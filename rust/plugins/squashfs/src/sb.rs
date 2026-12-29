//! The superblock, and the one of older versions.

pub const MAGIC: &[u8] = b"hsqs";
/// Written by a computer with the other byte order; only versions before 4 have that.
pub const SWAPPED: &[u8] = b"sqsh";
pub const LENGTH: u64 = 96;
/// The end of the superblock of version 3, and where its size is.
const LENGTH_3: usize = 119;
const SIZE_3: usize = 63;
/// A table that isn't there.
pub const NONE: u64 = u64::MAX;
/// The words for the compressions, from 1 on.
pub const COMPRESSIONS: [&str; 6] = ["gzip", "lzma", "lzo", "xz", "lz4", "zstd"];

pub fn n16(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 2).map_or(0, |b| u64::from(u16::from_le_bytes([b[0], b[1]])))
}
pub fn n32(b: &[u8], at: usize) -> u64 {
    n16(b, at) | n16(b, at + 2) << 16
}
pub fn n64(b: &[u8], at: usize) -> u64 {
    n32(b, at) | n32(b, at + 4) << 32
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Sb {
    pub inodes: u64,
    pub time: u64,
    pub block: u64,
    pub fragments: u64,
    /// From 1 on, as on the disk.
    pub compression: u64,
    pub flags: u64,
    pub ids: u64,
    /// Block and offset in it.
    pub root: u64,
    pub size: u64,
    pub id_table: u64,
    pub xattr_table: u64,
    pub inode_table: u64,
    pub dir_table: u64,
    pub fragment_table: u64,
}

/// A version that is not read.
#[derive(Debug, PartialEq)]
pub struct Old {
    pub major: u64,
    pub minor: u64,
    pub size: u64,
    pub big: bool,
}

impl Sb {
    /// Version 4.0, if everything in it can be.
    pub fn parse(b: &[u8]) -> Option<Sb> {
        if b.len() < LENGTH as usize || !b.starts_with(MAGIC) || n16(b, 28) != 4 || n16(b, 30) != 0 {
            return None;
        }
        let s = Sb {
            inodes: n32(b, 4),
            time: n32(b, 8),
            block: n32(b, 12),
            fragments: n32(b, 16),
            compression: n16(b, 20),
            flags: n16(b, 24),
            ids: n16(b, 26),
            root: n64(b, 32),
            size: n64(b, 40),
            id_table: n64(b, 48),
            xattr_table: n64(b, 56),
            inode_table: n64(b, 64),
            dir_table: n64(b, 72),
            fragment_table: n64(b, 80),
        };
        let log = n16(b, 22);
        let right = (12..=20).contains(&log)
            && s.block == 1 << log
            && s.compression != 0
            && s.inodes != 0
            && (LENGTH..s.dir_table).contains(&s.inode_table)
            && s.dir_table < s.id_table
            && s.id_table < s.size
            && s.size < 1 << 62
            && (s.fragment_table == NONE || (s.dir_table..s.size).contains(&s.fragment_table))
            && (s.xattr_table == NONE || (s.dir_table..s.size).contains(&s.xattr_table));
        right.then_some(s)
    }
    pub fn known(&self) -> bool {
        self.compression as usize <= COMPRESSIONS.len()
    }
}

impl Old {
    pub fn parse(b: &[u8]) -> Option<Old> {
        let big = b.starts_with(SWAPPED);
        if b.len() < LENGTH_3 || !big && !b.starts_with(MAGIC) {
            return None;
        }
        let number = |at: usize, n: usize| b[at..at + n].iter().enumerate().fold(0u64, |a, (i, x)| a | u64::from(*x) << (8 * if big { n - 1 - i } else { i }));
        let (major, minor, log) = (number(28, 2), number(30, 2), number(34, 2));
        let size = if major == 3 { number(SIZE_3, 8) } else { number(8, 4) };
        ((1..=3).contains(&major) && minor <= 1 && (12..=20).contains(&log) && number(4, 4) != 0 && (LENGTH_3 as u64..1 << 62).contains(&size)).then_some(Old { major, minor, size, big })
    }
}

/// The head of a block of a table: how many bytes follow, and whether they are packed.
pub fn head(b: &[u8]) -> (u64, bool) {
    let n = n16(b, 0);
    (if n & 0x7fff == 0 { 0x8000 } else { n & 0x7fff }, n & 0x8000 == 0)
}
