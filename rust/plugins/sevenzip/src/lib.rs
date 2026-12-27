//! The 7z parser plugin.
//!
//! * Root node: `{version, entries}`. One `folder` child for each run of files that are packed together, `{index, coders, size,
//!   packed_size, files}` with the packed data as its span, then one `entry` child for each file, in the archive's order:
//!   `{name, size, crc32, folder, offset, is_dir, mtime, attributes}`, with a `data` leaf, and what that is identified as.
//! * The header is at the end of the file, and is most often packed itself. A cut archive has none: then there is only an error.
//! * The data of a folder is a chain of derived sources, one for each coder, and files are ranges of the last one: nothing is
//!   decoded twice. Coders: Copy, LZMA, LZMA2, PPMd, Deflate, BZip2, Delta and the branch filters. Files that need another (BCJ2,
//!   Deflate64, AES) are there without data and with an `unsupported` error.
//! * The fixed state is as that of zip: `{verify: false, identify: false}` leaves the data of the files unread.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod header;
mod judge;

use alloc::vec;
use alloc::vec::Vec;
use header::{Coder, ENCODED, Folder, Header};
use pparse_digest::crc32;
use pparse_sdk::archive::{Member, Opts, member};
use pparse_sdk::cbor::Value;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::{Judged, Plugin, export_plugin};

const MAGIC: &[u8] = b"7z\xbc\xaf\x27\x1c";
/// Of the header at the beginning.
const START: u64 = 32;
const MAX_HEADER: u64 = 32 << 20;
/// How often a header may be packed in another.
const MAX_LEVELS: u64 = 4;
const R_BYTES: u64 = 1;
const R_DERIVE: u64 = 2;

/// Where a header is.
#[derive(Clone, Copy)]
struct Place {
    span: Span,
    crc: Option<u32>,
    level: u64,
}

/// A folder whose data is being made: how many coders it went through, and what came out.
#[derive(Clone, Copy)]
struct Chain {
    folder: usize,
    done: usize,
    data: Span,
}

#[derive(Default)]
struct St {
    place: Option<Place>,
    /// Folders and files that have their nodes.
    index: u64,
    reads: Reads,
    /// The bytes of the header, or of the folder that holds it: what follows is read from them.
    raw: Vec<u8>,
    header: Option<Header>,
    /// The folder that holds the header.
    outer: Option<Folder>,
    chain: Option<Chain>,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "7z")?;
        let index = r.u64()?;
        let mut st = St { index, ..St::default() };
        if r.u64()? == 1 {
            let span = Span { source: r.u64()?, offset: r.u64()?, length: r.u64()? };
            let crc = r.u64()?.checked_sub(1).map(|c| c as u32);
            st.place = Some(Place { span, crc, level: r.u64()? });
        }
        if r.u64()? == 1 {
            let (folder, done) = (r.u64()? as usize, r.u64()? as usize);
            st.chain = Some(Chain { folder, done, data: Span { source: r.u64()?, offset: r.u64()?, length: r.u64()? } });
        }
        st.reads = Reads::read(&mut r)?;
        st.raw = r.chunks()?;
        match st.raw.first() {
            None => {}
            Some(&ENCODED) => st.outer = Some(header::encoded(&st.raw).ok()?),
            Some(_) => st.header = Some(header::parse(&st.raw).ok()?),
        }
        Some(st)
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        let mut out = vec![PV::Str("7z"), PV::int(self.index), PV::int(self.place.is_some().into())];
        if let Some(p) = self.place {
            out.extend([p.span.source, p.span.offset, p.span.length, p.crc.map_or(0, |c| u64::from(c) + 1), p.level].map(PV::int));
        }
        out.push(PV::int(self.chain.is_some().into()));
        if let Some(c) = self.chain {
            out.extend([c.folder as u64, c.done as u64, c.data.source, c.data.offset, c.data.length].map(PV::int));
        }
        out.push(self.reads.encode(pool));
        out.push(pool.chunks(&self.raw));
        PV::List(out)
    }
}

/// What a method is called, and the codec that undoes it. `None`: nothing has to be done.
enum Method {
    Copy,
    Codec(&'static str, Vec<(&'static str, PV)>),
    No(&'static str),
}

fn method(cx: &mut Cx, c: &Coder, size: u64) -> (&'static str, Method) {
    let mut props = || PV::Bytes(cx.pool.add_slice(&c.props));
    let lzma = |format, mut more: Vec<_>| {
        more.push(("format", PV::Str(format)));
        Method::Codec("lzma", more)
    };
    let filter = |n: u64, props| lzma("filter", vec![("filter", PV::int(n)), ("props", props)]);
    match &c.method[..] {
        [0] => ("Copy", Method::Copy),
        [3, 1, 1] => ("LZMA", lzma("raw", vec![("props", props()), ("size", PV::int(size))])),
        [0x21] => ("LZMA2", lzma("raw2", vec![("props", props())])),
        [3, 4, 1] => ("PPMd", Method::Codec("ppmd", vec![("props", props()), ("size", PV::int(size))])),
        [4, 1, 8] => ("Deflate", Method::Codec("deflate", vec![("format", PV::Str("raw"))])),
        [4, 2, 2] => ("BZip2", Method::Codec("bzip2", vec![])),
        [3] => ("Delta", filter(3, props())),
        [4] | [3, 3, 1, 3] => ("BCJ x86", filter(4, props())),
        [5] | [3, 3, 2, 5] => ("BCJ PowerPC", filter(5, props())),
        [6] | [3, 3, 4, 1] => ("BCJ IA64", filter(6, props())),
        [7] | [3, 3, 5, 1] => ("BCJ ARM", filter(7, props())),
        [8] | [3, 3, 7, 1] => ("BCJ ARMT", filter(8, props())),
        [9] | [3, 3, 8, 5] => ("BCJ SPARC", filter(9, props())),
        [10] => ("BCJ ARM64", filter(10, props())),
        [11] => ("BCJ RISCV", filter(11, props())),
        [3, 3, 1, 0x1b] => ("BCJ2", Method::No("the data is packed with BCJ2, which is not supported")),
        [4, 1, 9] => ("Deflate64", Method::No("the data is packed with Deflate64, which is not supported")),
        [6, 0xf1, 7, 1] => ("AES", Method::No("the data is encrypted")),
        _ => ("unknown", Method::No("the data is packed in a way that is not known")),
    }
}

/// Why a folder cannot be decoded.
fn obstacle(cx: &mut Cx, f: &Folder, end: u64) -> Option<(ErrorCode, &'static str)> {
    for c in &f.coders {
        if let (_, Method::No(why)) = method(cx, c, 0) {
            return Some((ErrorCode::Unsupported, why));
        }
    }
    if f.size().is_none_or(|n| n >= 1 << 60) {
        return Some((ErrorCode::Malformed, "the data has a length that cannot be"));
    }
    if f.chain().is_none() {
        return Some((ErrorCode::Unsupported, "the coders of the data are not one after the other"));
    }
    match f.pack {
        Some((at, n)) if START.saturating_add(at).saturating_add(n) <= end => None,
        _ => Some((ErrorCode::Truncated, "the file ends before the data does")),
    }
}

/// The data of a folder that has no obstacle.
fn unpacked(cx: &mut Cx, input: &Input, at: &mut Option<Chain>, folder: usize, f: &Folder) -> Result<Span, Flow> {
    let gone = || Flow::Fail(ErrorCode::Internal, "a folder has no data");
    let coders = f.chain().ok_or_else(gone)?;
    let (start, length) = f.pack.ok_or_else(gone)?;
    let first = Chain { folder, done: 0, data: Span { source: input.span.source, offset: input.span.offset + START + start, length } };
    let c = at.get_or_insert(first);
    if c.folder != folder {
        *c = first;
    }
    let mut reply = input.replies.iter().find(|r| r.id == R_DERIVE);
    while let Some((coder, size)) = coders.get(c.done) {
        match method(cx, coder, *size).1 {
            Method::Copy => c.data.length = c.data.length.min(*size),
            Method::No(_) => return Err(gone()),
            Method::Codec(codec, params) => match reply.take().map(|r| &r.result) {
                None => return Err(Flow::Wait(vec![PReq::Derive { id: R_DERIVE, codec, params: PV::map(params), inputs: vec![c.data] }])),
                Some(ReplyResult::Source(s)) => c.data = Span { source: *s, offset: 0, length: *size },
                Some(ReplyResult::Error(e)) if e.code == ErrorCode::Limit => return Err(Flow::Fail(ErrorCode::Limit, "the data is not decoded: archives nest too deep")),
                _ => return Err(Flow::Fail(ErrorCode::Unsupported, "a codec of the archive is not available")),
            },
        }
        c.done += 1;
    }
    Ok(c.data)
}

fn fail(cx: &mut Cx, code: ErrorCode, message: &'static str) -> Flow {
    cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code, message });
    Flow::Fail(code, message)
}

fn find_header(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
    let span = input.span;
    let Some(place) = st.place else {
        st.reads.take(input, R_BYTES, span.offset + span.length);
        let b = match st.reads.get(span.offset, START) {
            Ok(b) => b,
            Err(Miss::Need) => return st.reads.ask(input, R_BYTES),
            Err(Miss::Cut) => return fail(cx, ErrorCode::Truncated, "the file ends inside its first header"),
        };
        if !b.starts_with(MAGIC) {
            return fail(cx, ErrorCode::Malformed, "it does not begin like a 7z archive");
        }
        let le = |at: usize, n: usize| b[at..at + n].iter().rev().fold(0, |v, b| v << 8 | u64::from(*b));
        if b[6] != 0 {
            return fail(cx, ErrorCode::Unsupported, "the version of the archive is not known");
        }
        if crc32(&b[12..]) as u64 != le(8, 4) {
            return fail(cx, ErrorCode::Malformed, "the first header does not have the checksum that is stored with it");
        }
        let (offset, length, crc) = (le(12, 8), le(20, 8), le(28, 4) as u32);
        let mut version = vec![b'0', b'.', b'0' + b[7] / 10 % 10, b'0' + b[7] % 10];
        if version[2] == b'0' {
            version.remove(2);
        }
        let version = cx.pool.text(&version);
        cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str("version")], value: version });
        cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str("entries")], value: PV::int(0) });
        if length == 0 {
            // An archive with nothing in it.
            return Flow::Done(START);
        }
        if START.checked_add(offset).and_then(|n| n.checked_add(length)).is_none_or(|n| n > span.length) {
            return fail(cx, ErrorCode::Truncated, "the file ends before its header, which is at the end");
        }
        st.place = Some(Place { span: Span { source: span.source, offset: span.offset + START + offset, length }, crc: Some(crc), level: 0 });
        st.reads = Reads::default();
        return Flow::Again;
    };
    if let Some(f) = &st.outer {
        return match unpacked(cx, input, &mut st.chain, 0, f) {
            Err(flow) => flow,
            Ok(data) => {
                st.place = Some(Place { span: data, crc: f.crc, level: place.level + 1 });
                (st.outer, st.chain, st.raw) = (None, None, Vec::new());
                Flow::Again
            }
        };
    }
    if place.span.length > MAX_HEADER {
        return fail(cx, ErrorCode::Limit, "the header is longer than is allowed");
    }
    st.reads.take_from(input, R_BYTES, place.span.offset + place.span.length, place.span.source);
    let b = match st.reads.get(place.span.offset, place.span.length) {
        Ok(b) => b,
        Err(Miss::Need) => return Flow::Wait(vec![st.reads.request_from(input, R_BYTES, place.span.source)]),
        Err(Miss::Cut) => return fail(cx, ErrorCode::Malformed, "the packed header cannot be decoded"),
    };
    if place.crc.is_some_and(|c| c != crc32(b)) {
        return fail(cx, ErrorCode::Malformed, "the header does not have the checksum that is stored with it");
    }
    if b.first() == Some(&ENCODED) && place.level < MAX_LEVELS {
        let f = match header::encoded(b) {
            Ok(f) => f,
            Err(why) => return fail(cx, ErrorCode::Malformed, why),
        };
        if f.coders.iter().any(|c| c.method[..] == [6, 0xf1, 7, 1]) {
            return fail(cx, ErrorCode::Unsupported, "the header is encrypted");
        }
        if let Some((code, why)) = obstacle(cx, &f, span.length) {
            return fail(cx, code, why);
        }
        (st.outer, st.raw) = (Some(f), b.to_vec());
        st.reads = Reads::default();
        return Flow::Again;
    }
    match header::parse(b) {
        Ok(h) => (st.header, st.raw) = (Some(h), b.to_vec()),
        Err(why) => return fail(cx, ErrorCode::Malformed, why),
    }
    (st.chain, st.reads) = (None, Reads::default());
    Flow::Again
}

fn advance(cx: &mut Cx, st: &mut St, input: &Input, opts: &Opts) -> Flow {
    let span = input.span;
    let Some(h) = &st.header else { return find_header(cx, st, input) };
    let folders = h.folders.len() as u64;
    if st.index < folders {
        let f = &h.folders[st.index as usize];
        let coders = f.coders.iter().map(|c| PV::Str(method(cx, c, 0).0)).collect();
        let value = vec![
            ("index", PV::int(st.index)),
            ("coders", PV::List(coders)),
            ("size", f.size().map_or(PV::Null, PV::int)),
            ("packed_size", f.pack.map_or(PV::Null, |p| PV::int(p.1))),
            ("files", PV::int(f.streams.len() as u64)),
        ];
        let place = f.pack.map(|(at, n)| Span { source: span.source, offset: span.offset.saturating_add(START).saturating_add(at), length: n });
        let place = place.filter(|p| p.offset.saturating_add(p.length) <= span.offset + span.length);
        cx.ops.push(POp::Add { local: 0, parent: NodeTarget::SelfNode, kind: "folder", span: place, value: PV::map(value) });
        st.index += 1;
        return Flow::Again;
    }
    let index = (st.index - folders) as usize;
    let Some(file) = h.files.get(index) else { return Flow::Done(span.length) };
    let found = file.place;
    let (mut data, mut error, mut crc) = (None, None, None);
    if let Some((i, offset, (size, sum))) = found {
        let f = &h.folders[i];
        error = obstacle(cx, f, span.length);
        crc = sum;
        if error.is_none() {
            match unpacked(cx, input, &mut st.chain, i, f) {
                Ok(d) => data = Some(Span { source: d.source, offset: d.offset + offset, length: size }),
                Err(flow) => return flow,
            }
        }
    } else if !file.empty_stream {
        error = Some((ErrorCode::Malformed, "the file is in no folder"));
    } else if file.empty_file && !file.anti {
        data = Some(Span { source: span.source, offset: span.offset + START, length: 0 });
    }
    // Seconds since 1970.
    let mtime = file.mtime.map_or(PV::Null, |t| PV::Int((i128::from(t) - 116_444_736_000_000_000).div_euclid(10_000_000)));
    let mut value = vec![
        ("size", PV::int(found.map_or(0, |f| f.2.0))),
        ("crc32", crc.map_or(PV::Null, |c| PV::int(c.into()))),
        ("folder", found.map_or(PV::Null, |f| PV::int(f.0 as u64))),
        ("offset", found.map_or(PV::Null, |f| PV::int(f.1))),
        ("is_dir", PV::Bool(file.empty_stream && !file.empty_file && !file.anti)),
        ("mtime", mtime),
        ("attributes", file.attributes.map_or(PV::Null, |a| PV::int(a.into()))),
    ];
    if file.anti {
        value.push(("anti", PV::Bool(true)));
    }
    let m = Member { name: &file.name, value, data, crc32: crc, error };
    if let Some(flow) = member(cx, input, opts, index as u64, m) {
        return flow;
    }
    st.index += 1;
    Flow::Again
}

#[derive(Default)]
pub struct SevenZip {
    live: Live<St>,
    opts: Opts,
}

impl Plugin for SevenZip {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "sevenzip",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".7z"],
                magic: vec![(0, MAGIC)],
                rank: Rank::Magic,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                // Not registered, but in wide use: in Debian's media-types and in shared-mime-info.
                mime: Some("application/x-7z-compressed"),
                judge: Some(pparse_sdk::msg::hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+7z"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Self::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.opts.set(value);
        Ok(())
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(offset, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        let opts = &self.opts;
        self.live.step(input, |cx, st| advance(cx, st, input, opts))
    }
}

export_plugin!(pparse_plugin_v1_sevenzip, SevenZip);
