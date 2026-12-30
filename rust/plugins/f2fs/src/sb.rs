//! The superblock and the checkpoint: where everything is, and which of two versions of it counts.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use pparse_digest::Crc32;
use pparse_sdk::fs::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

pub const MAGIC: &[u8] = &[0x10, 0x20, 0xf5, 0xf2];
const SEED: u32 = 0xf2f5_2010;
/// Where the superblock is in its block, and its length.
pub const PLACE: u64 = 1024;
pub const LENGTH: u64 = 3072;
/// The checksum of the superblock, if there is one.
const SUM: usize = 3068;
const DEVICES: usize = 2201;
const DEVICE: usize = 68;
/// The words are those of mkfs.f2fs.
pub const FEATURES: &[(u32, &str)] = &[
    (0x1, "encrypt"), (0x2, "blkzoned"), (0x4, "atomic_write"), (0x8, "extra_attr"), (0x10, "project_quota"), (0x20, "inode_checksum"), (0x40, "flexible_inline_xattr"), (0x80, "quota"), (0x100, "inode_crtime"), (0x200, "lost_found"),
    (0x400, "verity"), (0x800, "sb_checksum"), (0x1000, "casefold"), (0x2000, "compression"), (0x4000, "ro"), (0x8000, "device_alias"),
];
const INODE_SUM: u32 = 0x20;
const FLEXIBLE: u32 = 0x40;
const SB_SUM: u32 = 0x800;
const COMPRESSION: u32 = 0x2000;

pub fn n16(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 2).map_or(0, |b| u64::from(u16::from_le_bytes([b[0], b[1]])))
}
pub fn n32(b: &[u8], at: usize) -> u64 {
    n16(b, at) | n16(b, at + 2) << 16
}
pub fn n64(b: &[u8], at: usize) -> u64 {
    n32(b, at) | n32(b, at + 4) << 32
}

/// CRC-32 as this file system uses it: with a start of its own, and not turned over at the end.
pub fn crc(seed: u32, parts: &[&[u8]]) -> u32 {
    let mut c = Crc32::from_value(!seed);
    parts.iter().for_each(|p| c.update(p));
    !c.value()
}

/// The first bit of a byte is its highest one.
fn bit(map: &[u8], i: u64) -> bool {
    map.get((i / 8) as usize).is_some_and(|b| b >> (7 - i % 8) & 1 == 1)
}

#[derive(Clone, Default, Debug)]
pub struct Sb {
    pub raw: Vec<u8>,
    /// The logarithm of a block.
    pub bits: u64,
    /// Blocks of a segment, as a logarithm.
    pub seg: u64,
}

impl Sb {
    /// `None` if the numbers don't fit together: one area follows the other, and Linux wants that, too.
    pub fn parse(b: &[u8]) -> Option<Sb> {
        if b.len() < LENGTH as usize || b[..4] != *MAGIC {
            return None;
        }
        let s = Sb { raw: b[..LENGTH as usize].to_vec(), bits: n32(b, 16), seg: n32(b, 20) };
        if !(12..=16).contains(&s.bits) || s.seg != 9 || n32(b, 8).checked_add(n32(b, 12)) != Some(s.bits) || !(9..=16).contains(&n32(b, 8)) {
            return None;
        }
        let areas = [(s.cp(), 52), (s.sit(), 56), (s.nat(), 60), (s.ssa(), 64), (s.main(), 68)];
        let next = |i: usize| areas[i].0 + (n32(b, areas[i].1) << s.seg);
        let right = n32(b, 72) == s.cp() && s.cp() > 0 && (0..4).all(|i| next(i) == areas[i + 1].0) && next(4) <= s.cp() + (n32(b, 48) << s.seg) && s.blocks() >= next(4) && s.blocks() <= 1 << 40;
        let counts = n32(b, 52) == 2 && n32(b, 56) >= 2 && n32(b, 60) >= 2 && n32(b, 68) > 0 && n32(b, 24) > 0 && n32(b, 28) > 0;
        let numbers = n32(b, 100) == 1 && n32(b, 104) == 2 && n32(b, 96) == 3 && s.payload() < 1 << s.seg;
        (right && counts && numbers).then_some(s)
    }
    fn n(&self, at: usize) -> u64 {
        n32(&self.raw, at)
    }
    pub fn block(&self) -> u64 {
        1 << self.bits
    }
    pub fn blocks(&self) -> u64 {
        n64(&self.raw, 36)
    }
    pub fn cp(&self) -> u64 {
        self.n(76)
    }
    pub fn sit(&self) -> u64 {
        self.n(80)
    }
    pub fn nat(&self) -> u64 {
        self.n(84)
    }
    pub fn ssa(&self) -> u64 {
        self.n(88)
    }
    pub fn main(&self) -> u64 {
        self.n(92)
    }
    /// Segments for files and nodes.
    pub fn segments(&self) -> u64 {
        self.n(68)
    }
    pub fn root(&self) -> u64 {
        self.n(96)
    }
    pub fn payload(&self) -> u64 {
        self.n(1664)
    }
    pub fn feature(&self) -> u32 {
        self.n(2180) as u32
    }
    pub fn flexible(&self) -> bool {
        self.feature() & FLEXIBLE != 0
    }
    pub fn compresses(&self) -> bool {
        self.feature() & COMPRESSION != 0
    }
    pub fn sums(&self) -> bool {
        self.feature() & INODE_SUM != 0
    }
    pub fn summed(&self) -> bool {
        self.feature() & SB_SUM != 0
    }
    pub fn right(&self) -> bool {
        !self.summed() || u64::from(crc(SEED, &[&self.raw[..SUM]])) == self.n(SUM)
    }
    /// What the checksums of inodes begin with.
    pub fn seed(&self) -> u32 {
        crc(!0, &[&self.raw[108..124]])
    }
    /// The devices with their sizes in blocks, if there are several. The first one also has what is in front of the segments.
    pub fn devices(&self) -> Vec<(Vec<u8>, u64)> {
        let mut out = Vec::new();
        for i in 0..8 {
            let b = &self.raw[DEVICES + i * DEVICE..][..DEVICE];
            let name = b[..64].split(|c| *c == 0).next().unwrap_or(&[]);
            if name.is_empty() {
                break;
            }
            out.push((name.to_vec(), (n32(b, 64) << self.seg) + if i == 0 { self.cp() } else { 0 }));
        }
        out
    }
    /// Bytes on the first device.
    pub fn size(&self) -> u64 {
        self.devices().first().map_or(self.blocks(), |(_, n)| *n).min(self.blocks()) << self.bits
    }
    /// Is this a block for files and nodes?
    pub fn is_main(&self, block: u64) -> bool {
        block >= self.main() && block < self.main() + (self.segments() << self.seg)
    }
    /// Addresses in a node, and in an inode without any extras.
    pub fn per_node(&self) -> u64 {
        (self.block() - 24) / 4
    }
    pub fn per_inode(&self) -> u64 {
        (self.block() - 24 - 20 - 360) / 4
    }
    /// The most numbers of nodes that there can be.
    pub fn nodes(&self) -> u64 {
        ((self.n(60) / 2) << self.seg) * (self.block() / NAT)
    }
}

/// Bytes of an entry in the table of nodes, in the table of segments, and of one in the list that is newer than the first table.
const NAT: u64 = 9;
const SIT: u64 = 74;
const NEW_NAT: usize = 13;
const NEW_SIT: usize = 78;

const UMOUNT: u64 = 0x1;
const COMPACT: u64 = 0x4;
const FASTBOOT: u64 = 0x20;
const CRC_RECOVERY: u64 = 0x40;
const NOCRC_RECOVERY: u64 = 0x200;
const LARGE_NAT: u64 = 0x400;

/// One of the two checkpoints.
#[derive(Clone, Default, Debug)]
pub struct Cp {
    pub version: u64,
    flags: u64,
    sum: u64,
    /// The next block for nodes of files: those written after the checkpoint begin there.
    pub next: u64,
    nat_map: Vec<u8>,
    sit_map: Vec<u8>,
    /// Where nodes are that are newer than the table: number, inode and block.
    nats: BTreeMap<u64, u64>,
    /// Which blocks of a segment are in use, where that is newer than the table.
    sits: BTreeMap<u64, Vec<u8>>,
}

impl Cp {
    /// The first or the second one; `None` if it is damaged. It is there twice, with other things in between, so one that was not finished shows.
    fn read(f: &File, sb: &Sb, second: bool) -> Result<Option<Cp>, Miss> {
        let (size, first) = (sb.block(), sb.cp() + (u64::from(second) << sb.seg));
        let version = |at: u64| -> Result<Option<(&[u8], u64)>, Miss> {
            let b = f.get(at << sb.bits, size)?;
            let place = n32(b, 164) as usize;
            if place < 192 || place > b.len() - 4 {
                return Ok(None);
            }
            let sum = crc(SEED, &[&b[..place]]);
            let sum = if place < b.len() - 4 { crc(sum, &[&b[place + 4..]]) } else { sum };
            Ok((u64::from(sum) == n32(b, place)).then_some((b, n32(b, place))))
        };
        let Some((b, sum)) = version(first)? else { return Ok(None) };
        let (total, flags) = (n32(b, 136), n32(b, 132));
        if total > 1 << sb.seg || total <= 2 || version(first + total - 1)?.is_none_or(|(e, _)| n64(e, 0) != n64(b, 0)) {
            return Ok(None);
        }
        // The maps can go on in the blocks behind it.
        let whole = f.get(first << sb.bits, (1 + sb.payload()) << sb.bits)?;
        let (sits, nats) = (n32(b, 156) as usize, n32(b, 160) as usize);
        let (nat, sit) = if flags & LARGE_NAT != 0 {
            (196, 196 + nats)
        } else if sb.payload() > 0 {
            (192, size as usize)
        } else {
            (192 + sits, 192)
        };
        let (Some(nat_map), Some(sit_map)) = (whole.get(nat..nat.saturating_add(nats)), whole.get(sit..sit.saturating_add(sits))) else { return Ok(None) };
        let segment = n32(b, 36 + 4);
        let mut c = Cp { version: n64(b, 0), flags, sum, next: sb.main() + (segment << sb.seg) + n16(b, 68 + 2), nat_map: nat_map.to_vec(), sit_map: sit_map.to_vec(), ..Cp::default() };
        // The two short lists of what is newer than the tables are behind the summaries of a segment, or in front of them if they were made shorter.
        let entries = size as usize / 8 * 7;
        let journal = size as usize - 5 - entries;
        let (nat, sit) = if flags & COMPACT != 0 {
            let at = first + n32(b, 140);
            ((at, 0), (at, journal))
        } else {
            let from = total - if flags & (UMOUNT | FASTBOOT) != 0 { 7 } else { 4 }.min(total);
            ((first + from, entries), (first + from + 2, entries))
        };
        let list = |(at, skip): (u64, usize)| f.get((at << sb.bits) + skip as u64, journal as u64);
        let b = list(nat)?;
        for e in b[2..].chunks_exact(NEW_NAT).take(n16(b, 0) as usize) {
            c.nats.insert(n32(e, 0), n32(e, 9));
        }
        let b = list(sit)?;
        for e in b[2..].chunks_exact(NEW_SIT).take(n16(b, 0) as usize) {
            c.sits.insert(n32(e, 0), e[6..70].to_vec());
        }
        Ok(Some(c))
    }

    /// The newer one that is whole, and whether the other one is damaged.
    pub fn newest(f: &File, sb: &Sb) -> Result<Option<(Cp, bool)>, Miss> {
        let one = |second| match Cp::read(f, sb, second) {
            Err(Miss::Cut) => Ok(None),
            c => c,
        };
        let (a, b) = (one(false), one(true));
        Ok(match (a?, b?) {
            (Some(a), Some(b)) => Some((if b.version.wrapping_sub(a.version) as i64 > 0 { b } else { a }, false)),
            (a, b) => a.or(b).map(|c| (c, true)),
        })
    }

    pub fn clean(&self) -> bool {
        self.flags & UMOUNT != 0
    }

    /// Was this node written after the checkpoint?
    pub fn is_newer(&self, version: u64) -> bool {
        if self.flags & NOCRC_RECOVERY != 0 {
            return self.version as u32 == version as u32;
        }
        version == if self.flags & CRC_RECOVERY != 0 { self.version | self.sum << 32 } else { self.version }
    }

    /// The block of a node, or 0 if there is none with this number.
    pub fn node(&self, f: &File, sb: &Sb, number: u64) -> Result<u64, Miss> {
        if number == 0 || number >= sb.nodes() {
            return Ok(0);
        }
        if let Some(b) = self.nats.get(&number) {
            return Ok(*b);
        }
        let per = sb.block() / NAT;
        let (block, at) = (number / per, number % per * NAT);
        // The two versions of a segment of the table are one behind the other.
        let place = sb.nat() + (block << 1) - (block & ((1 << sb.seg) - 1)) + if bit(&self.nat_map, block) { 1 << sb.seg } else { 0 };
        f.number((place << sb.bits) + at + 5, 4, false)
    }

    /// The map of the blocks of a segment that are in use: 64 bytes for 512 blocks.
    pub fn segment<'a>(&'a self, f: &'a File, sb: &Sb, number: u64) -> Result<&'a [u8], Miss> {
        if let Some(m) = self.sits.get(&number) {
            return Ok(m);
        }
        let per = sb.block() / SIT;
        let (block, at) = (number / per, number % per * SIT);
        let place = sb.sit() + block + if bit(&self.sit_map, block) { (sb.nat() - sb.sit()) / 2 } else { 0 };
        f.around((place << sb.bits) + at + 2, 64)
    }
    pub fn uses(map: &[u8], block: u64) -> bool {
        bit(map, block)
    }

    pub fn save(&self, to: &mut Saver) {
        to.ints(&[self.version, self.flags, self.sum, self.next]);
        to.bytes(&self.nat_map);
        to.bytes(&self.sit_map);
        to.ints(&self.nats.iter().flat_map(|(a, b)| [*a, *b]).collect::<Vec<_>>());
        to.int(self.sits.len() as u64);
        for (n, m) in &self.sits {
            to.int(*n);
            to.bytes(m);
        }
    }
    pub fn load(from: &mut Loader) -> Option<Cp> {
        let [version, flags, sum, next] = from.ints()?[..] else { return None };
        let (nat_map, sit_map) = (from.bytes()?, from.bytes()?);
        let nats = from.ints()?.chunks_exact(2).map(|c| (c[0], c[1])).collect();
        let sits = (0..from.int()?).map(|_| Some((from.int()?, from.bytes()?))).collect::<Option<_>>()?;
        Some(Cp { version, flags, sum, next, nat_map, sit_map, nats, sits })
    }
}



/// The superblock, or its copy in the next block, and whether it is the first one.
pub fn superblock(f: &File) -> Result<Option<(Sb, bool)>, Miss> {
    let first = Sb::parse(f.up_to(PLACE, LENGTH)?);
    if first.as_ref().is_some_and(Sb::right) {
        return Ok(first.map(|s| (s, true)));
    }
    for bits in [12, 14, 16, 13, 15] {
        let copy = Sb::parse(f.up_to((1 << bits) + PLACE, LENGTH)?).filter(|s| s.bits == bits && s.right());
        if copy.is_some() {
            return Ok(copy.map(|s| (s, false)));
        }
    }
    Ok(first.map(|s| (s, true)))
}

pub fn words(bits: u32) -> Vec<Vec<u8>> {
    let mut out = vec![];
    for b in (0..32).map(|i| 1u32 << i).filter(|b| bits & b != 0) {
        out.push(match FEATURES.iter().find(|(n, _)| *n == b) {
            Some((_, w)) => w.as_bytes().to_vec(),
            None => alloc::format!("feature-{b:#x}").into_bytes(),
        });
    }
    out
}
