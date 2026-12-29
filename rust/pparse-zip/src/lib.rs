//! The zip parser (PKWARE APPNOTE 6.3, with zip64), for the plugin `zip` and for those of formats that add something to an archive: they run
//! [`Zip::advance`] with a state of their own and see each entry in [`St::last`].
//!
//! * Root node: `{entries}` (and `forward: true` when there was no central directory). One `entry` child per member (value: `name`, `method`, `flags`, `crc32`,
//!   `compressed_size`, `uncompressed_size`, `mod_time`, `mod_date`, `local_offset`, `data_offset`,
//!   `crc_ok`) with a `data` leaf: the member's bytes (stored: a span of the file; deflated: a source derived
//!   with the `deflate` codec, `dat+zip:/`) and, when the bytes are recognisable (tar, zip, gzip, or a
//!   `.safetensors` / `.json` name), a thunk of that parser over them.
//! * With a central directory (found by a bounded backward search for the end record, zip64 record and
//!   locator included) the entries come from it, in its order; a local header that disagrees with it is
//!   an error on the entry. Without one (a cut file, or one that was never finished) the local headers are
//!   walked forward, data descriptors (with or without signature, 32 or 64 bit sizes) included, and the root
//!   gets a `truncated` error: the entries found stay.
//! * Entries are processed one at a time (about six waits each); a member's crc32 is checked with the
//!   `digest` primitive over its bytes. Names are kept as the bytes in the file (text when UTF-8).
//!
//! A format built on zip asks for this parser as an `"array"` child, whose items are the entries: `deref`
//! pages give their values. The fixed state may be `{verify: false, identify: false}` to leave the members' bytes
//! unread (no crc32 check) and their content alone. With `parsers: [[name, parser, fixed], ...]` the parent says what
//! an entry is: the entry called `name`, in any directory, gets that parser with that fixed state. What is parsed
//! from an entry is always a thunk under the entry's `data` node.
//!
//! The `npz` profile is an archive of `.npy` members (`numpy.savez`): the same tree, and each member is opened by the
//! numpy parser because of what it is, like in any archive.
//!
//! Methods: stored, deflate, bzip2 (12), LZMA (14), zstd (93, 20), xz (95).
//!
//! Not done: encryption, split archives, deflate64, PPMd and other methods (the entry and its span are listed,
//! the data node has no content and the entry an `unsupported` error), stored members under a data
//! descriptor without sizes (an `unsupported` error ends the walk).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod fields;
pub use fields::fields;

mod judge;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::{Value, encode_value};
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::fields::Asked;
use pparse_sdk::msg::*;
use pparse_sdk::msg::hunt::{Judge, Number, Tag, Test};
use pparse_sdk::pool::*;
use pparse_sdk::zip::{TAIL, directory, find_eocd, names, u16_at, u32_at, u64_at};
use pparse_sdk::{Fields, Judged, Plugin, Probe};

const REC_WIN: u64 = 1024;
const MAX_REC: u64 = 1 << 20;
/// How much of the directory a profile's probe reads.
const PROBE_NAMES: u64 = 128 << 10;

// Phases.
const FIND: u64 = 0;
const Z64_REC: u64 = 2;
const ENTRY: u64 = 3; // read the central record (or, forward, the local header)
const LOCAL: u64 = 4;
const DERIVE: u64 = 5;
const DERIVED: u64 = 6;
const DESC: u64 = 7;
const DIGEST: u64 = 8;
const IDENTIFY: u64 = 9;
const SCAN: u64 = 10; // forward: where stored data of unknown size ends

// Request ids.
const R_TAIL: u64 = 1;
const R_Z64: u64 = 3;
const R_REC: u64 = 4;
const R_LOCAL: u64 = 2;
const R_DERIVE: u64 = 6;
const R_DERIVED: u64 = 7;
const R_DESC: u64 = 8;
const R_DIGEST: u64 = 9;
const R_IDENT: u64 = 10;
const R_SCAN: u64 = 11;
const R_FOUND: u64 = 12;
const R_PROPS: u64 = 13;

/// The method LZMA: two bytes with a version, two with the length of the properties, five with these, then the data.
const LZMA: u64 = 14;
const LZMA_HEADER: u64 = 9;

#[derive(Default)]
pub struct Zip {
    live: Live<St>,
    opts: Opts,
}

/// From the fixed state.
pub struct Opts {
    verify: bool,
    identify: bool,
    parsers: Vec<Named>,
    /// A profile's archives hold only members whose names end with this.
    suffix: Vec<u8>,
    /// Read an entry as Android does: it doesn't look at the flag for encryption, and what isn't deflated is stored.
    pub android: bool,
}

/// What the parent says the entries called `name` are.
struct Named {
    name: Vec<u8>,
    parser: Vec<u8>,
    /// An encoded Value.
    fixed: Vec<u8>,
    /// The kind of node it makes, if the parent wants to page through it.
    kind: Option<&'static str>,
}

impl Opts {
    pub fn android() -> Opts {
        Opts { android: true, ..Opts::default() }
    }

    /// Fixed state: null (the defaults) or `{verify: bool, identify: bool, parsers: [[name, parser, fixed, kind?], ...],
    /// suffix: text}`. The suffix is for the probe of a profile.
    pub fn read(&mut self, value: &Value<'_>) {
        if let Value::Map(pairs) = value {
            for (k, v) in pairs {
                match (k, v) {
                    (Value::Text("verify"), Value::Bool(b)) => self.verify = *b,
                    (Value::Text("identify"), Value::Bool(b)) => self.identify = *b,
                    (Value::Text("suffix"), Value::Text(s)) => self.suffix = s.as_bytes().to_vec(),
                    (Value::Text("parsers"), Value::List(rows)) => {
                        for row in rows {
                            let Value::List(row) = row else { continue };
                            let [Value::Text(name), Value::Text(parser), fixed, more @ ..] = row.as_slice() else { continue };
                            let kind = match more.first() {
                                Some(Value::Text("array")) => Some("array"),
                                Some(Value::Text("object")) => Some("object"),
                                _ => None,
                            };
                            let mut bytes = Vec::new();
                            encode_value(&mut bytes, fixed);
                            self.parsers.push(Named { name: name.as_bytes().to_vec(), parser: parser.as_bytes().to_vec(), fixed: bytes, kind });
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn named(&self, entry: &[u8]) -> Option<&Named> {
        self.parsers.iter().find(|n| entry.strip_suffix(n.name.as_slice()).is_some_and(|dir| dir.is_empty() || dir.ends_with(b"/")))
    }
}

impl Default for Opts {
    fn default() -> Self {
        Opts { verify: true, identify: true, parsers: Vec::new(), suffix: Vec::new(), android: false }
    }
}

/// An entry whose nodes were just made.
pub struct Entry {
    /// The number of its node in the output.
    pub local: u64,
    pub name: Vec<u8>,
    pub method: u64,
    pub encrypted: bool,
    /// Nothing was wrong with it.
    pub whole: bool,
    /// Its data, unpacked.
    pub data: Option<Span>,
    pub data_offset: u64,
}

pub struct St {
    phase: u64,
    /// 1 when walking local headers (no central directory).
    pub fwd: u64,
    base: u64,
    total: u64,
    idx: u64,
    cd_pos: u64,
    cd_end: u64,
    /// Forward walk: where the next local header is.
    pos: u64,
    win: u64,
    sid: u64,
    length: u64,
    used: u64,
    desc: u64,
    crc_ok: u64,
    /// The central record (or, forward, the local header) of the current entry, and its local header.
    rec: Vec<u8>,
    local: Vec<u8>,
    /// Set by the step that makes an entry. Whoever wants it takes it then: it is not saved.
    pub last: Option<Entry>,
}

impl St {
    /// Where the directory begins, once that is known and before the first entry was read.
    pub fn directory(&self) -> Option<u64> {
        (self.phase == ENTRY && self.idx == 0 && self.fwd == 0).then_some(self.cd_pos)
    }

    fn new(start: u64) -> St {
        St { phase: FIND, fwd: 0, base: start, total: 0, idx: 0, cd_pos: 0, cd_end: 0, pos: start, win: REC_WIN, sid: 0, length: 0, used: 0, desc: 0, crc_ok: 2, rec: Vec::new(), local: Vec::new(), last: None }
    }
}

impl State for St {
    fn decode(v: &Value, span: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::new(span.offset));
        }
        let mut r = StateReader::new(v, "z")?;
        Some(St {
            phase: r.u64()?,
            fwd: r.u64()?,
            base: r.u64()?,
            total: r.u64()?,
            idx: r.u64()?,
            cd_pos: r.u64()?,
            cd_end: r.u64()?,
            pos: r.u64()?,
            win: r.u64()?,
            sid: r.u64()?,
            length: r.u64()?,
            used: r.u64()?,
            desc: r.u64()?,
            crc_ok: r.u64()?,
            rec: r.bytes()?.to_vec(),
            local: r.bytes()?.to_vec(),
            last: None,
        })
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        PV::List(vec![
            PV::Str("z"),
            PV::int(self.phase),
            PV::int(self.fwd),
            PV::int(self.base),
            PV::int(self.total),
            PV::int(self.idx),
            PV::int(self.cd_pos),
            PV::int(self.cd_end),
            PV::int(self.pos),
            PV::int(self.win),
            PV::int(self.sid),
            PV::int(self.length),
            PV::int(self.used),
            PV::int(self.desc),
            PV::int(self.crc_ok),
            pool.bytes(&self.rec),
            pool.bytes(&self.local),
        ])
    }
}

/// What an entry's records say, merged (the central record wins; forward, the local header only).
#[derive(Default, Clone)]
struct Meta {
    flags: u64,
    /// How it is read, and what the archive says.
    method: u64,
    stored: u64,
    mtime: u64,
    mdate: u64,
    crc: u64,
    csize: u64,
    usize_: u64,
    lo: u64,
    name: (usize, usize),
    /// Local header: name and extra lengths, and its length.
    local_len: u64,
    /// Sizes of the record: zip64 extra consumed or not (a placeholder not resolved is an error).
    bad: Option<&'static str>,
    /// The record's total length.
    rec_len: u64,
}

impl Meta {
    /// The entry's name in the record this came from.
    fn name<'r>(&self, rec: &'r [u8]) -> &'r [u8] {
        rec.get(self.name.0..self.name.0 + self.name.1).unwrap_or(&[])
    }
}

/// Applies a zip64 extra field (id 1) to the placeholders it replaces, in the order the standard fixes.
fn zip64(extra: &[u8], m: &mut Meta, central: bool) {
    let mut at = 0;
    while at + 4 <= extra.len() {
        let id = u16_at(extra, at).unwrap_or(0);
        let len = u16_at(extra, at + 2).unwrap_or(0) as usize;
        let body = extra.get(at + 4..at + 4 + len).unwrap_or(&[]);
        if id == 1 {
            let mut o = 0;
            let mut take = |slot: &mut u64, flag: bool, bad: &mut Option<&'static str>| {
                if flag {
                    match u64_at(body, o) {
                        Some(v) => {
                            *slot = v;
                            o += 8;
                        }
                        None => *bad = Some("the zip64 extra field is too short"),
                    }
                }
            };
            let (us, cs, lo) = (m.usize_ == 0xFFFF_FFFF, m.csize == 0xFFFF_FFFF, central && m.lo == 0xFFFF_FFFF);
            let mut bad = m.bad;
            take(&mut m.usize_, us, &mut bad);
            take(&mut m.csize, cs, &mut bad);
            take(&mut m.lo, lo, &mut bad);
            m.bad = bad;
            return;
        }
        at += 4 + len;
    }
    if m.usize_ == 0xFFFF_FFFF || m.csize == 0xFFFF_FFFF || (central && m.lo == 0xFFFF_FFFF) {
        m.bad = Some("a size or offset is a zip64 placeholder and there is no zip64 extra field");
    }
}

/// Parses a central record; `None` when more bytes are needed or it is not one.
fn central(b: &[u8]) -> Result<Meta, bool> {
    if b.len() < 46 {
        return Err(true);
    }
    if &b[..4] != b"PK\x01\x02" {
        return Err(false);
    }
    let (nlen, elen, clen) = (u16_at(b, 28).unwrap_or(0) as usize, u16_at(b, 30).unwrap_or(0) as usize, u16_at(b, 32).unwrap_or(0) as usize);
    let total = 46 + nlen + elen + clen;
    if b.len() < total {
        return Err(true);
    }
    let mut m = Meta {
        flags: u16_at(b, 8).unwrap_or(0),
        method: u16_at(b, 10).unwrap_or(0),
        mtime: u16_at(b, 12).unwrap_or(0),
        mdate: u16_at(b, 14).unwrap_or(0),
        crc: u32_at(b, 16).unwrap_or(0),
        csize: u32_at(b, 20).unwrap_or(0),
        usize_: u32_at(b, 24).unwrap_or(0),
        lo: u32_at(b, 42).unwrap_or(0),
        name: (46, nlen),
        rec_len: total as u64,
        ..Meta::default()
    };
    zip64(&b[46 + nlen..46 + nlen + elen], &mut m, true);
    Ok(m)
}

/// Parses a local header (the same: `Err(true)` for more bytes). Sizes may be zero under a descriptor.
fn local(b: &[u8]) -> Result<Meta, bool> {
    if b.len() < 30 {
        return Err(true);
    }
    if &b[..4] != b"PK\x03\x04" {
        return Err(false);
    }
    let (nlen, elen) = (u16_at(b, 26).unwrap_or(0) as usize, u16_at(b, 28).unwrap_or(0) as usize);
    let total = 30 + nlen + elen;
    if b.len() < total {
        return Err(true);
    }
    let mut m = Meta {
        flags: u16_at(b, 6).unwrap_or(0),
        method: u16_at(b, 8).unwrap_or(0),
        mtime: u16_at(b, 10).unwrap_or(0),
        mdate: u16_at(b, 12).unwrap_or(0),
        crc: u32_at(b, 14).unwrap_or(0),
        csize: u32_at(b, 18).unwrap_or(0),
        usize_: u32_at(b, 22).unwrap_or(0),
        name: (30, nlen),
        local_len: total as u64,
        rec_len: total as u64,
        ..Meta::default()
    };
    if m.flags & 8 == 0 || m.csize != 0 || m.usize_ != 0 {
        zip64(&b[30 + nlen..total], &mut m, false);
    }
    Ok(m)
}

fn window<'a, 'b>(input: &'b Input<'a>, id: u64) -> Option<&'b Window<'a>> {
    input.windows.iter().find(|w| w.request == id)
}

fn reply<'a, 'b>(input: &'b Input<'a>, id: u64) -> Option<&'b ReplyResult<'a>> {
    input.replies.iter().find(|r| r.id == id).map(|r| &r.result)
}

fn bytes_req(id: u64, source: u64, offset: u64, length: u64) -> Flow {
    Flow::Wait(vec![PReq::Bytes { id, ranges: vec![Range { source, offset, length }] }])
}

/// The codec of a method, and its parameters but for LZMA's, which are in the data.
fn codec(method: u64) -> Option<(&'static str, Vec<(&'static str, PV)>)> {
    let (codec, format) = match method {
        8 => ("deflate", Some("raw")),
        12 => ("bzip2", None),
        LZMA => ("lzma", Some("raw")),
        20 | 93 => ("zstd", None),
        95 => ("lzma", Some("xz")),
        _ => return None,
    };
    let mut params = vec![("name", PV::Str("zip"))];
    params.extend(format.map(|f| ("format", PV::Str(f))));
    Some((codec, params))
}

impl Zip {
    pub fn advance(cx: &mut Cx, st: &mut St, input: &Input, opts: &Opts) -> Flow {
        let span = input.span;
        let src = span.source;
        let end = span.offset + span.length;
        match st.phase {
            FIND => {
                let want = TAIL.min(span.length);
                let from = end - want;
                let Some(w) = window(input, R_TAIL) else { return bytes_req(R_TAIL, src, from, want) };
                // A window can end early because the step takes no more bytes: then the rest comes next.
                st.rec.extend_from_slice(w.data);
                let have = st.rec.len() as u64;
                if !w.data.is_empty() && have < want {
                    return bytes_req(R_TAIL, src, from + have, want - have);
                }
                let tail = core::mem::take(&mut st.rec);
                if span.length == 0 {
                    cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Truncated, message: "the file is empty" });
                    return Flow::Fail(ErrorCode::Truncated, "the file is empty");
                }
                let Some(i) = find_eocd(&tail) else {
                    return Self::to_forward(cx, st, input);
                };
                let e = &tail[i..];
                let (mut total, mut cd_size, mut cd_off) = (u16_at(e, 10).unwrap_or(0), u32_at(e, 12).unwrap_or(0), u32_at(e, 16).unwrap_or(0));
                let eocd_at = from + i as u64;
                let single = |d: u64| d == 0 || d == 0xFFFF;
                if !single(u16_at(e, 4).unwrap_or(0)) || !single(u16_at(e, 6).unwrap_or(0)) {
                    cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Unsupported, message: "multi-disk archives are not supported" });
                    return Flow::Fail(ErrorCode::Unsupported, "multi-disk archives are not supported");
                }
                // A locator right before the end record means a zip64 record too, also when the end record's own fields
                // are filled in (PyTorch writes both: without this the 76 bytes would look like a prefix).
                let locator = i >= 20 && &tail[i - 20..i - 16] == b"PK\x06\x07";
                if total == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_off == 0xFFFF_FFFF || locator {
                    // zip64: the locator sits right before this record.
                    if i >= 20 && &tail[i - 20..i - 16] == b"PK\x06\x07" {
                        let rec = u64_at(&tail, i - 20 + 8).unwrap_or(0);
                        st.cd_pos = rec; // the zip64 record's offset, read in the next phase
                        st.cd_end = eocd_at;
                        st.phase = Z64_REC;
                        return Flow::Again;
                    }
                    cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Malformed, message: "the end record asks for zip64 and there is no locator" });
                    return Flow::Fail(ErrorCode::Malformed, "the end record asks for zip64 and there is no locator");
                }
                // Anything in front of the archive (a prefix) shifts the offsets.
                let shift = eocd_at.saturating_sub(span.offset).saturating_sub(cd_size + cd_off);
                st.base = span.offset + shift;
                st.cd_pos = st.base + cd_off;
                st.cd_end = st.cd_pos + cd_size;
                st.total = total;
                total = 0;
                cd_size = 0;
                cd_off = 0;
                let _ = (total, cd_size, cd_off);
                st.phase = ENTRY;
                st.win = REC_WIN;
                Flow::Again
            }
            Z64_REC => {
                let at = st.base + st.cd_pos;
                let Some(w) = window(input, R_Z64) else { return bytes_req(R_Z64, src, at, 56.min(end.saturating_sub(at))) };
                if w.data.len() < 56 || &w.data[..4] != b"PK\x06\x06" {
                    cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Malformed, message: "the zip64 end record is missing" });
                    return Flow::Fail(ErrorCode::Malformed, "the zip64 end record is missing");
                }
                let (total, cd_size, cd_off) = (u64_at(w.data, 32).unwrap_or(0), u64_at(w.data, 40).unwrap_or(0), u64_at(w.data, 48).unwrap_or(0));
                let shift = st.cd_end.saturating_sub(span.offset).saturating_sub(cd_size + cd_off + 56 + 20).max(0);
                st.base = span.offset + shift.min(st.cd_end - span.offset);
                st.cd_pos = st.base + cd_off;
                st.cd_end = st.cd_pos + cd_size;
                st.total = total;
                st.phase = ENTRY;
                st.win = REC_WIN;
                Flow::Again
            }
            ENTRY => Self::entry(cx, st, input),
            LOCAL | DERIVE | DERIVED | DESC | DIGEST | IDENTIFY | SCAN => Self::member(cx, st, input, opts),
            _ => Flow::Fail(ErrorCode::Internal, "unknown state"),
        }
    }

    /// No usable central directory: walk local headers.
    fn to_forward(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Truncated, message: "the central directory is missing; the entries are read from the local headers" });
        cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str("forward")], value: PV::Bool(true) });
        st.fwd = 1;
        st.pos = input.span.offset;
        st.idx = 0;
        st.phase = ENTRY;
        st.win = REC_WIN;
        Flow::Again
    }

    fn entry(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        let span = input.span;
        let src = span.source;
        let end = span.offset + span.length;
        if st.fwd == 0 {
            if st.idx >= st.total {
                return Flow::Done(span.length);
            }
            let at = st.cd_pos;
            let avail = st.cd_end.min(end).saturating_sub(at);
            let want = st.win.min(avail);
            let Some(w) = window(input, R_REC) else { return bytes_req(R_REC, src, at, want) };
            match central(w.data) {
                Ok(m) => {
                    st.rec = w.data[..m.rec_len as usize].to_vec();
                    st.phase = LOCAL;
                    Flow::Again
                }
                Err(true) if (w.data.len() as u64) >= want && want < avail && st.win < MAX_REC => {
                    st.win *= 2;
                    Flow::Again
                }
                Err(true) => {
                    cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Truncated, message: "the central directory ends inside an entry" });
                    Flow::Fail(ErrorCode::Truncated, "the central directory ends inside an entry")
                }
                Err(false) => {
                    cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Malformed, message: "a central directory entry has a bad signature" });
                    Flow::Fail(ErrorCode::Malformed, "a central directory entry has a bad signature")
                }
            }
        } else {
            // Forward: the local header is the record.
            let at = st.pos;
            if at >= end {
                return Flow::Done(span.length);
            }
            let avail = end - at;
            let want = st.win.min(avail);
            let Some(w) = window(input, R_REC) else { return bytes_req(R_REC, src, at, want) };
            if w.data.len() >= 4 && &w.data[..4] != b"PK\x03\x04" {
                // The central directory (or something else) starts here: the walk is over.
                return Flow::Done(span.length);
            }
            match local(w.data) {
                Ok(m) => {
                    st.cd_pos = at;
                    st.rec = w.data[..m.rec_len as usize].to_vec();
                    st.local = st.rec.clone();
                    st.phase = LOCAL;
                    Flow::Again
                }
                Err(true) if (w.data.len() as u64) >= want && want < avail && st.win < MAX_REC => {
                    st.win *= 2;
                    Flow::Again
                }
                Err(_) => {
                    // The file ends inside a header: the walk ends and the root says so (it already does).
                    Flow::Done(span.length)
                }
            }
        }
    }

    /// The data of one member: local header check, decode, crc, what it is, nodes.
    fn member(cx: &mut Cx, st: &mut St, input: &Input, opts: &Opts) -> Flow {
        let span = input.span;
        let src = span.source;
        let end = span.offset + span.length;
        let fwd = st.fwd == 1;
        let m = if fwd { local(&st.rec) } else { central(&st.rec) };
        let Ok(mut m) = m else { return Flow::Fail(ErrorCode::Internal, "stored record does not parse") };
        m.stored = m.method;
        if opts.android && m.method != 0 && m.method != 8 {
            (m.method, m.csize) = (0, m.usize_);
        }
        if !fwd {
            m.lo += st.base - span.offset;
        } else {
            m.lo = st.cd_pos - span.offset;
        }
        let lo = span.offset + m.lo;
        match st.phase {
            LOCAL => {
                if fwd {
                    st.phase = DERIVE;
                    return Flow::Again;
                }
                let want = st.win.min(end.saturating_sub(lo));
                let Some(w) = window(input, R_LOCAL) else { return bytes_req(R_LOCAL, src, lo, want) };
                match local(w.data) {
                    Ok(l) => {
                        st.local = w.data[..l.rec_len as usize].to_vec();
                        st.phase = DERIVE;
                        Flow::Again
                    }
                    Err(true) if (w.data.len() as u64) >= want && want < end.saturating_sub(lo) && st.win < MAX_REC => {
                        st.win *= 2;
                        Flow::Again
                    }
                    Err(_) => {
                        // Truncated or wrong: keep the entry from the central record, without data.
                        st.local = Vec::new();
                        st.phase = DERIVE;
                        Flow::Again
                    }
                }
            }
            DERIVE => {
                let l = if st.local.is_empty() { None } else { local(&st.local).ok() };
                let Some(l) = l else {
                    return Self::emit(cx, st, &m, span, Some("the local header is missing or damaged"), None);
                };
                if (m.flags | l.flags) & 1 != 0 && !opts.android {
                    return Self::emit(cx, st, &m, span, Some("the entry is encrypted"), None);
                }
                let data_start = lo + l.local_len;
                let descriptor = fwd && l.flags & 8 != 0 && l.csize == 0;
                let csize = if fwd { if descriptor { u64::MAX } else { l.csize } } else { m.csize };
                // How long the data is was found with its descriptor.
                let csize = if st.desc > 0 { st.desc } else { csize };
                let codec = codec(m.method);
                if m.method != 0 && codec.is_none() {
                    return Self::emit(cx, st, &m, span, Some("this compression method is not supported"), None);
                }
                // Deflate data has an end of its own. The other codecs go on with a further stream behind it.
                if m.method == 0 || m.method != 8 && csize == u64::MAX {
                    if csize == u64::MAX {
                        // The size follows the data, in a descriptor.
                        st.used = data_start;
                        st.cd_end = data_start; // where to look on
                        st.phase = SCAN;
                        return Flow::Again;
                    }
                    if csize > end.saturating_sub(data_start) {
                        return Self::emit(cx, st, &m, span, Some("the file ends inside the data"), Some(ErrorCode::Truncated));
                    }
                    st.sid = src;
                    st.length = csize;
                    st.used = data_start;
                    st.desc = 0;
                    st.phase = DIGEST;
                    return Flow::Again;
                }
                let (codec, mut params) = codec.unwrap_or_default();
                let len = if csize == u64::MAX { end.saturating_sub(data_start) } else { csize.min(end.saturating_sub(data_start)) };
                let Some(r) = reply(input, R_DERIVE) else {
                    let mut data = Span { source: src, offset: data_start, length: len };
                    if m.method == LZMA {
                        let Some(w) = window(input, R_PROPS) else { return bytes_req(R_PROPS, src, data_start, LZMA_HEADER.min(len)) };
                        let Some(props) = w.data.get(4..LZMA_HEADER as usize).filter(|_| u16_at(w.data, 2) == Some(5)) else {
                            let cut = (w.data.len() as u64) < LZMA_HEADER;
                            let code = if cut { ErrorCode::Truncated } else { ErrorCode::Malformed };
                            return Self::emit(cx, st, &m, span, Some("the LZMA data has no valid properties"), Some(code));
                        };
                        params.push(("props", PV::Bytes(cx.pool.add_slice(props))));
                        // Without a mark at the end the size says where that is.
                        if m.flags & 2 == 0 {
                            params.push(("size", PV::int(if st.desc > 0 { st.length } else { m.usize_ })));
                        }
                        (data.offset, data.length) = (data.offset + LZMA_HEADER, len - LZMA_HEADER);
                    }
                    return Flow::Wait(vec![PReq::Derive { id: R_DERIVE, codec, params: PV::map(params), inputs: vec![data] }]);
                };
                if matches!(r, ReplyResult::Error(e) if e.code == ErrorCode::Limit) {
                    return Self::emit(cx, st, &m, span, Some("the data is not decoded: archives nest too deep"), Some(ErrorCode::Limit));
                }
                let ReplyResult::Source(s) = r else { return Self::emit(cx, st, &m, span, Some("the codec of the data is not available"), None) };
                st.sid = *s;
                st.phase = DERIVED;
                Flow::Again
            }
            SCAN => {
                // A descriptor is its signature, the crc and twice the size; the size tells it from data that looks like one.
                if let Some(w) = window(input, R_FOUND) {
                    let at = w.range.offset;
                    let (d, n) = (w.data, at - st.used);
                    let stored = m.method == 0;
                    let narrow = u32_at(d, 8) == Some(n) && (!stored || u32_at(d, 12) == Some(n));
                    let wide = u64_at(d, 8) == Some(n) && (!stored || u64_at(d, 16) == Some(n));
                    if !narrow && !wide {
                        st.cd_end = at + 1;
                        return Flow::Again;
                    }
                    st.desc = n;
                    if !stored {
                        // The unpacked size is only here too.
                        st.length = if narrow { u32_at(d, 12) } else { u64_at(d, 16) }.unwrap_or(0);
                        st.phase = DERIVE;
                        return Flow::Again;
                    }
                    st.total = u32_at(d, 4).unwrap_or(0) + (1 << 40);
                    st.pos = at + if narrow { 16 } else { 24 };
                    st.sid = src;
                    st.length = n;
                    st.phase = DIGEST;
                    return Flow::Again;
                }
                match reply(input, R_SCAN) {
                    None => {
                        let pattern = cx.pool.add_slice(b"PK\x07\x08");
                        let range = Range { source: src, offset: st.cd_end, length: end.saturating_sub(st.cd_end) };
                        Flow::Wait(vec![PReq::Scan { id: R_SCAN, pattern, range }])
                    }
                    Some(ReplyResult::Scan(Some(at))) => bytes_req(R_FOUND, src, *at, 24.min(end - at)),
                    Some(ReplyResult::Scan(None)) => Self::emit(cx, st, &m, span, Some("the file ends inside the data"), Some(ErrorCode::Truncated)),
                    _ => Flow::Fail(ErrorCode::Internal, "unexpected reply"),
                }
            }
            DERIVED => {
                let Some(r) = reply(input, R_DERIVED) else { return Flow::Wait(vec![PReq::Derived { id: R_DERIVED, source: st.sid }]) };
                let ReplyResult::Derived { length, consumed, error } = r else { return Flow::Fail(ErrorCode::Internal, "unexpected reply") };
                st.length = *length;
                match (consumed, error) {
                    (Some(n), None) => {
                        st.desc = *n + if m.method == LZMA { LZMA_HEADER } else { 0 };
                        st.phase = DESC;
                        Flow::Again
                    }
                    (_, Some(e)) => {
                        let msg = match (m.method, e.code) {
                            (8, ErrorCode::Limit) => "the data is not decoded to its end: a limit is reached",
                            (8, ErrorCode::Truncated) => "the file ends inside the deflate stream",
                            (8, _) => "the deflate stream is not valid",
                            (_, ErrorCode::Truncated) => "the file ends inside the data",
                            (_, ErrorCode::Unsupported | ErrorCode::Limit) => "the data is packed in a way that is not supported",
                            _ => "the packed data is not valid",
                        };
                        // What was decoded before the damage is there, as in gzip.
                        let data = Some(Span { source: st.sid, offset: 0, length: st.length }).filter(|d| d.length > 0);
                        Self::emit_with(cx, st, &m, span, data, Some(msg), Some(e.code))
                    }
                    _ => Flow::Fail(ErrorCode::Internal, "unexpected reply"),
                }
            }
            DESC => {
                // `st.desc` is the compressed length that was used. A descriptor follows when flag 3 is set.
                let l = local(&st.local).ok();
                let has = l.as_ref().is_some_and(|l| l.flags & 8 != 0);
                if !has || !fwd && m.csize != 0 {
                    st.phase = DIGEST;
                    return Flow::Again;
                }
                let at = lo + l.map(|l| l.local_len).unwrap_or(0) + st.desc;
                let Some(w) = window(input, R_DESC) else { return bytes_req(R_DESC, src, at, 24.min(end.saturating_sub(at))) };
                let d = w.data;
                // Optional signature, then crc, compressed size, uncompressed size (32 or 64 bit).
                let o = if d.starts_with(b"PK\x07\x08") { 4 } else { 0 };
                let (crc, c32, u32_) = (u32_at(d, o), u32_at(d, o + 4), u32_at(d, o + 8));
                let (c64, u64_) = (u64_at(d, o + 4), u64_at(d, o + 12));
                let wide = !(c32 == Some(st.desc) && u32_ == Some(st.length)) && c64 == Some(st.desc) && u64_ == Some(st.length);
                let ok = crc.is_some() && ((c32 == Some(st.desc) && u32_ == Some(st.length)) || wide);
                if !ok {
                    let data = Some(Span { source: st.sid, offset: 0, length: st.length }).filter(|d| d.length > 0);
                    return Self::emit_with(cx, st, &m, span, data, Some("the data descriptor is missing or does not match"), Some(ErrorCode::Malformed));
                }
                st.total = crc.unwrap_or(0) + (1 << 40); // the descriptor's crc (forward walks keep no entry count)
                st.phase = DIGEST;
                st.rec.extend_from_slice(&[]);
                // Forward: where the next header is.
                st.pos = at + o as u64 + if wide { 20 } else { 12 };
                Flow::Again
            }
            DIGEST if !opts.verify => {
                st.phase = IDENTIFY;
                Flow::Again
            }
            DIGEST => {
                let want_crc = if fwd && st.total >= (1 << 40) { st.total - (1 << 40) } else { m.crc };
                let (offset, length) = if m.method == 0 { (st.used, st.length) } else { (0, st.length) };
                let Some(r) = reply(input, R_DIGEST) else {
                    if length == 0 {
                        st.crc_ok = (want_crc == 0) as u64;
                        st.phase = IDENTIFY;
                        return Flow::Again;
                    }
                    return Flow::Wait(vec![PReq::Digest { id: R_DIGEST, algorithm: Algorithm::Crc32, range: Range { source: st.sid, offset, length } }]);
                };
                match r {
                    ReplyResult::Digest(d) if d.len() == 4 => {
                        st.crc_ok = (u32::from_be_bytes([d[0], d[1], d[2], d[3]]) as u64 == want_crc) as u64;
                        st.phase = IDENTIFY;
                        Flow::Again
                    }
                    // Some of the data could not be decoded, and what follows it could.
                    ReplyResult::Error(_) => {
                        (st.crc_ok, st.phase) = (0, IDENTIFY);
                        Flow::Again
                    }
                    _ => Flow::Fail(ErrorCode::Internal, "the crc32 of the data could not be computed"),
                }
            }
            _ => {
                let (offset, length) = if m.method == 0 { (st.used, st.length) } else { (0, st.length) };
                let name = m.name(&st.rec);
                let asked = input.replies.iter().any(|r| r.id == R_IDENT);
                if !asked && length > 0 && opts.identify && opts.named(name).is_none() {
                    let name = cx.pool.file_name(name);
                    return Flow::Wait(vec![PReq::Identify { id: R_IDENT, name, range: Range { source: st.sid, offset, length } }]);
                }
                Self::finish(cx, st, &m, input, opts)
            }
        }
    }

    fn finish(cx: &mut Cx, st: &mut St, m: &Meta, input: &Input, opts: &Opts) -> Flow {
        let span = input.span;
        let l = local(&st.local).ok();
        let lo = span.offset + m.lo;
        let data_start = lo + l.map(|l| l.local_len).unwrap_or(0);
        let data = if m.method == 0 { Span { source: st.sid, offset: st.used, length: st.length } } else { Span { source: st.sid, offset: 0, length: st.length } };
        let name = m.name(&st.rec).to_vec();
        let fwd = st.fwd == 1;
        let crc_ok = st.crc_ok;
        let _ = data_start;
        let named = opts.named(&name).filter(|_| data.length > 0);
        let kind = named.and_then(|n| n.kind);
        let thunk = match named {
            Some(n) => {
                let fixed = PV::Encoded(cx.pool.add_slice(&n.fixed));
                Some((PName::Pool(cx.pool.add_slice(&n.parser)), PFixed::Value(fixed)))
            }
            None => cx.pool.identified(input, R_IDENT),
        };
        let thunk = thunk.map(|(parser, fixed)| (parser, fixed, kind));
        Self::emit_nodes(cx, st, m, Some(data), None, None, thunk, crc_ok);
        if fwd && st.total >= (1 << 40) {
            // `st.pos` already points after the descriptor.
        } else if fwd {
            let l = local(&st.local).ok().map(|l| l.local_len).unwrap_or(0);
            if m.method == 0 {
                st.pos = lo + l + st.length;
            } else if !local(&st.local).ok().is_some_and(|l| l.flags & 8 != 0) {
                st.pos = lo + l + local(&st.local).ok().map(|l| l.csize).unwrap_or(0);
            }
        } else {
            st.cd_pos += m.rec_len;
        }
        Self::next(st);
        Flow::Again
    }

    fn next(st: &mut St) {
        st.idx += 1;
        st.phase = ENTRY;
        st.win = REC_WIN;
        st.rec.clear();
        st.local.clear();
        st.sid = 0;
        st.length = 0;
        st.used = 0;
        st.desc = 0;
        st.crc_ok = 2;
        if st.fwd == 1 {
            st.total = 0;
        }
    }

    /// An entry that has no (usable) data.
    fn emit(cx: &mut Cx, st: &mut St, m: &Meta, span: Span, why: Option<&'static str>, code: Option<ErrorCode>) -> Flow {
        Self::emit_with(cx, st, m, span, None, why, code)
    }

    /// One that has an error, with what there is of its data.
    fn emit_with(cx: &mut Cx, st: &mut St, m: &Meta, span: Span, data: Option<Span>, why: Option<&'static str>, code: Option<ErrorCode>) -> Flow {
        Self::emit_nodes(cx, st, m, data, why, code, None, 2);
        if st.fwd == 1 {
            // The walk cannot go on past an entry whose size is not known.
            return Flow::Done(span.length);
        }
        st.cd_pos += m.rec_len;
        Self::next(st);
        Flow::Again
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_nodes(cx: &mut Cx, st: &mut St, m: &Meta, data: Option<Span>, why: Option<&'static str>, code: Option<ErrorCode>, thunk: Option<(PName, PFixed, Option<&'static str>)>, crc_ok: u64) {
        let name = m.name(&st.rec).to_vec();
        let local_len = local(&st.local).ok().map(|l| l.local_len).unwrap_or(0);
        let mut v: Vec<(&'static str, PV)> = vec![("name", cx.pool.text(&name)), ("method", PV::int(m.stored)), ("flags", PV::int(m.flags))];
        let crc = if st.fwd == 1 && st.total >= (1 << 40) { st.total - (1 << 40) } else { m.crc };
        let (csize, usize_) = if st.fwd == 1 && st.desc != 0 { (st.desc, st.length) } else { (m.csize, m.usize_) };
        // Forward, the size of a cut entry can be in the part that is missing.
        let unknown = st.fwd == 1 && m.flags & 8 != 0 && m.csize == 0 && st.total < (1 << 40);
        let known = |n| if unknown { PV::Null } else { PV::int(n) };
        v.push(("crc32", known(crc)));
        v.push(("compressed_size", known(csize)));
        v.push(("uncompressed_size", known(usize_)));
        v.push(("mod_time", PV::int(m.mtime)));
        v.push(("mod_date", PV::int(m.mdate)));
        v.push(("local_offset", PV::int(m.lo)));
        v.push(("data_offset", PV::int(m.lo + local_len)));
        let entry = cx.ops.len() as u64;
        cx.ops.push(POp::Add { local: entry, parent: NodeTarget::SelfNode, kind: "entry", span: None, value: PV::map(v) });
        cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str("entries")], value: PV::int(st.idx + 1) });
        let me = NodeTarget::Local(entry);
        let encrypted = (m.flags | local(&st.local).map_or(0, |l| l.flags)) & 1 != 0;
        st.last = Some(Entry { local: entry, name, method: m.stored, encrypted, whole: why.is_none(), data, data_offset: m.lo + local_len });
        if let Some(d) = data {
            let dl = cx.ops.len() as u64;
            cx.ops.push(POp::Add { local: dl, parent: me, kind: "data", span: Some(d), value: PV::Null });
            if let Some((parser, fixed, kind)) = thunk {
                let t = cx.ops.len() as u64;
                cx.ops.push(POp::Thunk { local: t, parent: NodeTarget::Local(dl), parser, fixed, init: PV::Null, span: d, required: false, kind });
            }
            if crc_ok == 0 {
                cx.ops.push(POp::Error { node: me, code: ErrorCode::Malformed, message: "the crc32 of the data does not match" });
            }
        }
        if let Some(msg) = why {
            if data.is_some() && st.phase != DESC {
                // It is as long as the stream got: cut itself, not just its entry.
                cx.ops.push(POp::Error { node: NodeTarget::Local(entry + 2), code: code.unwrap_or(ErrorCode::Unsupported), message: msg });
            }
            cx.ops.push(POp::Error { node: me, code: code.unwrap_or(ErrorCode::Unsupported), message: msg });
        }
    }
}

impl Plugin for Zip {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "zip",
            version: "0.1.1",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Fields],
            identification: Identification {
                extensions: vec![".zip"],
                magic: vec![(0, b"PK\x03\x04")],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                tags: Some(vec![
                    Tag::anywhere("local", b"PK\x03\x04").required(4, Number::U8, Test::Range(0, 63)),
                    Tag::anywhere("end", b"PK\x05\x06").supporting(20, Number::U16Le, Test::Fits(2)),
                ]),
                // IANA has registered it.
                mime: Some("application/zip"),
                judge: Some(Judge::Step),
                ..Default::default()
            },
            profiles: vec![Profile {
                name: "npz",
                fixed: Value::Map(vec![(Value::Text("suffix"), Value::Text(".npy"))]),
                bundle_file: None,
                identification: Identification {
                    extensions: vec![".npz"],
                    magic: vec![(0, b"PK\x03\x04"), (0, b"PK\x05\x06")],
                    rank: Rank::Structure,
                    supersedes: vec!["zip"],
                    load_policy: LoadPolicy::Full,
                    claims: vec![],
                    container: Some(Container { enumerates: true, random_access: true }),
                    ..Default::default()
                },
            }],
            unipath_drivers: vec!["ns+zip"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Zip::default()
    }

    /// An archive with an end record. Without one it can still be a cut archive. A profile also wants every member
    /// to have its suffix (of a very long directory, those the probe can read); an empty or cut archive says
    /// nothing about that, so there the file's own name decides.
    fn probe(&mut self, name: &str, input: &Input) -> Probe {
        let span = input.span;
        let range = |offset, length| Range { source: span.source, offset, length };
        let want = TAIL.min(span.length);
        let tail = window(input, R_TAIL);
        let suffix = &self.opts.suffix;
        if suffix.is_empty() {
            return match tail {
                None if want >= 22 => Probe::Read(vec![(R_TAIL, range(span.offset + span.length - want, want))]),
                Some(w) if find_eocd(w.data).is_some() => Probe::Is(true),
                _ => Probe::Unknown,
            };
        }
        let named = name.len() >= 4 && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".npz");
        if let Some(w) = window(input, R_REC) {
            let names = names(w.data);
            return Probe::Is(if names.is_empty() { named } else { names.iter().all(|n| n.ends_with(suffix)) });
        }
        let Some(w) = tail else {
            return if want >= 22 { Probe::Read(vec![(R_TAIL, range(span.offset + span.length - want, want))]) } else { Probe::Is(named) };
        };
        match directory(w.data, w.range.offset) {
            Some((at, size)) if at >= span.offset && size > 0 => Probe::Read(vec![(R_REC, range(at, size.min(PROBE_NAMES)))]),
            _ => Probe::Is(named),
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, tag: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(tag, offset, input)
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.opts.read(value);
        Ok(())
    }

    const FIELDS: bool = true;

    fn fields<'a>(&mut self, asked: &'a Asked<'a>, input: &'a Input<'a>) -> Fields<'a> {
        fields::fields(asked, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        let opts = &self.opts;
        self.live.step(input, |cx, st| Self::advance(cx, st, input, opts))
    }
}
