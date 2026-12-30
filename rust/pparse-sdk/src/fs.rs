//! Parsers of file systems (spec/disks.md). A parser says what is next, one file or one block of a directory at a time, as if the disk were in memory ([`Volume`]); this adds the nodes, puts the pieces of each file together, and
//! asks what is in it. [`Dirs`] and [`Taken`] are what all of them need: which directories are still to be read, and which places belong to a file already.

use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;
use pparse_cbor::{Value, encode_value};
use pparse_msg::*;

use crate::archive::Opts;
use crate::context::Mapping;
use crate::disk::{Fields, Place, Say, mapped};
use crate::live::{Cx, Flow, Live, State};
use crate::pool::{POp, PReq, PV, Pool, StateReader};
use crate::reads::{Miss, Reads};
use crate::walk::{File, Stop};

const R_BYTES: u64 = 1;
const R_JOIN: u64 = 1 << 32;
const R_IDENT: u64 = 2 << 32;
const R_DIGEST: u64 = 3 << 32;
const R_TABLES: u64 = 4 << 32;
const R_BLOCKS: u64 = 5 << 32;
/// The sources of [`Sources`], and their bytes: with the place in the list added.
const R_OWN: u64 = 6 << 32;
const R_OWN_BYTES: u64 = 7 << 32;
/// Checksums of one file.
const SUMS: usize = 8;
/// Nodes of one step, and the pieces that all of them have.
const NODES: usize = 32;
const PIECES: usize = 1 << 14;
/// A file in more pieces is given up to there.
pub const MOST_PIECES: usize = 1 << 16;
/// What is kept of the disk before it is read again.
const KEEP: u64 = 4 << 20;
/// Records of one step.
const RECORDS: usize = 1024;
/// The longest path, and how deep it goes.
const PATH: usize = 4096;
const LEVELS: u64 = 256;

const TOO_MANY: &str = "the file is in more pieces than what is read";
const ENDS: &str = "the disk ends before the file does";
const NO_JOIN: &str = "the pieces of the file are not put together";
const BAD_NAME: &str = "a name that can't be one: it is empty, a dot or two, or has a slash or a zero in it";
const TWICE: &str = "the directory was there already: it has a second name, or is inside of itself";
const DEEP: &str = "the path is longer than what is read";
const NO_BLOCK: &str = "the block of a table ends before this";
const WRONG: &str = "its checksum is wrong";
const NO_SUM: &str = "its checksum isn't compared: the files here are the same bytes many times over";
const ITSELF: &str = "it is the whole disk that it is on, so nothing looks into it";
const OURS: [&str; 9] = [ITSELF, TOO_MANY, ENDS, NO_JOIN, BAD_NAME, TWICE, DEEP, WRONG, NO_SUM];
const KINDS: [&str; 4] = ["entry", "area", "node", "property"];
const LISTS: [&str; 2] = ["deleted", "other_views"];
const CODES: [ErrorCode; 4] = [ErrorCode::Malformed, ErrorCode::Truncated, ErrorCode::Unsupported, ErrorCode::Limit];

pub type Fault = (ErrorCode, &'static str);

/// Some bytes of a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Piece {
    /// Offset and length on the disk.
    Disk(u64, u64),
    Zeros(u64),
    Packed(Packed),
    Rows(Rows),
}

/// Some bytes out of every so many: the data of the sectors of a CD, or of the pages of a flash chip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rows {
    /// Where the first ones are on the disk, and how far it is from there to the next.
    pub at: u64,
    pub step: u64,
    /// How many there are in each row, and in all of them. Neither is 0.
    pub take: u64,
    pub length: u64,
}

impl Rows {
    fn count(&self) -> u64 {
        self.length.div_ceil(self.take.max(1))
    }
    /// How many bytes are there if the disk ends at `end`: only whole rows count.
    fn until(&self, end: u64) -> u64 {
        let rows = end.checked_sub(self.at.saturating_add(self.take)).map_or(0, |n| n / self.step.max(1) + 1);
        self.length.min(rows.saturating_mul(self.take))
    }
}

/// One of [`Volume::CODECS`].
pub type Codec = (&'static str, &'static str, &'static [u8]);

/// What a codec makes of some bytes of the disk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Packed {
    /// Which one of [`Volume::CODECS`].
    pub codec: u64,
    /// Offset and length on the disk.
    pub at: u64,
    pub packed: u64,
    /// How many of its bytes to leave out first, and how many to take then: together at most 16 MiB.
    pub skip: u64,
    pub length: u64,
}

impl Piece {
    /// How many bytes of the file it has.
    pub fn length(&self) -> u64 {
        match self {
            Piece::Disk(_, n) | Piece::Zeros(n) => *n,
            Piece::Packed(p) => p.length,
            Piece::Rows(r) => r.length,
        }
    }
    fn cut(&mut self, length: u64) {
        let (Piece::Disk(_, n) | Piece::Zeros(n) | Piece::Packed(Packed { length: n, .. }) | Piece::Rows(Rows { length: n, .. })) = self;
        *n = (*n).min(length);
    }
}

/// Add a piece, as one with the last if it goes on there.
pub fn add_piece(to: &mut Vec<Piece>, p: Piece) {
    match (to.last_mut(), p) {
        (_, p) if p.length() == 0 => {}
        (Some(Piece::Disk(o, n)), Piece::Disk(at, more)) if *o + *n == at => *n += more,
        (Some(Piece::Zeros(n)), Piece::Zeros(more)) => *n += more,
        _ => to.push(p),
    }
}

/// Keep only the first `length` bytes.
pub fn cut_pieces(pieces: &mut Vec<Piece>, length: u64) {
    let mut left = length;
    pieces.retain_mut(|p| {
        p.cut(left);
        left -= p.length();
        p.length() > 0
    });
}

/// A checksum of all bytes of a file that the host compares.
#[derive(Clone, Debug, PartialEq)]
pub enum Sum {
    Crc32(u32),
    Sha256([u8; 32]),
}

#[derive(Default)]
pub struct Node {
    /// An area, and not an entry.
    pub area: bool,
    /// What it is if it is neither: `node` or `property`, in a format that isn't one of files. Nobody asks what is in it.
    pub kind: Option<&'static str>,
    pub sums: Vec<Sum>,
    /// Not in the tree, but in the list with this name beside it: `deleted` or `other_views`.
    pub list: Option<&'static str>,
    pub value: Fields,
    /// The bytes; `None` for what has none, such as a directory.
    pub data: Option<Vec<Piece>>,
    /// The bytes are in a source that the volume maps itself. Then `data` is `None`.
    pub own: Option<Own>,
    pub error: Option<Fault>,
}

impl Node {
    pub fn entry(value: Fields) -> Node {
        Node { value, ..Node::default() }
    }
    pub fn area(word: &'static str, offset: u64, length: u64) -> Node {
        Node { area: true, value: vec![("area", Say::Word(word))], data: Some(vec![Piece::Disk(offset, length)]), ..Node::default() }
    }
    /// The first error stays.
    pub fn error(&mut self, code: ErrorCode, message: &'static str) {
        self.error.get_or_insert((code, message));
    }
}

/// What a file system gives, in the order in which it comes.
pub enum Give {
    Node(Node),
    /// A field of the root's value.
    Set(&'static str, Say),
    /// An error of the root.
    Error(ErrorCode, &'static str),
}

/// A parser of a file system.
pub trait Volume: Sized {
    /// The id of the plugin: it makes the sources of files with holes, too.
    const ID: &'static str;
    /// All messages of its errors: one that was saved is found again here.
    const MESSAGES: &'static [&'static str];
    /// What a disk that ends too early is told.
    const CUT: &'static str;
    /// For [`Packed`]: the name of a codec, its `format`, which is empty if the codec has only one, and its `props`, if it needs some.
    const CODECS: &'static [Codec] = &[];
    /// For tables that are packed as well, in blocks: the length of the head of each block, and what one unpacks to at most.
    const BLOCKS: (u64, u64) = (0, 0);
    /// What such a head says: how many bytes follow it, and which codec they need, if any. `params` is what [`Volume::tables`] gave.
    fn block_head(_params: u64, _head: &[u8]) -> (u64, Option<u64>) {
        (0, None)
    }
    /// A number for [`Volume::block_head`], once it is known.
    fn tables(&self) -> u64 {
        0
    }
    /// What the sources of files with such pieces are called.
    const PACKED: &'static str = "unpacked";
    /// Names of views that `{view: NAME}` in the fixed state can ask for.
    const VIEWS: &'static [&'static str] = &[];

    fn new() -> Self;
    /// This one of [`Volume::VIEWS`] is asked for. It is said before each step.
    fn view(&mut self, _: usize) {}
    /// What comes next; `None` is the end. What it needs is read first; only then it changes itself. It can be nothing, if there is more to do. One call should read well below 4 MiB.
    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop>;
    /// The same with the blocks of packed tables, for those that have them.
    fn next_with(&mut self, f: &File, _: &Blocks) -> Result<Option<Vec<Give>>, Stop> {
        self.next(f)
    }
    /// The same for those that have sources of the kind [`Own`].
    fn next_from(&mut self, f: &File, blocks: &Blocks, _: &Sources) -> Result<Option<Vec<Give>>, Stop> {
        self.next_with(f, blocks)
    }
    /// Where the bytes of an [`Own`] are, from the offset on; `files` are its inputs. More than what was asked for is welcome. All that it reads is read again when more is missing, at most 1 MiB in all.
    fn map(_note: &[u64], _offset: u64, _length: u64, _files: &[File]) -> Result<Vec<Place>, Stop> {
        crate::walk::bad("nothing is mapped")
    }
    /// How much of the disk it is, at the end.
    fn used(&self, whole: u64) -> u64 {
        whole
    }
    fn save(&self, to: &mut Saver);
    fn load(from: &mut Loader) -> Option<Self>;
}

/// A source whose bytes are found when somebody reads them, for a file with an index of its own ([`Volume::map`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    /// What the volume wants to know then.
    pub note: Vec<u64>,
    pub length: u64,
    /// What it is made from. The first one should be different for each file, such as its index: the host compares a new source with all that have the same first input.
    pub inputs: Vec<Span>,
}

impl Own {
    fn params(&self, name: &'static str) -> PV {
        PV::map(vec![("map", PV::int(self.length)), ("name", PV::Str(name)), ("note", PV::List(self.note.iter().map(|n| PV::int(*n)).collect()))])
    }
    fn save(&self, to: &mut Saver) {
        to.ints(&self.note);
        to.int(self.length);
        to.ints(&self.inputs.iter().flat_map(|s| [s.source, s.offset, s.length]).collect::<Vec<_>>());
    }
    pub fn save_some(own: Option<&Own>, to: &mut Saver) {
        to.int(own.is_some().into());
        own.iter().for_each(|o| o.save(to));
    }
    pub fn load_some(from: &mut Loader) -> Option<Option<Own>> {
        if from.int()? == 0 {
            return Some(None);
        }
        let (note, length, inputs) = (from.ints()?, from.int()?, from.ints()?);
        Some(Some(Own { note, length, inputs: inputs.chunks_exact(3).map(|c| Span { source: c[0], offset: c[1], length: c[2] }).collect() }))
    }
}

/// Sources of the kind [`Own`] that the volume itself reads: a directory that is packed, or a file that has a part of all others.
#[derive(Default)]
pub struct Sources {
    disk: Option<Span>,
    /// The newest is the last.
    kept: Vec<Kept>,
    need: RefCell<Vec<Own>>,
    /// Which were used since the last step.
    used: RefCell<BTreeSet<u64>>,
}

struct Kept {
    own: Own,
    source: u64,
    none: bool,
    reads: Reads,
}

/// So many are kept.
const KEPT: usize = 8;

impl Sources {
    /// The whole disk, as an input of an [`Own`].
    pub fn disk(&self) -> Span {
        self.disk.unwrap_or(Span { source: 0, offset: 0, length: 0 })
    }
    fn find(&self, own: &Own) -> Result<&Kept, Miss> {
        match self.kept.iter().find(|k| k.own == *own) {
            Some(k) if k.none => Err(Miss::Cut),
            Some(k) if k.source != 0 => {
                self.used.borrow_mut().insert(k.source);
                Ok(k)
            }
            _ => {
                let mut need = self.need.borrow_mut();
                if !need.contains(own) {
                    need.push(own.clone());
                }
                Err(Miss::Need)
            }
        }
    }
    /// All of it, as an input of another one.
    pub fn span(&self, own: &Own) -> Result<Span, Miss> {
        self.find(own).map(|k| Span { source: k.source, offset: 0, length: own.length })
    }
    pub fn file(&self, own: &Own) -> Result<File<'_>, Miss> {
        self.find(own).map(|k| File::new(&k.reads, 0, own.length))
    }
    fn size(&self) -> u64 {
        self.kept.iter().map(|k| k.reads.size()).sum()
    }
    fn clear(&mut self) {
        self.kept.iter_mut().for_each(|k| k.reads.clear());
        self.need.borrow_mut().clear();
    }
    fn take(&mut self, input: &Input) {
        for (k, i) in self.kept.iter_mut().zip(0..) {
            for r in input.replies.iter().filter(|r| r.id == R_OWN + i) {
                match r.result {
                    ReplyResult::Source(s) => k.source = s,
                    _ => k.none = true,
                }
            }
            if k.source != 0 {
                k.reads.take_from(input, R_OWN_BYTES + i, k.own.length, k.source);
            }
        }
    }
    /// Ask for the sources that were missing, or for bytes of those that are there.
    fn ask<V: Volume>(&mut self, input: &Input) -> Option<Flow> {
        let (need, used) = (self.need.take(), self.used.take());
        let mut asks = Vec::new();
        if !need.is_empty() {
            // The oldest go that nobody uses now.
            let over = (self.kept.len() + need.len()).saturating_sub(KEPT);
            let mut gone = 0;
            self.kept.retain(|k| {
                let stays = gone >= over || used.contains(&k.source);
                gone += usize::from(!stays);
                stays
            });
            for own in need {
                asks.push(PReq::Derive { id: R_OWN + self.kept.len() as u64, codec: V::ID, params: own.params(V::PACKED), inputs: own.inputs.clone() });
                self.kept.push(Kept { own, source: 0, none: false, reads: Reads::default() });
            }
            return Some(Flow::Wait(asks));
        }
        for (k, i) in self.kept.iter().zip(0..) {
            if k.source != 0 && k.reads.waits() {
                // One after the other: together they would be more than a step gets.
                return Some(Flow::Wait(vec![k.reads.request_from(input, R_OWN_BYTES + i, k.source)]));
            }
        }
        None
    }
    fn encode(&self, pool: &mut Pool) -> PV {
        let mut to = Saver::default();
        for k in &self.kept {
            to.ints(&[k.source, k.none.into()]);
            Own::save_some(Some(&k.own), &mut to);
        }
        let mut all = vec![pool.chunks(&to.0)];
        all.extend(self.kept.iter().map(|k| k.reads.encode(pool)));
        PV::List(all)
    }
    fn decode(v: &Value) -> Option<Sources> {
        let Value::List(all) = v else { return None };
        let (Value::List(chunks), reads) = all.split_first()? else { return None };
        let mut b = Vec::new();
        for c in chunks {
            let Value::Bytes(c) = c else { return None };
            b.extend_from_slice(c);
        }
        let (mut from, mut out) = (Loader(&b), Sources::default());
        for r in reads {
            let [source, none] = from.ints()?[..] else { return None };
            out.kept.push(Kept { own: Own::load_some(&mut from)??, source, none: none != 0, reads: Reads::decode(r)? });
        }
        Some(out)
    }
}

/// The unpacked blocks of tables. They come from one mapped source for all of them: the block whose head is at `n` on the disk begins there at `n` times the most that a block unpacks to, so nobody needs a list of the blocks.
#[derive(Default)]
pub struct Blocks {
    /// The bytes, and whether they are all.
    have: BTreeMap<u64, (bool, Vec<u8>)>,
    size: u64,
    need: RefCell<BTreeSet<u64>>,
    source: u64,
    /// There is no such source.
    none: bool,
    /// How many bytes the disk has. A step sets it.
    end: u64,
}

impl Blocks {
    /// The block whose head is at this place on the disk. One that can't be unpacked is empty, or ends where the damage is.
    pub fn get(&self, at: u64) -> Result<&[u8], Miss> {
        // Behind the disk the source has nothing, and to ask for that would wait without an end.
        if self.none || at >= self.end {
            return Err(Miss::Cut);
        }
        self.have.get(&at).filter(|b| b.0).map(|b| &b.1[..]).ok_or_else(|| {
            self.need.borrow_mut().insert(at);
            Miss::Need
        })
    }
    fn clear(&mut self) {
        self.have.clear();
        self.size = 0;
    }
    fn take(&mut self, input: &Input, most: u64) {
        self.end = input.span.length;
        for r in input.replies.iter().filter(|r| r.id == R_TABLES) {
            match r.result {
                ReplyResult::Source(s) => self.source = s,
                _ => self.none = true,
            }
        }
        for w in input.windows.iter().filter(|w| w.request == R_BLOCKS) {
            let (at, skip) = (w.range.offset / most.max(1), w.range.offset % most.max(1));
            let (all, b) = self.have.entry(at).or_default();
            if b.len() as u64 == skip {
                b.extend_from_slice(w.data);
                self.size += w.data.len() as u64;
                // What was asked for fits into a step, so only the end of the block makes a window short.
                *all = b.len() as u64 >= most || (w.data.len() as u64) < w.range.length;
            }
        }
    }
    /// Ask for the blocks that were missing, or for their source.
    fn ask<V: Volume>(&self, input: &Input, params: u64) -> Option<Flow> {
        let need = core::mem::take(&mut *self.need.borrow_mut());
        if need.is_empty() {
            return None;
        }
        let most = V::BLOCKS.1;
        if self.source == 0 {
            let params = PV::map(vec![("map", PV::int(input.span.length.saturating_mul(most))), ("name", PV::Str("tables")), ("tables", PV::int(params))]);
            return Some(Flow::Wait(vec![PReq::Derive { id: R_TABLES, codec: V::ID, params, inputs: vec![input.span] }]));
        }
        let mut room = input.budget.bytes.max(1);
        let mut ranges = Vec::new();
        for at in need {
            let there = self.have.get(&at).map_or(0, |b| b.1.len() as u64);
            let length = most.saturating_sub(there).min(room);
            if length > 0 {
                ranges.push(Range { source: self.source, offset: at.saturating_mul(most) + there, length });
            }
            room -= length;
        }
        Some(Flow::Wait(vec![PReq::Bytes { id: R_BLOCKS, ranges }]))
    }
    fn save(&self, to: &mut Saver) {
        to.ints(&[self.source, self.none.into(), self.have.len() as u64]);
        for (at, (all, b)) in &self.have {
            to.ints(&[*at, (*all).into()]);
            to.bytes(b);
        }
    }
    fn load(from: &mut Loader) -> Option<Blocks> {
        let [source, none, count] = from.ints()?[..] else { return None };
        let mut out = Blocks { source, none: none != 0, ..Blocks::default() };
        for _ in 0..count {
            let [at, all] = from.ints()?[..] else { return None };
            let b = from.bytes()?;
            out.size += b.len() as u64;
            out.have.insert(at, (all != 0, b));
        }
        Some(out)
    }
}

/// Where the bytes of [`Blocks`] are: the answer to a question about one block. `None` as long as its head has to be read.
fn block_place<V: Volume>(params: u64, offset: u64, length: u64, input: &Input) -> Output<'static> {
    let (head, most) = V::BLOCKS;
    let disk = input.span;
    let (at, skip) = (offset / most.max(1), offset % most.max(1));
    let done = |length, from| Output { live: false, state: Value::List(vec![map::Piece { length, from }.value()]), ops: Vec::new(), requests: Vec::new(), status: Status::Done(0) };
    let missing = |code, message| done(most.max(1) - skip, map::From::Missing(StepError { code, message }));
    let Some(end) = at.checked_add(head).filter(|e| head > 0 && *e <= disk.length) else { return missing(ErrorCode::Truncated, V::CUT) };
    let Some(w) = input.windows.first() else {
        let ranges = vec![Range { source: disk.source, offset: disk.offset + at, length: head }];
        return Output { live: false, state: map::asked(offset, length), ops: Vec::new(), requests: vec![Request::Bytes { id: 1, ranges }], status: Status::Wait };
    };
    if (w.data.len() as u64) < head {
        return missing(ErrorCode::Truncated, V::CUT);
    }
    let (packed, codec) = V::block_head(params, w.data);
    if end.saturating_add(packed) > disk.length {
        return missing(ErrorCode::Truncated, V::CUT);
    }
    let span = Span { offset: disk.offset + end, length: packed, ..disk };
    match codec {
        None if skip < packed.min(most) => {
            let length = packed.min(most) - skip;
            done(length, map::From::Span(Span { offset: span.offset + skip, length, ..span }))
        }
        None => missing(ErrorCode::Malformed, NO_BLOCK),
        Some(c) => match V::CODECS.get(c as usize) {
            Some(c) => done(most - skip, map::From::Codec { codec: c.0, params: codec_params(c), span, skip }),
            None => missing(ErrorCode::Unsupported, NO_BLOCK),
        },
    }
}

/// The params of one of [`Volume::CODECS`]: some codecs have only one format, and no word for it.
fn codec_params(&(_, format, props): &Codec) -> Value<'static> {
    let mut all = if format.is_empty() { vec![] } else { vec![(Value::Text("format"), Value::Text(format))] };
    if !props.is_empty() {
        all.push((Value::Text("props"), Value::Bytes(props)));
    }
    Value::Map(all)
}

/// Places in a state that are none.
const ZEROS: u64 = u64::MAX;
const PACKED: u64 = u64::MAX - 1;
const ROWS: u64 = u64::MAX - 2;

/// The bytes of a state.
#[derive(Default)]
pub struct Saver(pub Vec<u8>);

impl Saver {
    pub fn int(&mut self, n: u64) {
        self.0.extend_from_slice(&n.to_le_bytes());
    }
    pub fn ints(&mut self, n: &[u64]) {
        self.int(n.len() as u64);
        n.iter().for_each(|n| self.int(*n));
    }
    pub fn bytes(&mut self, b: &[u8]) {
        self.int(b.len() as u64);
        self.0.extend_from_slice(b);
    }
    pub fn pieces(&mut self, p: &[Piece]) {
        self.int(p.len() as u64);
        for p in p {
            let (at, n) = match p {
                Piece::Disk(o, n) => (*o, *n),
                Piece::Zeros(n) => (ZEROS, *n),
                Piece::Packed(p) => (PACKED, p.length),
                Piece::Rows(r) => (ROWS, r.length),
            };
            self.int(at);
            self.int(n);
            match p {
                Piece::Packed(p) => [p.codec, p.at, p.packed, p.skip].into_iter().for_each(|n| self.int(n)),
                Piece::Rows(r) => [r.at, r.step, r.take].into_iter().for_each(|n| self.int(n)),
                _ => {}
            }
        }
    }
}

pub struct Loader<'a>(pub &'a [u8]);

impl Loader<'_> {
    pub fn int(&mut self) -> Option<u64> {
        let (n, rest) = self.0.split_first_chunk::<8>()?;
        self.0 = rest;
        Some(u64::from_le_bytes(*n))
    }
    /// How many things follow, of at least `each` bytes.
    pub fn count(&mut self, each: usize) -> Option<usize> {
        let n = usize::try_from(self.int()?).ok()?;
        (n.checked_mul(each)? <= self.0.len()).then_some(n)
    }
    pub fn ints(&mut self) -> Option<Vec<u64>> {
        (0..self.count(8)?).map(|_| self.int()).collect()
    }
    pub fn bytes(&mut self) -> Option<Vec<u8>> {
        let n = self.count(1)?;
        let (b, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(b.to_vec())
    }
    pub fn pieces(&mut self) -> Option<Vec<Piece>> {
        let one = |s: &mut Self| {
            let (at, length) = (s.int()?, s.int()?);
            Some(match at {
                ZEROS => Piece::Zeros(length),
                PACKED => Piece::Packed(Packed { codec: s.int()?, at: s.int()?, packed: s.int()?, skip: s.int()?, length }),
                ROWS => Piece::Rows(Rows { at: s.int()?, step: s.int()?, take: s.int()?, length }),
                _ => Piece::Disk(at, length),
            })
        };
        (0..self.count(16)?).map(|_| one(self)).collect()
    }
}

/// The directories that are still to be read, one after another in the order in which they were found.
#[derive(Default)]
pub struct Dirs {
    queue: VecDeque<Dir>,
    seen: BTreeSet<u64>,
}

#[derive(Clone, Default, Debug)]
pub struct Dir {
    /// Without a slash at its end; empty for the root.
    pub path: Vec<u8>,
    /// What tells it from others: its inode, or its first cluster.
    pub id: u64,
    pub level: u64,
}

impl Dirs {
    /// Begin with the root.
    pub fn root(id: u64) -> Dirs {
        let mut d = Dirs::default();
        d.seen.insert(id);
        d.queue.push_back(Dir { path: Vec::new(), id, level: 0 });
        d
    }
    /// The next one.
    pub fn take(&mut self) -> Option<Dir> {
        self.queue.pop_front()
    }
    /// The next one, which stays the next one.
    pub fn peek(&self) -> Option<&Dir> {
        self.queue.front()
    }
    /// The directory `node`, whose path is `path`, was found in `from`. It is read later, or the node gets an error.
    pub fn found(&mut self, from: &Dir, path: Vec<u8>, id: u64, node: &mut Node) {
        if from.level + 1 >= LEVELS || path.len() > PATH {
            node.error(ErrorCode::Limit, DEEP);
        } else if node.error.is_some() {
        } else if self.seen.insert(id) {
            self.queue.push_back(Dir { path, id, level: from.level + 1 });
        } else {
            node.error(ErrorCode::Malformed, TWICE);
        }
    }
    pub fn save(&self, to: &mut Saver) {
        to.int(self.queue.len() as u64);
        self.queue.iter().for_each(|d| d.save(to));
        to.ints(&self.seen.iter().copied().collect::<Vec<_>>());
    }
    pub fn load(from: &mut Loader) -> Option<Dirs> {
        Some(Dirs { queue: (0..from.count(24)?).map(|_| Dir::load(from)).collect::<Option<_>>()?, seen: from.ints()?.into_iter().collect() })
    }
}

impl Dir {
    pub fn save(&self, to: &mut Saver) {
        to.bytes(&self.path);
        to.int(self.id);
        to.int(self.level);
    }
    pub fn load(from: &mut Loader) -> Option<Dir> {
        Some(Dir { path: from.bytes()?, id: from.int()?, level: from.int()? })
    }
    /// The path of `name` in it. A name that would lead elsewhere stays as it is, with an error.
    pub fn join(&self, name: &[u8]) -> (Vec<u8>, Option<Fault>) {
        let bad = name.is_empty() || name == b"." || name == b".." || name.iter().any(|c| matches!(c, 0 | b'/'));
        let slash: &[u8] = if self.path.is_empty() { b"" } else { b"/" };
        ([&self.path, slash, name].concat(), bad.then_some((ErrorCode::Malformed, BAD_NAME)))
    }
}

/// Places that belong to something, in any unit.
#[derive(Default)]
pub struct Taken {
    /// Where each run begins and ends.
    runs: BTreeMap<u64, u64>,
}

impl Taken {
    /// Is a part of it taken already? Then it is not added. With very many runs, nobody knows any more.
    pub fn add(&mut self, from: u64, count: u64) -> bool {
        const MOST: usize = 1 << 20;
        let to = from.saturating_add(count);
        if count == 0 || self.runs.len() >= MOST {
            return false;
        }
        let before = self.runs.range(..=from).next_back().map(|(a, b)| (*a, *b));
        if before.is_some_and(|(_, b)| b > from) || self.runs.range(from..to).next().is_some() {
            return true;
        }
        let end = self.runs.remove(&to).unwrap_or(to);
        match before {
            Some((a, b)) if b == from => self.runs.insert(a, end),
            _ => self.runs.insert(from, end),
        };
        false
    }
    /// The runs that are taken: (first, count).
    pub fn runs(&self) -> impl Iterator<Item = (u64, u64)> {
        self.runs.iter().map(|(a, b)| (*a, b - a))
    }
    /// Take as many from `from` on as are free, at most `count`, and say how many.
    pub fn most(&mut self, from: u64, count: u64) -> u64 {
        let free = self.free(from, from.saturating_add(count)).next().filter(|(at, _)| *at == from).map_or(0, |(_, n)| n);
        self.add(from, free);
        free
    }
    /// Is all of it taken?
    pub fn has(&self, from: u64, count: u64) -> bool {
        self.free(from, from.saturating_add(count)).next().is_none()
    }
    /// Take what of it is free.
    pub fn all(&mut self, from: u64, count: u64) {
        let free = self.free(from, from.saturating_add(count)).collect::<Vec<_>>();
        free.into_iter().for_each(|(at, n)| {
            self.add(at, n);
        });
    }
    /// The runs in `from..to` that are not taken: (first, count).
    pub fn free(&self, from: u64, to: u64) -> impl Iterator<Item = (u64, u64)> {
        let mut at = from;
        let ends = self.runs.range(..to).map(|(a, b)| (*a, *b)).chain([(to, to)]);
        ends.filter_map(move |(a, b)| {
            let free = (a > at).then(|| (at, a - at));
            at = at.max(b);
            free
        })
    }
    pub fn save(&self, to: &mut Saver) {
        to.ints(&self.runs.iter().flat_map(|(a, b)| [*a, *b]).collect::<Vec<_>>());
    }
    pub fn load(from: &mut Loader) -> Option<Taken> {
        Some(Taken { runs: from.ints()?.chunks_exact(2).map(|c| (c[0], c[1])).collect() })
    }
}

/// What the table of a file system says of a cluster.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Link {
    Next(u64),
    End,
    /// It is free, bad, or no cluster.
    Not,
}

const SHORT: &str = "the chain of its clusters ends before the file does";
const LONG: &str = "the chain of its clusters goes on behind the end of the file";
const SHARED: &str = "one of its clusters belongs to something else, or is there twice";
/// For [`Volume::MESSAGES`].
pub const CHAIN: [&str; 3] = [SHORT, LONG, SHARED];
/// Clusters that one call follows.
const LINKS: usize = 1 << 13;

/// Following a chain of clusters, in several calls if it is long. What was found is kept when something has to be read first.
#[derive(Default)]
pub struct Chain {
    pub pieces: Vec<Piece>,
    pub fault: Option<Fault>,
    at: u64,
    /// Clusters that are still to come; for a directory, that is the most that it can have.
    left: u64,
    dir: bool,
}

impl Chain {
    pub fn new(first: u64, clusters: u64, dir: bool) -> Chain {
        Chain { at: first, left: clusters, dir, ..Chain::default() }
    }
    /// True at its end. `place` is where a cluster is on the disk, if it is one, and `link` what the table says of it.
    pub fn follow(&mut self, taken: &mut Taken, size: u64, place: impl Fn(u64) -> Option<u64>, link: impl Fn(u64) -> Result<Link, Miss>) -> Result<bool, Miss> {
        for _ in 0..LINKS {
            if self.left == 0 {
                self.fault = Some((ErrorCode::Malformed, LONG));
                return Ok(true);
            }
            let Some(at) = place(self.at) else {
                self.fault = Some((ErrorCode::Malformed, SHORT));
                return Ok(true);
            };
            let next = link(self.at)?;
            if taken.add(self.at, 1) {
                self.fault = Some((ErrorCode::Malformed, SHARED));
                return Ok(true);
            }
            add_piece(&mut self.pieces, Piece::Disk(at, size));
            self.left -= 1;
            match next {
                Link::Next(n) => self.at = n,
                Link::End => {
                    if self.left > 0 && !self.dir {
                        self.fault = Some((ErrorCode::Malformed, SHORT));
                    }
                    return Ok(true);
                }
                Link::Not => self.at = u64::MAX,
            }
            if self.left == 0 && next == Link::Not {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub fn save(&self, to: &mut Saver) {
        // A chain with a fault has ended, and is not saved.
        to.pieces(&self.pieces);
        to.ints(&[self.at, self.left, u64::from(self.dir)]);
    }
    pub fn load(from: &mut Loader) -> Option<Chain> {
        let pieces = from.pieces()?;
        let [at, left, dir] = from.ints()?[..] else { return None };
        Some(Chain { pieces, fault: None, at, left, dir: dir != 0 })
    }
}

/// Where the byte `pos` of something in pieces is on the disk, and how many follow it there.
pub fn place_of(pieces: &[Piece], pos: u64) -> Option<(u64, u64)> {
    let mut at = 0;
    for p in pieces {
        let n = p.length();
        if pos < at + n {
            return if let Piece::Disk(o, _) = p { Some((o + pos - at, at + n - pos)) } else { None };
        }
        at += n;
    }
    None
}

/// The most areas of the kind `free` that are listed.
pub const FREE: usize = 1024;

/// What nothing uses, as areas and in the root: `unit` is the size of a place, and the first one is at `at`.
pub fn free_areas(taken: &Taken, places: core::ops::Range<u64>, at: u64, unit: u64) -> Vec<Give> {
    let (mut out, mut count, mut sum) = (Vec::new(), 0u64, 0u64);
    for (from, n) in taken.free(places.start, places.end) {
        if out.len() < FREE {
            out.push(Give::Node(Node::area("free", at + (from - places.start) * unit, n * unit)));
        }
        count += 1;
        sum += n;
    }
    out.extend([Give::Set("free_areas", Say::Int(count)), Give::Set("free", Say::Int(sum * unit))]);
    out
}

/// What waits for its node. It is made of bytes, so that it can be saved.
enum Held {
    /// `split`: the file is in pieces. Then it has a node for its bytes, also if only one of them is there.
    Node { kind: usize, sums: Vec<Sum>, list: usize, value: Vec<u8>, data: Option<Vec<Piece>>, own: Option<Own>, split: bool, error: Option<Fault>, source: u64 },
    Set(Vec<u8>, Vec<u8>),
    Error(Fault),
}

fn encoded(v: PV, pool: &Pool) -> Vec<u8> {
    let mut out = Vec::new();
    encode_value(&mut out, &v.build(pool));
    out
}

impl Held {
    /// `end`: how many bytes the disk has.
    fn new(g: Give, end: u64) -> Held {
        let mut pool = Pool::default();
        match g {
            Give::Set(key, v) => {
                let v = v.value(&mut pool);
                Held::Set(key.as_bytes().to_vec(), encoded(v, &pool))
            }
            Give::Error(code, message) => Held::Error((code, message)),
            Give::Node(mut n) => {
                let split = n.data.as_ref().is_some_and(|d| d.len() > 1 || matches!(d[..], [Piece::Zeros(_) | Piece::Packed(_) | Piece::Rows(_)])) || n.own.is_some();
                if let Some(d) = &mut n.data {
                    if d.len() > MOST_PIECES {
                        d.truncate(MOST_PIECES);
                        n.error.get_or_insert((ErrorCode::Limit, TOO_MANY));
                    }
                    // From the first byte that is not there, nothing is given.
                    if let Some(i) = d.iter().position(|p| matches!(p, Piece::Disk(o, n) | Piece::Packed(Packed { at: o, packed: n, .. }) if o.saturating_add(*n) > end) || matches!(p, Piece::Rows(r) if r.until(end) < r.length)) {
                        d.truncate(i + 1);
                        match d.last_mut() {
                            Some(Piece::Disk(o, n)) if *o < end => *n = end - *o,
                            Some(Piece::Rows(r)) if r.until(end) > 0 => r.length = r.until(end),
                            _ => {
                                d.pop();
                            }
                        }
                        // Of what isn't all there, no checksum is right.
                        n.sums.clear();
                        if !n.area {
                            n.error.get_or_insert((ErrorCode::Truncated, ENDS));
                        }
                    }
                    if !n.area && !split && end > 0 && matches!(d[..], [Piece::Disk(0, length)] if length == end) {
                        n.error.get_or_insert((ErrorCode::Malformed, ITSELF));
                    }
                }
                let value = PV::map(n.value.iter().map(|(k, v)| (*k, v.value(&mut pool))).collect());
                let list = n.list.and_then(|l| LISTS.iter().position(|x| *x == l)).map_or(0, |i| i + 1);
                let kind = n.kind.and_then(|k| KINDS.iter().position(|x| *x == k)).unwrap_or(usize::from(n.area));
                n.sums.truncate(SUMS);
                Held::Node { kind, sums: n.sums, list, value: encoded(value, &pool), data: n.data, own: n.own, split, error: n.error, source: 0 }
            }
        }
    }

    fn save(&self, to: &mut Saver) {
        let fault = |to: &mut Saver, e: &Option<Fault>| {
            let e = e.unwrap_or((ErrorCode::Malformed, ""));
            to.int(CODES.iter().position(|c| *c == e.0).unwrap_or(0) as u64);
            to.bytes(e.1.as_bytes());
        };
        match self {
            Held::Node { kind, sums, list, value, data, own, split, error, source } => {
                to.ints(&[0, *kind as u64, *list as u64, *source, u64::from(data.is_some()), u64::from(*split)]);
                to.bytes(value);
                to.pieces(data.as_deref().unwrap_or(&[]));
                Own::save_some(own.as_ref(), to);
                fault(to, error);
                to.int(sums.len() as u64);
                sums.iter().for_each(|s| match s {
                    Sum::Crc32(n) => to.bytes(&n.to_be_bytes()),
                    Sum::Sha256(b) => to.bytes(b),
                });
            }
            Held::Set(k, v) => {
                to.ints(&[1]);
                to.bytes(k);
                to.bytes(v);
            }
            Held::Error(e) => {
                to.ints(&[2]);
                fault(to, &Some(*e));
            }
        }
    }

    fn load(from: &mut Loader, messages: &[&'static str]) -> Option<Held> {
        let fault = |from: &mut Loader| -> Option<Option<Fault>> {
            let (code, text) = (*CODES.get(from.int()? as usize)?, from.bytes()?);
            let known = messages.iter().chain(&OURS).find(|m| m.as_bytes() == text).copied();
            Some((!text.is_empty()).then_some((code, known.unwrap_or("damaged"))))
        };
        Some(match from.ints()?[..] {
            [0, kind, list, source, some, split] => {
                let (value, data, own, error) = (from.bytes()?, from.pieces()?, Own::load_some(from)?, fault(from)?);
                let sum = |b: Vec<u8>| b[..].try_into().map(|b| Sum::Crc32(u32::from_be_bytes(b))).or_else(|_| b[..].try_into().map(Sum::Sha256)).ok();
                let sums = (0..from.count(8)?).map(|_| from.bytes().and_then(sum)).collect::<Option<_>>()?;
                Held::Node { kind: (kind as usize).min(KINDS.len() - 1), sums, list: list as usize, value, data: (some != 0).then_some(data), own, split: split != 0, error, source }
            }
            [1] => Held::Set(from.bytes()?, from.bytes()?),
            [2] => Held::Error(fault(from)??),
            _ => return None,
        })
    }
}

/// How it ends.
#[derive(Clone, Copy, PartialEq)]
enum End {
    No,
    Done,
    Fail(ErrorCode, &'static str),
}

/// Requests whose answers are waited for.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Gather,
    Join,
    Digest,
    Identify,
}

const STAGES: [Stage; 4] = [Stage::Gather, Stage::Join, Stage::Digest, Stage::Identify];
/// How often all of the disk can go into checksums.
const TIMES: u64 = 4;

struct St<V> {
    reads: Reads,
    inner: V,
    /// What was read was let go for what is next: from now on it is kept.
    again: bool,
    held: Vec<Held>,
    stage: Stage,
    end: End,
    blocks: Blocks,
    sources: Sources,
    /// Children of the root, and which of them are the lists (from 1).
    children: u64,
    lists: [u64; 2],
    /// The bytes that went into checksums.
    summed: u64,
}

impl<V: Volume> State for St<V> {
    fn decode(v: &Value, _: Span) -> Option<Self> {
        let mut st = St { reads: Reads::default(), blocks: Blocks::default(), sources: Sources::default(), inner: V::new(), again: false, held: Vec::new(), stage: Stage::Gather, end: End::No, children: 0, lists: [0; 2], summed: 0 };
        if *v == Value::Null {
            return Some(st);
        }
        let mut r = StateReader::new(v, "fs")?;
        let messages: Vec<&'static str> = V::MESSAGES.iter().chain([&V::CUT]).copied().collect();
        st.reads = Reads::read(&mut r)?;
        let b = r.chunks()?;
        let mut from = Loader(&b);
        let [again, stage, end, children, a, b, summed] = from.ints()?[..] else { return None };
        (st.again, st.stage, st.children, st.lists, st.summed) = (again != 0, *STAGES.get(stage as usize)?, children, [a, b], summed);
        let text = from.bytes()?;
        st.end = match end {
            0 => End::No,
            1 => End::Done,
            n => End::Fail(*CODES.get(n as usize - 2)?, messages.iter().chain(&OURS).find(|m| m.as_bytes() == text).copied().unwrap_or("damaged")),
        };
        st.held = (0..from.count(8)?).map(|_| Held::load(&mut from, &messages)).collect::<Option<_>>()?;
        st.blocks = Blocks::load(&mut from)?;
        st.inner = V::load(&mut from)?;
        // They are only there if the volume has some.
        if let Some(v) = r.list_value() {
            st.sources = Sources::decode(v)?;
        }
        Some(st)
    }
    fn encode(&self, pool: &mut Pool) -> PV {
        let mut to = Saver::default();
        let (end, text) = match self.end {
            End::No => (0, ""),
            End::Done => (1, ""),
            End::Fail(code, m) => (2 + CODES.iter().position(|c| *c == code).unwrap_or(0) as u64, m),
        };
        let stage = STAGES.iter().position(|s| *s == self.stage).unwrap_or(0) as u64;
        to.ints(&[u64::from(self.again), stage, end, self.children, self.lists[0], self.lists[1], self.summed]);
        to.bytes(text.as_bytes());
        to.int(self.held.len() as u64);
        self.held.iter().for_each(|h| h.save(&mut to));
        self.blocks.save(&mut to);
        self.inner.save(&mut to);
        let mut all = vec![PV::Str("fs"), self.reads.encode(pool), pool.chunks(&to.0)];
        if !self.sources.kept.is_empty() {
            all.push(self.sources.encode(pool));
        }
        PV::List(all)
    }
}

impl<V: Volume> St<V> {
    /// Collect what comes next. `Some` if something has to be read first.
    fn gather(&mut self, input: &Input) -> Option<Flow> {
        let span = input.span;
        let mut pieces = 0;
        for _ in 0..RECORDS {
            if self.end != End::No || self.held.len() >= NODES || pieces >= PIECES {
                return None;
            }
            let f = File::new(&self.reads, span.offset, span.length);
            let end = f.end();
            match self.inner.next_from(&f, &self.blocks, &self.sources) {
                Ok(Some(some)) => {
                    self.again = false;
                    for g in some {
                        if let Give::Node(Node { data: Some(d), .. }) = &g {
                            pieces += d.len();
                        }
                        self.held.push(Held::new(g, end));
                    }
                }
                Ok(None) => self.end = End::Done,
                Err(Stop::Miss(Miss::Need)) => {
                    if self.reads.size() + self.blocks.size + self.sources.size() > KEEP && !self.again {
                        self.again = true;
                        self.reads.clear();
                        self.blocks.clear();
                        self.sources.clear();
                        continue;
                    }
                    // What was missing before comes first.
                    if !self.reads.waits()
                        && let Some(flow) = self.blocks.ask::<V>(input, self.inner.tables())
                    {
                        return Some(flow);
                    }
                    if !self.reads.waits()
                        && let Some(flow) = self.sources.ask::<V>(input)
                    {
                        return Some(flow);
                    }
                    self.blocks.need.borrow_mut().clear();
                    return Some(self.reads.ask(input, R_BYTES));
                }
                Err(Stop::Miss(Miss::Cut)) => self.end = End::Fail(ErrorCode::Truncated, V::CUT),
                Err(Stop::Bad(code, message)) => self.end = End::Fail(code, message),
            }
        }
        if self.held.is_empty() { Some(Flow::Again) } else { None }
    }

    /// Where the bytes of a node are: a range of the disk, or of the source that was made for it.
    fn place(&self, data: &[Piece], split: bool, source: u64, span: Span) -> Option<Span> {
        match data {
            [] if split => None,
            [] => Some(Span { length: 0, ..span }),
            [Piece::Disk(o, n)] if !split => Some(Span { source: span.source, offset: span.offset + o, length: *n }),
            _ if source == 0 => None,
            many => Some(Span { source, offset: 0, length: many.iter().map(Piece::length).sum() }),
        }
    }

    fn asks(&self, stage: Stage, cx: &mut Cx, opts: &Opts, span: Span) -> Vec<PReq> {
        let nodes = self.held.iter().zip(0u64..).filter_map(|(h, i)| match h {
            Held::Node { kind, sums, data: Some(d), split, source, .. } if !d.is_empty() && (*kind == 0 || stage == Stage::Digest && !*split && !sums.is_empty()) => Some((i, d, *split, *source)),
            _ => None,
        });
        let owns = self.held.iter().zip(0u64..).filter_map(|(h, i)| if let Held::Node { own: Some(o), source, .. } = h { Some((i, o, *source)) } else { None });
        let mapped = |d: &[Piece]| d.iter().any(|p| !matches!(p, Piece::Disk(..)));
        match stage {
            Stage::Gather => Vec::new(),
            Stage::Join => {
                let mut out: Vec<PReq> = nodes
                    .filter(|(_, _, split, _)| *split)
                    .map(|(i, d, ..)| {
                        let id = R_JOIN + i;
                        if mapped(d) {
                            let name = if d.iter().any(|p| matches!(p, Piece::Packed(_) | Piece::Rows(_))) { V::PACKED } else { "sparse" };
                            // Only the part of the disk that the file needs: the host compares a new source with all that were made from the same bytes.
                            let (d, from, length) = closer(d, span.length);
                            return PReq::Derive { id, codec: V::ID, params: params(&d, name), inputs: vec![Span { offset: span.offset + from, length, ..span }] };
                        }
                        let input = |p: &Piece| if let Piece::Disk(o, n) = p { Some(Span { source: span.source, offset: span.offset + o, length: *n }) } else { None };
                        PReq::Derive { id, codec: "join", params: PV::Null, inputs: d.iter().filter_map(input).collect() }
                    })
                    .chain(owns.map(|(i, o, _)| PReq::Derive { id: R_JOIN + i, codec: V::ID, params: o.params(V::PACKED), inputs: o.inputs.clone() }))
                    .collect();
                // In the order of the files, whichever way they are made.
                out.sort_by_key(|r| if let PReq::Derive { id, .. } = r { *id } else { 0 });
                out
            }
            Stage::Digest => {
                let mut out = Vec::new();
                for (i, d, split, source) in nodes {
                    let Held::Node { sums, .. } = &self.held[i as usize] else { continue };
                    let Some(s) = self.place(d, split, source, span) else { continue };
                    for (sum, k) in sums.iter().zip(0u64..) {
                        let algorithm = if let Sum::Crc32(_) = sum { Algorithm::Crc32 } else { Algorithm::Sha256 };
                        out.push(PReq::Digest { id: R_DIGEST + i * SUMS as u64 + k, algorithm, range: Range { source: s.source, offset: s.offset, length: s.length } });
                    }
                }
                out
            }
            Stage::Identify if !opts.identify => Vec::new(),
            Stage::Identify => {
                let name = cx.pool.file_name(b"");
                let mut out = Vec::new();
                let own = owns.filter(|(_, o, source)| *source != 0 && o.length > 0).map(|(i, o, source)| (i, Some(Span { source, offset: 0, length: o.length })));
                for (i, place) in nodes.map(|(i, d, split, source)| (i, self.place(d, split, source, span))).chain(own) {
                    let Held::Node { value, list: 0, .. } = &self.held[i as usize] else { continue };
                    // A disk that has itself in it would be parsed without an end.
                    let Some(s) = place.filter(|s| *s != span) else { continue };
                    // The name of the file says what it could be, too.
                    let own = pparse_cbor::decode_value(value, &pparse_cbor::Limits::DEFAULT).ok().and_then(|v| match v {
                        Value::Map(m) => m.into_iter().find(|(k, _)| *k == Value::Text("name")).and_then(|(_, v)| match v {
                            Value::Text(t) => Some(cx.pool.file_name(t.as_bytes())),
                            Value::EncodedText { raw, .. } => Some(cx.pool.file_name(raw)),
                            _ => None,
                        }),
                        _ => None,
                    });
                    out.push(PReq::Identify { id: R_IDENT + i, name: own.unwrap_or(name), range: Range { source: s.source, offset: s.offset, length: s.length } });
                }
                out
            }
        }
    }

    /// Take the answers to what was asked in this stage.
    fn answers(&mut self, input: &Input) {
        for r in &input.replies {
            if let (Stage::Digest, ReplyResult::Digest(have), Some(id)) = (self.stage, &r.result, r.id.checked_sub(R_DIGEST)) {
                if let Some(Held::Node { sums, error, .. }) = self.held.get_mut(id as usize / SUMS) {
                    let right = match sums.get(id as usize % SUMS) {
                        Some(Sum::Crc32(n)) => **have == n.to_be_bytes(),
                        Some(Sum::Sha256(b)) => **have == *b,
                        None => true,
                    };
                    if !right {
                        error.get_or_insert((ErrorCode::Malformed, WRONG));
                    }
                }
                continue;
            }
            let made = if let ReplyResult::Source(s) = &r.result { Some(*s) } else { None };
            match self.stage {
                Stage::Join => {
                        if let Some(Held::Node { source, error, .. }) = r.id.checked_sub(R_JOIN).and_then(|i| self.held.get_mut(i as usize)) {
                            match made {
                                Some(s) => *source = s,
                                None => *error = Some((ErrorCode::Limit, NO_JOIN)),
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    
        fn emit(&mut self, cx: &mut Cx, input: &Input) {
            let me = NodeTarget::SelfNode;
            let mut lists = [None; 2];
            for (i, h) in core::mem::take(&mut self.held).into_iter().enumerate() {
                let next = |cx: &Cx| cx.ops.len() as u64;
                match h {
                    Held::Error((code, message)) => cx.ops.push(POp::Error { node: me, code, message }),
                    Held::Set(key, value) => {
                        let (key, value) = (cx.pool.text(&key), PV::Encoded(cx.pool.add(value)));
                        cx.ops.push(POp::Set { node: me, path: vec![key], value });
                    }
                    Held::Node { kind, list, value, data, own: made, split, error, source, .. } => {
                        let parent = match list.checked_sub(1) {
                            None => {
                                self.children += 1;
                                me
                            }
                            Some(l) => *lists[l].get_or_insert_with(|| {
                                let local = next(cx);
                                if self.lists[l] == 0 {
                                    self.children += 1;
                                    self.lists[l] = self.children;
                                    cx.ops.push(POp::Add { local, parent: me, kind: "array", span: None, value: PV::Str(LISTS[l]) });
                                } else {
                                    cx.ops.push(POp::At { local, parent: me, ordinal: self.lists[l] - 1 });
                                }
                                NodeTarget::Local(local)
                            }),
                        };
                        let at = match made {
                            Some(o) => (source != 0).then_some(Span { source, offset: 0, length: o.length }),
                            None => data.as_deref().and_then(|d| self.place(d, split, source, input.span)),
                        };
                        let own = !split;
                        let local = next(cx);
                        let value = PV::Encoded(cx.pool.add(value));
                        cx.ops.push(POp::Add { local, parent, kind: KINDS[kind], span: at.filter(|_| own), value });
                        let mut holder = local;
                        if let Some(span) = at.filter(|_| !own) {
                            holder += 1;
                            cx.ops.push(POp::Add { local: holder, parent: NodeTarget::Local(local), kind: "data", span: Some(span), value: PV::Null });
                        }
                        if let (Some(span), Some((parser, fixed))) = (at, cx.pool.identified(input, R_IDENT + i as u64)) {
                            cx.ops.push(POp::Thunk { local: holder + 1, parent: NodeTarget::Local(holder), parser, fixed, init: PV::Null, span, required: false, kind: None });
                        }
                        if let Some((code, message)) = error {
                            // Where the bytes end is said of the bytes.
                            let node = NodeTarget::Local(if code == ErrorCode::Truncated { holder } else { local });
                            cx.ops.push(POp::Error { node, code, message });
                        }
                    }
                }
            }
        }
    
        fn step(&mut self, cx: &mut Cx, opts: &Opts, input: &Input) -> Flow {
            self.reads.take(input, R_BYTES, input.span.offset + input.span.length);
            self.blocks.take(input, V::BLOCKS.1);
            self.sources.disk = Some(input.span);
            self.sources.take(input);
            if self.stage == Stage::Gather {
                if let Some(flow) = self.gather(input) {
                    return flow;
                }
            } else {
                self.answers(input);
            }
            let done = STAGES.iter().position(|s| *s == self.stage).unwrap_or(0);
            if self.stage == Stage::Gather {
                for h in &mut self.held {
                    let Held::Node { sums, data: Some(d), error, .. } = h else { continue };
                    let n = d.iter().map(Piece::length).fold(0u64, u64::saturating_add).saturating_mul(sums.len() as u64);
                    if self.summed.saturating_add(n) > input.span.length.saturating_mul(TIMES) {
                        sums.clear();
                        error.get_or_insert((ErrorCode::Limit, NO_SUM));
                    } else {
                        self.summed += n;
                    }
                }
            }
            for s in &STAGES[done + 1..] {
                let asks = self.asks(*s, cx, opts, input.span);
                if !asks.is_empty() {
                    self.stage = *s;
                    return Flow::Wait(asks);
                }
            }
            self.emit(cx, input);
            self.stage = Stage::Gather;
            match self.end {
                End::No => Flow::Again,
                End::Done => Flow::Done(self.inner.used(input.span.length).min(input.span.length)),
                End::Fail(code, message) => Flow::Fail(code, message),
            }
        }
    }
    
    /// The running nodes of a plugin whose file system is `V`.
    pub struct Files<V> {
        live: Live<St<V>>,
        opts: Opts,
        /// Of the file with holes that is asked for.
        pieces: Vec<Piece>,
        /// Of the source of [`Blocks`].
        tables: Option<u64>,
        view: Option<usize>,
        /// Of the [`Own`] that is asked for.
        note: Vec<u64>,
        places: Vec<Place>,
    }
    
    impl<V> Default for Files<V> {
        fn default() -> Self {
            Files { live: Live::default(), opts: Opts::default(), pieces: Vec::new(), tables: None, view: None, note: Vec::new(), places: Vec::new() }
        }
    }
    
    /// The params of the source of a file with holes or packed blocks: `{map: LENGTH, name: "sparse", pieces: [place, length, ...]}`, with -1 as the place of zeros. That of a packed block is `[codec, offset, length on the disk, bytes to leave out]`, and that of rows `[offset, from one to the next, bytes in each]`.
    fn params(pieces: &[Piece], name: &'static str) -> PV {
        let mut all = Vec::with_capacity(pieces.len() * 2);
        for p in pieces {
            all.push(match p {
                Piece::Disk(o, _) => PV::int(*o),
                Piece::Zeros(_) => PV::Int(-1),
                Piece::Packed(p) => PV::List([p.codec, p.at, p.packed, p.skip].map(PV::int).into()),
                Piece::Rows(r) => PV::List([r.at, r.step, r.take].map(PV::int).into()),
            });
            all.push(PV::int(p.length()));
        }
        PV::map(vec![("map", PV::int(pieces.iter().fold(0, |a, p| a.saturating_add(p.length())))), ("name", PV::Str(name)), ("pieces", PV::List(all))])
    }
    
    /// The same pieces, counted from the first byte that one of them needs, with that place and how many bytes there are up to the last one.
    fn closer(pieces: &[Piece], disk: u64) -> (Vec<Piece>, u64, u64) {
        let place = |p: &Piece| match p {
            Piece::Disk(at, n) => Some((*at, *n)),
            Piece::Zeros(_) => None,
            Piece::Packed(p) => Some((p.at, p.packed)),
            Piece::Rows(r) => Some((r.at, (r.count().saturating_sub(1)).saturating_mul(r.step).saturating_add(r.take))),
        };
        let Some(from) = pieces.iter().filter_map(place).map(|p| p.0).min().filter(|f| *f <= disk) else { return (pieces.to_vec(), 0, disk) };
        let end = pieces.iter().filter_map(place).fold(from, |e, (at, n)| e.max(at.saturating_add(n))).min(disk);
        let mut out = pieces.to_vec();
        for p in &mut out {
            match p {
                Piece::Disk(at, _) | Piece::Packed(Packed { at, .. }) | Piece::Rows(Rows { at, .. }) => *at -= from,
                Piece::Zeros(_) => {}
            }
        }
        (out, from, end - from)
    }
    
    fn pieces_of(params: &Value) -> Vec<Piece> {
        let Value::Map(m) = params else { return Vec::new() };
        let Some((_, Value::List(l))) = m.iter().find(|(k, _)| *k == Value::Text("pieces")) else { return Vec::new() };
        let number = |v: &Value| if let Value::Int(n) = v { u64::try_from(*n).ok() } else { None };
        let one = |place: &Value, length: u64| match place {
            Value::List(p) => {
                match p.iter().filter_map(number).collect::<Vec<_>>()[..] {
                    [codec, at, packed, skip] => Some(Piece::Packed(Packed { codec, at, packed, skip, length })),
                    [at, step, take] if take > 0 => Some(Piece::Rows(Rows { at, step, take, length })),
                    _ => None,
                }
            }
            p => Some(number(p).map_or(Piece::Zeros(length), |o| Piece::Disk(o, length))),
        };
        l.chunks_exact(2).filter_map(|c| one(&c[0], number(&c[1])?)).collect()
    }
    
    /// The answer to a question of spec/step-contract.md, "Maps": the pieces from `offset` on.
    fn answer(pieces: &[Piece], codecs: &'static [Codec], offset: u64, disk: Span) -> Output<'static> {
        let out = given(pieces, codecs, offset, disk).into_iter().map(map::Piece::value).collect();
        Output { live: false, state: Value::List(out), ops: Vec::new(), requests: Vec::new(), status: Status::Done(0) }
    }

    fn given(pieces: &[Piece], codecs: &'static [Codec], offset: u64, disk: Span) -> Vec<map::Piece<'static>> {
        let (mut at, mut out) = (0u64, Vec::new());
        for p in pieces {
            let n = p.length();
            let skip = offset.saturating_sub(at).min(n);
            at = at.saturating_add(n);
            if let Piece::Rows(r) = p {
                for i in skip / r.take..r.count() {
                    if out.len() >= map::MOST_PIECES {
                        break;
                    }
                    let skip = skip.saturating_sub(i * r.take);
                    let length = r.take.min(n - i * r.take) - skip;
                    out.push(map::Piece { length, from: map::From::Span(Span { offset: disk.offset.saturating_add(r.at + i * r.step + skip), length, ..disk }) });
                }
                continue;
            }
            if skip < n && out.len() < map::MOST_PIECES {
                let length = n - skip;
                let from = match p {
                    Piece::Disk(o, _) => map::From::Span(Span { offset: disk.offset.saturating_add(o + skip), length, ..disk }),
                    Piece::Zeros(_) | Piece::Rows(_) => map::From::Fill(0),
                    Piece::Packed(p) => {
                        let Some(c) = codecs.get(p.codec as usize) else { break };
                        let span = Span { offset: disk.offset.saturating_add(p.at), length: p.packed, ..disk };
                        map::From::Codec { codec: c.0, params: codec_params(c), span, skip: p.skip + skip }
                    }
                };
                out.push(map::Piece { length, from });
            }
        }
        out
    }
    
    impl<V: Volume> Files<V> {
        /// The fixed state: options, or the [`params`] of a source.
        pub fn fixed(&mut self, value: &Value) {
            self.opts = Opts::default();
            self.opts.set(value);
            self.pieces = pieces_of(value);
            (self.view, self.tables) = (None, None);
            self.note.clear();
            if let Value::Map(m) = value {
                self.tables = m.iter().find(|(k, _)| *k == Value::Text("tables")).and_then(|(_, v)| if let Value::Int(n) = v { u64::try_from(*n).ok() } else { None });
                if let Some((_, Value::List(l))) = m.iter().find(|(k, _)| *k == Value::Text("note")) {
                    self.note = l.iter().filter_map(|v| if let Value::Int(n) = v { u64::try_from(*n).ok() } else { None }).collect();
                }
                let asked = m.iter().find(|(k, _)| *k == Value::Text("view")).map(|(_, v)| v);
                self.view = V::VIEWS.iter().position(|w| asked == Some(&Value::Text(w)));
            }
        }
        /// For [`Plugin::map`](crate::Plugin::map), of a volume that has sources of the kind [`Own`], and maybe files with holes as well.
        pub fn map<'a>(&'a mut self, offset: u64, length: u64, input: &'a Input) -> Mapping<'a> {
            let note = &self.note;
            if note.is_empty() {
                return Mapping::Are(given(&self.pieces, V::CODECS, offset, input.span));
            }
            mapped(length, input, &mut self.places, |files| V::map(note, offset, length, files))
        }
        pub fn step<'a>(&'a mut self, input: &Input) -> Output<'a> {
            if !input.live && let Some((offset, length, _)) = map::question(&input.state) {
                if let Some(params) = self.tables {
                    return block_place::<V>(params, offset, length, input);
                }
                return answer(&self.pieces, V::CODECS, offset, input.span);
            }
            let opts = &self.opts;
            let view = self.view;
            self.live.step(input, |cx, st| {
                if let Some(v) = view {
                    st.inner.view(v);
                }
                st.step(cx, opts, input)
            })
        }
    }
    
    /// A time of FAT, as text: the local time of a computer that nobody knows. `tens` are hundredths of a second to add.
    pub fn dos_time(date: u16, time: Option<u16>, tens: u8) -> Option<Vec<u8>> {
        let (y, m, d) = (1980 + (date >> 9), date >> 5 & 15, date & 31);
        if date == 0 {
            return None;
        }
        let mut out = alloc::format!("{y:04}-{m:02}-{d:02}");
        if let Some(t) = time {
            let s = (t & 31) * 2 + u16::from(tens / 100);
            out += &alloc::format!(" {:02}:{:02}:{s:02}", t >> 11, t >> 5 & 63);
            if tens % 100 != 0 {
                out += &alloc::format!(".{:02}", tens % 100);
            }
        }
        Some(out.into_bytes())
    }
    
    /// The attributes that FAT and exFAT have in the same bits.
    pub fn dos_attributes(bits: u8) -> Option<(&'static str, Say)> {
        let words = [(1, "read-only"), (2, "hidden"), (4, "system"), (32, "archive")].into_iter().filter(|(b, _)| bits & b != 0).map(|(_, w)| w).collect::<Vec<_>>();
        (!words.is_empty()).then_some(("attributes", Say::Words(words)))
    }
    
    /// UTF-16 as text, with U+FFFD for half of a pair.
    pub fn utf16(units: &[u16]) -> Vec<u8> {
        char::decode_utf16(units.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect::<alloc::string::String>().into_bytes()
    }
    
    /// Seconds since 1970 of a date and time in UTC.
    pub fn unix_time(y: i64, m: i64, d: i64, h: i64, min: i64, s: i64) -> i64 {
        // Days since 1 March of the year 0: a leap day is the last one of such a year.
        let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
        let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + d - 1 - 719_468;
        days * 86_400 + h * 3600 + min * 60 + s
    }
    
    #[cfg(test)]
    mod tests {
        use super::*;
    
        #[test]
        fn times() {
            assert_eq!(unix_time(1970, 1, 1, 0, 0, 0), 0);
            assert_eq!(unix_time(2024, 5, 1, 12, 30, 8), 1_714_566_608);
            assert_eq!(unix_time(2000, 2, 29, 23, 59, 59), 951_868_799);
            assert_eq!(unix_time(1969, 12, 31, 23, 59, 59), -1);
            assert_eq!(dos_time(0x58a1, Some(0x63c4), 150).unwrap(), b"2024-05-01 12:30:09.50");
        }
    
        #[test]
        fn taken_places() {
            let mut t = Taken::default();
            assert!(!t.add(2, 3) && !t.add(10, 5) && !t.add(5, 5));
            assert!(t.add(14, 1) && t.add(0, 3) && t.add(1, 20) && !t.add(15, 0));
            assert!(!t.add(20, 1));
            let mut u = Taken::default();
            assert!(!u.add(5, 2) && u.most(2, 9) == 3 && u.most(5, 1) == 0 && u.most(7, 4) == 4);
            assert_eq!(u.free(0, 20).collect::<Vec<_>>(), [(0, 2), (11, 9)]);
            assert_eq!(t.free(0, 30).collect::<Vec<_>>(), [(0, 2), (15, 5), (21, 9)]);
            let mut to = Saver::default();
            t.save(&mut to);
            assert_eq!(Taken::load(&mut Loader(&to.0)).unwrap().runs, t.runs);
        }
    
        #[test]
        fn rows() {
            let r = Rows { at: 16, step: 2352, take: 2048, length: 3 * 2048 };
            assert_eq!([2063, 2064, 2352 + 2063, 2352 + 2064, 1 << 20].map(|e| r.until(e)), [0, 2048, 2048, 4096, 6144]);
            let disk = Span { source: 1, offset: 100, length: 1 << 20 };
            let got = answer(&[Piece::Zeros(10), Piece::Rows(r)], &[], 10 + 2048 + 5, disk).state;
            let Value::List(got) = got else { panic!() };
            let got = got.iter().map(|p| map::Piece::read(p).unwrap()).collect::<Vec<_>>();
            let span = |offset, length| map::Piece { length, from: map::From::Span(Span { source: 1, offset, length }) };
            assert_eq!(got, [span(100 + 16 + 2352 + 5, 2043), span(100 + 16 + 4704, 2048)]);
            let mut to = Saver::default();
            to.pieces(&[Piece::Rows(r)]);
            assert_eq!(Loader(&to.0).pieces().unwrap(), [Piece::Rows(r)]);
        }
    
        #[test]
        fn only_what_a_file_needs() {
            let packed = |at| Piece::Packed(Packed { codec: 0, at, packed: 7, skip: 1, length: 9 });
            assert_eq!(closer(&[Piece::Zeros(5), Piece::Disk(300, 10), packed(100)], 1000), (vec![Piece::Zeros(5), Piece::Disk(200, 10), packed(0)], 100, 210));
            assert_eq!(closer(&[Piece::Zeros(5)], 1000), (vec![Piece::Zeros(5)], 0, 1000));
            let r = Rows { at: 16, step: 2352, take: 2048, length: 3 * 2048 };
            assert_eq!(closer(&[Piece::Rows(r)], 1 << 20), (vec![Piece::Rows(Rows { at: 0, ..r })], 16, 2 * 2352 + 2048));
            assert_eq!(closer(&[Piece::Rows(r)], 3000).2, 2984);
        }
    
        #[test]
        fn pieces_of_a_file() {
            let mut p = Vec::new();
            for x in [Piece::Disk(0, 10), Piece::Disk(10, 10), Piece::Zeros(5), Piece::Zeros(5), Piece::Disk(0, 0), Piece::Disk(50, 10)] {
                add_piece(&mut p, x);
            }
            assert_eq!(p, [Piece::Disk(0, 20), Piece::Zeros(10), Piece::Disk(50, 10)]);
            cut_pieces(&mut p, 25);
            assert_eq!(p, [Piece::Disk(0, 20), Piece::Zeros(5)]);
        }
    }
