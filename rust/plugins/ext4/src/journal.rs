//! The journal (jbd2). Changes are written there first, a transaction at a time, and to their places later. If the computer stopped in between, the blocks of the transactions that ended are newer than those on the disk.
//!
//! Nothing is written here: [`Over`] says for each such block where its newer copy lies, and everything that reads the disk asks it. All numbers in the journal are big-endian.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;
use pparse_sdk::fs::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::sb::crc;

const MAGIC: u64 = 0xc03b_3998;
const DESCRIPTOR: u64 = 1;
const COMMIT: u64 = 2;
const SUPERBLOCKS: [u64; 2] = [3, 4];
const REVOKE: u64 = 5;

const BITS64: u64 = 2;
const CSUM2: u64 = 8;
const CSUM3: u64 = 0x10;
const FAST: u64 = 0x20;
/// Revoke, 64bit, async_commit, checksums, fast_commit.
const KNOWN: u64 = 0x3f;

/// Of a tag: the first four bytes of the block were the mark of the journal, and are zeros in the copy.
const ESCAPED: u64 = 1;
const SAME_UUID: u64 = 2;
const LAST: u64 = 8;

/// Bytes that one call reads.
const READ: u64 = 1 << 20;

fn be(b: &[u8], at: usize, n: usize) -> u64 {
    b.get(at..at + n).map_or(0, |b| b.iter().fold(0, |v, x| v << 8 | u64::from(*x)))
}

/// Which blocks have a newer copy: (the block that has it, whether its first bytes were taken away).
#[derive(Clone, Default, Debug)]
pub struct Over {
    pub blocks: BTreeMap<u64, (u64, bool)>,
    /// A place on the disk with the mark of the journal.
    pub mark: u64,
}

impl Over {
    /// Where the byte `at` is now.
    pub fn at(&self, at: u64, unit: u64) -> u64 {
        if self.blocks.is_empty() {
            return at;
        }
        self.blocks.get(&(at / unit)).map_or(at, |(b, _)| b * unit + at % unit)
    }
    /// The pieces of blocks that lie in a row.
    pub fn pieces(&self, to: &mut Vec<Piece>, first: u64, count: u64, unit: u64) {
        let mut at = first;
        for (b, (copy, escaped)) in self.blocks.range(first..first + count) {
            add_piece(to, Piece::Disk(at * unit, (b - at) * unit));
            if *escaped {
                add_piece(to, Piece::Disk(self.mark, 4));
                add_piece(to, Piece::Disk(copy * unit + 4, unit - 4));
            } else {
                add_piece(to, Piece::Disk(copy * unit, unit));
            }
            at = b + 1;
        }
        add_piece(to, Piece::Disk(at * unit, (first + count - at) * unit));
    }
    pub fn save(&self, to: &mut Saver) {
        to.int(self.mark);
        to.ints(&self.blocks.iter().flat_map(|(b, (c, e))| [*b, *c, u64::from(*e)]).collect::<Vec<_>>());
    }
    pub fn load(from: &mut Loader) -> Option<Over> {
        let mark = from.int()?;
        Some(Over { mark, blocks: from.ints()?.chunks_exact(3).map(|c| (c[0], (c[1], c[2] != 0))).collect() })
    }
}

/// A block that a descriptor announces: its place, the flags, and the checksum of the copy.
type Tag = [u64; 3];

/// How the reading ended.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    /// There was nothing to do.
    Clean,
    Replayed,
    /// What is right of it was taken.
    Damaged,
    /// The fast commits behind the transactions were not read.
    Fast,
}

/// The reading of a journal whose bytes are `pieces`.
#[derive(Default)]
pub struct Journal {
    pub pieces: Vec<Piece>,
    started: bool,
    unit: u64,
    features: u64,
    seed: u32,
    /// The first block of the log, the one behind its last, and the one that comes next, with the number of its transaction.
    first: u64,
    last: u64,
    pos: u64,
    sequence: u64,
    /// Blocks that were read: a log has no more than it is long.
    count: u64,
    tags: VecDeque<Tag>,
    /// Of the transaction that has not ended: copies (block, copy, escaped), and blocks whose older copies don't count any more.
    copies: Vec<[u64; 3]>,
    revoked: Vec<u64>,
    /// Of all that did: with the number of the transaction.
    all: BTreeMap<u64, (u64, bool, u64)>,
    gone: BTreeMap<u64, u64>,
}

impl Journal {
    pub fn new(pieces: Vec<Piece>, unit: u64) -> Journal {
        Journal { pieces, unit, ..Journal::default() }
    }

    fn block<'a>(&self, f: &'a File, n: u64) -> Result<Option<(u64, &'a [u8])>, Miss> {
        let Some((at, left)) = place_of(&self.pieces, n.saturating_mul(self.unit)) else { return Ok(None) };
        match f.near(at, self.unit, left.min(READ)) {
            Err(Miss::Cut) => Ok(None),
            b => b.map(|b| Some((at, b))),
        }
    }
    fn sums(&self) -> bool {
        self.features & (CSUM2 | CSUM3) != 0
    }
    /// Is the checksum at `at` in the block right?
    fn right(&self, b: &[u8], at: usize) -> bool {
        !self.sums() || u64::from(crc(self.seed, &[&b[..at], &[0; 4], &b[at + 4..]])) == be(b, at, 4)
    }

    fn start(&mut self, f: &File) -> Result<Option<End>, Miss> {
        let Some((_, b)) = self.block(f, 0)? else { return Ok(Some(End::Damaged)) };
        let (last, first, sequence, pos) = (be(b, 0x10, 4), be(b, 0x14, 4), be(b, 0x18, 4), be(b, 0x1c, 4));
        self.features = if be(b, 4, 4) == SUPERBLOCKS[1] { be(b, 0x28, 4) } else { 0 };
        self.seed = crc(!0, &[&b[0x30..0x40]]);
        let fast = if self.features & FAST != 0 { if be(b, 0x54, 4) == 0 { 256 } else { be(b, 0x54, 4) } } else { 0 };
        let right = be(b, 0, 4) == MAGIC && SUPERBLOCKS.contains(&be(b, 4, 4)) && be(b, 0xc, 4) == self.unit && self.features & !KNOWN == 0 && first > 0 && last > first + fast;
        if !right || self.sums() && u64::from(crc(!0, &[&b[..0xfc], &[0; 4], &b[0x100..1024]])) != be(b, 0xfc, 4) {
            return Ok(Some(End::Damaged));
        }
        (self.first, self.last, self.pos, self.sequence, self.started) = (first, last - fast, pos, sequence, true);
        if pos == 0 {
            return self.fast(f, End::Clean).map(Some);
        }
        Ok(if pos < first || pos >= self.last { Some(End::Damaged) } else { None })
    }

    /// Behind the log there is a place for fast commits. One that belongs to the transaction that would come next is newer than everything else.
    fn fast(&self, f: &File, end: End) -> Result<End, Miss> {
        if self.features & FAST == 0 {
            return Ok(end);
        }
        // The first thing there is a head: its kind (9), its length, the features, and the number of the transaction. These numbers are little-endian.
        let Some((_, b)) = self.block(f, self.last)? else { return Ok(end) };
        let head = b[..4] == [9, 0, 8, 0] && be(&[b[11], b[10], b[9], b[8]], 0, 4) == self.sequence;
        Ok(if head { End::Fast } else { end })
    }

    fn step(&mut self) {
        self.pos = if self.pos + 1 >= self.last { self.first } else { self.pos + 1 };
        self.count += 1;
    }

    fn tags_of(&self, b: &[u8]) -> Vec<Tag> {
        let wide = self.features & BITS64 != 0;
        let size = if self.features & CSUM3 != 0 { 16 } else { 8 + if wide { 4 } else { 0 } + if self.features & CSUM2 != 0 { 2 } else { 0 } };
        let end = b.len() - if self.sums() { 4 } else { 0 };
        let (mut at, mut out) = (12, Vec::new());
        while at + size <= end {
            let (flags, sum, high) = if size == 16 { (be(b, at + 4, 4), be(b, at + 12, 4), be(b, at + 8, 4)) } else { (be(b, at + 6, 2), be(b, at + 4, 2), if wide { be(b, at + 8, 4) } else { 0 }) };
            out.push([be(b, at, 4) | if wide { high << 32 } else { 0 }, flags, sum]);
            at += size + if flags & SAME_UUID == 0 { 16 } else { 0 };
            if flags & LAST != 0 {
                break;
            }
        }
        out
    }

    /// `Some` at the end.
    pub fn follow(&mut self, f: &File) -> Result<Option<End>, Miss> {
        if !self.started {
            return self.start(f);
        }
        for _ in 0..(READ / self.unit).max(1) {
            if self.count > self.last {
                return Ok(Some(End::Damaged));
            }
            let Some((at, b)) = self.block(f, self.pos)? else { return Ok(Some(End::Damaged)) };
            if let Some([block, flags, sum]) = self.tags.front().copied() {
                let own = u64::from(crc(self.seed, &[&(self.sequence as u32).to_be_bytes(), b]));
                if self.sums() && sum != if self.features & CSUM3 != 0 { own } else { own & 0xffff } {
                    return Ok(Some(End::Damaged));
                }
                self.tags.pop_front();
                self.copies.push([block, at / self.unit, flags & ESCAPED]);
                self.step();
                continue;
            }
            if be(b, 0, 4) != MAGIC || be(b, 8, 4) != self.sequence {
                return self.fast(f, End::Replayed).map(Some);
            }
            let tail = b.len() - 4;
            match be(b, 4, 4) {
                DESCRIPTOR if self.right(b, tail) => self.tags = self.tags_of(b).into(),
                REVOKE if self.right(b, tail) => {
                    let size = if self.features & BITS64 != 0 { 8 } else { 4 };
                    let end = (be(b, 12, 4) as usize).min(b.len());
                    self.revoked.extend(b.get(16..end).unwrap_or(&[]).chunks_exact(size).map(|c| be(c, 0, size)));
                }
                COMMIT if self.right(b, 16) => {
                    let n = self.sequence;
                    self.all.extend(self.copies.drain(..).map(|[b, c, e]| (b, (c, e != 0, n))));
                    self.gone.extend(self.revoked.drain(..).map(|b| (b, n)));
                    self.sequence = n + 1 & 0xffff_ffff;
                }
                _ => return Ok(Some(End::Damaged)),
            }
            self.step();
        }
        Ok(None)
    }

    /// The newest copy of each block that wasn't taken back later, or in the same transaction.
    pub fn over(&self) -> Over {
        let newer = |a: u64, b: u64| (a as u32).wrapping_sub(b as u32) < 1 << 31;
        let blocks = self.all.iter().filter(|(b, (_, _, n))| !self.gone.get(b).is_some_and(|g| newer(*g, *n))).map(|(b, (c, e, _))| (*b, (*c, *e))).collect();
        Over { blocks, mark: place_of(&self.pieces, 0).map_or(0, |(at, _)| at) }
    }

    pub fn save(&self, to: &mut Saver) {
        to.pieces(&self.pieces);
        to.ints(&[self.started.into(), self.unit, self.features, self.seed.into(), self.first, self.last, self.pos, self.sequence, self.count]);
        to.ints(&self.tags.iter().flatten().copied().collect::<Vec<_>>());
        to.ints(&self.copies.concat());
        to.ints(&self.revoked);
        to.ints(&self.all.iter().flat_map(|(b, (c, e, n))| [*b, *c, u64::from(*e), *n]).collect::<Vec<_>>());
        to.ints(&self.gone.iter().flat_map(|(b, n)| [*b, *n]).collect::<Vec<_>>());
    }
    pub fn load(from: &mut Loader) -> Option<Journal> {
        let pieces = from.pieces()?;
        let [started, unit, features, seed, first, last, pos, sequence, count] = from.ints()?[..] else { return None };
        let threes = |v: Vec<u64>| v.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>();
        let (tags, copies, revoked) = (threes(from.ints()?).into(), threes(from.ints()?), from.ints()?);
        let all = from.ints()?.chunks_exact(4).map(|c| (c[0], (c[1], c[2] != 0, c[3]))).collect();
        let gone = from.ints()?.chunks_exact(2).map(|c| (c[0], c[1])).collect();
        Some(Journal { pieces, started: started != 0, unit, features, seed: seed as u32, first, last, pos, sequence, count, tags, copies, revoked, all, gone })
    }
}
