//! The gzip parser plugin (M3 stage 2). RFC 1952; format notes: `docs/formats`.
//!
//! * Root node: `{members}`. One `stream` child per gzip member, in order, with the header fields
//!   (`mtime`, `os`, `xfl`, `flags`, `name`, `comment`, `extra`), the trailer (`crc32`, `isize`) and the
//!   checks (`crc_ok`, `size_ok`, `header_crc_ok`). A member node exists once its end is known, so
//!   an unfinished member is added together with the error that stopped it.
//! * Under each member a `data` leaf whose span is the decompressed bytes (a derived source made by
//!   the `deflate` codec and named `dat+gzip:/`), and, when the data is recognisable (tar, zip, gzip,
//!   or a `.safetensors` / `.tar` name), a thunk of that parser over the same span.
//! * The data is decompressed lazily by the host; this plugin asks only how the stream ended (to find
//!   the trailer) and for the crc32 of the output (the `digest` primitive), and reads 512 bytes to
//!   recognise the content.
//! * Errors: bad magic `malformed`; the input ending inside a header, a stream or a trailer
//!   `truncated` (the member stays with the data decoded so far); a crc32 or isize mismatch is an
//!   error on the member node and the walk goes on. Bytes after the last member that are not another
//!   member become a `trailing` node.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod fields;

mod judge;

use alloc::vec;
use alloc::vec::Vec;
use pparse_digest::crc32;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::{Flow, Live, State};
use pparse_sdk::msg::fields::Asked;
use pparse_sdk::msg::*;
use pparse_sdk::msg::hunt::{Number, Tag, Test};
use pparse_sdk::pool::*;
use pparse_sdk::{Fields, Judged, Plugin, export_plugin};

const HEADER_WINDOW: u64 = 4096;
const MAX_HEADER: u64 = 1 << 20;

const HEADER: u64 = 0;
const DERIVE: u64 = 1;
const DERIVED: u64 = 2;
const TRAILER: u64 = 3;
const DIGEST: u64 = 4;
const IDENTIFY: u64 = 5;
const NEXT: u64 = 6;

// Request ids.
const R_BYTES: u64 = 1;
const R_DERIVE: u64 = 2;
const R_DERIVED: u64 = 3;
const R_TRAILER: u64 = 4;
const R_DIGEST: u64 = 5;
const R_IDENT: u64 = 6;
const R_NEXT: u64 = 7;

// How a member ended.
const E_NONE: u64 = 0;
const E_TRUNC_STREAM: u64 = 1;
const E_BAD_STREAM: u64 = 2;
const E_TRUNC_TRAILER: u64 = 3;
const E_LIMIT: u64 = 4;

#[derive(Default)]
pub struct Gzip {
    live: Live<St>,
}

struct St {
    phase: u64,
    /// Absolute offset of the current member.
    pos: u64,
    idx: u64,
    hdr_win: u64,
    sid: u64,
    /// Output length, input used by the deflate stream (from the payload start).
    length: u64,
    used: u64,
    end: u64,
    crc: u64,
    isize: u64,
    crc_ok: u64,
    hdr: Vec<u8>,
}

impl St {
    fn new(pos: u64) -> St {
        St { phase: HEADER, pos, idx: 0, hdr_win: HEADER_WINDOW, sid: 0, length: 0, used: 0, end: E_NONE, crc: 0, isize: 0, crc_ok: 2, hdr: Vec::new() }
    }
}

impl State for St {
    fn decode(v: &Value, span: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::new(span.offset));
        }
        let mut r = StateReader::new(v, "g")?;
        Some(St {
            phase: r.u64()?,
            pos: r.u64()?,
            idx: r.u64()?,
            hdr_win: r.u64()?,
            sid: r.u64()?,
            length: r.u64()?,
            used: r.u64()?,
            end: r.u64()?,
            crc: r.u64()?,
            isize: r.u64()?,
            crc_ok: r.u64()?,
            hdr: r.bytes()?.to_vec(),
        })
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        PV::List(vec![
            PV::Str("g"),
            PV::int(self.phase),
            PV::int(self.pos),
            PV::int(self.idx),
            PV::int(self.hdr_win),
            PV::int(self.sid),
            PV::int(self.length),
            PV::int(self.used),
            PV::int(self.end),
            PV::int(self.crc),
            PV::int(self.isize),
            PV::int(self.crc_ok),
            pool.bytes(&self.hdr),
        ])
    }
}

/// A parsed member header.
struct Header {
    len: usize,
    flags: u8,
    mtime: u32,
    xfl: u8,
    os: u8,
    extra: Option<(usize, usize)>,
    name: Option<(usize, usize)>,
    comment: Option<(usize, usize)>,
    header_crc_ok: Option<bool>,
}

enum Parse {
    Ok(Header),
    /// The bytes end before the header does.
    More,
    Bad(&'static str),
}

fn cstring(d: &[u8], from: usize) -> Result<(usize, usize), ()> {
    match d[from.min(d.len())..].iter().position(|b| *b == 0) {
        Some(n) => Ok((from, from + n)),
        None => Err(()),
    }
}

fn parse_header(d: &[u8]) -> Parse {
    if d.len() < 2 {
        return Parse::More;
    }
    if d[0] != 0x1f || d[1] != 0x8b {
        return Parse::Bad("not a gzip member (bad magic)");
    }
    if d.len() < 10 {
        return Parse::More;
    }
    if d[2] != 8 {
        return Parse::Bad("unsupported gzip compression method");
    }
    let flags = d[3];
    if flags & 0xe0 != 0 {
        return Parse::Bad("reserved gzip flag bits are set");
    }
    let mut h = Header {
        len: 10,
        flags,
        mtime: u32::from_le_bytes([d[4], d[5], d[6], d[7]]),
        xfl: d[8],
        os: d[9],
        extra: None,
        name: None,
        comment: None,
        header_crc_ok: None,
    };
    if flags & 4 != 0 {
        if d.len() < h.len + 2 {
            return Parse::More;
        }
        let n = u16::from_le_bytes([d[h.len], d[h.len + 1]]) as usize;
        h.extra = Some((h.len + 2, h.len + 2 + n));
        h.len += 2 + n;
        if d.len() < h.len {
            return Parse::More;
        }
    }
    for (bit, slot) in [(8u8, 0), (16, 1)] {
        if flags & bit != 0 {
            match cstring(d, h.len) {
                Ok((a, b)) => {
                    if slot == 0 {
                        h.name = Some((a, b));
                    } else {
                        h.comment = Some((a, b));
                    }
                    h.len = b + 1;
                }
                Err(()) => return Parse::More,
            }
        }
    }
    if flags & 2 != 0 {
        if d.len() < h.len + 2 {
            return Parse::More;
        }
        let stored = u16::from_le_bytes([d[h.len], d[h.len + 1]]);
        h.header_crc_ok = Some((crc32(&d[..h.len]) & 0xffff) as u16 == stored);
        h.len += 2;
    }
    Parse::Ok(h)
}

fn window<'a, 'b>(input: &'b Input<'a>, id: u64) -> Option<&'b Window<'a>> {
    input.windows.iter().find(|w| w.request == id)
}

fn reply<'a, 'b>(input: &'b Input<'a>, id: u64) -> Option<&'b ReplyResult<'a>> {
    input.replies.iter().find(|r| r.id == id).map(|r| &r.result)
}

fn field(h: &Header, hdr: &[u8], r: Option<(usize, usize)>) -> Option<Vec<u8>> {
    let _ = h;
    r.map(|(a, b)| hdr[a..b].to_vec())
}

impl Gzip {
    fn advance(pool: &mut Pool, ops: &mut Vec<POp>, st: &mut St, input: &Input) -> Flow {
        let span = input.span;
        let span_end = span.offset + span.length;
        match st.phase {
            HEADER => {
                if st.pos >= span_end {
                    if st.idx == 0 {
                        ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Truncated, message: "the file is empty" });
                        return Flow::Fail(ErrorCode::Truncated, "the file is empty");
                    }
                    return Flow::Done(span.length);
                }
                let Some(w) = window(input, R_BYTES) else {
                    let length = st.hdr_win.min(span_end - st.pos);
                    return Flow::Wait(vec![PReq::Bytes { id: R_BYTES, ranges: vec![Range { source: span.source, offset: st.pos, length }] }]);
                };
                match parse_header(w.data) {
                    Parse::Bad(m) => {
                        if st.idx == 0 {
                            ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Malformed, message: m });
                            Flow::Fail(ErrorCode::Malformed, m)
                        } else {
                            Self::trailing(ops, st, span)
                        }
                    }
                    Parse::More if (w.data.len() as u64) >= st.hdr_win.min(span_end - st.pos) && st.hdr_win < MAX_HEADER && (w.data.len() as u64) < span_end - st.pos => {
                        st.hdr_win *= 2;
                        Flow::Again
                    }
                    Parse::More => {
                        ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Truncated, message: "the file ends inside a gzip member header" });
                        Flow::Fail(ErrorCode::Truncated, "the file ends inside a gzip member header")
                    }
                    Parse::Ok(h) => {
                        st.hdr = w.data[..h.len].to_vec();
                        st.phase = DERIVE;
                        Flow::Again
                    }
                }
            }
            DERIVE => {
                let payload = st.pos + st.hdr.len() as u64;
                let Some(r) = reply(input, R_DERIVE) else {
                    let params = PV::map(vec![("format", PV::Str("raw")), ("name", PV::Str("gzip"))]);
                    return Flow::Wait(vec![PReq::Derive { id: R_DERIVE, codec: "deflate", params, inputs: vec![Span { source: span.source, offset: payload, length: span_end - payload }] }]);
                };
                match r {
                    ReplyResult::Source(s) => {
                        st.sid = *s;
                        st.phase = DERIVED;
                        Flow::Again
                    }
                    ReplyResult::Error(e) if e.code == ErrorCode::Limit => Flow::Fail(ErrorCode::Limit, "the data is not decoded: archives nest too deep"),
                    _ => Flow::Fail(ErrorCode::Unsupported, "the deflate codec is not available"),
                }
            }
            DERIVED => {
                let Some(r) = reply(input, R_DERIVED) else {
                    return Flow::Wait(vec![PReq::Derived { id: R_DERIVED, source: st.sid }]);
                };
                let ReplyResult::Derived { length, consumed, error } = r else { return Flow::Fail(ErrorCode::Internal, "unexpected reply") };
                st.length = *length;
                match (consumed, error) {
                    (Some(n), None) => {
                        st.used = *n;
                        st.phase = TRAILER;
                    }
                    (_, Some(e)) => {
                        st.end = match e.code {
                            ErrorCode::Truncated => E_TRUNC_STREAM,
                            // The host stopped, and nothing is known to be wrong.
                            ErrorCode::Limit => E_LIMIT,
                            _ => E_BAD_STREAM,
                        };
                        st.phase = IDENTIFY;
                    }
                    _ => return Flow::Fail(ErrorCode::Internal, "unexpected reply"),
                }
                Flow::Again
            }
            TRAILER => {
                let at = st.pos + st.hdr.len() as u64 + st.used;
                let Some(w) = window(input, R_TRAILER) else {
                    let length = 8u64.min(span_end.saturating_sub(at));
                    return Flow::Wait(vec![PReq::Bytes { id: R_TRAILER, ranges: vec![Range { source: span.source, offset: at, length }] }]);
                };
                if w.data.len() < 8 {
                    st.end = E_TRUNC_TRAILER;
                    st.phase = IDENTIFY;
                    return Flow::Again;
                }
                st.crc = u32::from_le_bytes([w.data[0], w.data[1], w.data[2], w.data[3]]) as u64;
                st.isize = u32::from_le_bytes([w.data[4], w.data[5], w.data[6], w.data[7]]) as u64;
                st.phase = DIGEST;
                Flow::Again
            }
            DIGEST => {
                let Some(r) = reply(input, R_DIGEST) else {
                    if st.length == 0 {
                        // The crc32 of nothing is 0; no request needed.
                        st.crc_ok = (st.crc == 0) as u64;
                        st.phase = IDENTIFY;
                        return Flow::Again;
                    }
                    return Flow::Wait(vec![PReq::Digest { id: R_DIGEST, algorithm: Algorithm::Crc32, range: Range { source: st.sid, offset: 0, length: st.length } }]);
                };
                match r {
                    ReplyResult::Digest(d) if d.len() == 4 => {
                        st.crc_ok = (u32::from_be_bytes([d[0], d[1], d[2], d[3]]) as u64 == st.crc) as u64;
                        st.phase = IDENTIFY;
                        Flow::Again
                    }
                    _ => Flow::Fail(ErrorCode::Internal, "the crc32 of the data could not be computed"),
                }
            }
            IDENTIFY => {
                if st.length > 0 && !input.replies.iter().any(|r| r.id == R_IDENT) {
                    let name = match parse_header(&st.hdr) {
                        Parse::Ok(h) => field(&h, &st.hdr, h.name),
                        _ => None,
                    };
                    let name = pool.file_name(name.as_deref().unwrap_or(&[]));
                    return Flow::Wait(vec![PReq::Identify { id: R_IDENT, name, range: Range { source: st.sid, offset: 0, length: st.length } }]);
                }
                Self::add_member(pool, ops, st, input)
            }
            NEXT => {
                let Some(w) = window(input, R_NEXT) else {
                    return Flow::Wait(vec![PReq::Bytes { id: R_NEXT, ranges: vec![Range { source: span.source, offset: st.pos, length: 2.min(span_end - st.pos) }] }]);
                };
                if w.data.starts_with(&[0x1f, 0x8b]) || w.data == [0x1f] {
                    // A lone 0x1f at the end is a cut magic, not trailing data: the header phase says so.
                    st.phase = HEADER;
                    st.hdr_win = HEADER_WINDOW;
                    Flow::Again
                } else {
                    Self::trailing(ops, st, span)
                }
            }
            _ => Flow::Fail(ErrorCode::Internal, "unknown state"),
        }
    }

    fn trailing(ops: &mut Vec<POp>, st: &St, span: Span) -> Flow {
        let local = ops.len() as u64;
        ops.push(POp::Add {
            local,
            parent: NodeTarget::SelfNode,
            kind: "trailing",
            span: Some(Span { source: span.source, offset: st.pos, length: span.offset + span.length - st.pos }),
            value: PV::Null,
        });
        Flow::Done(span.length)
    }

    fn add_member(pool: &mut Pool, ops: &mut Vec<POp>, st: &mut St, input: &Input) -> Flow {
        let span = input.span;
        let span_end = span.offset + span.length;
        let hdr = st.hdr.clone();
        let Parse::Ok(h) = parse_header(&hdr) else { return Flow::Fail(ErrorCode::Internal, "stored header does not parse") };
        let payload = st.pos + hdr.len() as u64;
        let complete = st.end == E_NONE;
        let member_end = if complete { payload + st.used + 8 } else { span_end };
        let name = field(&h, &hdr, h.name);
        let mut m: Vec<(&'static str, PV)> = vec![
            ("index", PV::int(st.idx)),
            ("flags", PV::int(h.flags as u64)),
            ("mtime", PV::int(h.mtime as u64)),
            ("xfl", PV::int(h.xfl as u64)),
            ("os", PV::int(h.os as u64)),
        ];
        if let Some(n) = &name {
            m.push(("name", pool.text(n)));
        }
        if let Some(c) = field(&h, &hdr, h.comment) {
            m.push(("comment", pool.text(&c)));
        }
        if let Some(e) = field(&h, &hdr, h.extra) {
            m.push(("extra", pool.bytes(&e)));
        }
        if let Some(ok) = h.header_crc_ok {
            m.push(("header_crc_ok", PV::Bool(ok)));
        }
        m.push(("data_length", PV::int(st.length)));
        if complete {
            m.push(("crc32", PV::int(st.crc)));
            m.push(("isize", PV::int(st.isize)));
            m.push(("crc_ok", PV::Bool(st.crc_ok == 1)));
            m.push(("size_ok", PV::Bool(st.isize == st.length & 0xffff_ffff)));
        }
        let member = ops.len() as u64;
        ops.push(POp::Add {
            local: member,
            parent: NodeTarget::SelfNode,
            kind: "stream",
            span: Some(Span { source: span.source, offset: st.pos, length: member_end - st.pos }),
            value: PV::map(m),
        });
        let data = ops.len() as u64;
        ops.push(POp::Add {
            local: data,
            parent: NodeTarget::Local(member),
            kind: "data",
            span: Some(Span { source: st.sid, offset: 0, length: st.length }),
            value: PV::Null,
        });
        if let Some((parser, fixed)) = pool.identified(input, R_IDENT) {
            let local = ops.len() as u64;
            ops.push(POp::Thunk {
                local,
                parent: NodeTarget::Local(data),
                parser,
                fixed,
                init: PV::Null,
                span: Span { source: st.sid, offset: 0, length: st.length },
                required: false,
                kind: None,
            });
        }
        let node = NodeTarget::Local(member);
        let (code, msg) = match st.end {
            E_TRUNC_STREAM => (Some(ErrorCode::Truncated), "the file ends inside the deflate stream"),
            E_BAD_STREAM => (Some(ErrorCode::Malformed), "the deflate stream is not valid"),
            E_LIMIT => (Some(ErrorCode::Limit), "the data is not decoded to its end: a limit is reached"),
            E_TRUNC_TRAILER => (Some(ErrorCode::Truncated), "the file ends inside the gzip trailer"),
            _ => (None, ""),
        };
        if let Some(code) = code {
            if st.end != E_TRUNC_TRAILER {
                // The decoded data is as long as the stream got: it is cut itself, not just its member.
                ops.push(POp::Error { node: NodeTarget::Local(data), code, message: msg });
            }
            ops.push(POp::Error { node, code, message: msg });
            ops.push(POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str("members")], value: PV::int(st.idx + 1) });
            return Flow::Fail(code, msg);
        }
        if st.crc_ok != 1 {
            ops.push(POp::Error { node, code: ErrorCode::Malformed, message: "the crc32 of the data does not match the trailer" });
        }
        if st.isize != st.length & 0xffff_ffff {
            ops.push(POp::Error { node, code: ErrorCode::Malformed, message: "the size in the trailer does not match the data" });
        }
        ops.push(POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str("members")], value: PV::int(st.idx + 1) });
        st.pos = member_end;
        st.idx += 1;
        st.sid = 0;
        st.hdr.clear();
        st.end = E_NONE;
        st.crc_ok = 2;
        if st.pos >= span_end {
            return Flow::Done(span.length);
        }
        st.phase = NEXT;
        Flow::Again
    }
}

impl Plugin for Gzip {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "gzip",
            version: "0.1.1",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Fields],
            identification: Identification {
                extensions: vec![".gz"],
                magic: vec![(0, &[0x1f, 0x8b, 0x08])],
                rank: Rank::Magic,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                tags: Some(vec![
                    // Known flags; what a compressor says about itself is mostly one of these.
                    Tag::at("member", 0, &[0x1f, 0x8b, 0x08]).required(3, Number::U8, Test::Range(0, 31)).supporting(8, Number::U8, Test::In(vec![0, 2, 4])),
                ]),
                // IANA has registered it.
                mime: Some("application/gzip"),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["dat+gzip"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(offset, input)
    }

    fn new() -> Self {
        Gzip::default()
    }

    const FIELDS: bool = true;

    fn fields<'a>(&mut self, asked: &'a Asked<'a>, input: &'a Input<'a>) -> Fields<'a> {
        fields::fields(asked, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.live.step(input, |cx, st| Self::advance(cx.pool, &mut cx.ops, st, input))
    }
}

export_plugin!(pparse_plugin_v1_gzip, Gzip);
