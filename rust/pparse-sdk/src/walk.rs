//! Parsers that go through a file from one record to the next ([`Reads`] and [`Live`] put together). A parser says what the next record
//! is, as if the file were in memory; what is not there yet is read, and it is asked again.

use alloc::vec::Vec;
use pparse_cbor::Value;
use pparse_msg::{ErrorCode, hunt, Input, NodeTarget, Output, Range, Span};

use crate::{Judged, Probe};
use crate::live::{Cx, Flow, Live, State};
use crate::pool::{PFixed, POp, PReq, PV, Pool, StateReader};
use crate::reads::{Miss, Reads};

const R_BYTES: u64 = 1;
/// Ops of one step.
const OPS: usize = 512;
/// What is kept of the file before it is read again.
const KEEP: u64 = 4 << 20;
const BLOCK: u64 = 32 << 10;
/// Of a text that ends with a zero.
const LONGEST: u64 = 64 << 10;
/// Records of one step without an op.
const RECORDS: usize = 4096;

/// Why there is no record.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Stop {
    Miss(Miss),
    Bad(ErrorCode, &'static str),
}

impl From<Miss> for Stop {
    fn from(m: Miss) -> Stop {
        Stop::Miss(m)
    }
}

/// The file is damaged.
pub fn bad<T>(message: &'static str) -> Result<T, Stop> {
    Err(Stop::Bad(ErrorCode::Malformed, message))
}

/// The file is right, but it is not read.
pub fn unsupported<T>(message: &'static str) -> Result<T, Stop> {
    Err(Stop::Bad(ErrorCode::Unsupported, message))
}

/// What a record adds. Offsets are from the start of the file.
pub struct Out<'c, 'p> {
    pub cx: &'c mut Cx<'p>,
    pub span: Span,
}

impl Out<'_, '_> {
    pub fn place(&self, offset: u64, length: u64) -> Span {
        Span { source: self.span.source, offset: self.span.offset + offset, length }
    }
    /// A node with the bytes `(offset, length)`.
    pub fn add(&mut self, parent: NodeTarget, kind: &'static str, at: Option<(u64, u64)>, value: PV) -> NodeTarget {
        let local = self.cx.ops.len() as u64;
        let span = at.map(|(o, n)| self.place(o, n));
        self.cx.ops.push(POp::Add { local, parent, kind, span, value });
        NodeTarget::Local(local)
    }
    pub fn error(&mut self, node: NodeTarget, code: ErrorCode, message: &'static str) {
        self.cx.ops.push(POp::Error { node, code, message });
    }
    /// A child that an earlier step added.
    pub fn child(&mut self, parent: NodeTarget, ordinal: u64) -> NodeTarget {
        let local = self.cx.ops.len() as u64;
        self.cx.ops.push(POp::At { local, parent, ordinal });
        NodeTarget::Local(local)
    }
    /// The bytes `(offset, length)` as a child of `parent` that `parser` reads with `profile`, or without one if that is empty.
    pub fn open(&mut self, parent: NodeTarget, parser: &'static str, profile: &str, at: (u64, u64)) {
        let local = self.cx.ops.len() as u64;
        let span = self.place(at.0, at.1);
        let fixed = if profile.is_empty() { PFixed::Empty } else { PFixed::Profile(self.cx.pool.add_slice(profile.as_bytes())) };
        self.cx.ops.push(POp::Thunk { local, parent, parser: parser.into(), fixed, init: PV::Null, span, required: false, kind: None });
    }
    /// The value of the root.
    pub fn root(&mut self, value: PV) {
        self.cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: Vec::new(), value });
    }
    pub fn text(&mut self, b: &[u8]) -> PV {
        self.cx.pool.text(b)
    }
}

/// Lists that are the first children of the root, for a parser that adds to them in turns. A step that adds one must not read after that,
/// since what it does is then done again.
#[derive(Default)]
pub struct Lists {
    count: u64,
    /// Those that have a name in this output.
    here: Vec<(u64, NodeTarget)>,
}

impl Lists {
    /// There are `count` of them already.
    pub fn after(count: u64) -> Lists {
        Lists { count, here: Vec::new() }
    }
    pub fn count(&self) -> u64 {
        self.count
    }
    /// For [`Walk::begin`].
    pub fn begin(&mut self) {
        self.here.clear();
    }
    /// Another one.
    pub fn add(&mut self, out: &mut Out, value: PV) -> NodeTarget {
        let node = out.add(NodeTarget::SelfNode, "array", None, value);
        self.here.push((self.count, node));
        self.count += 1;
        node
    }
    pub fn at(&mut self, out: &mut Out, i: u64) -> NodeTarget {
        if let Some((_, node)) = self.here.iter().find(|h| h.0 == i) {
            return *node;
        }
        let local = out.cx.ops.len() as u64;
        out.cx.ops.push(POp::At { local, parent: NodeTarget::SelfNode, ordinal: i });
        self.here.push((i, NodeTarget::Local(local)));
        NodeTarget::Local(local)
    }
}

/// The bytes of the file, from its start.
pub struct File<'r> {
    reads: &'r Reads,
    base: u64,
    length: u64,
}

impl<'r> File<'r> {
    /// The bytes of `reads` from `base` on, for a parser that isn't a [`Walk`].
    pub fn new(reads: &'r Reads, base: u64, length: u64) -> Self {
        File { reads, base, length }
    }
    pub fn get(&self, offset: u64, length: u64) -> Result<&[u8], Miss> {
        self.reads.get(self.base.checked_add(offset).ok_or(Miss::Cut)?, length)
    }
    /// As `get`, and asks for `ahead` bytes if they are not there.
    pub fn near(&self, offset: u64, length: u64, ahead: u64) -> Result<&[u8], Miss> {
        let b = self.reads.near(self.base.checked_add(offset).ok_or(Miss::Cut)?, length, ahead)?;
        if (b.len() as u64) < length { Err(Miss::Cut) } else { Ok(b) }
    }
    /// Up to `length` bytes, fewer only at the end.
    pub fn up_to(&self, offset: u64, length: u64) -> Result<&[u8], Miss> {
        self.reads.up_to(self.base.checked_add(offset).ok_or(Miss::Cut)?, length)
    }
    /// Little endian.
    pub fn uint(&self, offset: u64, length: u64) -> Result<u64, Miss> {
        self.reads.uint(self.base.checked_add(offset).ok_or(Miss::Cut)?, length)
    }
    pub fn u32(&self, offset: u64) -> Result<u64, Miss> {
        self.uint(offset, 4)
    }
    pub fn i32(&self, offset: u64) -> Result<i32, Miss> {
        Ok(self.uint(offset, 4)? as u32 as i32)
    }
    pub fn u64(&self, offset: u64) -> Result<u64, Miss> {
        self.uint(offset, 8)
    }
    /// The same from this offset on.
    pub fn from(&self, offset: u64) -> File<'r> {
        File { reads: self.reads, base: self.base.saturating_add(offset), length: self.length.saturating_sub(offset) }
    }
    /// Where it ends, as far as that is known.
    pub fn end(&self) -> u64 {
        self.length.min(self.reads.end().saturating_sub(self.base))
    }
    /// Is this range in the file?
    pub fn has(&self, offset: u64, length: u64) -> Result<(), Miss> {
        if offset.checked_add(length).is_some_and(|e| e <= self.end()) { Ok(()) } else { Err(Miss::Cut) }
    }
    /// The bytes `(offset, length)`, read with all of the blocks of 32 KiB they are in: for a parser that goes to and fro.
    pub fn around(&self, offset: u64, length: u64) -> Result<&[u8], Miss> {
        self.has(offset, length)?;
        let from = offset / BLOCK * BLOCK;
        let skip = offset - from;
        let b = self.up_to(from, (skip + length).div_ceil(BLOCK).max(1) * BLOCK)?;
        b.get(skip as usize..(skip + length) as usize).ok_or(Miss::Cut)
    }
    /// A number of at most 8 bytes, read as [`File::around`] does.
    pub fn number(&self, offset: u64, length: u64, big: bool) -> Result<u64, Miss> {
        let b = self.around(offset, length)?;
        let add = |n: u64, x: &u8| n << 8 | u64::from(*x);
        Ok(if big { b.iter().fold(0, add) } else { b.iter().rev().fold(0, add) })
    }
    /// The bytes up to a zero, read as [`File::around`] does; `None` if there is none before `limit` or in 64 KiB.
    pub fn string(&self, offset: u64, limit: u64) -> Result<Option<&[u8]>, Miss> {
        let (limit, mut n) = (limit.min(self.end()), 64);
        loop {
            let have = limit.saturating_sub(offset).min(n);
            let b = self.around(offset, have)?;
            if let Some(i) = b.iter().position(|c| *c == 0) {
                return Ok(Some(&b[..i]));
            }
            if have < n || n >= LONGEST {
                return Ok(None);
            }
            n *= 4;
        }
    }
    /// The bytes up to `stop`, which is not one of them, but at most `most`.
    pub fn until(&self, offset: u64, stop: u8, most: u64) -> Result<Option<&[u8]>, Miss> {
        let mut n = 256;
        loop {
            let b = self.up_to(offset, n)?;
            if let Some(i) = b.iter().position(|c| *c == stop) {
                return Ok(Some(&b[..i]));
            }
            if n >= most {
                return Ok(None);
            }
            if (b.len() as u64) < n {
                return Err(Miss::Cut);
            }
            n = (n * 4).min(most);
        }
    }
}

/// A parser of records.
pub trait Walk: State {
    /// What a file that ends too early is told.
    const CUT: &'static str;

    /// The next record: true if it was the last. What it needs is read first; only then it changes itself. What it added when it
    /// stops with [`Stop::Miss`] is taken back; with [`Stop::Bad`] it stays. What one record reads should be well below 4 MiB: it is kept as long as the record
    /// needs it, and read twice if the one before it left something.
    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop>;

    /// A new output begins: nodes that were added to the last one are now known only by their ordinals.
    fn begin(&mut self) {}

    /// How much of the file the node is, at the end.
    fn length(&self, whole: u64) -> u64 {
        whole
    }
}

struct Walked<S> {
    reads: Reads,
    inner: S,
    /// What was read was let go for the record that is next: from now on it is kept, or a long one would never be there.
    again: bool,
}

impl<S: State> State for Walked<S> {
    fn decode(v: &Value, span: Span) -> Option<Self> {
        if *v == Value::Null {
            return Some(Walked { reads: Reads::default(), inner: S::decode(v, span)?, again: false });
        }
        let mut r = StateReader::new(v, "walk")?;
        // `again` is only there if it is set.
        Some(Walked { reads: Reads::read(&mut r)?, inner: S::decode(r.list_value()?, span)?, again: r.list_value().is_some() })
    }
    fn encode(&self, pool: &mut Pool) -> PV {
        let mut out = alloc::vec![PV::Str("walk"), self.reads.encode(pool), self.inner.encode(pool)];
        if self.again {
            out.push(PV::List(Vec::new()));
        }
        PV::List(out)
    }
}

/// The running nodes of a plugin whose parser is `S`.
pub struct Walker<S>(Live<Walked<S>>);

impl<S> Default for Walker<S> {
    fn default() -> Self {
        Walker(Live::default())
    }
}

impl<S: Walk> Walker<S> {
    pub fn step<'a>(&'a mut self, input: &Input) -> Output<'a> {
        self.0.step(input, |cx, st| {
            let span = input.span;
            st.reads.take(input, R_BYTES, span.offset + span.length);
            st.inner.begin();
            for _ in 0..RECORDS {
                let before = cx.ops.len();
                if before >= OPS {
                    return Flow::Again;
                }
                let f = File { reads: &st.reads, base: span.offset, length: span.length };
                match st.inner.next(&f, &mut Out { cx, span }) {
                    Ok(true) => return Flow::Done(st.inner.length(span.length)),
                    Ok(false) => st.again = false,
                    Err(Stop::Miss(Miss::Need)) => {
                        cx.ops.truncate(before);
                        if st.reads.size() > KEEP && !st.again {
                            st.again = true;
                            st.reads.clear();
                            return Flow::Again;
                        }
                        return st.reads.ask(input, R_BYTES);
                    }
                    Err(Stop::Miss(Miss::Cut)) => {
                        cx.ops.truncate(before);
                        return Flow::Fail(ErrorCode::Truncated, S::CUT);
                    }
                    Err(Stop::Bad(code, message)) => return Flow::Fail(code, message),
                }
            }
            Flow::Again
        })
    }
}

/// A probe that looks at the first bytes of a file: fewer than `length` only if the file is shorter.
pub fn probe_head(input: &Input, length: u64, is: impl FnOnce(&[u8]) -> Probe) -> Probe {
    let span = input.span;
    match input.windows.first() {
        Some(w) => is(w.data),
        None if span.length == 0 => Probe::Is(false),
        None => Probe::Read(alloc::vec![(R_BYTES, Range { source: span.source, offset: span.offset, length: length.min(span.length) })]),
    }
}

/// An answer about the bytes of a source, or what has to be read for it.
fn ask_file<T>(input: &Input, is: impl FnOnce(&File) -> Result<T, Miss>) -> Result<Option<T>, Vec<(u64, Range)>> {
    let span = input.span;
    let mut reads = Reads::default();
    reads.take(input, R_BYTES, span.offset + span.length);
    match is(&File::new(&reads, span.offset, span.length)) {
        Ok(v) => Ok(Some(v)),
        Err(Miss::Cut) => Ok(None),
        Err(Miss::Need) => {
            // What is there is let go with this step.
            let mut ranges: Vec<_> = input.windows.iter().map(|w| w.range).collect();
            if let PReq::Bytes { ranges: more, .. } = reads.request(input, R_BYTES) {
                ranges.extend(more);
            }
            Err(ranges.into_iter().map(|r| (R_BYTES, r)).collect())
        }
    }
}

/// A judge that reads the space as a [`File`]. What it says is only made of the bytes: it is asked again when more was read, and no is the answer when a part of it is not there.
pub fn judge_file(input: &Input, is: impl FnOnce(&File) -> Result<hunt::Verdict<'static>, Miss>) -> Judged {
    ask_file(input, is).map_or_else(Judged::Read, |v| Judged::Is(v.unwrap_or(hunt::Verdict::No)))
}

/// A probe that does the same.
pub fn probe_file(input: &Input, is: impl FnOnce(&File) -> Result<bool, Miss>) -> Probe {
    ask_file(input, is).map_or_else(Probe::Read, |v| Probe::Is(v.unwrap_or(false)))
}

/// A number as decimal text, for the names of what has none.
pub fn digits(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        out.insert(0, b'0' + (n % 10) as u8);
        n /= 10;
        if n == 0 {
            return out;
        }
    }
}
