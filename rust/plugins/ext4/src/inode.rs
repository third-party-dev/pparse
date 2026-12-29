//! An inode: everything about a file but its name.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::Piece;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::sb::{Sb, crc, n16, n32};
use crate::xattr::MAGIC;

const ENCRYPTED: u64 = 0x800;
const EXTENTS: u64 = 0x80000;
const VERITY: u64 = 0x10_0000;
const INLINE: u64 = 0x1000_0000;
/// The place of the block numbers, and how many bytes they are.
const BLOCKS: usize = 0x28;
const INSIDE: u64 = 60;

pub struct Inode<'a> {
    pub number: u64,
    pub b: &'a [u8],
    /// Where it is on the disk.
    pub at: u64,
}

impl<'a> Inode<'a> {
    /// `None` if there is no such number.
    pub fn read(f: &'a File, sb: &Sb, number: u64) -> Result<Option<Inode<'a>>, Miss> {
        if number == 0 || number > sb.inodes() {
            return Ok(None);
        }
        let g = sb.read_group(f, (number - 1) / sb.inodes_per_group())?;
        let at = g.inode_table.saturating_mul(sb.block).saturating_add((number - 1) % sb.inodes_per_group() * sb.inode_size());
        let at = sb.over.at(at, sb.block);
        Ok(Some(Inode { number, b: f.around(at, sb.inode_size())?, at }))
    }
    pub fn mode(&self) -> u64 {
        n16(self.b, 0)
    }
    pub fn flags(&self) -> u64 {
        n32(self.b, 0x20)
    }
    pub fn links(&self) -> u64 {
        n16(self.b, 0x1a)
    }
    pub fn size(&self) -> u64 {
        n32(self.b, 4) | n32(self.b, 0x6c) << 32
    }
    pub fn is(&self, kind: u64) -> bool {
        self.mode() >> 12 == kind
    }
    pub fn is_dir(&self) -> bool {
        self.is(4)
    }
    pub fn is_file(&self) -> bool {
        self.is(8)
    }
    pub fn is_link(&self) -> bool {
        self.is(10)
    }
    pub fn typeflag(&self) -> &'static str {
        match self.mode() >> 12 {
            1 => "fifo",
            2 => "chardev",
            4 => "directory",
            6 => "blockdev",
            8 => "regular",
            10 => "symlink",
            12 => "socket",
            _ => "other",
        }
    }
    pub fn encrypted(&self) -> bool {
        self.flags() & ENCRYPTED != 0
    }
    pub fn has_extents(&self) -> bool {
        self.flags() & EXTENTS != 0
    }
    pub fn is_inline(&self) -> bool {
        self.flags() & INLINE != 0
    }
    pub fn map_at(&self) -> u64 {
        self.at + BLOCKS as u64
    }
    /// How many bytes behind the first 128 have a meaning.
    fn extra(&self) -> usize {
        if self.b.len() > 128 { (n16(self.b, 0x80) as usize).min(self.b.len() - 128) } else { 0 }
    }
    /// Where the attributes behind it begin.
    pub fn body(&self) -> usize {
        128 + self.extra()
    }
    /// The block with more attributes, or 0.
    pub fn attribute_block(&self, sb: &Sb) -> u64 {
        n32(self.b, 0x68) | if sb.descriptor() >= 64 { n16(self.b, 0x76) << 32 } else { 0 }
    }
    /// When it was deleted, or for a file that was still open then the next one of these.
    pub fn deleted(&self) -> u64 {
        n32(self.b, 0x14)
    }
    /// The seed for the checksums of everything that belongs to the file.
    pub fn seed(&self, sb: &Sb) -> u32 {
        crc(sb.seed, &[&(self.number as u32).to_le_bytes(), &self.b[0x64..0x68]])
    }
    pub fn right(&self, sb: &Sb) -> bool {
        if !sb.checksums() {
            return true;
        }
        let high = self.extra() >= 4;
        let mut b = self.b.to_vec();
        b[0x7c..0x7e].fill(0);
        if high {
            b[0x82..0x84].fill(0);
        }
        let (want, sum) = (n16(self.b, 0x7c) | if high { n16(self.b, 0x82) << 16 } else { 0 }, u64::from(crc(self.seed(sb), &[&b])));
        want == if high { sum } else { sum & 0xffff }
    }

    /// The bytes of a small file: 60 in the place of the block numbers, and the rest in an attribute behind the inode.
    pub fn inside(&self) -> Vec<Piece> {
        let mut out = vec![Piece::Disk(self.map_at(), INSIDE)];
        out.extend(self.inline_rest().map(|(at, n)| Piece::Disk(self.at + at as u64, n as u64)));
        out
    }
    /// Where the attribute `system.data` is in the inode, and its length.
    fn inline_rest(&self) -> Option<(usize, usize)> {
        let start = self.body();
        if n32(self.b, start) != MAGIC {
            return None;
        }
        let first = start + 4;
        let mut at = first;
        while self.b.len() >= at + 16 && n32(self.b, at) != 0 {
            let name = usize::from(self.b[at]);
            if self.b[at + 1] == 7 && self.b.get(at + 16..at + 16 + name) == Some(b"data") && n32(self.b, at + 4) == 0 {
                let (from, n) = (first + n16(self.b, at + 2) as usize, n32(self.b, at + 8) as usize);
                return (n > 0 && from.checked_add(n)? <= self.b.len()).then_some((from, n));
            }
            at += (16 + name + 3) & !3;
        }
        None
    }
    /// The target of a symbolic link, if it is in the inode.
    pub fn short_link(&self) -> Option<Vec<u8>> {
        if self.is_inline() {
            let mut out = self.b[BLOCKS..BLOCKS + INSIDE as usize].to_vec();
            out.extend(self.inline_rest().map(|(at, n)| &self.b[at..at + n]).unwrap_or(&[]));
            out.truncate(self.size().try_into().ok()?);
            return Some(out);
        }
        (!self.has_extents() && self.size() < INSIDE).then(|| self.b[BLOCKS..BLOCKS + self.size() as usize].to_vec())
    }

    pub fn value(&self, path: Vec<u8>) -> Fields {
        let b = self.b;
        let mut v = vec![("name", Say::Text(path))];
        if self.is_file() {
            v.push(("size", Say::Int(self.size())));
        }
        v.extend([("mode", self.mode() & 0o7777), ("uid", n16(b, 2) | n16(b, 0x78) << 16), ("gid", n16(b, 0x18) | n16(b, 0x7a) << 16)].map(|(k, n)| (k, Say::Int(n))));
        let extra = self.extra();
        for (key, rest, at, more) in [("mtime", "mtime_ns", 0x10, 0x88), ("atime", "atime_ns", 8, 0x8c), ("ctime", "ctime_ns", 0xc, 0x84), ("crtime", "crtime_ns", 0x90, 0x94)] {
            if at > 128 && extra < at + 4 - 128 {
                continue;
            }
            let x = if extra >= more + 4 - 128 { n32(b, more) } else { 0 };
            // Two bits more for the seconds, and 30 for the nanoseconds.
            v.push((key, Say::Num(i128::from(n32(b, at) as u32 as i32) + i128::from(x & 3) * (1 << 32))));
            if x >> 2 != 0 {
                v.push((rest, Say::Int(x >> 2)));
            }
        }
        v.extend([("typeflag", Say::Word(self.typeflag())), ("inode", Say::Int(self.number))]);
        if self.is(2) || self.is(6) {
            let (old, new) = (n32(b, BLOCKS), n32(b, BLOCKS + 4));
            v.push(("rdev", Say::Ints(if old != 0 { vec![old >> 8 & 0xff, old & 0xff] } else { vec![new >> 8 & 0xfff, new & 0xff | new >> 12 & 0xfff00] })));
        }
        if self.encrypted() {
            v.push(("encrypted", Say::Yes));
        }
        if self.flags() & VERITY != 0 {
            v.push(("verity", Say::Yes));
        }
        v
    }
}
