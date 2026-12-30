//! An inode: everything about a file but where its bytes are.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::Piece;

use crate::sb::{Sb, crc, n16, n32, n64};

const COMPRESSED: u64 = 0x4;
const VERITY: u64 = 0x40;
const DEVICE: u64 = 0x8000_0000;
const ENCRYPTED: u64 = 0x4;
const KEEP_SIZE: u64 = 0x10;
const INLINE_XATTR: u64 = 0x1;
const INLINE_DATA: u64 = 0x2;
const INLINE_DENTRY: u64 = 0x4;
const EXTRA: u64 = 0x20;
/// Where the addresses of the blocks begin. What newer versions added is in front of them, in their place.
pub const ADDRESSES: usize = 360;
const XATTR_MAGIC: u64 = 0xf2f5_2011;
/// Longer values are only given with their length.
const LONGEST: usize = 4096;
/// Bytes of a name in a directory: its entry, and one of the slots for its text.
const ENTRY: usize = 11;
const SLOT: usize = 8;

pub struct Inode<'a> {
    pub number: u64,
    pub b: &'a [u8],
    /// Where it is on the disk.
    pub at: u64,
}

/// What stands at the end of a node.
pub struct Footer {
    pub number: u64,
    pub inode: u64,
    pub flag: u64,
    pub version: u64,
    pub next: u64,
}

pub fn footer(b: &[u8]) -> Footer {
    let at = b.len().saturating_sub(24);
    Footer { number: n32(b, at), inode: n32(b, at + 4), flag: n32(b, at + 8), version: n64(b, at + 12), next: n32(b, at + 20) }
}

/// How the bytes of a compressed file are made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Compression {
    pub algorithm: u64,
    /// Blocks of a cluster, as a logarithm.
    pub cluster: u64,
}

impl<'a> Inode<'a> {
    /// `None` if this block is not that inode.
    pub fn new(b: &'a [u8], at: u64, number: u64) -> Option<Inode<'a>> {
        let f = footer(b);
        (f.number == number && f.inode == number && f.flag >> 3 == 0 && n16(b, 0) != 0).then_some(Inode { number, b, at })
    }
    pub fn mode(&self) -> u64 {
        n16(self.b, 0)
    }
    pub fn is(&self, kind: u64) -> bool {
        self.mode() >> 12 == kind
    }
    pub fn links(&self) -> u64 {
        n32(self.b, 12)
    }
    pub fn size(&self) -> u64 {
        n64(self.b, 16)
    }
    fn advice(&self) -> u64 {
        self.b[2].into()
    }
    fn inline(&self) -> u64 {
        self.b[3].into()
    }
    fn flags(&self) -> u64 {
        n32(self.b, 80)
    }
    pub fn encrypted(&self) -> bool {
        self.advice() & ENCRYPTED != 0
    }
    /// The size counts, even if there are blocks behind it.
    pub fn keeps_size(&self) -> bool {
        self.advice() & KEEP_SIZE != 0
    }
    pub fn attribute_node(&self) -> u64 {
        n32(self.b, 76)
    }
    pub fn parent(&self) -> u64 {
        n32(self.b, 84)
    }
    /// The last name that it got, for finding it again after a crash.
    pub fn name(&self) -> &[u8] {
        &self.b[92..92 + (n32(self.b, 88) as usize).min(255)]
    }
    pub fn is_inline(&self) -> bool {
        self.inline() & if self.is(4) { INLINE_DENTRY } else { INLINE_DATA } != 0
    }
    /// How many bytes were added in front of the addresses.
    pub fn extra(&self) -> u64 {
        if self.inline() & EXTRA != 0 { n16(self.b, 360) & !3 } else { 0 }
    }
    fn has(&self, end: u64) -> bool {
        self.extra() >= end
    }
    /// How many addresses the attributes take away from the end.
    fn attributes(&self, sb: &Sb) -> u64 {
        if sb.flexible() {
            if self.has(4) { n16(self.b, 362) } else { 0 }
        } else if self.inline() & (INLINE_XATTR | INLINE_DENTRY) != 0 {
            50
        } else {
            0
        }
    }
    pub fn compression(&self, sb: &Sb) -> Option<Compression> {
        (self.is(8) && sb.compresses() && self.flags() & COMPRESSED != 0 && self.has(36)).then(|| Compression { algorithm: self.b[392].into(), cluster: self.b[393].into() })
    }
    /// How many blocks it leads to itself, without the nodes.
    pub fn blocks(&self, sb: &Sb) -> u64 {
        sb.per_inode().saturating_sub(self.extra() / 4 + self.attributes(sb))
    }
    /// The nodes with more blocks: two with addresses, two with nodes of that kind, and one with nodes of these.
    pub fn nodes(&self) -> [u64; 5] {
        core::array::from_fn(|i| n32(self.b, self.b.len() - 44 + 4 * i))
    }
    /// Where the bytes of a small file are, or the names of a small directory, and how many fit in.
    pub fn inside(&self, sb: &Sb) -> (usize, usize) {
        (ADDRESSES + self.extra() as usize + 4, (self.blocks(sb) as usize * 4).saturating_sub(4))
    }
    /// The part of another device that this file is.
    pub fn device(&self, sb: &Sb) -> Option<Piece> {
        (self.is(8) && self.flags() & DEVICE != 0).then(|| Piece::Disk(n32(self.b, 352) << sb.bits, n32(self.b, 356) << sb.bits))
    }
    pub fn right(&self, sb: &Sb) -> bool {
        if !sb.sums() || !self.has(12) {
            return true;
        }
        let seed = crc(sb.seed(), &[&(self.number as u32).to_le_bytes(), &self.b[68..72]]);
        u64::from(crc(seed, &[&self.b[..368], &[0; 4], &self.b[372..]])) == n32(self.b, 368)
    }

    pub fn value(&self, path: Vec<u8>, size: u64) -> Fields {
        let b = self.b;
        let mut v = vec![("name", Say::Text(path))];
        if self.is(8) {
            v.push(("size", Say::Int(size)));
        }
        v.extend([("mode", self.mode() & 0o7777), ("uid", n32(b, 4)), ("gid", n32(b, 8))].map(|(k, n)| (k, Say::Int(n))));
        for (key, rest, at, more) in [("mtime", "mtime_ns", 48, 64), ("atime", "atime_ns", 32, 56), ("ctime", "ctime_ns", 40, 60), ("crtime", "crtime_ns", 372, 380)] {
            if at > 360 && !self.has(24) {
                continue;
            }
            v.push((key, Say::Num((n64(b, at) as i64).into())));
            if n32(b, more) != 0 {
                v.push((rest, Say::Int(n32(b, more))));
            }
        }
        v.extend([("typeflag", Say::Word(self.typeflag())), ("inode", Say::Int(self.number))]);
        if self.is(2) || self.is(6) {
            let at = ADDRESSES + self.extra() as usize;
            let (old, new) = (n32(b, at), n32(b, at + 4));
            v.push(("rdev", Say::Ints(if old != 0 { vec![old >> 8 & 0xff, old & 0xff] } else { vec![new >> 8 & 0xfff, new & 0xff | new >> 12 & 0xfff00] })));
        }
        if self.encrypted() {
            v.push(("encrypted", Say::Yes));
        }
        if self.advice() & VERITY != 0 {
            v.push(("verity", Say::Yes));
        }
        v
    }
    fn typeflag(&self) -> &'static str {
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

    /// The attributes, and whether they are right: those in the inode, and `node` with more of them, which go on in the middle of one.
    pub fn xattrs(&self, sb: &Sb, node: Option<&[u8]>) -> (Vec<(Vec<u8>, Say)>, bool) {
        let mut all = Vec::new();
        if self.inline() & INLINE_XATTR != 0 {
            let end = ADDRESSES + sb.per_inode() as usize * 4;
            all.extend_from_slice(&self.b[end - (self.attributes(sb) as usize * 4).min(end - ADDRESSES)..end]);
        }
        all.extend_from_slice(node.map_or(&[], |b| &b[..b.len() - 24]));
        // Room that nobody used yet.
        if all.is_empty() || n32(&all, 0) != XATTR_MAGIC {
            return (Vec::new(), node.is_none() && all.get(..4).is_none_or(|b| *b == [0; 4]));
        }
        let (mut at, mut out) = (24, Vec::new());
        while all.len() >= at + 4 && n32(&all, at) != 0 {
            let (index, name, size) = (usize::from(all[at]), usize::from(all[at + 1]), n16(&all, at + 2) as usize);
            let from = at + 4 + name;
            let (Some(text), Some(value)) = (all.get(at + 4..from), all.get(from..from + size)) else { return (sorted(out), false) };
            let name = [PREFIXES.get(index).unwrap_or(&"").as_bytes(), text].concat();
            let list = if matches!(index, 2 | 3) { access_list(value) } else { None };
            out.push((name, if size > LONGEST { Say::Int(size as u64) } else { Say::Bytes(list.unwrap_or_else(|| value.to_vec())) }));
            at = (from + size + 3) & !3;
        }
        (sorted(out), true)
    }
}

const PREFIXES: [&str; 8] = ["", "user.", "system.posix_acl_access", "system.posix_acl_default", "trusted.", "", "security.", "system.advise"];

fn sorted(mut v: Vec<(Vec<u8>, Say)>) -> Vec<(Vec<u8>, Say)> {
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v.dedup_by(|a, b| a.0 == b.0);
    v
}

/// An access list as it is given to programs. On the disk, only entries for one user or one group have a number.
fn access_list(b: &[u8]) -> Option<Vec<u8>> {
    if n32(b, 0) != 1 {
        return None;
    }
    let (mut at, mut out) = (4, vec![2, 0, 0, 0]);
    while at < b.len() {
        let e = b.get(at..at + 4)?;
        out.extend_from_slice(e);
        at += 4;
        if matches!(n16(e, 0), 2 | 8) {
            out.extend_from_slice(b.get(at..at + 4)?);
            at += 4;
        } else {
            out.extend([0xff; 4]);
        }
    }
    Some(out)
}

/// The names in a block of a directory, or in an inode, with the numbers of their inodes; false if they can't all be right.
pub fn names(b: &[u8]) -> (Vec<(u64, Vec<u8>)>, bool) {
    let count = b.len() * 8 / ((ENTRY + SLOT) * 8 + 1);
    let (entries, texts) = (b.len() - count * (ENTRY + SLOT), b.len() - count * SLOT);
    let (mut i, mut out, mut right) = (0, Vec::new(), true);
    while i < count {
        // Here, the first bit of a byte is its lowest one.
        if b[i / 8] >> (i % 8) & 1 == 0 {
            i += 1;
            continue;
        }
        let e = &b[entries + i * ENTRY..][..ENTRY];
        let (number, length) = (n32(e, 4), n16(e, 8) as usize);
        let from = texts + i * SLOT;
        if length == 0 || length > 255 || from + length > b.len() || number == 0 {
            right = false;
            i += 1;
            continue;
        }
        let name = &b[from..from + length];
        if name != b"." && name != b".." {
            out.push((number, name.to_vec()));
        }
        i += length.div_ceil(SLOT);
    }
    (out, right)
}

