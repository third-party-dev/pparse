//! The superblock, 1024 bytes into the disk.

use pparse_digest::crc32c;

pub const MAGIC: &[u8] = &[0xe2, 0xe1, 0xf5, 0xe0];
/// Where it is, and how many of its bytes are read.
pub const PLACE: u64 = 1024;
pub const LENGTH: u64 = 144;
/// Without a checksum there is nothing of it but these numbers.
const CHECKED: u64 = 1;
pub const SHARED_IN_METABOX: u64 = 8;
pub const PLAIN_PREFIXES: u64 = 16;

pub const PADDED: u64 = 1;
pub const CONFIGS: u64 = 2;
pub const DEVICES: u64 = 8;
pub const FRAGMENTS: u64 = 0x20;
pub const PREFIXES: u64 = 0x40;
pub const LARGE: u64 = 0x80;
pub const METABOX: u64 = 0x100;
const KNOWN: u64 = 0x1ff;
/// Some bits stand for two things that came at the same time.
pub const FEATURES: [(u64, &str); 9] = [
    (PADDED, "zero-padding"), (CONFIGS, "big-clusters"), (4, "chunks"), (DEVICES, "devices"), (0x10, "tail-packing"), (FRAGMENTS, "fragments"), (PREFIXES, "xattr-prefixes"), (LARGE, "48-bit"), (METABOX, "metabox"),
];
pub const COMPRESSIONS: [&str; 4] = ["lz4", "lzma", "deflate", "zstd"];

pub fn n16(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 2).map_or(0, |b| u64::from(u16::from_le_bytes([b[0], b[1]])))
}
pub fn n32(b: &[u8], at: usize) -> u64 {
    n16(b, at) | n16(b, at + 2) << 16
}
pub fn n64(b: &[u8], at: usize) -> u64 {
    n32(b, at) | n32(b, at + 4) << 32
}

/// `n` up to the next multiple of a power of two.
pub fn up(n: u64, to: u64) -> u64 {
    n.saturating_add(to - 1) & !(to - 1)
}

#[derive(Clone, Default)]
pub struct Sb {
    /// The block size as a power of two.
    pub bits: u64,
    pub compat: u64,
    pub features: u64,
    pub root: u64,
    pub inodes: u64,
    /// The time of all inodes that have none, or that only have the seconds after it.
    pub epoch: u64,
    pub nanoseconds: u64,
    pub built: u64,
    pub blocks: u64,
    /// Blocks where inodes, and attributes that several files share, are counted from.
    pub meta: u64,
    pub shared: u64,
    pub uuid: [u8; 16],
    pub label: [u8; 16],
    /// Bits for [`COMPRESSIONS`], if there are configurations.
    pub compressions: u64,
    pub devices: u64,
    pub slots: u64,
    pub prefixes: u64,
    pub prefix_place: u64,
    pub packed: u64,
    pub metabox: u64,
    /// Where the superblock with its extensions ends.
    pub end: u64,
}

impl Sb {
    /// From its first [`LENGTH`] bytes.
    pub fn parse(b: &[u8]) -> Option<Sb> {
        let (bits, extra) = (u64::from(*b.get(12)?), u64::from(b[13]));
        if !b.starts_with(MAGIC) || !(9..=16).contains(&bits) || b.len() < 128 || b[90] != 0 {
            return None;
        }
        let features = n32(b, 80);
        let far = features & LARGE != 0 && n64(b, 112) != 0;
        let end = 128 + 16 * extra;
        let s = Sb {
            bits, compat: n32(b, 8), features,
            root: if far { n64(b, 112) } else { n16(b, 14) },
            inodes: n64(b, 16), epoch: n64(b, 24), nanoseconds: n32(b, 32), built: n32(b, 108),
            blocks: n32(b, 36) | if far { n16(b, 14) << 32 } else { 0 },
            meta: n32(b, 40), shared: n32(b, 44),
            uuid: b[48..64].try_into().ok()?, label: b[64..80].try_into().ok()?,
            compressions: if features & CONFIGS != 0 { n16(b, 84) } else { 0 },
            devices: if features & DEVICES != 0 { n16(b, 86) } else { 0 },
            slots: n16(b, 88) * 128,
            prefixes: if features & PREFIXES != 0 { b[91].into() } else { 0 }, prefix_place: n32(b, 92) * 4,
            packed: if features & FRAGMENTS != 0 { n64(b, 96) } else { 0 },
            metabox: if features & METABOX != 0 { n64(b, 128) } else { 0 },
            end: PLACE + end,
        };
        (s.blocks > 0 && s.inodes > 0 && s.size() > PLACE && s.nanoseconds < 1_000_000_000).then_some(s)
    }
    pub fn block(&self) -> u64 {
        1 << self.bits
    }
    pub fn size(&self) -> u64 {
        self.blocks.saturating_mul(self.block())
    }
    pub fn has(&self, feature: u64) -> bool {
        self.features & feature != 0
    }
    pub fn unknown(&self) -> u64 {
        self.features & !KNOWN
    }
    /// How many bytes from its beginning the checksum is about, if there is one.
    pub fn checked(&self) -> Option<u64> {
        let block = self.block();
        (self.compat & CHECKED != 0).then_some(if block > PLACE { block - PLACE } else { block })
    }
}

/// `b` is what [`Sb::checked`] says.
pub fn right(b: &[u8]) -> bool {
    b.len() > 8 && u64::from(!crc32c(&[&b[..4], &[0; 4], &b[8..]].concat())) == n32(b, 4)
}
