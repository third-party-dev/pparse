//! Which blocks a file has: a tree of extents (ext4), or blocks full of block numbers (ext2 and ext3).

use alloc::vec::Vec;
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::inode::Inode;
use crate::sb::{Sb, crc, n16, n32};

type Fault = (ErrorCode, &'static str);
const TREE: &str = "the map of its blocks is damaged";
const OUTSIDE: &str = "one of its blocks is outside of the file system";
const SHARED: &str = "one of its blocks belongs to something else, or is there twice";
const SUM: &str = "a checksum in the map of its blocks is wrong";
const REUSED: &str = "its blocks belong to another file by now";
const LONG: &str = "it says that it is longer than a file can be";
pub const MESSAGES: [&str; 6] = [TREE, OUTSIDE, SHARED, SUM, LONG, REUSED];

const MAGIC: u64 = 0xf30a;
const DEEPEST: u64 = 5;
/// The level of the numbers in the inode: 12 of blocks, and three that lead to more.
const TOP: u64 = 9;
/// Entries that one call follows, and blocks of the map that it reads.
const STEPS: usize = 1 << 13;
const READS: usize = 64;

/// A node of the tree: where its entries begin, how many there are, which one is next, and how many levels are below it.
type Frame = [u64; 4];

#[derive(Default)]
pub struct Map {
    pub pieces: Vec<Piece>,
    pub fault: Option<Fault>,
    extents: bool,
    /// The block of the file that comes next, and how many it has.
    pos: u64,
    end: u64,
    seed: u32,
    stack: Vec<Frame>,
}

/// What the blocks of files and of their maps are remembered in.
pub struct Used<'a> {
    pub files: &'a mut Taken,
    pub maps: &'a mut Taken,
    /// The file was deleted: its blocks only count if nobody uses them now.
    pub free: bool,
}

/// The number of entries of a node, if it is right.
fn node(b: &[u8], room: u64, depth: Option<u64>) -> Option<(u64, u64)> {
    let (n, most, own) = (n16(b, 2), n16(b, 4), n16(b, 6));
    (n16(b, 0) == MAGIC && n <= most && most <= room && own <= DEEPEST && depth.is_none_or(|d| d == own)).then_some((n, own))
}

impl Map {
    pub fn new(i: &Inode, sb: &Sb) -> Map {
        let mut m = Map { extents: i.has_extents(), seed: i.seed(sb), end: i.size().div_ceil(sb.block), ..Map::default() };
        if m.end > 1 << 32 {
            m.end = 1 << 32;
            m.fault = Some((ErrorCode::Malformed, LONG));
        }
        if !m.extents {
            m.stack.push([i.map_at(), 15, 0, TOP]);
        } else if let Some((n, depth)) = node(&i.b[0x28..], 4, None) {
            m.stack.push([i.map_at() + 12, n, 0, depth]);
        } else {
            m.fault = Some((ErrorCode::Malformed, TREE));
        }
        m
    }

    fn stop(&mut self, message: &'static str) {
        self.fault = Some((ErrorCode::Malformed, message));
        self.stack.clear();
    }

    /// Add blocks of the disk. False if that is not right.
    fn blocks(&mut self, sb: &Sb, used: &mut Used, first: u64, count: u64) -> bool {
        if first < sb.first().max(1) || first.saturating_add(count) > sb.blocks {
            self.stop(OUTSIDE);
            return false;
        }
        if used.files.add(first, count) && !sb.shares() {
            self.stop(SHARED);
            return false;
        }
        sb.over.pieces(&mut self.pieces, first, count, sb.block);
        self.pos += count;
        true
    }

    fn hole(&mut self, sb: &Sb, count: u64) {
        let n = count.min(self.end.saturating_sub(self.pos));
        add_piece(&mut self.pieces, Piece::Zeros(n * sb.block));
        self.pos += count;
    }

    /// Go down to a block of the map. It is read first.
    fn down(&mut self, used: &mut Used, block: u64, frame: Frame) {
        if used.maps.add(block, 1) {
            return self.stop(SHARED);
        }
        if let Some(top) = self.stack.last_mut() {
            top[2] += 1;
        }
        self.stack.push(frame);
    }

    /// True at the end. All bytes that a turn needs are read before it changes anything.
    pub fn follow(&mut self, f: &File, sb: &Sb, used: &mut Used) -> Result<bool, Miss> {
        let mut reads = 0;
        for _ in 0..STEPS {
            if self.pieces.len() > MOST_PIECES {
                return Ok(true);
            }
            let Some(&[at, count, i, level]) = self.stack.last() else {
                if self.fault.is_none_or(|(_, m)| m == LONG || m == SUM) {
                    self.hole(sb, self.end.saturating_sub(self.pos));
                }
                return Ok(true);
            };
            if i == count || !self.extents && self.pos >= self.end {
                self.stack.pop();
                continue;
            }
            if reads == READS {
                return Ok(false);
            }
            if self.extents {
                let e = f.around(at + 12 * i, 12)?;
                let first = n32(e, 0);
                if first < self.pos {
                    self.stop(TREE);
                } else if level > 0 {
                    let block = n32(e, 4) | n16(e, 8) << 32;
                    if block >= sb.blocks {
                        self.stop(OUTSIDE);
                        continue;
                    }
                    let place = sb.over.at(block * sb.block, sb.block);
                    let b = f.around(place, sb.block)?;
                    reads += 1;
                    let Some((n, _)) = node(b, (sb.block - 12) / 12, Some(level - 1)).filter(|(n, _)| *n > 0) else {
                        self.stop(TREE);
                        continue;
                    };
                    let tail = 12 + 12 * n16(b, 4) as usize;
                    if sb.checksums() && b.len() >= tail + 4 && u64::from(crc(self.seed, &[&b[..tail]])) != n32(b, tail) {
                        self.fault.get_or_insert((ErrorCode::Malformed, SUM));
                    }
                    self.down(used, block, [place + 12, n, 0, level - 1]);
                } else {
                    let (n, start) = (n16(e, 4), n32(e, 8) | n16(e, 6) << 32);
                    if n == 0 {
                        self.stop(TREE);
                        continue;
                    }
                    // More than 32,768 blocks: they are reserved, but nobody wrote them.
                    let (n, written) = if n > 32768 { (n - 32768, false) } else { (n, true) };
                    if used.free && written && start >= sb.first() && start + n <= sb.blocks {
                        reads += 1;
                        if !sb.is_free(f, start, n)? {
                            self.stop(REUSED);
                            continue;
                        }
                    }
                    self.hole(sb, first - self.pos);
                    if !written {
                        used.files.add(start, n);
                        self.hole(sb, n);
                    } else if !self.blocks(sb, used, start, n) {
                        continue;
                    }
                    self.stack.last_mut().into_iter().for_each(|t| t[2] += 1);
                }
                continue;
            }
            let block = n32(f.around(at + 4 * i, 4)?, 0);
            // In a deleted file, each number asks for a bitmap.
            reads += usize::from(used.free);
            // How many levels of numbers are below this entry, and how many blocks of the file.
            let below = if level == TOP { i.saturating_sub(11) } else { level };
            if block == 0 {
                self.hole(sb, (sb.block / 4).pow(below as u32));
            } else if below > 0 {
                if block >= sb.blocks {
                    self.stop(OUTSIDE);
                    continue;
                }
                let place = sb.over.at(block * sb.block, sb.block);
                f.around(place, sb.block)?;
                reads += 1;
                self.down(used, block, [place, sb.block / 4, 0, below - 1]);
                continue;
            } else if used.free && block >= sb.first() && block < sb.blocks && !sb.is_free(f, block, 1)? {
                self.stop(REUSED);
                continue;
            } else if !self.blocks(sb, used, block, 1) {
                continue;
            }
            self.stack.last_mut().into_iter().for_each(|t| t[2] += 1);
        }
        Ok(false)
    }

    pub fn save(&self, to: &mut Saver) {
        let fault = self.fault.and_then(|(_, m)| MESSAGES.iter().position(|x| *x == m)).map_or(0, |i| i as u64 + 1);
        to.pieces(&self.pieces);
        to.ints(&[self.extents.into(), self.pos, self.end, self.seed.into(), fault]);
        to.ints(&self.stack.concat());
    }
    pub fn load(from: &mut Loader) -> Option<Map> {
        let pieces = from.pieces()?;
        let [extents, pos, end, seed, fault] = from.ints()?[..] else { return None };
        let fault = fault.checked_sub(1).and_then(|i| MESSAGES.get(i as usize)).map(|m| (ErrorCode::Malformed, *m));
        let stack = from.ints()?.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
        Some(Map { pieces, fault, extents: extents != 0, pos, end, seed: seed as u32, stack })
    }
}

/// A file whose bytes are in its inode.
pub fn inside(i: &Inode) -> Vec<Piece> {
    let mut p = i.inside();
    cut_pieces(&mut p, i.size());
    p
}

/// What is in a block of a directory: (inode, name).
#[derive(Default)]
pub struct Names {
    pub names: Vec<(u64, Vec<u8>)>,
    /// What is left of names that were deleted: an entry is only added to the length of the one before it.
    pub left: Vec<(u64, Vec<u8>)>,
    pub right: bool,
}

fn remains(b: &[u8], types: bool, out: &mut Vec<(u64, Vec<u8>)>) {
    let mut at = 0;
    while at + 8 < b.len() {
        let name = usize::from(b[at + 6]);
        let own = (8 + name + 3) & !3;
        let n = n16(b, at + 4) as usize;
        let kind = if types { (1..=7).contains(&b[at + 7]) } else { b[at + 7] == 0 };
        let text = b.get(at + 8..at + 8 + name).filter(|t| !t.is_empty() && !t.iter().any(|c| matches!(c, 0 | b'/')) && *t != b"." && *t != b"..");
        match text {
            Some(t) if n32(b, at) != 0 && n >= own && n % 4 == 0 && n <= b.len() - at && kind => {
                out.push((n32(b, at), t.to_vec()));
                at += own;
            }
            _ => at += 4,
        }
    }
}

pub fn names(b: &[u8], types: bool) -> Names {
    let (mut at, mut all) = (0, Names::default());
    while at < b.len() {
        if b.len() - at < 8 {
            return all;
        }
        let mut n = n16(b, at + 4) as usize;
        if b.len() > 32768 {
            // 65,536 doesn't fit into 16 bits. The lowest two are free, since all lengths are multiples of 4.
            n = if n == 0 || n == 65535 { 65536 } else { n & 65532 | (n & 3) << 16 };
        }
        let name = if types { b[at + 6].into() } else { n16(b, at + 6) as usize };
        if n < 8 || n % 4 != 0 || n > b.len() - at || n32(b, at) != 0 && name + 8 > n {
            return all;
        }
        let own = if n32(b, at) != 0 { (8 + name + 3) & !3 } else { 12 };
        if n32(b, at) != 0 {
            all.names.push((n32(b, at), b[at + 8..at + 8 + name].to_vec()));
        }
        remains(b.get(at + own..at + n).unwrap_or(&[]), types, &mut all.left);
        at += n;
    }
    all.right = true;
    all
}
