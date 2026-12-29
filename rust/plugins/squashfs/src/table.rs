//! What is in the packed tables: inodes, names, owners, ends of files, and extended attributes.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::sb::*;

/// What a block of a table has, but for the last one.
pub const BLOCK: u64 = 8192;
/// No end in a fragment, and no attributes.
const NO: u64 = 0xffff_ffff;
/// Longer values are only given with their length.
const LONGEST: u64 = 4096;
/// Attributes of one file, and their bytes.
const ATTRIBUTES: u64 = 1024;
const BYTES: u64 = 1 << 20;
const PREFIXES: [&[u8]; 3] = [b"user.", b"trusted.", b"security."];

/// The disk and its unpacked tables.
pub struct Tables<'a> {
    pub f: &'a File<'a>,
    pub blocks: &'a Blocks,
    pub sb: &'a Sb,
}

/// A place in a table: where the head of the block is on the disk, and how far in it.
#[derive(Clone, Copy, Default, Debug)]
pub struct Place {
    pub block: u64,
    pub skip: u64,
}

impl Place {
    /// A reference has the block, counted from the start of the table, and 16 bits for what is in it.
    fn new(table: u64, reference: u64) -> Place {
        Place { block: table.saturating_add(reference >> 16), skip: reference & 0xffff }
    }
}

impl Tables<'_> {
    /// The next `n` bytes. They can go on in the next block.
    pub fn read(&self, p: &mut Place, n: u64) -> Result<Vec<u8>, Miss> {
        let (mut out, mut at) = (Vec::new(), *p);
        while (out.len() as u64) < n {
            let b = self.blocks.get(at.block)?;
            let left = n - out.len() as u64;
            if at.skip >= BLOCK && b.len() as u64 == BLOCK {
                at = Place { block: at.block + 2 + head(self.f.around(at.block, 2)?).0, skip: at.skip - BLOCK };
                continue;
            }
            let some = b.get(at.skip as usize..).filter(|b| !b.is_empty()).ok_or(Miss::Cut)?;
            let some = &some[..some.len().min(left as usize)];
            out.extend_from_slice(some);
            at.skip += some.len() as u64;
        }
        *p = at;
        Ok(out)
    }

    /// Entry `i` of a table whose blocks are in a list at `list`.
    fn entry(&self, list: u64, i: u64, size: u64) -> Result<Vec<u8>, Miss> {
        let each = BLOCK / size;
        let at = list.checked_add(i / each * 8).ok_or(Miss::Cut)?;
        self.read(&mut Place { block: n64(self.f.around(at, 8)?, 0), skip: i % each * size }, size)
    }

    fn owner(&self, i: u64) -> Result<Option<u64>, Miss> {
        if i >= self.sb.ids { Ok(None) } else { there(self.entry(self.sb.id_table, i, 4)).map(|b| b.map(|b| n32(&b, 0))) }
    }

    /// Where a fragment is, and its size with the bit for one that isn't packed.
    fn fragment(&self, i: u64) -> Result<Option<(u64, u64)>, Miss> {
        if i >= self.sb.fragments || self.sb.fragment_table == NONE {
            return Ok(None);
        }
        there(self.entry(self.sb.fragment_table, i, 16)).map(|b| b.map(|b| (n64(&b, 0), n32(&b, 8))))
    }

    /// The attributes with this number, sorted by name, and whether they are right.
    pub fn attributes(&self, i: u64) -> Result<(Vec<(Vec<u8>, Say)>, bool), Miss> {
        let mut out = Vec::new();
        let right = match self.sb.xattr_table {
            _ if i == NO => return Ok((out, true)),
            NONE => false,
            table => there(self.some_attributes(table, i, &mut out))?.is_some_and(|r| r),
        };
        out.sort_by(|a: &(Vec<u8>, Say), b| a.0.cmp(&b.0));
        Ok((out, right))
    }

    fn some_attributes(&self, table: u64, i: u64, out: &mut Vec<(Vec<u8>, Say)>) -> Result<bool, Miss> {
        let h = self.f.around(table, 16)?;
        let (start, count) = (n64(h, 0), n32(h, 8));
        if i >= count {
            return Ok(false);
        }
        let e = self.entry(table + 16, i, 16)?;
        let (mut at, count, mut bytes) = (Place::new(start, n64(&e, 0)), n32(&e, 8), 0);
        for _ in 0..count.min(ATTRIBUTES) {
            let h = self.read(&mut at, 4)?;
            let (kind, length) = (n16(&h, 0), n16(&h, 2));
            let name = self.read(&mut at, length)?;
            let n = n32(&self.read(&mut at, 4)?, 0);
            // A value that several files have is there once, and the others say where.
            let (value, size) = if kind & 0x100 != 0 {
                let mut far = Place::new(start, n64(&self.read(&mut at, 8)?, 0));
                let size = n32(&self.read(&mut far, 4)?, 0);
                (self.read(&mut far, if size > LONGEST { 0 } else { size })?, size)
            } else if n > 0x1_0000 {
                return Ok(false);
            } else {
                (self.read(&mut at, n)?, n)
            };
            bytes += length + n;
            let Some(prefix) = PREFIXES.get(kind as usize & 0xff) else { return Ok(false) };
            if bytes > BYTES {
                return Ok(false);
            }
            out.push(([prefix, &name[..]].concat(), if size > LONGEST { Say::Int(size) } else { Say::Bytes(value) }));
        }
        Ok(count <= ATTRIBUTES)
    }
}

/// `None` for what isn't there.
pub fn there<T>(x: Result<T, Miss>) -> Result<Option<T>, Miss> {
    match x {
        Err(Miss::Cut) => Ok(None),
        x => x.map(Some),
    }
}

#[derive(Default)]
pub struct Inode {
    /// 1 directory, 2 file, 3 link, 4 block device, 5 character device, 6 fifo, 7 socket.
    pub kind: u64,
    mode: u64,
    /// Places in the table of owners.
    uid: u64,
    gid: u64,
    time: u64,
    pub number: u64,
    pub links: u64,
    pub size: u64,
    /// Of a file: its first block. Of a directory: where its names are.
    start: u64,
    skip: u64,
    fragment: u64,
    attributes: u64,
    device: u64,
    pub target: Vec<u8>,
    /// Where the sizes of the blocks are.
    list: Place,
}

impl Inode {
    /// `None` if it is none.
    pub fn read(t: &Tables, reference: u64) -> Result<Option<Inode>, Miss> {
        let mut at = Place::new(t.sb.inode_table, reference);
        if at.block >= t.sb.dir_table {
            return Ok(None);
        }
        let h = t.read(&mut at, 16)?;
        let kind = n16(&h, 0);
        let mut i = Inode { kind, mode: n16(&h, 2), uid: n16(&h, 4), gid: n16(&h, 6), time: n32(&h, 8), number: n32(&h, 12), links: 1, fragment: NO, attributes: NO, ..Inode::default() };
        let mut more = |n| t.read(&mut at, n);
        match kind {
            1 => {
                let b = more(16)?;
                (i.start, i.links, i.size, i.skip) = (n32(&b, 0), n32(&b, 4), n16(&b, 8), n16(&b, 10));
            }
            2 => {
                let b = more(16)?;
                (i.start, i.fragment, i.skip, i.size) = (n32(&b, 0), n32(&b, 4), n32(&b, 8), n32(&b, 12));
            }
            3 | 10 => {
                let b = more(8)?;
                (i.links, i.size) = (n32(&b, 0), n32(&b, 4));
                if i.size > 0xffff {
                    return Ok(None);
                }
                i.target = more(i.size)?;
                if kind == 10 {
                    i.attributes = n32(&more(4)?, 0);
                }
            }
            4 | 5 | 11 | 12 => {
                let b = more(8)?;
                (i.links, i.device) = (n32(&b, 0), n32(&b, 4));
                if kind > 7 {
                    i.attributes = n32(&more(4)?, 0);
                }
            }
            6 | 7 | 13 | 14 => {
                i.links = n32(&more(4)?, 0);
                if kind > 7 {
                    i.attributes = n32(&more(4)?, 0);
                }
            }
            8 => {
                let b = more(24)?;
                (i.links, i.size, i.start, i.skip, i.attributes) = (n32(&b, 0), n32(&b, 4), n32(&b, 8), n16(&b, 18), n32(&b, 20));
            }
            9 => {
                let b = more(40)?;
                (i.start, i.size, i.links, i.fragment, i.skip, i.attributes) = (n64(&b, 0), n64(&b, 8), n32(&b, 24), n32(&b, 28), n32(&b, 32), n32(&b, 36));
            }
            _ => return Ok(None),
        }
        if kind > 7 {
            i.kind -= 7;
        }
        i.list = at;
        Ok(Some(i))
    }

    pub fn typeflag(&self) -> &'static str {
        ["other", "directory", "regular", "symlink", "blockdev", "chardev", "fifo", "socket"][self.kind as usize & 7]
    }

    /// Where its names are, and how many bytes they have. The size counts three for `.` and `..`, which aren't there.
    pub fn names(&self, sb: &Sb) -> (Place, u64) {
        (Place { block: sb.dir_table.saturating_add(self.start), skip: self.skip }, self.size.saturating_sub(3))
    }

    /// The fields, and whether all of them are there.
    pub fn value(&self, t: &Tables, path: Vec<u8>) -> Result<(Fields, bool), Miss> {
        let mut v = vec![("name", Say::Text(path))];
        if self.kind == 2 {
            v.push(("size", Say::Int(self.size)));
        }
        v.push(("mode", Say::Int(self.mode & 0o7777)));
        let owners = [("uid", t.owner(self.uid)?), ("gid", t.owner(self.gid)?)];
        let (attributes, mut right) = t.attributes(self.attributes)?;
        for (key, n) in owners {
            right &= n.is_some();
            v.extend(n.map(|n| (key, Say::Int(n))));
        }
        v.extend([("mtime", Say::Int(self.time)), ("typeflag", Say::Word(self.typeflag())), ("inode", Say::Int(self.number))]);
        if matches!(self.kind, 4 | 5) {
            let d = self.device;
            v.push(("rdev", Say::Ints(vec![d >> 8 & 0xfff, d & 0xff | d >> 12 & 0xfff00])));
        }
        if self.kind == 3 {
            v.push(("linkname", Say::Text(self.target.clone())));
        }
        if !attributes.is_empty() {
            v.push(("xattrs", Say::Map(attributes)));
        }
        Ok((v, right))
    }

    /// The bytes of a file, and false if the list of its blocks is damaged: then those before the damage.
    pub fn pieces(&self, t: &Tables) -> Result<(Vec<Piece>, bool), Miss> {
        let (mut out, block) = (Vec::new(), t.sb.block);
        let end = self.fragment != NO;
        let count = if end { self.size / block } else { self.size.div_ceil(block) };
        // One more than what is read, so that the end is seen to be missing.
        let some = count.min(MOST_PIECES as u64 + 1);
        let Some(list) = there(t.read(&mut { self.list }, some * 4))? else { return Ok((out, false)) };
        let mut at = self.start;
        for (n, i) in list.chunks_exact(4).map(|c| n32(c, 0)).zip(0u64..) {
            let length = block.min(self.size - i * block);
            let Some(p) = piece(t.sb, at, n, 0, length) else { return Ok((out, false)) };
            add_piece(&mut out, p);
            at = at.saturating_add(n & 0xff_ffff);
        }
        let left = self.size % block;
        if end && some == count && left > 0 {
            match t.fragment(self.fragment)?.and_then(|(at, n)| piece(t.sb, at, n, self.skip, left).filter(|_| n & 0xff_ffff != 0)) {
                Some(p) => add_piece(&mut out, p),
                None => return Ok((out, false)),
            }
        }
        Ok((out, true))
    }
}

/// `length` bytes of a block, whose size has a bit for one that isn't packed.
fn piece(sb: &Sb, at: u64, n: u64, skip: u64, length: u64) -> Option<Piece> {
    let packed = n & 0xff_ffff;
    let inside = at >= LENGTH && at.checked_add(packed)? <= sb.size && skip + length <= sb.block;
    match (packed, n & 1 << 24) {
        (0, _) => Some(Piece::Zeros(length)),
        _ if !inside || packed > sb.block => None,
        (_, 0) => Some(Piece::Packed(Packed { codec: sb.compression - 1, at, packed, skip, length })),
        _ => (skip + length <= packed).then_some(Piece::Disk(at + skip, length)),
    }
}
