//! From the anchor to the file set: the descriptors of the volume, and the partitions with what lies between their blocks and those of the disk.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad, unsupported};

use crate::icb::{self, Icb};
use crate::tag::*;
pub use pparse_sdk::udf::{AREA, FIRST, SECTOR};

pub const SIZES: [u64; 7] = [2048, 512, 4096, 1024, 8192, 16384, 32768];
/// Descriptors of one sequence, and how often it goes on elsewhere.
const MOST: u64 = 128;
const JUMPS: usize = 8;
/// Blocks at the end of a disc in which its virtual allocation table is looked for, and entries of it.
const LAST: u64 = 512;
const ENTRIES: u64 = 1 << 20;
const PARTS: u64 = 64;

const NO_ANCHOR: &str = "there is no anchor that leads to the descriptors of the volume";
const NO_VOLUME: &str = "the descriptors of the volume or of its partitions are missing or damaged";
const RESERVE: &str = "the descriptors of the volume are damaged: their reserve was read";
const BLOCK: &str = "blocks of a size that no sector of the disk has";
const MAP: &str = "a kind of partition that isn't known";
const NO_VAT: &str = "there is no virtual allocation table at the end of the disc";
const SPARING: &str = "the table of replaced packets is damaged";
const METADATA: &str = "the file with the metadata is damaged";
const NO_SET: &str = "there is no file set where the volume says it is";
const LARGE: &str = "the virtual allocation table is larger than what is read";
pub const MESSAGES: [&str; 10] = [NO_ANCHOR, NO_VOLUME, RESERVE, BLOCK, MAP, NO_VAT, SPARING, METADATA, NO_SET, LARGE];

/// What a partition descriptor says.
#[derive(Clone, Copy, Debug)]
pub struct Partition {
    seq: u64,
    number: u64,
    pub start: u64,
    pub count: u64,
    /// Its own bitmaps and tables: length and block.
    own: [(u64, u64); 5],
}

/// The descriptors of a sequence that count, each with its number.
#[derive(Default)]
pub struct Sequence {
    primary: Option<(u64, Vec<u8>)>,
    pub logical: Option<(u64, Vec<u8>)>,
    pub partitions: Vec<Partition>,
    damaged: bool,
}

impl Sequence {
    /// Take the descriptor in `b`. True if it is the last one, and the sequence goes on at the extent.
    pub fn take(&mut self, b: &[u8]) -> (bool, Option<(u64, u64)>) {
        let Some(kind) = tag(b) else {
            self.damaged |= b.iter().any(|x| *x != 0);
            return (true, None);
        };
        if !right(b) {
            self.damaged = true;
            return (false, None);
        }
        let seq = n32(b, 16);
        match kind {
            PRIMARY if self.primary.as_ref().is_none_or(|p| p.0 < seq) => self.primary = Some((seq, b.to_vec())),
            LOGICAL if self.logical.as_ref().is_none_or(|p| p.0 < seq) => self.logical = Some((seq, b.to_vec())),
            PARTITION => {
                let own = core::array::from_fn(|i| (n32(b, 56 + i * 8) & 0x3fff_ffff, n32(b, 60 + i * 8)));
                let p = Partition { seq, number: n16(b, 22), start: n32(b, 188), count: n32(b, 192), own };
                match self.partitions.iter_mut().find(|x| x.number == p.number) {
                    Some(x) if x.seq < seq => *x = p,
                    Some(_) => {}
                    None => self.partitions.push(p),
                }
            }
            POINTER => return (true, Some((n32(b, 20), n32(b, 24)))),
            END => return (true, None),
            _ => {}
        }
        (false, None)
    }
    pub fn whole(&self) -> bool {
        self.logical.is_some() && !self.partitions.is_empty()
    }
    fn read(f: &File, block: u64, mut at: (u64, u64), to: &mut Vec<(u64, u64)>) -> Result<Sequence, Miss> {
        let mut s = Sequence::default();
        for _ in 0..JUMPS {
            let count = (at.0 / block).min(MOST);
            to.push((at.1, count));
            let mut next = None;
            for i in 0..count {
                let b = match f.around((at.1 + i) * block, block) {
                    Err(Miss::Cut) => return Ok(s),
                    b => b?,
                };
                let (last, jump) = s.take(b);
                next = jump;
                if last {
                    break;
                }
            }
            match next {
                Some(n) => at = n,
                None => break,
            }
        }
        Ok(s)
    }
    /// The first block behind all partitions.
    pub fn end(&self) -> u64 {
        self.partitions.iter().map(|p| p.start + p.count).max().unwrap_or(0)
    }
}

/// How the blocks of a partition are numbered.
#[derive(Clone, Default, Debug)]
enum Kind {
    #[default]
    Direct,
    /// Packets of so many blocks, and where on the disk those are that were replaced.
    Spared(u64, BTreeMap<u64, u64>),
    /// Where each block is now.
    Virtual(Vec<u32>),
    /// They are those of a file.
    Metadata(Vec<Piece>),
}

#[derive(Clone, Default, Debug)]
pub struct Part {
    start: u64,
    count: u64,
    kind: Kind,
}

/// Everything that finds a block.
#[derive(Clone, Default, Debug)]
pub struct Volume {
    /// The size of a block, and how many the volume has.
    pub block: u64,
    pub blocks: u64,
    pub parts: Vec<Part>,
}

impl Volume {
    /// Which block of the disk that is, and how many follow each other from there on.
    pub fn place(&self, at: At) -> Option<(u64, u64)> {
        let p = self.parts.get(at.part as usize)?;
        let direct = |n: u64| (n < p.count).then(|| (p.start + n, p.count - n));
        match &p.kind {
            Kind::Direct => direct(at.block),
            Kind::Spared(size, map) => {
                let (within, (place, run)) = (at.block % size, direct(at.block)?);
                let packet = at.block - within;
                match map.get(&packet) {
                    Some(to) => Some((to + within, run.min(size - within))),
                    None => Some((place, map.range(packet..).next().map_or(run, |(next, _)| run.min(next - at.block)))),
                }
            }
            Kind::Virtual(table) => direct(u64::from(*table.get(at.block as usize)?)).map(|(n, _)| (n, 1)),
            Kind::Metadata(pieces) => place_of(pieces, at.block * self.block).map(|(n, run)| (n / self.block, run.div_ceil(self.block))),
        }
    }

    pub fn save(&self, to: &mut Saver) {
        to.ints(&[self.block, self.blocks]);
        to.int(self.parts.len() as u64);
        for p in &self.parts {
            to.int(p.start);
            to.int(p.count);
            match &p.kind {
                Kind::Direct => to.int(0),
                Kind::Spared(size, map) => {
                    to.int(1);
                    to.int(*size);
                    to.ints(&map.iter().flat_map(|(a, b)| [*a, *b]).collect::<Vec<_>>());
                }
                Kind::Virtual(table) => {
                    to.int(2);
                    to.bytes(&table.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>());
                }
                Kind::Metadata(pieces) => {
                    to.int(3);
                    to.pieces(pieces);
                }
            }
        }
    }
    pub fn load(from: &mut Loader) -> Option<Volume> {
        let [block, blocks] = from.ints()?[..] else { return None };
        if block != 0 && !SIZES.contains(&block) {
            return None;
        }
        let mut parts = Vec::new();
        for _ in 0..from.count(24)? {
            let (start, count) = (from.int()?, from.int()?);
            let kind = match from.int()? {
                0 => Kind::Direct,
                1 => Kind::Spared(from.int().filter(|n| *n > 0)?, from.ints()?.chunks_exact(2).map(|c| (c[0], c[1])).collect()),
                2 => Kind::Virtual(from.bytes()?.chunks_exact(4).map(|c| n32(c, 0) as u32).collect()),
                3 => Kind::Metadata(from.pieces()?),
                _ => return None,
            };
            parts.push(Part { start, count, kind });
        }
        Some(Volume { block, blocks, parts })
    }
}

/// What was found out before the first directory.
pub struct Opened {
    pub volume: Volume,
    /// Where the root directory is, and the directory with what belongs to the system.
    pub root: At,
    pub streams: Option<At>,
    pub gives: Vec<Give>,
    /// Blocks of the disk, and how many: what has an area of its own.
    pub tables: Vec<(u64, u64)>,
}

/// The size of a block, the anchor, and its number. An anchor names its own block, so a wrong size finds none.
fn anchor(f: &File) -> Result<Option<(u64, Vec<u8>)>, Miss> {
    let mut need = false;
    let mut found = None;
    let last = |size: u64| f.end() / size;
    let places = SIZES.iter().map(|s| (*s, FIRST)).chain(SIZES.iter().flat_map(|s| [(*s, last(*s).saturating_sub(1)), (*s, last(*s).saturating_sub(FIRST + 1)), (*s, 2 * FIRST)]));
    for (size, n) in places {
        match f.around(n * size, 512) {
            Err(Miss::Need) => need = true,
            Err(Miss::Cut) => {}
            Ok(b) => {
                if found.is_none() && is_anchor(b, n) {
                    found = Some((size, b.to_vec()));
                }
            }
        }
    }
    if need { Err(Miss::Need) } else { Ok(found) }
}

/// The marks at the start: how many sectors they have, and whether one of them is that of ISO 9660.
fn marks(f: &File, block: u64) -> Result<(u64, bool), Miss> {
    let (step, mut iso) = (block.max(SECTOR), false);
    for i in 0..64 {
        let b = match f.around(AREA + i * step, 7) {
            Err(Miss::Cut) => return Ok((i, iso)),
            b => b?,
        };
        match &b[1..6] {
            b"CD001" => iso = true,
            b"BEA01" | b"NSR02" | b"NSR03" | b"TEA01" | b"BOOT2" | b"CDW02" => {}
            _ => return Ok((i, iso)),
        }
    }
    Ok((64, iso))
}

/// The table at the end of a disc that was written block by block. It is found by its inode, which is the last thing on it.
fn virtual_table(f: &File, v: &Volume, part: u64) -> Result<Result<(Vec<u32>, u64), Fault>, Miss> {
    let p = &v.parts[part as usize];
    let last = (f.end() / v.block).min(p.start + p.count);
    let first = last.saturating_sub(LAST).max(p.start);
    for n in (first..last).rev() {
        // From the back, in large pieces.
        let from = n - (n - first) % 64;
        let all = f.get(from * v.block, (last - from).min(64) * v.block)?;
        let b = &all[((n - from) * v.block) as usize..][..v.block as usize];
        let Some(i) = Icb::parse(b, n * v.block).filter(|i| matches!(i.kind, 0 | icb::VIRTUAL) && n32(b, 12) == n - p.start) else { continue };
        let old = i.kind == 0;
        if i.size / 4 > ENTRIES {
            return Ok(Err((ErrorCode::Limit, LARGE)));
        }
        let (pieces, _) = icb::extents(f, v, part, &i)?;
        let table = match icb::bytes(f, &pieces, i.size) {
            Err(Miss::Cut) => continue,
            t => t?,
        };
        let entries = if old {
            // The old form has its mark behind the entries.
            let Some(end) = table.len().checked_sub(36).filter(|at| table[at + 1..].starts_with(b"*UDF Virtual Alloc Tbl")) else { continue };
            &table[..end]
        } else {
            table.get(n16(&table, 0) as usize..).unwrap_or(&[])
        };
        return Ok(Ok((entries.chunks_exact(4).map(|c| n32(c, 0) as u32).collect(), n)));
    }
    Ok(Err((ErrorCode::Malformed, NO_VAT)))
}

/// Which packets were replaced. Several tables say the same.
fn sparing(f: &File, block: u64, map: &[u8], to: &mut Vec<(u64, u64)>) -> Result<Option<BTreeMap<u64, u64>>, Miss> {
    const FREE: u64 = 0xffff_fff0;
    let size = n32(map, 44);
    for i in 0..usize::from(map[42]).min(4) {
        let at = n32(map, 48 + i * 4);
        let b = match f.up_to(at * block, size.min(56 + 8 * 65536)) {
            Err(Miss::Cut) => continue,
            b => b?,
        };
        to.push((at, size.div_ceil(block)));
        if b.len() < 56 || !b[17..].starts_with(b"*UDF Sparing Table") || n32(b, 12) != at {
            continue;
        }
        let entries = b[56..].chunks_exact(8).take(n16(b, 48) as usize).map(|c| (n32(c, 0), n32(c, 4)));
        return Ok(Some(entries.filter(|(from, _)| *from < FREE).collect()));
    }
    Ok(None)
}

pub fn open(f: &File) -> Result<Opened, Stop> {
    let Some((block, a)) = anchor(f)? else {
        return if f.end() <= FIRST * SECTOR { Err(Stop::Miss(Miss::Cut)) } else { bad(NO_ANCHOR) };
    };
    let mut gives = Vec::new();
    let mut tables = Vec::new();
    let mut seq = Sequence::read(f, block, (n32(&a, 16), n32(&a, 20)), &mut tables)?;
    let second = Sequence::read(f, block, (n32(&a, 24), n32(&a, 28)), &mut tables)?;
    if (seq.damaged || !seq.whole()) && second.whole() {
        seq = second;
        gives.push(Give::Error(ErrorCode::Malformed, RESERVE));
    }
    let (Some((_, l)), false) = (&seq.logical, seq.partitions.is_empty()) else {
        return if (n32(&a, 20) + n32(&a, 16) / block) * block > f.end() { Err(Stop::Miss(Miss::Cut)) } else { bad(NO_VOLUME) };
    };
    if n32(l, 212) != block {
        return unsupported(BLOCK);
    }
    let mut v = Volume { block, blocks: tables.iter().map(|(at, n)| at + n).max().unwrap_or(0).max(seq.end()).max(FIRST + 1), parts: Vec::new() };
    let mut words = Vec::new();
    // First where each partition is; what lies in between may need all of them.
    let mut maps = Vec::new();
    let mut rest = l.get(440..440 + n32(l, 264) as usize).unwrap_or(&[]);
    for _ in 0..n32(l, 268).min(PARTS) {
        let Some((m, more)) = rest.get(1).and_then(|n| rest.split_at_checked(usize::from(*n))).filter(|(m, _)| m.len() >= 6) else { return bad(NO_VOLUME) };
        rest = more;
        let long = m[0] == 2 && m.len() == 64;
        if !(long || m[0] == 1) {
            return unsupported(MAP);
        }
        let number = n16(m, if long { 38 } else { 4 });
        let Some(p) = seq.partitions.iter().find(|p| p.number == number) else { return bad(NO_VOLUME) };
        v.parts.push(Part { start: p.start, count: p.count, kind: Kind::Direct });
        maps.push((m, number, long));
    }
    for i in 0..maps.len() {
        let (m, number, long) = maps[i];
        if !long {
            words.push("physical");
        } else if m[5..].starts_with(b"*UDF Sparable Partition") {
            words.push("sparable");
            let map = sparing(f, block, m, &mut tables)?;
            if map.is_none() {
                gives.push(Give::Error(ErrorCode::Malformed, SPARING));
            }
            v.parts[i].kind = Kind::Spared(n16(m, 40).max(1), map.unwrap_or_default());
        } else if m[5..].starts_with(b"*UDF Virtual Partition") {
            words.push("virtual");
            match virtual_table(f, &v, i as u64)? {
                Ok((table, at)) => {
                    v.parts[i].kind = Kind::Virtual(table);
                    // How much could be written on it is of no interest.
                    v.blocks = at + 1;
                    tables.push((at, 1));
                }
                Err((code, message)) => return Err(Stop::Bad(code, message)),
            }
        } else if m[5..].starts_with(b"*UDF Metadata Partition") {
            words.push("metadata");
            // Its blocks can be in packets that were replaced.
            let below = (0..i).find(|j| maps[*j].1 == number).unwrap_or(i) as u64;
            let mut found = None;
            for at in [40, 44] {
                let at = At { block: n32(m, at), part: below };
                if found.is_some() {
                    continue;
                }
                if let Ok(i) = icb::read(f, &v, at)? {
                    let (pieces, fault) = icb::extents(f, &v, below, &i)?;
                    if fault.is_none() && !pieces.is_empty() {
                        tables.extend(v.place(at).map(|(n, _)| (n, 1)));
                        found = Some(pieces);
                    }
                } else if v.place(at).is_some_and(|(n, _)| (n + 1) * block > f.end()) {
                    return Err(Stop::Miss(Miss::Cut));
                }
            }
            let Some(pieces) = found else { return bad(METADATA) };
            v.parts[i].kind = Kind::Metadata(pieces);
        } else {
            return unsupported(MAP);
        }
    }

    let (_, set) = long(l, 248);
    let Some((n, _)) = v.place(set) else { return bad(NO_SET) };
    let s = f.around(n * block, 512)?;
    if tag(s) != Some(FILE_SET) {
        return bad(NO_SET);
    }
    tables.push((n, 1));
    let root = long(s, 400).1;
    let streams = Some(long(s, 464)).filter(|(n, _)| *n > 0).map(|(_, at)| at);

    let revision = n16(l, 240);
    let mut say: Fields = vec![("variant", Say::Text(alloc::format!("{:x}.{:02x}", revision >> 8, revision & 255).into_bytes()))];
    say.push(("partitions", Say::Words(words)));
    say.extend(field(&l[84..212]).map(|t| ("label", Say::Text(t))));
    if let Some((_, p)) = &seq.primary {
        say.extend(field(&p[24..56]).map(|t| ("volume", Say::Text(t))));
        say.extend(field(&p[72..200]).map(|t| ("volume_set", Say::Text(t))));
        time(&mut say, "crtime", "crtime_ns", &p[376..388]);
        let name = p[345..368].split(|c| *c == 0).next().unwrap_or(&[]);
        say.extend((!name.is_empty()).then(|| ("application", Say::Text(name.to_vec()))));
    }
    say.extend([("block_size", Say::Int(block)), ("blocks", Say::Int(v.blocks)), ("size", Say::Int(v.blocks * block))]);
    let (length, mut at) = (n32(l, 432), n32(l, 436));
    let mut open = None;
    let mut left = (length / block).min(MOST);
    tables.push((at, left));
    // The last one counts, and each can say that they go on elsewhere.
    for _ in 0..MOST {
        let b = match f.around(at * block, 80) {
            _ if left == 0 => break,
            Err(Miss::Cut) => break,
            b => b?,
        };
        if tag(b) != Some(INTEGRITY) {
            break;
        }
        open = Some(n32(b, 28) == 0);
        (left, at) = (left - 1, at + 1);
        if n32(b, 32) > 0 {
            (left, at) = ((n32(b, 32) / block).min(MOST), n32(b, 36));
            tables.push((at, left));
        }
    }
    say.extend(open.map(|o| ("state", Say::Word(if o { "dirty" } else { "clean" }))));
    let (count, iso) = marks(f, block)?;
    tables.push((AREA / block, count * block.max(SECTOR) / block));
    let head = f.around(0, 512)?;
    let mut others = vec![];
    others.extend(iso.then_some("iso9660"));
    others.extend((head[510..512] == [0x55, 0xaa]).then_some("mbr"));
    say.extend((!others.is_empty()).then(|| ("hybrid", Say::Words(others))));
    for p in &seq.partitions {
        tables.extend(p.own.iter().filter(|(n, at)| *n > 0 && *at < p.count).map(|(n, at)| (p.start + at, n.div_ceil(block))));
    }
    // Anchors are where they can be.
    let last = f.end() / block;
    for n in [FIRST, 2 * FIRST, last.saturating_sub(FIRST + 1), last.saturating_sub(1)] {
        if f.up_to(n * block, 16)?.get(..).is_some_and(|b| tag(b) == Some(ANCHOR) && n32(b, 12) == n) {
            tables.push((n, 1));
        }
    }
    gives.splice(0..0, say.into_iter().map(|(k, v)| Give::Set(k, v)));
    Ok(Opened { volume: v, root, streams, gives, tables })
}
