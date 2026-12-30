//! Where the bytes of a file are. What is needed for that is worked out once, as a [`Plan`]; the index is read where somebody reads the file.
//!
//! A packed file is cut into logical clusters, mostly of one block. For each of them the index says whether something begins in it, and where, or how far it is back to where it began. What begins there is an extent: a physical cluster of one or more blocks on the disk, and what
//! it unpacks to.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::{Place, Src, add_place};
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad, unsupported};

use crate::sb::{n16, n32, n64, up};

pub const INDEX: &str = "the index of its clusters is damaged";
pub const LAYOUT: &str = "its bytes are arranged in a way that this parser doesn't know";
pub const NO_PACKED: &str = "a part of it is in a file for such parts, which can't be read";
const DEVICE: &str = "these bytes are on another device of the file system";
const NO_DEVICE: &str = "these bytes are on a device that the file system doesn't have";
const LONG: &str = "its index is longer than what is read";

pub const PLAIN: u64 = 0;
pub const FULL: u64 = 1;
pub const INLINE: u64 = 2;
pub const COMPACT: u64 = 3;
pub const CHUNKS: u64 = 4;

/// The inputs of a source. The first one only tells files from each other, and nothing is read from it: a host looks for a range in the first input that has its place, so a cluster right behind an index that is an input would not be found.
/// The second one is the disk, the third one the file for parts of others, if there are some in it, and the last one the metabox, if the inode is in it.
pub const KEY: u64 = 16;
pub const DISK: usize = 1;
const PARTS: usize = 2;

/// In the header of an index.
const SHORT: u64 = 1;
const EXTENTS: u64 = 1;
const BIG_1: u64 = 2;
const BIG_2: u64 = 4;
const TAIL: u64 = 8;
const ROTATED: u64 = 0x10;
const FRAGMENT: u64 = 0x20;
const ALL_PACKED: u64 = 1 << 63;

/// The largest cluster on the disk, and what it may unpack to.
const MOST_PACKED: u64 = 2 << 20;
const MOST: u64 = 12 << 20;
/// Steps back to where an extent begins, extents of one answer, and bytes of an index that has to be added up.
const HOPS: usize = 64;
const MANY: usize = 1024;
const SUMMED: u64 = 512 << 10;
/// Bytes of an index that are read at once.
const AHEAD: u64 = 4096;
const NO_BLOCK: u64 = 0xffff_ffff;

/// All that has to be known of an inode. Places are counted from where inodes are: the disk, or the metabox.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Plan {
    pub bits: u64,
    /// Zeros come before the data of a cluster, if there is room.
    pub padded: u64,
    pub layout: u64,
    pub size: u64,
    /// The inode, and what follows it and its attributes.
    pub at: u64,
    pub body: u64,
    /// The first block, or `u64::MAX` for none; for chunks, how they are arranged.
    pub start: u64,
    /// The eight bytes before an index.
    pub header: u64,
    /// The logical cluster in which the last extent begins, plus 1, if that is not on the disk like others, and where it is instead: in the file for such parts, or behind the index.
    pub tail: u64,
    pub place: u64,
    /// Of LZMA.
    pub dictionary: u64,
    pub devices: u64,
    pub slots: u64,
    /// Which input has the inode: the disk, or the metabox.
    pub home: u64,
    /// How much of the index is read at once: not a part of the note.
    pub ahead: u64,
}

/// What the index says of a logical cluster.
#[derive(Clone, Copy, Default, Debug)]
struct Lc {
    /// 0 and up: not packed, packed in the first way, nothing begins here, packed in the second way.
    kind: u64,
    skip: u64,
    block: u64,
    back: u64,
    /// Blocks of the cluster that began before.
    blocks: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum From {
    Hole,
    /// In the file for parts of others.
    Part(u64),
    /// Behind the index.
    Behind,
    Disk,
}

const PLAIN_CLUSTER: u64 = 16;
const ROTATED_CLUSTER: u64 = 17;

#[derive(Clone, Copy, Debug)]
struct Extent {
    at: u64,
    length: u64,
    from: From,
    place: u64,
    packed: u64,
    how: u64,
}

impl Plan {
    pub fn note(&self) -> Vec<u64> {
        vec![self.bits, self.padded, self.layout, self.size, self.at, self.body, self.start, self.header, self.tail, self.place, self.dictionary, self.devices, self.slots, self.home]
    }
    pub fn read(note: &[u64]) -> Option<Plan> {
        let [bits, padded, layout, size, at, body, start, header, tail, place, dictionary, devices, slots, home] = *note else { return None };
        (9..=16).contains(&bits).then_some(Plan { bits, padded, layout, size, at, body, start, header, tail, place, dictionary, devices, slots, home, ahead: 0 })
    }
    fn block(&self) -> u64 {
        1 << self.bits
    }
    fn advise(&self) -> u64 {
        self.header >> 32 & 0xffff
    }
    /// The size of a logical cluster as a power of two.
    fn cluster(&self) -> u64 {
        self.bits + (self.header >> 56 & 15)
    }
    fn whole(&self) -> bool {
        self.header & ALL_PACKED != 0
    }
    fn extents(&self) -> bool {
        self.layout == FULL && !self.whole() && self.advise() & EXTENTS != 0
    }
    fn compressed(&self) -> bool {
        matches!(self.layout, FULL | COMPACT)
    }
    /// A part of it is in the file for such parts.
    pub fn in_parts(&self) -> bool {
        self.compressed() && (self.whole() || self.advise() & FRAGMENT != 0)
    }
    /// What was packed with the index.
    fn behind(&self) -> u64 {
        if self.compressed() && !self.whole() && !self.extents() && self.advise() & (TAIL | FRAGMENT) == TAIL { self.header >> 16 & 0xffff } else { 0 }
    }
    /// The whole blocks of a flat file whose end is behind the inode.
    pub fn flat(&self) -> u64 {
        if self.layout == INLINE { (self.size.max(1) - 1) >> self.bits << self.bits } else { self.size }
    }

    /// Fill in what the index says. `f` is where the inodes are.
    pub fn complete(&mut self, f: &File) -> Result<(), Stop> {
        if !self.compressed() || self.size == 0 {
            return Ok(());
        }
        self.header = n64(f.get(up(self.body, 8), 8)?, 0);
        if self.whole() || self.extents() {
            return Ok(());
        }
        let both = self.advise() & (BIG_1 | BIG_2);
        if self.cluster() > 24 || self.layout == COMPACT && both != 0 && both != BIG_1 | BIG_2 {
            return bad(INDEX);
        }
        if self.behind() == 0 && !self.in_parts() {
            return Ok(());
        }
        let last = self.size - 1;
        let first = self.lc(f, last >> self.cluster(), 0)?;
        let (n, head) = self.head(f, last, first)?;
        self.tail = n + 1;
        self.place = if self.in_parts() { self.header & 0xffff_ffff | if self.layout == FULL { head.block << 32 } else { 0 } } else { self.lc_place(last >> self.cluster()).map_or(0, |p| p.0 + p.1) };
        Ok(())
    }

    /// Where the record of a logical cluster is: the group in which it is packed with others, or it alone.
    fn lc_place(&self, n: u64) -> Option<(u64, u64)> {
        let base = up(self.body, 8) + 8;
        if self.layout == FULL {
            return n.checked_mul(8)?.checked_add(base + 8).map(|at| (at, 8));
        }
        let (at, unit) = self.compact(n);
        let group = if unit == 2 { 32 } else { 8 };
        Some((at & !(group - 1), group))
    }

    /// The place in a compact index, and the bytes that each logical cluster has there: groups of 2 with 4 bytes each up to where 32 divides the place, then of 16 with 2 bytes each, then again those of 4.
    fn compact(&self, n: u64) -> (u64, u64) {
        let base = up(self.body, 8) + 8;
        let all = self.size.div_ceil(self.block());
        let first = (32 - base % 32) / 4 & 7;
        let short = if self.advise() & SHORT != 0 && first < all { (all - first) / 16 * 16 } else { 0 };
        match n.checked_sub(first) {
            None => (base + n * 4, 4),
            Some(n) if n < short => (base + first * 4 + n * 2, 2),
            Some(n) => (base + first * 4 + short * 2 + (n - short) * 4, 4),
        }
    }

    fn lc(&self, f: &File, n: u64, ahead: u64) -> Result<Lc, Stop> {
        let Some((place, length)) = self.lc_place(n) else { return bad(INDEX) };
        let b = f.near(place, length, ahead.max(self.ahead))?;
        let cluster = self.cluster();
        if self.layout == FULL {
            let (advise, skip) = (n16(b, 0), n16(b, 2));
            let kind = advise & 3;
            if kind != 2 {
                return if skip >> cluster == 0 { Ok(Lc { kind, skip, block: n32(b, 4), ..Lc::default() }) } else { bad(INDEX) };
            }
            let back = n16(b, 4);
            return Ok(if back & 0x800 != 0 && self.advise() & (BIG_1 | BIG_2) != 0 { Lc { kind, back: 1, blocks: back & !0x800, ..Lc::default() } } else { Lc { kind, back, ..Lc::default() } });
        }
        let (at, unit) = self.compact(n);
        if cluster > 14 || unit == 2 && cluster > 12 {
            return unsupported(LAYOUT);
        }
        // Each has 2 bits for its kind and at least 12 for a number; the last 4 bytes are the first block of the group.
        let (count, bits) = (length / unit, cluster.max(12));
        let wide = (length - 4) * 8 / count;
        let one = |i: u64| {
            let v = n32(b, (i * wide / 8) as usize) >> (i * wide % 8);
            (v & ((1 << bits) - 1), v >> bits & 3)
        };
        let big = self.advise() & BIG_1 != 0;
        let i = (at - place) / unit;
        let (low, kind) = one(i);
        if kind == 2 {
            return Ok(if low & 0x800 != 0 {
                if !big {
                    return bad(INDEX);
                }
                Lc { kind, back: 1, blocks: low & !0x800, ..Lc::default() }
            } else if i + 1 < count {
                Lc { kind, back: low, ..Lc::default() }
            } else {
                // The last one says how far it is to the next that begins, so the one before it is asked.
                let back = match one(i - 1) {
                    (low, 2) if low & 0x800 != 0 => 1,
                    (low, 2) => low,
                    _ => 0,
                };
                Lc { kind, back: back + 1, ..Lc::default() }
            });
        }
        if low >> cluster != 0 {
            return bad(INDEX);
        }
        // The blocks of all that begin before it in this group.
        let (mut i, mut blocks) = (i as i64, u64::from(!big));
        while i > 0 {
            i -= 1;
            let (low, kind) = one(i as u64);
            if kind != 2 {
                blocks += 1;
            } else if !big {
                i -= low as i64;
                blocks += u64::from(i >= 0);
            } else if low & 0x800 != 0 {
                i -= 1;
                blocks += low & !0x800;
            } else if low <= 1 {
                return bad(INDEX);
            } else {
                i -= low as i64 - 2;
            }
        }
        Ok(Lc { kind, skip: low, block: n32(b, length as usize - 4).wrapping_add(blocks) & 0xffff_ffff, ..Lc::default() })
    }

    /// Where the extent begins that has the byte `offset`; `l` is the logical cluster that has it.
    fn head(&self, f: &File, offset: u64, l: Lc) -> Result<(u64, Lc), Stop> {
        let mut n = offset >> self.cluster();
        if l.kind != 2 && offset & ((1 << self.cluster()) - 1) >= l.skip {
            return Ok((n, l));
        }
        let mut back = if l.kind == 2 { l.back } else { 1 };
        for _ in 0..HOPS {
            if back == 0 || back > n {
                break;
            }
            n -= back;
            let l = self.lc(f, n, 0)?;
            if l.kind != 2 {
                return Ok((n, l));
            }
            back = l.back;
        }
        bad(INDEX)
    }

    /// The extent that has the byte `offset`, which is in the file.
    fn extent(&self, f: &File, offset: u64) -> Result<Extent, Stop> {
        if self.whole() {
            return Ok(Extent { at: 0, length: self.size, from: From::Part(self.header & !ALL_PACKED), place: 0, packed: 0, how: 0 });
        }
        if self.extents() {
            return self.record(f, offset);
        }
        let cluster = self.cluster();
        let (n, l) = self.head(f, offset, self.lc(f, offset >> cluster, 0)?)?;
        let at = n << cluster | l.skip;
        let plain = if self.advise() & ROTATED != 0 { ROTATED_CLUSTER } else { PLAIN_CLUSTER };
        let how = match l.kind {
            0 => plain,
            1 => self.header >> 48 & 15,
            _ => self.header >> 52 & 15,
        };
        let mut e = Extent { at, length: self.size - at, from: From::Disk, place: l.block << self.bits, packed: self.block(), how };
        if self.tail == n + 1 {
            (e.from, e.place, e.packed) = if self.in_parts() { (From::Part(self.place), 0, 0) } else { (From::Behind, self.place, self.behind()) };
            return Ok(e);
        }
        let big = if l.kind == 1 { BIG_1 } else { BIG_2 };
        let mut next = n + 1;
        if self.advise() & big != 0 && next << cluster < self.size {
            let l = self.lc(f, next, 0)?;
            if l.kind == 2 {
                if l.back != 1 || l.blocks == 0 {
                    return bad(INDEX);
                }
                e.packed = l.blocks << self.bits;
            }
        }
        // Up to where the next one begins.
        while next << cluster < self.size {
            if (next - n) << cluster > MOST + (1 << cluster) {
                return bad(INDEX);
            }
            // More and more at once, since nothing says how far it is.
            let l = self.lc(f, next, (next - n) * 32)?;
            if l.kind != 2 {
                e.length = (next << cluster | l.skip) - at;
                break;
            }
            next += 1;
        }
        Ok(e)
    }

    /// Where the records of an index of extents are, and the size of each.
    fn records(&self) -> (u64, u64) {
        let record = 4 << (self.advise() >> 1 & 3);
        (up(up(self.body, 8) + 8, record), record)
    }

    /// The same in an index of extents.
    fn record(&self, f: &File, offset: u64) -> Result<Extent, Stop> {
        let (first, record) = self.records();
        let get = |at: u64, n: u64| f.near(first.checked_add(at).ok_or(Miss::Cut)?, n, self.ahead);
        let (at, end, packed, place, last);
        if record <= 8 {
            // One for each logical cluster.
            let (cluster, n) = (self.cluster(), offset >> self.cluster());
            (at, end) = (n << cluster, ((n + 1) << cluster).min(self.size));
            last = end == self.size;
            if record == 4 {
                if n * 4 > SUMMED {
                    return Err(Stop::Bad(ErrorCode::Limit, LONG));
                }
                let b = get(0, 12 + n * 4)?;
                let before = (0..n as usize).map(|i| n32(b, 8 + 4 * i) & (MOST_PACKED - 1)).sum::<u64>();
                (packed, place) = (n32(b, 8 + 4 * n as usize), n64(b, 0).saturating_add(before));
            } else {
                let b = get(n.checked_mul(8).ok_or(Miss::Cut)?, 8)?;
                (packed, place) = (n32(b, 0), n32(b, 4));
            }
        } else {
            let start = |b: &[u8]| n32(b, 12) | if record > 16 { n32(b, 16) << 32 } else { 0 };
            let count = self.header & 0xffff_ffff | self.header >> 48 << 32;
            // The first record that begins behind the offset, looked for in many places at a time.
            let (mut lo, mut hi) = (0, count);
            while lo < hi {
                let step = (hi - lo).div_ceil(32);
                let all = (0..32).map(|i| lo + i * step).take_while(|i| *i < hi).map(|i| i.checked_mul(record).map_or(Err(Miss::Cut), |at| f.near(first.saturating_add(at), record, record)).map(|b| (i, start(b)))).collect::<Vec<_>>();
                if all.contains(&Err(Miss::Need)) {
                    return Err(Miss::Need.into());
                }
                let all = all.into_iter().collect::<Result<Vec<_>, _>>()?;
                match all.iter().position(|(_, s)| *s > offset) {
                    Some(0) => hi = lo,
                    Some(i) => (lo, hi) = (all[i - 1].0 + 1, all[i].0),
                    None => lo = all.last().map_or(hi, |l| l.0 + 1),
                }
            }
            if lo == 0 {
                return bad(INDEX);
            }
            let b = get((lo - 1) * record, record)?;
            (at, packed, place) = (start(b), n32(b, 0), n32(b, 4) | n32(b, 8) << 32);
            last = lo >= count;
            end = if last { self.size } else { start(get(lo * record, record)?).min(self.size) };
        }
        if end <= offset {
            return bad(INDEX);
        }
        let mut e = Extent { at, length: end - at, from: From::Disk, place: place.min(1 << 62), packed: packed & (MOST_PACKED - 1), how: 0 };
        if last && self.advise() & FRAGMENT != 0 {
            e.from = From::Part(packed | if record > 4 { place << 32 } else { 0 });
        } else if packed == 0 {
            e.from = From::Hole;
        }
        e.how = match packed >> 28 {
            0 if self.advise() & ROTATED != 0 && place % self.block() == 0 => ROTATED_CLUSTER,
            0 => PLAIN_CLUSTER,
            n => n - 1,
        };
        Ok(e)
    }

    /// The places of what an extent has from `offset` on. `parts` is the number of the file for parts of others, if it is there.
    fn unpack(&self, files: &[File], e: &Extent, offset: u64) -> Result<Vec<Place>, Stop> {
        let (skip, length) = (offset - e.at, e.length - (offset - e.at));
        let one = |from| Ok(vec![Place { length, from }]);
        let (file, place) = match e.from {
            From::Hole => return one(Src::Zeros),
            From::Part(at) if files.len() > PARTS => return one(Src::File(PARTS, at.saturating_add(skip))),
            From::Part(_) => return bad(NO_PACKED),
            From::Behind => (self.home as usize, e.place),
            From::Disk => (DISK, e.place),
        };
        if matches!(e.how, PLAIN_CLUSTER | ROTATED_CLUSTER) {
            if e.length > e.packed {
                return bad(INDEX);
            }
            // The bytes are at their places in a block, and those that don't fit come first.
            if e.how == PLAIN_CLUSTER {
                return one(Src::File(file, place + skip));
            }
            let shift = e.at % self.block();
            let first = (self.block() - shift).min(e.length);
            let mut out = Vec::new();
            if skip < first {
                add_place(&mut out, Place { length: first - skip, from: Src::File(file, (place + e.packed).saturating_sub(self.block() - shift) + skip) });
            }
            let done = skip.max(first);
            add_place(&mut out, Place { length: e.length - done, from: Src::File(file, place + done - first) });
            return Ok(out);
        }
        if e.length > MOST || e.packed == 0 || e.packed > MOST_PACKED / 2 {
            return bad(INDEX);
        }
        let mut zeros = 0;
        if self.padded != 0 {
            // Mostly few, but they can be blocks.
            let mut n = 64;
            loop {
                let b = files[file].up_to(place, n.min(e.packed))?;
                if let Some(i) = b.iter().position(|c| *c != 0) {
                    zeros = i as u64;
                    break;
                }
                if (b.len() as u64) < n {
                    break;
                }
                n *= 32;
            }
        }
        let text = |s| Value::Text(s);
        let (codec, params) = match e.how {
            0 => ("lz4", vec![(text("format"), text("raw"))]),
            1 => ("lzma", vec![(text("size"), Value::Int(e.length.into())), (text("format"), text("micro")), (text("dictionary"), Value::Int(self.dictionary.into()))]),
            2 => ("deflate", vec![(text("format"), text("raw"))]),
            3 => ("zstd", vec![]),
            _ => return unsupported(LAYOUT),
        };
        one(Src::Coded { codec, params: Value::Map(params), file, offset: place + zeros, length: e.packed - zeros, skip })
    }

    fn chunks(&self, files: &[File], offset: u64, length: u64) -> Result<Vec<Place>, Stop> {
        let (bits, unit) = (self.bits + (self.start & 31), if self.start & 0x20 != 0 { 8 } else { 4 });
        if self.start & !0x7f != 0 {
            return unsupported(LAYOUT);
        }
        let index = up(self.body, unit);
        let mut out = Vec::new();
        let (first, mut at) = (offset >> bits.min(63), offset);
        for n in first..first.saturating_add(MANY as u64) {
            if at >= self.size || at - offset >= length.max(1 << 20) {
                break;
            }
            let next = (n + 1).checked_shl(bits as u32).filter(|x| x >> bits == n + 1).unwrap_or(u64::MAX).min(self.size);
            let one = n.checked_mul(unit).and_then(|x| x.checked_add(index)).ok_or(Miss::Cut).and_then(|x| files[self.home as usize].near(x, unit, self.ahead)).map_err(Stop::from).and_then(|b| {
                let (block, device) = if unit == 8 { (n32(b, 4) | if self.start & 0x40 != 0 { n16(b, 0) << 32 } else { 0 }, n16(b, 2)) } else { (n32(b, 0), 0) };
                let none = if self.start & 0x40 != 0 && unit == 8 { (1 << 48) - 1 } else { NO_BLOCK };
                if block == none { Ok(Src::Zeros) } else { self.device(&files[DISK], block, device & ((self.devices + 1).next_power_of_two() - 1), at - (n << bits)) }
            });
            match one {
                Ok(from) => add_place(&mut out, Place { length: next - at, from }),
                // What is known is an answer already.
                Err(_) if at > offset => break,
                Err(e) => return Err(e),
            }
            at = next;
        }
        Ok(out)
    }

    /// The byte `skip` behind the beginning of a block. Blocks of other devices can be behind those of the first one.
    fn device(&self, disk: &File, block: u64, device: u64, skip: u64) -> Result<Src, Stop> {
        let mut first = 0;
        if device > self.devices {
            return Ok(Src::Missing(ErrorCode::Malformed, NO_DEVICE.into()));
        }
        if device > 0 {
            first = n32(disk.get(self.slots + (device - 1) * 128, 128)?, 68);
        }
        let place = first.saturating_add(block).saturating_mul(self.block()).saturating_add(skip);
        Ok(if device > 0 && (first == 0 || place >= disk.end()) { Src::Missing(ErrorCode::Truncated, DEVICE.into()) } else { Src::File(DISK, place) })
    }

    /// For [`Volume::map`](pparse_sdk::fs::Volume::map): the files are the inputs.
    pub fn places(&self, offset: u64, length: u64, files: &[File]) -> Result<Vec<Place>, Stop> {
        if files.len() <= DISK || files.len() <= self.home as usize || offset >= self.size {
            return bad(INDEX);
        }
        // As much as what is wanted needs, if it is in small parts.
        let ahead = (length >> self.bits).saturating_mul(if self.extents() { 16 } else { 8 }).clamp(128, AHEAD);
        Plan { ahead, ..*self }.find(offset, length, files)
    }

    fn find(&self, offset: u64, length: u64, files: &[File]) -> Result<Vec<Place>, Stop> {
        match self.layout {
            PLAIN | INLINE => {
                let (whole, mut out) = (self.flat(), Vec::new());
                if offset < whole {
                    let from = if self.start == u64::MAX { Src::Zeros } else { Src::File(DISK, self.start.saturating_mul(self.block()).saturating_add(offset)) };
                    out.push(Place { length: whole - offset, from });
                }
                let at = offset.max(whole);
                add_place(&mut out, Place { length: self.size - at, from: Src::File(self.home as usize, self.body.saturating_add(at - whole)) });
                return Ok(out);
            }
            CHUNKS => return self.chunks(files, offset, length),
            _ => {}
        }
        let (mut found, mut at) = (Vec::new(), offset);
        while at < self.size && at - offset < length.max(1) && found.len() < MANY {
            match self.extent(&files[self.home as usize], at) {
                Ok(e) => {
                    let next = e.at.saturating_add(e.length);
                    if e.at > at || next <= at {
                        return bad(INDEX);
                    }
                    found.push((e, at));
                    at = next;
                }
                // Those before it are an answer already.
                Err(_) if !found.is_empty() => break,
                Err(e) => return Err(e),
            }
        }
        // All are asked, so that what is missing is read at once. Those before the first that isn't there are an answer.
        let mut all = found.iter().map(|(e, at)| self.unpack(files, e, *at)).collect::<Vec<_>>();
        match all.iter().position(|p| matches!(p, Err(Stop::Miss(Miss::Need)))) {
            Some(0) => return Err(Miss::Need.into()),
            Some(n) => all.truncate(n),
            None => {}
        }
        let mut out = Vec::new();
        for ((e, at), p) in found.iter().zip(all) {
            match p {
                Ok(p) => p.into_iter().for_each(|p| add_place(&mut out, p)),
                Err(Stop::Bad(code, message)) => add_place(&mut out, Place { length: e.at + e.length - at, from: Src::Missing(code, message.into()) }),
                Err(Stop::Miss(_)) => add_place(&mut out, Place { length: e.at + e.length - at, from: Src::Missing(ErrorCode::Truncated, "the image ends before these bytes".into()) }),
            }
        }
        Ok(out)
    }
}
