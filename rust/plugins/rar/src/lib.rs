//! The RAR parser plugin, for version 5 and for the one before it (RAR 1.5 to 4).
//!
//! * Root node: `{version, offset, solid, volume, volume_number, entries}`; `offset` is where the archive begins, behind a program
//!   that unpacks it. One `entry` child for each file: `{name, size, packed_size, crc32, method, solid, is_dir, encrypted, split,
//!   mtime, attributes, host_os, target, blake2sp}`, with a `data` leaf, and what that is identified as. `service` children are what RAR
//!   keeps for itself, such as comments, with the data as their span.
//! * All headers are read first, each behind the data of the one before. Files that need the ones before them (solid) are decoded as
//!   one stream: their packed data is joined to one source, and that is decoded by `unrar`.
//! * Without data and with an `unsupported` error are: encrypted files, the packing of RAR 7 and of before 2.9, and files that are split
//!   over volumes. Each volume is an archive of its own.
//! * The fixed state is as that of zip: `{verify: false, identify: false}` leaves the data of the files unread.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod header;
mod judge;

use alloc::vec;
use alloc::vec::Vec;
use header::{Block, File, Kind as K};
use pparse_sdk::archive::{Member, Opts, member};
use pparse_sdk::cbor::Value;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::{Judged, Plugin, export_plugin};

const MAGIC: &[u8] = b"Rar!\x1a\x07";
/// How far the program before an archive can reach.
const MAX_BEFORE: u64 = 1 << 20;
const MAX_HEADERS: usize = 32 << 20;
/// Read with each header, for the next one.
const AHEAD: u64 = 4096;
const R_BYTES: u64 = 1;
const R_DERIVE: u64 = 2;

struct Entry {
    kind: K,
    /// Where its data is.
    at: u64,
    file: File,
    /// The chain that it is decoded with, and where in that it begins.
    run: Option<(usize, u64)>,
    error: Option<(ErrorCode, &'static str)>,
}

/// Files that are decoded as one stream.
struct Run {
    members: Vec<usize>,
    version: u64,
    dictionary: u64,
    length: u64,
    /// It cannot be decoded; then no file that follows can.
    broken: bool,
}

#[derive(Default)]
struct St {
    /// 0 before the signature was found.
    version: u64,
    /// The archive says that it has files that need others.
    solid: bool,
    /// Where the next header is.
    at: u64,
    /// Why there is no further one: `Some(None)` is the end.
    end: Option<Option<(ErrorCode, &'static str)>>,
    /// Entries that have their nodes.
    index: u64,
    /// The source of a run: its number, how far it is made (1: joined, 2: decoded).
    source: Option<(u64, u64, u64)>,
    reads: Reads,
    /// The headers of the entries: where each is, its length, its bytes.
    raw: Vec<u8>,
    // Made from that.
    entries: Vec<Entry>,
    runs: Vec<Run>,
}

/// Why the headers can end too early; the state has the number.
const ENDS: [(ErrorCode, &str); 6] = [
    (ErrorCode::Truncated, "the file ends inside a header"),
    (ErrorCode::Truncated, "the file ends before the data does"),
    (ErrorCode::Truncated, "the archive has no end"),
    (ErrorCode::Malformed, "a header is damaged"),
    (ErrorCode::Unsupported, "the headers are encrypted"),
    (ErrorCode::Limit, "the headers are longer than is allowed"),
];

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "rar")?;
        let mut st = St { version: r.u64()?, at: r.u64()?, index: r.u64()?, solid: r.u64()? == 1, ..St::default() };
        st.end = match r.u64()? {
            0 => None,
            1 => Some(None),
            n => Some(Some(*ENDS.get(n as usize - 2)?)),
        };
        let s = (r.u64()?, r.u64()?, r.u64()?);
        st.source = Some(s).filter(|s| s.1 > 0);
        st.reads = Reads::read(&mut r)?;
        let raw = r.chunks()?;
        let mut rest = &raw[..];
        while let Some((head, b)) = rest.split_first_chunk::<16>() {
            let n = |i: usize| head[i..i + 8].iter().rev().fold(0u64, |v, b| v << 8 | u64::from(*b));
            let (b, next) = b.split_at_checked(n(8) as usize)?;
            st.add(n(0), header::parse(b, st.version == 5).ok()?);
            rest = next;
        }
        st.raw = raw;
        Some(st)
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        let end = match &self.end {
            None => 0,
            Some(None) => 1,
            Some(Some(e)) => ENDS.iter().position(|x| x == e).unwrap_or(3) as u64 + 2,
        };
        let s = self.source.unwrap_or_default();
        let mut out = vec![PV::Str("rar")];
        out.extend([self.version, self.at, self.index, self.solid.into(), end, s.0, s.1, s.2].map(PV::int));
        out.push(self.reads.encode(pool));
        out.push(pool.chunks(&self.raw));
        PV::List(out)
    }
}

impl St {
    /// A file, of which the header is at `at`.
    fn add(&mut self, at: u64, b: Block) {
        let file = b.file;
        let mut e = Entry { kind: b.kind, at, run: None, error: None, file };
        let f = &e.file;
        if b.kind != K::File || f.is_dir || (f.target.is_some() && f.packed == 0) {
            self.entries.push(e);
            return;
        }
        let no = |why| Some((ErrorCode::Unsupported, why));
        e.error = match f.version {
            _ if f.encrypted => no("the data is encrypted"),
            _ if f.before || f.after => no("the data is split over more than one volume"),
            _ if f.size.is_none() => no("the header does not say how long the data is"),
            _ if f.method == 0 => None,
            3 | 5 => None,
            7 => no("the data is packed as by RAR 7, which is not supported"),
            _ => no("the data is packed as by RAR before 2.9, which is not supported"),
        };
        let size = f.size.unwrap_or(0);
        if f.method == 0 {
            if e.error.is_none() && size != f.packed {
                e.error = Some((ErrorCode::Malformed, "the data is stored, but not as long as it should be"));
            }
            self.entries.push(e);
            return;
        }
        let number = self.entries.len();
        let runs = self.runs.len();
        match self.runs.last_mut().filter(|_| f.solid) {
            Some(run) => {
                let fits = !run.broken && run.version == f.version;
                if e.error.is_none() && fits && run.length.checked_add(size).is_some() {
                    e.run = Some((runs - 1, run.length));
                    run.members.push(number);
                    run.dictionary = run.dictionary.max(f.dictionary);
                    run.length += size;
                } else {
                    // The files before it can still be read, but none that is packed with it.
                    e.error = e.error.or(no("the data is packed with files before it that cannot be decoded"));
                    self.runs.push(Run { members: vec![], version: f.version, dictionary: 0, length: 0, broken: true });
                }
            }
            None => {
                if f.solid && e.error.is_none() {
                    e.error = no("the data is packed with files that are not there");
                }
                let broken = e.error.is_some();
                e.run = Some((self.runs.len(), 0)).filter(|_| !broken);
                self.runs.push(Run { members: vec![number], version: f.version, dictionary: f.dictionary, length: size, broken });
            }
        }
        self.entries.push(e);
    }
}

fn set(cx: &mut Cx, key: &'static str, value: PV) {
    cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str(key)], value });
}

/// Where the archive begins, and whether it is version 5. The header behind the signature has to be right; only if there is no
/// such one, it may be cut.
fn signature(b: &[u8]) -> Option<(usize, bool)> {
    let mut cut = None;
    let found = b.windows(8).enumerate().filter(|(_, w)| w.starts_with(MAGIC)).find_map(|(i, w)| {
        let five = match w[6..] {
            [1, 0] => true,
            [0, _] => false,
            _ => return None,
        };
        let rest = &b[i + 7 + usize::from(five)..];
        let n = header::frame(rest, five).ok()?.map(|f| f.0);
        match n.and_then(|n| rest.get(..n)) {
            Some(h) => header::parse(h, five).is_ok().then_some((i, five)),
            None => {
                cut = cut.or(Some((i, five)));
                None
            }
        }
    });
    found.or(cut)
}

fn find(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
    let span = input.span;
    let found = match st.reads.up_to(span.offset, 8) {
        Err(_) => return st.reads.ask(input, R_BYTES),
        Ok(b) if b.starts_with(MAGIC) => match b.get(6..) {
            Some([1, 0]) => Some((0, true)),
            Some([0, _]) => Some((0, false)),
            Some([_, _]) => None,
            _ => return fail(cx, (ErrorCode::Truncated, "the file ends inside its signature")),
        },
        Ok(_) => match st.reads.up_to(span.offset, MAX_BEFORE) {
            Err(_) => return st.reads.ask(input, R_BYTES),
            Ok(b) => signature(b),
        },
    };
    let Some((at, five)) = found else { return fail(cx, (ErrorCode::Malformed, "there is no signature of a RAR archive")) };
    st.version = if five { 5 } else { 4 };
    st.at = span.offset + at as u64 + 7 + u64::from(five);
    set(cx, "version", PV::int(st.version));
    set(cx, "offset", PV::int(at as u64));
    set(cx, "entries", PV::int(0));
    Flow::Again
}

fn fail(cx: &mut Cx, (code, message): (ErrorCode, &'static str)) -> Flow {
    cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code, message });
    Flow::Fail(code, message)
}

/// Read the next header.
fn walk(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
    let (five, file_end) = (st.version == 5, input.span.offset + input.span.length);
    let stop = |st: &mut St, i: usize| {
        st.end = Some(Some(ENDS[i]));
        st.reads = Reads::default();
        Flow::Again
    };
    let head = match st.reads.near(st.at, 7, AHEAD) {
        Ok(b) => b,
        Err(Miss::Need) => return st.reads.ask(input, R_BYTES),
        Err(Miss::Cut) => return stop(st, 0),
    };
    if head.is_empty() {
        // So it is with RAR before 3 too, which wrote no end; but most often it is a file that was cut.
        return stop(st, 2);
    }
    let n = match header::frame(head, five) {
        Ok(Some((n, _))) => n as u64,
        Ok(None) => return stop(st, 0),
        Err(_) => return stop(st, 3),
    };
    let b = match st.reads.near(st.at, n, AHEAD.max(n)) {
        Ok(b) if b.len() as u64 == n => b,
        Err(Miss::Need) => return st.reads.ask(input, R_BYTES),
        _ => return stop(st, 0),
    };
    let Ok(block) = header::parse(b, five) else { return stop(st, 3) };
    let (data, size) = (st.at + n, block.data);
    match block.kind {
        K::Crypt => return stop(st, 4),
        K::Main => {
            let m = &block.main;
            set(cx, "solid", PV::Bool(m.solid));
            st.solid = m.solid;
            set(cx, "volume", PV::Bool(m.volume));
            set(cx, "volume_number", PV::int(m.number));
            if m.encrypted {
                return stop(st, 4);
            }
        }
        K::End => {
            st.end = Some(None);
            st.at = data;
            st.reads = Reads::default();
            return Flow::Again;
        }
        K::File | K::Service => {
            if st.raw.len() + b.len() > MAX_HEADERS {
                return stop(st, 5);
            }
            st.raw.extend_from_slice(&data.to_le_bytes());
            st.raw.extend_from_slice(&n.to_le_bytes());
            st.raw.extend_from_slice(b);
            st.add(data, block);
        }
        K::Other => {}
    }
    match data.checked_add(size).filter(|n| *n <= file_end) {
        Some(next) => st.at = next,
        None => return stop(st, 1),
    }
    if st.reads.size() > 1 << 20 {
        st.reads.clear();
    }
    Flow::Again
}

fn advance(cx: &mut Cx, st: &mut St, input: &Input, opts: &Opts) -> Flow {
    let span = input.span;
    if st.end.is_none() {
        st.reads.take(input, R_BYTES, span.offset + span.length);
        return if st.version == 0 { find(cx, st, input) } else { walk(cx, st, input) };
    }
    let Some(e) = st.entries.get(st.index as usize) else {
        return match st.end {
            Some(Some(e)) => fail(cx, e),
            _ => Flow::Done(st.at - span.offset),
        };
    };
    let f = &e.file;
    let here = e.at.saturating_add(f.packed) <= span.offset + span.length;
    let packed = Span { source: span.source, offset: e.at, length: f.packed };
    if e.kind == K::Service {
        if !here {
            // The error of the archive follows.
            st.index += 1;
            return Flow::Again;
        }
        let name = cx.pool.text(&f.name);
        let value = PV::map(vec![("name", name), ("size", f.size.map_or(PV::Null, PV::int)), ("method", PV::int(f.method))]);
        cx.ops.push(POp::Add { local: 0, parent: NodeTarget::SelfNode, kind: "service", span: Some(packed), value });
        st.index += 1;
        return Flow::Again;
    }
    let mut data = None;
    let error = e.error.or((!here).then_some(ENDS[1]));
    if let (Some(size), None, false) = (f.size, error, f.is_dir) {
        data = Some(packed);
        if let Some((run, at)) = e.run {
            match unpacked(st, input, run) {
                Ok(source) => data = Some(Span { source, offset: at, length: size }),
                Err(flow) => return flow,
            }
        }
    }
    let e = &st.entries[st.index as usize];
    let f = &e.file;
    let mut value = vec![
        ("size", f.size.map_or(PV::Null, PV::int)),
        ("packed_size", PV::int(f.packed)),
        ("crc32", f.crc.map_or(PV::Null, |c| PV::int(c.into()))),
        ("method", PV::int(f.method)),
        ("solid", PV::Bool(f.solid)),
        ("is_dir", PV::Bool(f.is_dir)),
        ("encrypted", PV::Bool(f.encrypted)),
        ("split", PV::Bool(f.before || f.after)),
        ("mtime", f.mtime.map_or(PV::Null, |t| PV::Int(t.into()))),
        ("attributes", PV::int(f.attributes)),
        ("host_os", PV::Str(f.host)),
    ];
    if let Some(t) = &f.target {
        value.push(("target", cx.pool.text(t)));
    }
    if let Some(h) = &f.blake2 {
        value.push(("blake2sp", cx.pool.bytes(h)));
    }
    let m = Member { name: &f.name, value, data, crc32: f.crc, error };
    if let Some(flow) = member(cx, input, opts, st.index, m) {
        return flow;
    }
    st.index += 1;
    Flow::Again
}

/// The source with the data of a run.
fn unpacked(st: &mut St, input: &Input, number: usize) -> Result<u64, Flow> {
    let run = &st.runs[number];
    let mut reply = input.replies.iter().find(|r| r.id == R_DERIVE);
    let (mut done, mut source) = match st.source {
        Some((n, done, source)) if n == number as u64 => (done, source),
        _ => (0, 0),
    };
    let packed = || run.members.iter().map(|m| &st.entries[*m]).map(|e| Span { source: input.span.source, offset: e.at, length: e.file.packed });
    // In a solid archive a file that was cut has the same sources as the whole one, where more files follow in the run.
    let joined = st.solid || run.members.len() > 1;
    if !joined && done == 0 {
        done = 1;
    }
    let mut take = || match reply.take().map(|r| &r.result) {
        None => Ok(None),
        Some(ReplyResult::Source(s)) => Ok(Some(*s)),
        Some(ReplyResult::Error(e)) if e.code == ErrorCode::Limit => Err(Flow::Fail(ErrorCode::Limit, "the data is not decoded: archives nest too deep")),
        Some(_) => Err(Flow::Fail(ErrorCode::Unsupported, "a codec of the archive is not available")),
    };
    if done == 0 {
        match take()? {
            Some(s) => (done, source) = (1, s),
            None => return Err(Flow::Wait(vec![PReq::Derive { id: R_DERIVE, codec: "join", params: PV::Null, inputs: packed().collect() }])),
        }
        st.source = Some((number as u64, done, source));
    }
    if done == 1 {
        match take()? {
            Some(s) => (done, source) = (2, s),
            None => {
                let whole = Span { source, offset: 0, length: packed().map(|s| s.length).sum() };
                let input = if joined { vec![whole] } else { packed().collect() };
                let sizes = run.members.iter().map(|m| &st.entries[*m].file);
                let params = PV::map(vec![
                    ("version", PV::int(run.version)),
                    ("dict", PV::int(run.dictionary)),
                    ("files", PV::List(sizes.flat_map(|f| [f.packed, f.size.unwrap_or(0)]).map(PV::int).collect())),
                ]);
                return Err(Flow::Wait(vec![PReq::Derive { id: R_DERIVE, codec: "unrar", params, inputs: input }]));
            }
        }
        st.source = Some((number as u64, done, source));
    }
    Ok(source)
}

#[derive(Default)]
pub struct Rar {
    live: Live<St>,
    opts: Opts,
}

impl Plugin for Rar {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "rar",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".rar", ".cbr"],
                magic: vec![(0, MAGIC)],
                rank: Rank::Magic,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                // IANA has registered it.
                mime: Some("application/vnd.rar"),
                judge: Some(pparse_sdk::msg::hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+rar"],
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

export_plugin!(pparse_plugin_v1_rar, Rar);
