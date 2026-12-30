//! From a file to its blocks: the inode has the addresses of the first ones, and the numbers of nodes that have the others.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::{Place, Src, add_place};
use pparse_sdk::fs::*;
use pparse_sdk::msg::{ErrorCode, Span};
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

use crate::inode::{ADDRESSES, Inode, footer};
use crate::sb::{Cp, Sb, n32};

pub const NODE: &str = "a node with addresses of the file is damaged";
pub const ADDRESS: &str = "a block of the file is where no files are";
pub const CUT_NODE: &str = "the disk ends before a node of the file";
pub const LARGE: &str = "the file is larger than what its nodes can have";
pub const COMPRESSED: &str = "the file is compressed in a way that is not known";
pub const CLUSTER: &str = "a cluster is damaged";
const CUT_CLUSTER: &str = "the disk ends before these bytes";
pub const MAPS: &str = "the list of the nodes of the file is damaged";

/// Addresses that stand for something else: a block that is not written yet, and a cluster that is compressed.
const NEW: u64 = 0xffff_ffff;
const PACKED: u64 = 0xffff_fffe;
/// A file in more pieces is mapped when it is read.
const PIECES: u64 = 4096;
const DIR_PIECES: u64 = 1 << 17;
/// The most nodes of a file that are remembered, those that one call reads, and those that are asked for at once.
const NODES: usize = 1 << 17;
const TURN: usize = 128;
const AHEAD: u64 = 32;
/// In front of a compressed cluster: its length, a checksum and room.
const HEADER: u64 = 24;
/// The node with attributes.
pub const ATTRIBUTES: u64 = 0x1fff_ffff;

/// Nodes that were written after the checkpoint, by file and place in it.
pub type Newer = BTreeMap<(u64, u64), u64>;

/// Everything that is needed to find a node.
pub struct Nodes<'a> {
    pub f: &'a File<'a>,
    pub sb: &'a Sb,
    pub cp: &'a Cp,
    pub newer: &'a Newer,
}

enum Leaf {
    /// Number and block of a node with addresses. The number is 0 if only its place in the file is known.
    Node(u64, u64),
    /// So many of them aren't there.
    None(u64),
}

impl<'a> Nodes<'a> {
    /// The bytes of a node, if it is the one that it should be.
    pub fn read(&self, block: u64, number: u64, inode: u64, place: u64) -> Result<Option<&'a [u8]>, Miss> {
        if !self.sb.is_main(block) {
            return Ok(None);
        }
        let b = self.f.get(block << self.sb.bits, self.sb.block())?;
        let e = footer(b);
        Ok((e.inode == inode && e.flag >> 3 == place && (number == 0 || e.number == number)).then_some(b))
    }

    /// `None` if there is none with this number.
    pub fn inode(&self, number: u64) -> Result<Option<Inode<'a>>, Miss> {
        let block = match self.newer.get(&(number, 0)) {
            Some(b) => *b,
            None => self.cp.node(self.f, self.sb, number)?,
        };
        Ok(self.read(block, number, number, 0)?.and_then(|b| Inode::new(b, block << self.sb.bits, number)))
    }

    /// The node with attributes. `Some(None)` is a damaged one.
    pub fn attributes(&self, i: &Inode) -> Result<Option<Option<&'a [u8]>>, Miss> {
        if let Some(b) = self.newer.get(&(i.number, ATTRIBUTES)) {
            return self.read(*b, 0, i.number, ATTRIBUTES).map(Some);
        }
        let number = i.attribute_node();
        if number == 0 {
            return Ok(None);
        }
        self.read(self.cp.node(self.f, self.sb, number)?, number, i.number, ATTRIBUTES).map(Some)
    }

    fn is_newer(&self, inode: u64) -> bool {
        self.newer.range((inode, 0)..(inode + 1, 0)).next().is_some()
    }

    /// The numbers in a node of nodes. `None` if it isn't there.
    fn list(&self, number: u64, inode: u64, place: u64) -> Result<Option<&'a [u8]>, Stop> {
        let block = self.cp.node(self.f, self.sb, number)?;
        if number == 0 || block == 0 && self.is_newer(inode) {
            return Ok(None);
        }
        match self.read(block, number, inode, place)? {
            Some(b) => Ok(Some(b)),
            None => bad(NODE),
        }
    }

    /// Node number `i` with addresses.
    fn leaf(&self, nodes: &[u64; 5], inode: u64, i: u64) -> Result<Leaf, Stop> {
        let n = self.sb.per_node();
        // Its number, its place in the file, and how many are missing if it is.
        let (number, place, rest) = if i < 2 {
            (nodes[i as usize], 1 + i, 1)
        } else if i < 2 + 2 * n {
            let (which, at) = ((i - 2) / n, (i - 2) % n);
            let own = 3 + which * (n + 1);
            let list = self.list(nodes[2 + which as usize], inode, own)?;
            (list.map_or(0, |b| n32(b, at as usize * 4)), own + 1 + at, if list.is_some() { 1 } else { n - at })
        } else if i < 2 + 2 * n + n * n {
            let (which, at) = ((i - 2 - 2 * n) / n, (i - 2 - 2 * n) % n);
            let top = 5 + 2 * n;
            let own = top + 1 + which * (n + 1);
            let number = self.list(nodes[4], inode, top)?.map_or(0, |b| n32(b, which as usize * 4));
            let list = self.list(number, inode, own)?;
            (list.map_or(0, |b| n32(b, at as usize * 4)), own + 1 + at, if list.is_some() { 1 } else { n - at })
        } else {
            return bad(LARGE);
        };
        // One that is newer counts, even if nothing leads to it.
        if let Some(((_, p), block)) = self.newer.range((inode, place)..(inode, place + rest)).next() {
            return Ok(if *p == place { Leaf::Node(0, *block) } else { Leaf::None(p - place) });
        }
        if number == 0 {
            return Ok(Leaf::None(rest));
        }
        match self.cp.node(self.f, self.sb, number)? {
            0 if self.is_newer(inode) => Ok(Leaf::None(1)),
            0 => bad(NODE),
            block => Ok(Leaf::Node(number, block)),
        }
    }
    fn place(&self, i: u64) -> u64 {
        let n = self.sb.per_node();
        match i.checked_sub(2) {
            None => 1 + i,
            Some(j) if j < 2 * n => 4 + j / n * (n + 1) + j % n,
            Some(j) => 7 + 2 * n + (j - 2 * n) / n * (n + 1) + (j - 2 * n) % n,
        }
    }

    /// If only nodes with addresses are newer, but not the inode, then the file can have grown: where its last block ends.
    pub fn grown(&self, i: &Inode) -> Result<u64, Miss> {
        if i.keeps_size() || self.newer.contains_key(&(i.number, 0)) {
            return Ok(0);
        }
        let Some(((_, place), block)) = self.newer.range((i.number, 1)..(i.number, ATTRIBUTES)).next_back() else { return Ok(0) };
        let Some(b) = self.read(*block, 0, i.number, *place)? else { return Ok(0) };
        let (n, first, per) = (self.sb.per_node(), i.blocks(self.sb), self.sb.per_node());
        let leaf = match *place {
            p @ 0..=2 => p.saturating_sub(1),
            p if p < 5 + 2 * n => 2 + (p - 3) / (n + 1) * n + ((p - 3) % (n + 1)).saturating_sub(1),
            p => 2 + 2 * n + (p.saturating_sub(6 + 2 * n)) / (n + 1) * n + ((p.saturating_sub(6 + 2 * n)) % (n + 1)).saturating_sub(1),
        };
        let Some(last) = (0..per).rev().find(|a| n32(b, *a as usize * 4) != 0) else { return Ok(0) };
        Ok((first + leaf * per + last + 1) << self.sb.bits)
    }
}

/// Following the nodes of one file, in several calls if it is long. What was found is kept when something has to be read first.
#[derive(Clone, Debug, Default)]
pub struct Map {
    pub inode: u64,
    /// Blocks that the file has, and how many of them are known.
    blocks: u64,
    done: u64,
    pub pieces: Vec<Piece>,
    /// Nodes with addresses, the inode being number 0: which one, and its block.
    nodes: Vec<u64>,
    /// There are more pieces than `most`.
    many: bool,
    most: u64,
    /// The blocks of a cluster are not all one behind the other.
    scattered: bool,
    pub fault: Option<Fault>,
}

impl Map {
    pub fn new(i: &Inode, sb: &Sb, size: u64) -> Map {
        let mut m = Map { inode: i.number, blocks: size.div_ceil(sb.block()), most: if i.is(4) { DIR_PIECES } else { PIECES }, ..Map::default() };
        if i.compression(sb).is_some_and(|c| c.algorithm > 3 || !(2..=8).contains(&c.cluster)) {
            (m.fault, m.blocks) = (Some((ErrorCode::Unsupported, COMPRESSED)), 0);
        }
        m
    }
    fn fail(&mut self, code: ErrorCode, message: &'static str) {
        self.fault = Some((code, message));
        self.blocks = self.done;
    }
    /// Blocks in the inode, and in each node: whole clusters.
    fn shape(i: &Inode, sb: &Sb) -> (u64, u64, u64) {
        let c = i.compression(sb).map_or(0, |c| c.cluster.min(8));
        (c, i.blocks(sb) >> c << c, sb.per_node() >> c << c)
    }
    fn add(&mut self, p: Piece) {
        if !self.many {
            add_piece(&mut self.pieces, p);
            if self.pieces.len() as u64 > self.most {
                self.many = true;
                self.pieces.clear();
            }
        }
    }

    /// True when all of it is known. `seen` gets the blocks of files with newer nodes.
    pub fn follow(&mut self, n: &Nodes, i: &Inode, seen: &mut Taken) -> Result<bool, Miss> {
        let (cluster, first, per) = Self::shape(i, n.sb);
        let newer = n.is_newer(i.number);
        let nodes = i.nodes();
        for _ in 0..TURN {
            if self.done >= self.blocks {
                return Ok(true);
            }
            let left = self.blocks - self.done;
            let (index, block, b, count) = if self.done < first {
                let at = ADDRESSES + i.extra() as usize;
                (0, i.at >> n.sb.bits, i.b.get(at..).unwrap_or(&[]), first)
            } else {
                let k = (self.done - first) / per;
                let leaf = |k| -> Result<Result<(u64, Option<&[u8]>), u64>, Stop> {
                    Ok(match n.leaf(&nodes, i.number, k)? {
                        Leaf::None(more) => Err(more),
                        Leaf::Node(number, block) => Ok((block, n.read(block, number, i.number, n.place(k))?)),
                    })
                };
                match leaf(k) {
                    Ok(Err(more)) => {
                        let blocks = left.min(more.saturating_mul(per));
                        self.add(Piece::Zeros(blocks << n.sb.bits));
                        self.done += blocks;
                        continue;
                    }
                    Ok(Ok((block, Some(b)))) => (k + 1, block, b, per),
                    Err(Stop::Miss(Miss::Need)) => {
                        // The next ones are asked for as well.
                        let last = (self.blocks - first).div_ceil(per);
                        for k in k + 1..last.min(k + AHEAD) {
                            let _ = leaf(k);
                        }
                        return Err(Miss::Need);
                    }
                    Err(Stop::Miss(Miss::Cut)) => {
                        self.fail(ErrorCode::Truncated, CUT_NODE);
                        return Ok(true);
                    }
                    Err(Stop::Bad(code, message)) => {
                        self.fail(code, message);
                        return Ok(true);
                    }
                    Ok(Ok((_, None))) => {
                        self.fail(ErrorCode::Malformed, NODE);
                        return Ok(true);
                    }
                }
            };
            if self.nodes.len() >= 2 * NODES {
                self.fail(ErrorCode::Limit, LARGE);
                return Ok(true);
            }
            self.nodes.extend([index, block]);
            if newer {
                seen.all(block, 1);
            }
            let (mut packed, mut before) = (false, 0);
            for a in 0..count.min(left) {
                let address = n32(b, a as usize * 4);
                if a & ((1 << cluster) - 1) == 0 {
                    (packed, before) = (cluster > 0 && address == PACKED, 0);
                    if packed {
                        self.done += 1;
                        continue;
                    }
                }
                if address != 0 && address != NEW {
                    if !n.sb.is_main(address) {
                        self.fail(ErrorCode::Malformed, ADDRESS);
                        return Ok(true);
                    }
                    if newer {
                        seen.all(address, 1);
                    }
                    self.scattered |= packed && before != 0 && address != before + 1;
                    before = address;
                }
                if cluster == 0 {
                    self.add(if address == 0 || address == NEW { Piece::Zeros(n.sb.block()) } else { Piece::Disk(address << n.sb.bits, n.sb.block()) });
                }
                self.done += 1;
            }
        }
        Ok(self.done >= self.blocks)
    }

    /// The bytes as a source, for a file that is compressed or in many pieces.
    pub fn own(&self, i: &Inode, sb: &Sb, size: u64, s: &Sources) -> Result<Option<Own>, Miss> {
        let c = i.compression(sb);
        if c.is_none() && !self.many || self.done == 0 {
            return Ok(None);
        }
        let (cluster, first, per) = Self::shape(i, sb);
        let disk = s.disk();
        let key = Span { offset: disk.offset + i.at.min(disk.length), length: 16.min(disk.length.saturating_sub(i.at)), ..disk };
        let mut note = vec![sb.bits, 0, cluster, c.map_or(0, |c| c.algorithm), first, per, ADDRESSES as u64 + i.extra(), size.min(self.done << sb.bits)];
        note.extend(&self.nodes);
        let mut own = Own { note, length: size.min(self.done << sb.bits), inputs: vec![key, disk] };
        if self.scattered {
            // Another source has the blocks in their order, so that a cluster is in one piece there.
            let mut raw = own.clone();
            (raw.note[1], raw.note[7], raw.length) = (1, self.done << sb.bits, self.done << sb.bits);
            own.inputs.push(s.span(&raw)?);
        }
        Ok(Some(own))
    }

    pub fn save(&self, to: &mut Saver) {
        let fault = self.fault.map_or(0, |(c, m)| (MESSAGES.iter().position(|x| *x == m).unwrap_or(0) as u64) << 2 | CODES.iter().position(|x| *x == c).unwrap_or(0) as u64 | 1 << 32);
        to.ints(&[self.inode, self.blocks, self.done, self.many.into(), self.scattered.into(), fault, self.most]);
        to.pieces(&self.pieces);
        to.ints(&self.nodes);
    }
    pub fn load(from: &mut Loader) -> Option<Map> {
        let [inode, blocks, done, many, scattered, fault, most] = from.ints()?[..] else { return None };
        let fault = (fault != 0).then(|| Some((*CODES.get(fault as usize & 3)?, *MESSAGES.get((fault as u32 >> 2) as usize)?))).map_or(Some(None), |f| f.map(Some))?;
        Some(Map { inode, blocks, done, many: many != 0, scattered: scattered != 0, most, fault, pieces: from.pieces()?, nodes: from.ints()? })
    }
}

const CODES: [ErrorCode; 4] = [ErrorCode::Malformed, ErrorCode::Truncated, ErrorCode::Unsupported, ErrorCode::Limit];
const MESSAGES: [&str; 5] = [NODE, ADDRESS, CUT_NODE, LARGE, COMPRESSED];

/// Where the bytes of [`Map::own`] are.
pub fn places(note: &[u64], offset: u64, length: u64, files: &[File]) -> Result<Vec<Place>, Stop> {
    let Some((&[bits, raw, cluster, algorithm, first, per, start, size], nodes)) = note.split_first_chunk::<8>() else { return bad(MAPS) };
    if !(12..=16).contains(&bits) || cluster > 8 || per == 0 || per > 1 << 14 || first > 1 << 14 || nodes.len() % 2 != 0 || files.len() < 2 || offset >= size {
        return bad(MAPS);
    }
    let (disk, block, unit) = (&files[1], 1u64 << bits, 1u64 << cluster);
    let nodes = nodes.chunks_exact(2).map(|c| (c[0], c[1])).collect::<Vec<_>>();
    let (mut at, end, mut out) = (offset, offset.saturating_add(length.max(1)).min(size), Vec::new());
    // What is behind the first thing that has to be read is no answer yet, but is asked for as well.
    let mut need = false;
    let mut put = |need: bool, from: u64, to: u64, src: Src| if !need { add_place(&mut out, Place { length: to.min(size) - from, from: src }) };
    while at < end {
        let page = at >> bits;
        let (index, mut a, count) = if page < first { (0, page, first) } else { (1 + (page - first) / per, (page - first) % per, per) };
        let node = match nodes.binary_search_by_key(&index, |n| n.0) {
            Ok(i) => nodes[i].1,
            // A hole up to the next one.
            Err(i) => {
                let next = nodes.get(i).map_or(size, |n| (first + n.0.saturating_sub(1).saturating_mul(per)).saturating_mul(block)).clamp(at + 1, size);
                put(need, at, next, Src::Zeros);
                at = next;
                continue;
            }
        };
        let last = (page - a + count) * block;
        let b = match disk.near((node << bits) + if index == 0 { start } else { 0 }, count * 4, count * 4) {
            Err(Miss::Need) => {
                (need, at) = (true, last);
                continue;
            }
            Err(Miss::Cut) => {
                put(need, at, last, Src::Missing(ErrorCode::Truncated, CUT_NODE.into()));
                at = last;
                continue;
            }
            Ok(b) => b,
        };
        let address = |a: u64| n32(b, a as usize * 4);
        while a < count && at < end {
            let top = a & !(unit - 1);
            let (from, next) = if raw == 0 && cluster > 0 && address(top) == PACKED {
                let begin = (at >> bits) - (a - top);
                a = top + unit;
                let from = match packed(files, bits, unit, algorithm, begin, &|i| address(top + i), at - (begin << bits)) {
                    Ok(from) => from,
                    Err(Stop::Miss(Miss::Need)) => {
                        need = true;
                        Src::Zeros
                    }
                    Err(Stop::Miss(Miss::Cut)) => Src::Missing(ErrorCode::Truncated, CUT_CLUSTER.into()),
                    Err(Stop::Bad(code, m)) => Src::Missing(code, m.into()),
                };
                (from, (begin + unit) << bits)
            } else {
                a += 1;
                let from = match address(a - 1) {
                    0 | NEW | PACKED => Src::Zeros,
                    x => Src::File(1, (x << bits) + at % block),
                };
                (from, ((at >> bits) + 1) << bits)
            };
            put(need, at, next, from);
            at = next;
        }
    }
    if out.is_empty() { Err(Miss::Need.into()) } else { Ok(out) }
}

/// A compressed cluster that begins at block `page` of the file: a mark, then its blocks. `skip` bytes of what it makes are left out.
fn packed(files: &[File], bits: u64, unit: u64, algorithm: u64, page: u64, address: &dyn Fn(u64) -> u64, skip: u64) -> Result<Src, Stop> {
    let count = (1..unit).take_while(|i| !matches!(address(*i), 0 | NEW | PACKED)).count() as u64;
    if count == 0 {
        return bad(CLUSTER);
    }
    let (file, place) = if (2..=count).all(|i| address(i) == address(1) + i - 1) {
        (1, address(1) << bits)
    } else if files.len() > 2 {
        (2, (page + 1) << bits)
    } else {
        return bad(CLUSTER);
    };
    let length = files[file].u32(place)?;
    if length == 0 || length > (count << bits) - HEADER {
        return bad(CLUSTER);
    }
    let text = |s| Value::Text(s);
    let (codec, params) = match algorithm {
        0 | 3 => ("lzo", vec![(text("most"), Value::Int((unit << bits).into()))]),
        1 => ("lz4", vec![(text("format"), text("raw"))]),
        _ => ("zstd", vec![]),
    };
    Ok(Src::Coded { codec, params: Value::Map(params), file, offset: place + HEADER, length, skip })
}
