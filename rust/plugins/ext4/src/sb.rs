//! The superblock, the descriptors of the groups, and what is computed from them.

use alloc::string::String;
use alloc::vec::Vec;
use pparse_digest::Crc32c;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::journal::Over;

pub const MARK: &[u8] = &[0x53, 0xef];
/// Where the superblock is, and its length.
pub const AT: u64 = 1024;
pub const LENGTH: u64 = 1024;

const RECOVER: u32 = 0x4;
const JOURNAL_DEV: u32 = 0x8;
const META_BG: u32 = 0x10;
const BITS64: u32 = 0x80;
const CSUM_SEED: u32 = 0x2000;
/// What is read: filetype, recover, meta_bg, extents, 64bit, mmp, flex_bg, ea_inode, csum_seed, largedir, inline_data, encrypt, casefold.
const KNOWN: u32 = 0x3e7d6;
const SPARSE_SUPER: u32 = 0x1;
const GDT_CSUM: u32 = 0x10;
const BIGALLOC: u32 = 0x200;
const METADATA_CSUM: u32 = 0x400;
const SHARED_BLOCKS: u32 = 0x4000;
const SPARSE_SUPER2: u32 = 0x200;

const COMPAT_NAMES: &[(u32, &str)] = &[(0x1, "dir_prealloc"), (0x4, "has_journal"), (0x8, "ext_attr"), (0x10, "resize_inode"), (0x20, "dir_index"), (0x200, "sparse_super2"), (0x400, "fast_commit"), (0x800, "stable_inodes"), (0x1000, "orphan_file")];
const INCOMPAT_NAMES: &[(u32, &str)] = &[
    (0x1, "compression"), (0x2, "filetype"), (0x4, "needs_recovery"), (0x8, "journal_dev"), (0x10, "meta_bg"), (0x40, "extent"), (0x80, "64bit"), (0x100, "mmp"), (0x200, "flex_bg"), (0x400, "ea_inode"), (0x1000, "dirdata"),
    (0x2000, "metadata_csum_seed"), (0x4000, "large_dir"), (0x8000, "inline_data"), (0x10000, "encrypt"), (0x20000, "casefold"),
];
const RO_NAMES: &[(u32, &str)] = &[
    (0x1, "sparse_super"), (0x2, "large_file"), (0x8, "huge_file"), (0x10, "uninit_bg"), (0x20, "dir_nlink"), (0x40, "extra_isize"), (0x100, "quota"), (0x200, "bigalloc"), (0x400, "metadata_csum"), (0x1000, "read-only"), (0x2000, "project"),
    (0x4000, "shared_blocks"), (0x8000, "verity"), (0x10000, "orphan_present"),
];

pub fn n16(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 2).map_or(0, |b| u64::from(u16::from_le_bytes([b[0], b[1]])))
}

pub fn n32(b: &[u8], at: usize) -> u64 {
    n16(b, at) | n16(b, at + 2) << 16
}

/// CRC-32C as this file system uses it: with a start of its own, and not turned over at the end.
pub fn crc(seed: u32, parts: &[&[u8]]) -> u32 {
    let mut c = Crc32c::from_value(!seed);
    parts.iter().for_each(|p| c.update(p));
    !c.value()
}

fn crc16(parts: &[&[u8]]) -> u16 {
    parts.iter().flat_map(|p| p.iter()).fold(0xffff, |c, b| (0..8).fold(c ^ u16::from(*b), |c, _| if c & 1 != 0 { c >> 1 ^ 0xa001 } else { c >> 1 }))
}

/// The bytes that count.
#[derive(Clone, Default, Debug)]
pub struct Sb {
    pub raw: Vec<u8>,
    /// Bytes of a block.
    pub block: u64,
    pub blocks: u64,
    /// The block in which this superblock is; the descriptors follow it.
    pub home: u64,
    pub seed: u32,
    /// Blocks whose newer copy is in the journal.
    pub over: Over,
}

/// The descriptor of a group.
pub struct Group {
    pub block_bitmap: u64,
    pub inode_bitmap: u64,
    pub inode_table: u64,
    /// Nobody ever wrote the bitmap of its blocks.
    pub no_bitmap: bool,
    /// How many inodes at the end of its table were never used.
    pub unused: u64,
    pub right: bool,
}

impl Sb {
    /// `None` if the numbers don't fit together. `home`: the block in which it was found.
    pub fn parse(b: &[u8], home: u64) -> Option<Sb> {
        if b.len() < LENGTH as usize || b[0x38..0x3a] != *MARK || n32(b, 0x18) > 6 || n32(b, 0x4c) > 1 {
            return None;
        }
        let block = 1024 << n32(b, 0x18);
        let mut s = Sb { raw: b.to_vec(), block, blocks: n32(b, 4), home, seed: 0, over: Over::default() };
        if s.incompat() & BITS64 != 0 {
            s.blocks |= n32(b, 0x150) << 32;
        }
        s.seed = if s.incompat() & CSUM_SEED != 0 { n32(b, 0x270) as u32 } else { crc(!0, &[&b[0x68..0x78]]) };
        if s.incompat() & JOURNAL_DEV != 0 {
            return Some(s);
        }
        let (first, per, inodes, clusters) = (s.first(), s.per_group(), s.inodes_per_group(), n32(b, 0x1c));
        let size = s.inode_size();
        let right = first <= 1 && (first == 0 || block == 1024) && s.blocks > first && s.blocks <= 1 << 48 && per > 0 && per % 8 == 0 && inodes > 0 && inodes % 8 == 0 && inodes <= block * 8
            && size.is_power_of_two() && (128..=block).contains(&size) && clusters <= 20
            && s.cluster_ratio() * block * 8 >= per && s.descriptor().is_power_of_two() && (32..=1024).contains(&s.descriptor());
        (right && s.groups() * inodes == s.inodes()).then_some(s)
    }

    pub fn compat(&self) -> u32 {
        n32(&self.raw, 0x5c) as u32
    }
    pub fn incompat(&self) -> u32 {
        n32(&self.raw, 0x60) as u32
    }
    pub fn read_only(&self) -> u32 {
        n32(&self.raw, 0x64) as u32
    }
    pub fn first(&self) -> u64 {
        n32(&self.raw, 0x14)
    }
    pub fn per_group(&self) -> u64 {
        n32(&self.raw, 0x20)
    }
    pub fn inodes_per_group(&self) -> u64 {
        n32(&self.raw, 0x28)
    }
    pub fn inodes(&self) -> u64 {
        n32(&self.raw, 0)
    }
    /// Blocks for each bit of a bitmap.
    pub fn cluster_ratio(&self) -> u64 {
        if self.read_only() & BIGALLOC != 0 { 1 << n32(&self.raw, 0x1c).saturating_sub(n32(&self.raw, 0x18)).min(20) } else { 1 }
    }
    pub fn inode_size(&self) -> u64 {
        if n32(&self.raw, 0x4c) == 0 { 128 } else { n16(&self.raw, 0x58) }
    }
    pub fn descriptor(&self) -> u64 {
        if self.incompat() & BITS64 != 0 { n16(&self.raw, 0xfe) } else { 32 }
    }
    pub fn groups(&self) -> u64 {
        (self.blocks - self.first()).div_ceil(self.per_group())
    }
    /// The number that a copy has of its group.
    pub fn group(&self) -> u64 {
        n16(&self.raw, 0x5a)
    }
    pub fn size(&self) -> u64 {
        self.blocks.saturating_mul(self.block)
    }
    pub fn has_types(&self) -> bool {
        self.incompat() & 2 != 0
    }
    pub fn checksums(&self) -> bool {
        self.read_only() & METADATA_CSUM != 0
    }
    /// Several files may have the same blocks, as in Android's images.
    pub fn shares(&self) -> bool {
        self.read_only() & SHARED_BLOCKS != 0
    }
    pub fn right(&self) -> bool {
        !self.checksums() || u64::from(crc(!0, &[&self.raw[..0x3fc]])) == n32(&self.raw, 0x3fc)
    }
    pub fn clean(&self) -> bool {
        n16(&self.raw, 0x3a) & 3 == 1 && self.incompat() & RECOVER == 0
    }
    pub fn has_journal(&self) -> bool {
        self.compat() & 4 != 0
    }
    pub fn needs_recovery(&self) -> bool {
        self.incompat() & RECOVER != 0
    }
    pub fn is_journal(&self) -> bool {
        self.incompat() & JOURNAL_DEV != 0
    }
    /// As blkid decides it: by what only ext4 has, then by the journal.
    pub fn variant(&self) -> &'static str {
        if self.is_journal() {
            "journal"
        } else if self.incompat() & !0x16 != 0 || self.read_only() & !7 != 0 {
            "ext4"
        } else if self.compat() & 4 != 0 {
            "ext3"
        } else {
            "ext2"
        }
    }

    pub fn features(&self) -> Vec<Vec<u8>> {
        [(self.compat(), COMPAT_NAMES, "compat"), (self.incompat(), INCOMPAT_NAMES, "incompat"), (self.read_only(), RO_NAMES, "ro_compat")].into_iter().flat_map(|(bits, names, set)| words(bits, names, set)).collect()
    }
    /// Those without which nobody can read the file system.
    pub fn unknown(&self) -> Vec<Vec<u8>> {
        words(self.incompat() & !KNOWN, INCOMPAT_NAMES, "incompat")
    }

    pub fn group_at(&self, g: u64) -> u64 {
        self.first() + g * self.per_group()
    }
    /// Has the group a copy of the superblock and of the descriptors?
    pub fn has_copy(&self, g: u64) -> bool {
        let power = |of: u64| {
            let mut n = of;
            while n < g {
                n *= of;
            }
            n == g
        };
        if self.compat() & SPARSE_SUPER2 != 0 {
            return g == 0 || g == n32(&self.raw, 0x24c) || g == n32(&self.raw, 0x250);
        }
        self.read_only() & SPARSE_SUPER == 0 || g <= 1 || power(3) || power(5) || power(7)
    }
    /// How many descriptors a block has.
    fn per_block(&self) -> u64 {
        self.block / self.descriptor()
    }
    /// The first group whose descriptors lie in their own part of the disk.
    fn first_meta(&self) -> u64 {
        if self.incompat() & META_BG != 0 { n32(&self.raw, 0x104) * self.per_block() } else { u64::MAX }
    }
    /// The blocks at the start of a group that have copies: superblock, descriptors, and room for more of them.
    pub fn copies(&self, g: u64) -> u64 {
        let own = u64::from(self.has_copy(g));
        if g < self.first_meta() {
            let all = self.groups().min(self.first_meta()).div_ceil(self.per_block());
            return own * (1 + all + n16(&self.raw, 0xce));
        }
        let at = g % self.per_block();
        own + u64::from(at <= 1 || at == self.per_block() - 1)
    }
    fn descriptor_at(&self, g: u64) -> u64 {
        let (block, at) = (g / self.per_block(), g % self.per_block() * self.descriptor());
        if g < self.first_meta() {
            return (self.home + 1 + block) * self.block + at;
        }
        let first = block * self.per_block();
        (self.group_at(first) + u64::from(self.has_copy(first))) * self.block + at
    }
    pub fn read_group(&self, f: &File, g: u64) -> Result<Group, Miss> {
        let size = self.descriptor();
        let b = f.around(self.over.at(self.descriptor_at(g), self.block), size)?;
        let high = |at| if size >= 64 { n32(b, at) << 32 } else { 0 };
        let number = (g as u32).to_le_bytes();
        let right = if self.checksums() {
            crc(self.seed, &[&number, &b[..0x1e], &[0, 0], &b[0x20..]]) & 0xffff == n16(b, 0x1e) as u32
        } else if self.read_only() & GDT_CSUM != 0 {
            crc16(&[&self.raw[0x68..0x78], &number, &b[..0x1e], &b[0x20..]]) == n16(b, 0x1e) as u16
        } else {
            true
        };
        let unused = if n16(b, 0x12) & 1 != 0 { self.inodes_per_group() } else { n16(b, 0x1c) | if size >= 64 { n16(b, 0x32) << 16 } else { 0 } };
        let marks = self.checksums() || self.read_only() & GDT_CSUM != 0;
        Ok(Group { block_bitmap: n32(b, 0) | high(0x20), inode_bitmap: n32(b, 4) | high(0x24), inode_table: n32(b, 8) | high(0x28), no_bitmap: marks && n16(b, 0x12) & 2 != 0, unused: if marks { unused.min(self.inodes_per_group()) } else { 0 }, right })
    }
    /// Does the bitmap say that nobody uses these blocks?
    pub fn is_free(&self, f: &File, first: u64, count: u64) -> Result<bool, Miss> {
        let mut at = first;
        while at < first + count {
            let (g, i) = ((at - self.first()) / self.per_group(), (at - self.first()) % self.per_group());
            let d = self.read_group(f, g)?;
            let n = (first + count - at).min(self.per_group() - i);
            if !d.no_bitmap {
                let (from, to) = (i / self.cluster_ratio(), (i + n - 1) / self.cluster_ratio());
                let b = f.around(self.over.at(d.block_bitmap * self.block, self.block) + from / 8, to / 8 - from / 8 + 1)?;
                if (from..=to).any(|x| b[(x / 8 - from / 8) as usize] >> (x % 8) & 1 == 1) {
                    return Ok(false);
                }
            }
            at += n;
        }
        Ok(true)
    }
    /// The blocks of the table of inodes of a group.
    pub fn table(&self) -> u64 {
        (self.inodes_per_group() * self.inode_size()).div_ceil(self.block)
    }
}

fn words(bits: u32, names: &[(u32, &str)], set: &str) -> Vec<Vec<u8>> {
    let one = |b: &u32| match names.iter().find(|(n, _)| n == b) {
        Some((_, w)) => String::from(*w),
        None => alloc::format!("{set}-{b:#x}"),
    };
    (0..32).map(|i| 1u32 << i).filter(|b| bits & b != 0).map(|b| one(&b).into_bytes()).collect()
}
