//! The nodes that everything on the chip is made of. All numbers are little-endian.

use alloc::vec::Vec;
use pparse_digest::crc32;

pub const MARK: &[u8] = b"\x31\x18\x10\x06";
/// What each node begins with.
pub const HEAD: u64 = 24;
/// What is before the bytes of a file, and before those of an inode.
pub const DATA: u64 = 48;
pub const INODE: u64 = 160;
/// The bytes of one node of data.
pub const BLOCK: u64 = 4096;
/// Kinds of nodes.
pub const INO: u8 = 0;
pub const DAT: u8 = 1;
pub const DENT: u8 = 2;
pub const XENT: u8 = 3;
pub const TRUN: u8 = 4;
const PAD: u8 = 5;
pub const SB: u8 = 6;
pub const MASTER: u8 = 7;
pub const REF: u8 = 8;
pub const INDEX: u8 = 9;
pub const START: u8 = 10;

pub fn n16(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 2).map_or(0, |b| u64::from(u16::from_le_bytes([b[0], b[1]])))
}
pub fn n32(b: &[u8], at: usize) -> u64 {
    n16(b, at) | n16(b, at + 2) << 16
}
pub fn n64(b: &[u8], at: usize) -> u64 {
    n32(b, at) | n32(b, at + 4) << 32
}

/// A key: the inode, then what of it (3 bits), then the number of the block or a hash of the name. Keys are in this order in the index.
pub fn key(inode: u64, kind: u8, rest: u64) -> u64 {
    inode << 32 | u64::from(kind) << 29 | rest
}
/// The key of a node, or of a branch.
pub fn key_at(b: &[u8], at: usize) -> u64 {
    n32(b, at) << 32 | n32(b, at + 4)
}
pub const REST: u64 = (1 << 29) - 1;

/// The length and the kind of the node that begins here, if its header can be one.
pub fn header(b: &[u8]) -> Option<(u64, u8)> {
    (b.len() >= HEAD as usize && b.starts_with(MARK)).then(|| (n32(b, 16), b[20])).filter(|(n, _)| *n >= HEAD)
}

/// All of a node, with a right checksum.
pub fn right(b: &[u8], kind: u8) -> bool {
    header(b).is_some_and(|(n, k)| n == b.len() as u64 && k == kind) && u64::from(!crc32(&b[8..])) == n32(b, 4)
}

/// The superblock.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Sb {
    pub flags: u64,
    pub unit: u64,
    /// The size of an erase block, and how many there are.
    pub erase: u64,
    pub count: u64,
    pub log: u64,
    pub version: u64,
    pub compression: u64,
    pub uuid: Vec<u8>,
}

impl Sb {
    pub const LENGTH: u64 = 4096;
    pub fn parse(b: &[u8]) -> Option<Sb> {
        let s = Sb { flags: n32(b, 28), unit: n32(b, 32), erase: n32(b, 36), count: n32(b, 40), log: n32(b, 56), version: n32(b, 80), compression: n16(b, 84), uuid: b.get(108..124)?.to_vec() };
        let sizes = s.unit.is_power_of_two() && (8..=1 << 17).contains(&s.unit) && (4096..=1 << 24).contains(&s.erase) && s.erase % 8 == 0;
        (header(b) == Some((Self::LENGTH, SB)) && sizes && s.count >= 3 && s.log < s.count).then_some(s)
    }
    pub fn size(&self) -> u64 {
        self.count * self.erase
    }
}

/// A node that says something about a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    pub order: u64,
    pub key: u64,
    pub at: u64,
    pub length: u64,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// How many names it has.
    Inode(u64),
    /// How many bytes.
    Data(u64),
    /// Also an attribute. Without an inode, it takes the name away.
    Name(Vec<u8>, u64),
    /// Cut to this size.
    Cut(u64),
}

impl Rec {
    /// From the start of a node. Of data, only the header is needed.
    pub fn parse(b: &[u8], at: u64) -> Option<Rec> {
        let (length, kind) = header(b)?;
        let what = match kind {
            INO if length >= INODE && b.len() >= INODE as usize => What::Inode(n32(b, 92)),
            DAT if length >= DATA && b.len() >= DATA as usize => What::Data(n32(b, 40)),
            DENT | XENT if length > 56 && b.len() as u64 >= length => What::Name(b.get(56..56 + n16(b, 50) as usize)?.to_vec(), n64(b, 40)),
            TRUN if length >= 56 && b.len() >= 56 => What::Cut(n64(b, 48)),
            _ => return None,
        };
        let key = if kind == TRUN { n32(b, 24) << 32 } else { key_at(b, 24) };
        Some(Rec { order: n64(b, 8), key, at, length, what })
    }
}

/// The nodes of an erase block that begins at `at` on the disk, up to where nothing is or something is damaged. False if it was damage.
pub fn nodes(b: &[u8], at: u64, mut take: impl FnMut(u8, &[u8], u64)) -> bool {
    let mut i = 0;
    while let Some(rest) = b.get(i..).filter(|r| r.len() >= 8) {
        if rest.iter().take(8).all(|x| *x == 0xff) {
            return rest.iter().take(4096).all(|x| *x == 0xff);
        }
        // Less than a node is filled up with these.
        if rest.starts_with(&[0xce; 4]) {
            i += 8;
            continue;
        }
        let Some((length, kind)) = header(rest) else { return false };
        let Some(node) = rest.get(..length as usize).filter(|n| right(n, kind)) else { return false };
        take(kind, node, at + i as u64);
        i += (length as usize + 7) & !7;
        if kind == PAD {
            i = i.saturating_add(n32(node, 24) as usize);
        }
    }
    true
}
