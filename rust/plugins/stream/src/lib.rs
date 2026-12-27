//! The parser for files that are one compressed stream: snappy, zstd, bzip2, lz4, xz, lzma, zlib. (gzip has a parser of its own: its
//! members have headers with names.)
//!
//! * Root node: `{format}`, one `stream` child `{index, data_length}`, and under it a `data` leaf whose span is the decoded
//!   bytes, with a thunk of what they are identified as. Streams or frames that follow each other are one stream, as the tools
//!   of these formats read them.
//! * An xz file of one stream has an index: then nothing is decoded to open it, and if it has several blocks, the stream has a
//!   `block` child `{index, data_offset, data_length, check}` for each, with a `data` leaf.
//!   The data of the stream is those of the blocks joined, so reading a part of it decodes only the blocks that it is in.
//! * zlib and `.lzma` files begin with nothing that is only theirs. They need the right extension.
//! * What follows the stream and is none of it is a `trailing` child of the root, with its span.
//! * If the file is damaged, `data` is what could be decoded, and it and the stream have the error.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod judge;
mod xz;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::*;
use pparse_sdk::msg::hunt::{Number, Tag, Test};
use pparse_sdk::pool::*;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

const HEAD: u64 = 16;
const R_HEAD: u64 = 1;
const R_DERIVE: u64 = 2;
const R_DERIVED: u64 = 3;
const R_IDENT: u64 = 4;
const R_TAIL: u64 = 5;
/// And the blocks after it.
const R_BLOCK: u64 = 16;

/// A format: what it is called in paths, its codec and the parameters of that, how it begins, and what files are called.
struct Format {
    name: &'static str,
    codec: &'static str,
    params: &'static [(&'static str, &'static str)],
    magic: &'static [&'static [u8]],
    /// Whether the first [`HEAD`] bytes, or all if there are fewer, are those of the format.
    fits: fn(&[u8]) -> bool,
    extensions: &'static [&'static str],
}

const fn format(name: &'static str, codec: &'static str, params: &'static [(&'static str, &'static str)], magic: &'static [&'static [u8]], extensions: &'static [&'static str]) -> Format {
    Format { name, codec, params, magic, fits: |_| true, extensions }
}

const FORMATS: &[Format] = &[
    format("snappy", "snappy", &[("format", "framed")], &[b"\xff\x06\x00\x00sNaPpY"], &[".sz"]),
    // The second is a frame to skip, which pzstd begins its files with.
    format("zstd", "zstd", &[], &[b"\x28\xb5\x2f\xfd", b"\x50\x2a\x4d\x18"], &[".zst"]),
    Format { fits: bzip2, ..format("bzip2", "bzip2", &[], &[b"BZh"], &[".bz2"]) },
    format("lz4", "lz4", &[("format", "framed")], &[b"\x04\x22\x4d\x18", b"\x02\x21\x4c\x18"], &[".lz4"]),
    format("xz", "lzma", &[("format", "xz")], &[b"\xfd7zXZ\0"], &[".xz"]),
    Format { fits: zlib, ..format("zlib", "deflate", &[("format", "zlib")], &[], &[".zlib", ".zz", ".z"]) },
    Format { fits: lzma, ..format("lzma", "lzma", &[("format", "alone")], &[], &[".lzma"]) },
];

/// A block or the end follows the header.
fn bzip2(b: &[u8]) -> bool {
    matches!(b.get(3), Some(b'1'..=b'9')) && (b[4..].starts_with(b"1AY&SY") || b[4..].starts_with(b"\x17\x72\x45\x38\x50\x90"))
}

fn zlib(b: &[u8]) -> bool {
    matches!(b, [a, f, ..] if a & 15 == 8 && a >> 4 < 8 && f & 0x20 == 0 && (u16::from(*a) << 8 | u16::from(*f)) % 31 == 0)
}

/// Properties, a dictionary of 2^n or 2^n + 2^(n-1) bytes, a length that can be, and the zero that the stream begins with.
fn lzma(b: &[u8]) -> bool {
    let Some(h) = b.first_chunk::<14>() else { return false };
    let dictionary = u32::from_le_bytes([h[1], h[2], h[3], h[4]]);
    let bits = dictionary.count_ones();
    let round = bits == 1 || (bits == 2 && dictionary & dictionary << 1 != 0) || dictionary == !0;
    h[0] < 225 && round && (h[5..13] == [0xff; 8] || h[10..13] == [0; 3]) && h[13] == 0
}

fn known(head: &[u8]) -> Option<usize> {
    FORMATS.iter().position(|f| (f.magic.is_empty() || f.magic.iter().any(|m| head.starts_with(m))) && (f.fits)(head))
}

/// The file ends before it can be told.
fn cut(head: &[u8]) -> bool {
    head.len() < 14 && FORMATS.iter().any(|f| f.magic.iter().any(|m| m.starts_with(&head[..head.len().min(m.len())])))
}

#[derive(Default)]
struct St {
    format: Option<usize>,
    source: Option<u64>,
    length: u64,
    /// The place in `CODES` of why decoding stopped early.
    error: Option<u64>,
    done: bool,
    /// How much of the file the stream took.
    used: u64,
    /// For xz: how much of the end was asked for, and that the index is of no use.
    tail: u64,
    lost: bool,
    blocks: Vec<xz::Block>,
}

const CODES: [ErrorCode; 6] = [ErrorCode::Truncated, ErrorCode::Malformed, ErrorCode::Unsupported, ErrorCode::Limit, ErrorCode::Scope, ErrorCode::Internal];

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "s")?;
        let format = r.u64()?.checked_sub(1).map(|n| n as usize);
        let source = r.u64()?.checked_sub(1);
        let (length, done, code) = (r.u64()?, r.u64()? != 0, r.u64()?);
        let (used, tail, lost) = (r.u64()?, r.u64()?, r.u64()? != 0);
        Some(St { format, source, length, done, used, error: code.checked_sub(1), tail, lost, blocks: xz::decode(r.list()?)? })
    }

    fn encode(&self, _: &mut Pool) -> PV {
        PV::List(vec![
            PV::Str("s"),
            PV::int(self.format.map_or(0, |n| n as u64 + 1)),
            PV::int(self.source.map_or(0, |n| n + 1)),
            PV::int(self.length),
            PV::int(self.done.into()),
            PV::int(self.error.map_or(0, |e| e + 1)),
            PV::int(self.used),
            PV::int(self.tail),
            PV::int(self.lost.into()),
            xz::encode(&self.blocks),
        ])
    }
}

#[derive(Default)]
pub struct Stream {
    live: Live<St>,
}

fn reply<'a, 'b>(input: &'b Input<'a>, id: u64) -> Option<&'b ReplyResult<'a>> {
    input.replies.iter().find(|r| r.id == id).map(|r| &r.result)
}

/// Messages are static text: the codecs' own are told apart by what they mean.
fn message(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::Truncated => "the file ends inside the compressed stream",
        ErrorCode::Malformed => "the compressed stream is damaged",
        ErrorCode::Unsupported => "the compressed stream uses something that is not supported",
        ErrorCode::Limit => "the data is not decoded to its end: a limit is reached",
        _ => "the compressed stream could not be decoded",
    }
}

fn advance(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
    let span = input.span;
    let me = NodeTarget::SelfNode;
    let Some(format) = st.format else {
        let Some(w) = input.windows.iter().find(|w| w.request == R_HEAD) else {
            if span.length == 0 {
                cx.ops.push(POp::Error { node: me, code: ErrorCode::Truncated, message: "the file is empty" });
                return Flow::Fail(ErrorCode::Truncated, "the file is empty");
            }
            return Flow::Wait(vec![PReq::Bytes { id: R_HEAD, ranges: vec![Range { source: span.source, offset: span.offset, length: HEAD.min(span.length) }] }]);
        };
        let Some(f) = known(w.data) else {
            let (code, message) = if cut(w.data) { (ErrorCode::Truncated, "the file ends inside the header") } else { (ErrorCode::Malformed, "it begins like no format of compressed streams") };
            cx.ops.push(POp::Error { node: me, code, message });
            return Flow::Fail(code, message);
        };
        st.format = Some(f);
        cx.ops.push(POp::Set { node: me, path: vec![PV::Str("format")], value: PV::Str(FORMATS[f].name) });
        return Flow::Again;
    };
    let Some(f) = FORMATS.get(format) else { return Flow::Fail(ErrorCode::Internal, "unknown state") };
    if !st.done && !st.lost && f.name == "xz" {
        let wait = |n: u64| Flow::Wait(vec![PReq::Bytes { id: R_TAIL, ranges: vec![Range { source: span.source, offset: span.offset + span.length - n, length: n }] }]);
        let Some(w) = input.windows.iter().find(|w| w.request == R_TAIL && st.tail > 0) else {
            st.tail = xz::TAIL.min(span.length);
            return wait(st.tail);
        };
        match xz::index(w.data, span.length) {
            Some(xz::Found::Tail(n)) if n > st.tail => {
                st.tail = n;
                return wait(n);
            }
            Some(xz::Found::Blocks(b)) => {
                (st.length, st.done, st.used) = (b.iter().map(|b| b.plain).sum(), true, span.length);
                st.blocks = b;
            }
            _ => st.lost = true,
        }
        return Flow::Again;
    }
    if st.blocks.len() > 1 && st.blocks[0].source == 0 {
        if reply(input, R_BLOCK).is_none() {
            return Flow::Wait(st.blocks.iter().enumerate().map(|(i, b)| xz::derive(R_BLOCK + i as u64, span, *b)).collect());
        }
        for (i, b) in st.blocks.iter_mut().enumerate() {
            let Some(ReplyResult::Source(s)) = reply(input, R_BLOCK + i as u64) else {
                return Flow::Fail(ErrorCode::Unsupported, "the codec of the stream is not available");
            };
            b.source = *s;
        }
        return Flow::Again;
    }
    let Some(source) = st.source else {
        return match reply(input, R_DERIVE) {
            None if st.blocks.len() > 1 => {
                let inputs = st.blocks.iter().map(|b| Span { source: b.source, offset: 0, length: b.plain }).collect();
                Flow::Wait(vec![PReq::Derive { id: R_DERIVE, codec: "join", params: PV::Null, inputs }])
            }
            None => {
                let mut params: Vec<_> = f.params.iter().map(|(k, v)| (*k, PV::Str(v))).collect();
                params.push(("name", PV::Str(f.name)));
                let params = PV::map(params);
                Flow::Wait(vec![PReq::Derive { id: R_DERIVE, codec: f.codec, params, inputs: vec![span] }])
            }
            Some(ReplyResult::Source(s)) => {
                st.source = Some(*s);
                Flow::Again
            }
            Some(ReplyResult::Error(e)) if e.code == ErrorCode::Limit => Flow::Fail(ErrorCode::Limit, "the data is not decoded: archives nest too deep"),
            _ => Flow::Fail(ErrorCode::Unsupported, "the codec of the stream is not available"),
        };
    };
    if !st.done {
        let Some(r) = reply(input, R_DERIVED) else { return Flow::Wait(vec![PReq::Derived { id: R_DERIVED, source }]) };
        let ReplyResult::Derived { length, consumed, error } = r else { return Flow::Fail(ErrorCode::Internal, "unexpected reply") };
        (st.length, st.done, st.used) = (*length, true, consumed.unwrap_or(span.length).min(span.length));
        st.error = error.as_ref().map(|e| CODES.iter().position(|c| *c == e.code).unwrap_or(5) as u64);
        return Flow::Again;
    }
    let data = Span { source, offset: 0, length: st.length };
    if st.length > 0 && !input.replies.iter().any(|r| r.id == R_IDENT) {
        let name = cx.pool.file_name(b"");
        return Flow::Wait(vec![PReq::Identify { id: R_IDENT, name, range: Range { source, offset: 0, length: st.length } }]);
    }
    let value = PV::map(vec![("index", PV::int(0)), ("data_length", PV::int(st.length))]);
    cx.ops.push(POp::Add { local: 0, parent: me, kind: "stream", span: Some(Span { length: st.used, ..span }), value });
    cx.ops.push(POp::Add { local: 1, parent: NodeTarget::Local(0), kind: "data", span: Some(data), value: PV::Null });
    if let Some((parser, fixed)) = cx.pool.identified(input, R_IDENT) {
        cx.ops.push(POp::Thunk { local: 2, parent: NodeTarget::Local(1), parser, fixed, init: PV::Null, span: data, required: false, kind: None });
    }
    if st.blocks.len() > 1 {
        let mut offset = 0;
        for (i, b) in st.blocks.iter().enumerate() {
            let local = 3 + 2 * i as u64;
            let value = PV::map(vec![("index", PV::int(i as u64)), ("data_offset", PV::int(offset)), ("data_length", PV::int(b.plain)), ("check", PV::int(b.check.into()))]);
            offset += b.plain;
            let place = Span { source: span.source, offset: span.offset + b.at, length: b.stored };
            cx.ops.push(POp::Add { local, parent: NodeTarget::Local(0), kind: "block", span: Some(place), value });
            let data = Span { source: b.source, offset: 0, length: b.plain };
            cx.ops.push(POp::Add { local: local + 1, parent: NodeTarget::Local(local), kind: "data", span: Some(data), value: PV::Null });
        }
    }
    if let Some(code) = st.error {
        let code = CODES.get(code as usize).copied().unwrap_or(ErrorCode::Internal);
        cx.ops.push(POp::Error { node: NodeTarget::Local(1), code, message: message(code) });
        cx.ops.push(POp::Error { node: NodeTarget::Local(0), code, message: message(code) });
        return Flow::Fail(code, message(code));
    }
    if st.used < span.length {
        let rest = Span { offset: span.offset + st.used, length: span.length - st.used, ..span };
        cx.ops.push(POp::Add { local: cx.ops.len() as u64, parent: me, kind: "trailing", span: Some(rest), value: PV::Null });
    }
    Flow::Done(span.length)
}

impl Plugin for Stream {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "stream",
            version: "0.1.1",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: FORMATS.iter().flat_map(|f| f.extensions).copied().collect(),
                magic: FORMATS.iter().flat_map(|f| f.magic).map(|m| (0, *m)).collect(),
                rank: Rank::Magic,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                tags: Some(vec![
                    Tag::at("snappy", 0, b"\xff\x06\x00\x00sNaPpY"),
                    Tag::at("zstd", 0, b"\x28\xb5\x2f\xfd").required(4, Number::U8, Test::Mask { mask: 8, value: 0 }),
                    // The level, then the first block or the end.
                    Tag::at("bzip2", 0, b"BZh01AY&SY").mask(b"\xff\xff\xff\0\xff\xff\xff\xff\xff\xff").required(3, Number::U8, Test::Range(0x31, 0x39)),
                    Tag::at("bzip2-empty", 0, b"BZh0\x17\x72\x45\x38\x50\x90").mask(b"\xff\xff\xff\0\xff\xff\xff\xff\xff\xff").required(3, Number::U8, Test::Range(0x31, 0x39)),
                    Tag::at("lz4", 0, b"\x04\x22\x4d\x18").required(4, Number::U8, Test::Mask { mask: 0xc0, value: 0x40 }),
                    Tag::at("lz4-legacy", 0, b"\x02\x21\x4c\x18"),
                    Tag::at("xz", 0, b"\xfd7zXZ\0"),
                ]),
                judge: Some(pparse_sdk::msg::hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["dat+snappy", "dat+zstd", "dat+bzip2", "dat+lz4", "dat+xz", "dat+zlib", "dat+lzma"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Stream::default()
    }

    fn probe(&mut self, name: &str, input: &Input) -> Probe {
        let span = input.span;
        let Some(w) = input.windows.first() else {
            return if span.length == 0 { Probe::Unknown } else { Probe::Read(vec![(1, Range { source: span.source, offset: span.offset, length: HEAD.min(span.length) })]) };
        };
        let ends = |e: &&str| name.len() >= e.len() && name.as_bytes()[name.len() - e.len()..].eq_ignore_ascii_case(e.as_bytes());
        match known(w.data) {
            Some(f) if !FORMATS[f].magic.is_empty() => Probe::Is(true),
            Some(f) => Probe::Is(FORMATS[f].extensions.iter().any(ends)),
            None if cut(w.data) || FORMATS.iter().flat_map(|f| f.extensions).any(ends) => Probe::Unknown,
            None => Probe::Is(false),
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, tag: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(tag, offset, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.live.step(input, |cx, st| advance(cx, st, input))
    }
}

export_plugin!(pparse_plugin_v1_stream, Stream);
