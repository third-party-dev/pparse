//! The headers of QCOW2 and of the format before it, and the list of snapshots.

use alloc::vec::Vec;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad, unsupported};

pub const MARK: &[u8] = b"QFI\xfb";
/// The shortest header, and where that of version 2 ends.
pub const OLD: usize = 48;
pub const SECOND: usize = 72;
const EXTENSIONS: usize = 64;
/// A table of the first level is at most 32 MiB in QEMU.
pub const LEVEL1: u64 = 32 << 20;
/// Where an offset is in an entry of a table.
pub const PLACE: u64 = 0x00ff_ffff_ffff_fe00;

pub const CLUSTERS: &str = "clusters of a size that there is not";
pub const TABLE: &str = "the table of the first level lies elsewhere than where one can be, or is too short for the disk";
pub const FEATURES: &str = "the image needs something that isn't known here";
pub const CUT: &str = "the image ends before its last cluster does";
pub const LISTED: &str = "the list of snapshots is damaged";

pub fn b16(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 2).map_or(0, |b| u64::from(b[0]) << 8 | u64::from(b[1]))
}
pub fn b32(b: &[u8], at: usize) -> u64 {
    b16(b, at) << 16 | b16(b, at + 2)
}
pub fn b64(b: &[u8], at: usize) -> u64 {
    b32(b, at) << 32 | b32(b, at + 4)
}

/// What a header says.
#[derive(Clone, Default, Debug)]
pub struct Head {
    pub version: u64,
    /// The disk's length.
    pub size: u64,
    pub cluster_bits: u64,
    /// How many entries a table of the second level has, as a power of two, and how many bytes each has.
    pub l2_bits: u64,
    pub entry: u64,
    /// The table of the first level, and its entries.
    pub l1: u64,
    pub l1_count: u64,
    pub crypt: u64,
    pub backing: Option<Vec<u8>>,
    pub backing_format: Option<Vec<u8>>,
    pub data_file: Option<Vec<u8>>,
    pub incompatible: u64,
    pub compatible: u64,
    pub autoclear: u64,
    pub zstd: bool,
    pub snapshots: (u64, u64),
    /// The table of the reference counts: where it is, its bytes, and the bits of one count.
    pub counts: (u64, u64, u64),
}

pub const DIRTY: u64 = 1;
pub const CORRUPT: u64 = 2;
pub const DATA_FILE: u64 = 4;
pub const EXTENDED: u64 = 16;
const KNOWN: u64 = 31;

impl Head {
    /// As far as `b`, the first bytes, say it. `None`: it is no header.
    pub fn parse(b: &[u8]) -> Option<Head> {
        if !b.starts_with(MARK) || b.len() < OLD {
            return None;
        }
        let version = b32(b, 4);
        let mut h = Head { version, size: b64(b, 24), entry: 8, ..Head::default() };
        match version {
            1 => {
                (h.cluster_bits, h.l2_bits, h.crypt, h.l1) = (b[32].into(), b[33].into(), b32(b, 36), b64(b, 40));
                if !(9..=21).contains(&h.cluster_bits) || !(1..=18).contains(&h.l2_bits) {
                    return None;
                }
                h.l1_count = h.size.div_ceil(1 << (h.cluster_bits + h.l2_bits));
            }
            2 | 3 if b.len() >= SECOND => {
                (h.cluster_bits, h.crypt, h.l1_count, h.l1) = (b32(b, 20), b32(b, 32), b32(b, 36), b64(b, 40));
                if !(9..=21).contains(&h.cluster_bits) {
                    return None;
                }
                h.counts = (b64(b, 48), b32(b, 56) << h.cluster_bits, 16);
                h.snapshots = (b64(b, 64), b32(b, 60));
                if version == 3 {
                    (h.incompatible, h.compatible, h.autoclear) = (b64(b, 72), b64(b, 80), b64(b, 88));
                    h.counts.2 = 1 << b32(b, 96).min(6);
                    h.zstd = b32(b, 100) > 104 && b.get(104) == Some(&1);
                }
                h.entry = if h.incompatible & EXTENDED != 0 { 16 } else { 8 };
                h.l2_bits = h.cluster_bits - h.entry.trailing_zeros() as u64;
            }
            _ => return None,
        }
        Some(h)
    }

    /// The header, its extensions, and the name of the file under it.
    pub fn read(f: &File) -> Result<Head, Stop> {
        let b = f.up_to(0, 65536)?;
        let Some(mut h) = Head::parse(b) else { return if b.len() < SECOND { Err(Stop::Miss(Miss::Cut)) } else { bad(CLUSTERS) } };
        let (at, n) = (b64(b, 8), b32(b, 16));
        if at > 0 && n > 0 {
            h.backing = Some(f.get(at, n.min(1023))?.to_vec());
        }
        if h.version > 1 {
            let mut at = if h.version == 3 { b32(b, 100) as usize } else { SECOND };
            for _ in 0..EXTENSIONS {
                let (kind, n) = (b32(b, at), b32(b, at + 4) as usize);
                let Some(data) = b.get(at + 8..).and_then(|b| b.get(..n)).filter(|_| kind != 0) else { break };
                match kind {
                    0xe279_2aca => h.backing_format = Some(data.to_vec()),
                    0x4441_5441 => h.data_file = Some(data.to_vec()),
                    _ => {}
                }
                at += 8 + n.next_multiple_of(8);
            }
        }
        Ok(h)
    }

    /// Can it be read? Else why not.
    pub fn check(&self) -> Result<(), Stop> {
        if self.incompatible & !KNOWN != 0 {
            return unsupported(FEATURES);
        }
        if !self.fits(self.l1, self.l1_count, self.size) {
            return Err(Stop::Bad(ErrorCode::Malformed, TABLE));
        }
        Ok(())
    }
    /// Can a table of the first level be there, for a disk of so many bytes?
    pub fn fits(&self, l1: u64, count: u64, size: u64) -> bool {
        let covers = 1u128 << (self.cluster_bits + self.l2_bits);
        count * 8 <= LEVEL1 && (self.version == 1 || l1 % (1 << self.cluster_bits) == 0) && u128::from(size) <= covers * u128::from(count) && (l1 >= OLD as u64 || count == 0)
    }

    pub fn encryption(&self) -> Option<&'static str> {
        match self.crypt {
            0 => None,
            1 => Some("aes"),
            2 => Some("luks"),
            _ => Some("unknown"),
        }
    }

    /// Where the last cluster ends that something refers to, if the counts of the references say it.
    pub fn end(&self, f: &File) -> Result<Option<u64>, Miss> {
        let (at, n, bits) = self.counts;
        // One block of counts is for so many clusters.
        let block = 8 << self.cluster_bits;
        let Some(table) = (n > 0).then(|| f.up_to(at, n.min(1 << 20))).transpose()? else { return Ok(None) };
        let Some((i, e)) = table.chunks_exact(8).enumerate().rev().map(|(i, e)| (i as u64, b64(e, 0))).find(|(_, e)| *e != 0) else { return Ok(None) };
        let b = f.up_to(e & PLACE, 1 << self.cluster_bits)?;
        let Some(last) = b.iter().rposition(|x| *x != 0) else { return Ok(None) };
        let count = (last as u64 * 8 + 7) / bits;
        Ok(i.checked_mul(block / bits).and_then(|n| (n + count + 1).checked_mul(1 << self.cluster_bits)))
    }
}

/// A snapshot in the image.
#[derive(Clone, Default, Debug)]
pub struct Snapshot {
    pub l1: u64,
    pub l1_count: u64,
    pub id: Vec<u8>,
    pub name: Vec<u8>,
    pub seconds: u64,
    pub nanoseconds: u64,
    pub state: u64,
    pub size: Option<u64>,
}

/// QEMU takes as many.
const SNAPSHOTS: u64 = 65536;

/// All of them, and what is wrong with the list.
pub fn snapshots(f: &File, h: &Head) -> Result<(Vec<Snapshot>, Option<(ErrorCode, &'static str)>), Miss> {
    let (cut, damaged) = (Some((ErrorCode::Truncated, CUT)), Some((ErrorCode::Malformed, LISTED)));
    let (mut at, count) = h.snapshots;
    let mut out = Vec::new();
    for _ in 0..count.min(SNAPSHOTS) {
        let b = match f.around(at, 40) {
            Err(Miss::Cut) => return Ok((out, cut)),
            b => b?,
        };
        let (id, name, extra) = (b16(b, 12), b16(b, 14), b32(b, 36));
        let mut s = Snapshot { l1: b64(b, 0), l1_count: b32(b, 8), seconds: b32(b, 16), nanoseconds: b32(b, 20), state: b32(b, 32), ..Snapshot::default() };
        if extra > 1024 || s.l1 == 0 && s.l1_count > 0 || id == 0 && name == 0 {
            return Ok((out, damaged));
        }
        let b = match f.around(at + 40, extra + id + name) {
            Err(Miss::Cut) => return Ok((out, cut)),
            b => b?,
        };
        let (more, words) = b.split_at(extra as usize);
        if extra >= 8 {
            s.state = b64(more, 0);
        }
        s.size = (extra >= 16).then(|| b64(more, 8));
        (s.id, s.name) = (words[..id as usize].to_vec(), words[id as usize..].to_vec());
        out.push(s);
        at += (40 + extra + id + name).next_multiple_of(8);
    }
    Ok((out, damaged.filter(|_| count > SNAPSHOTS)))
}
