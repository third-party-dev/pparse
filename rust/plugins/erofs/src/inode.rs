//! Inodes, which are as long as two or four slots of 32 bytes, and their attributes.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::map::{CHUNKS, INLINE, PLAIN, Plan};
use crate::sb::{LARGE, SHARED_IN_METABOX, Sb, n16, n32, n64, up};

const IN_METABOX: u64 = 1 << 63;
/// Longer values are only given with their length.
const LONGEST: u64 = 4096;
/// Bytes that are read ahead: inodes of one directory are often side by side.
const AHEAD: u64 = 4096;
const PREFIXES: [&str; 7] = ["", "user.", "system.posix_acl_access", "system.posix_acl_default", "trusted.", "lustre.", "security."];

/// Where inodes can be.
#[derive(Clone, Copy)]
pub struct Places<'a, 'f> {
    pub disk: &'a File<'f>,
    /// If there is one, and it can be read.
    pub metabox: Option<&'a File<'f>>,
    pub sb: &'a Sb,
    /// The long beginnings of names: the number of a short one, and what follows it.
    pub prefixes: &'a [(u8, Vec<u8>)],
}

#[derive(Clone, Default, Debug)]
pub struct Inode {
    pub number: u64,
    pub in_metabox: bool,
    pub plan: Plan,
    pub mode: u64,
    pub links: u64,
    owner: u64,
    group: u64,
    time: i64,
    nanoseconds: u64,
    device: u64,
    /// The bytes of the attributes behind the inode.
    attributes: u64,
}

impl Inode {
    /// `None` if there is none that can be right.
    pub fn read(p: &Places, number: u64) -> Result<Option<Inode>, Miss> {
        let in_metabox = number & IN_METABOX != 0;
        let Some(f) = (if in_metabox { p.metabox } else { Some(p.disk) }) else { return Ok(None) };
        let base = if in_metabox { 0 } else { p.sb.meta.saturating_mul(p.sb.block()) };
        let Some(at) = (number & !IN_METABOX).checked_mul(32).and_then(|n| n.checked_add(base)) else { return Ok(None) };
        let b = f.near(at, 32, AHEAD)?;
        let (format, count, mode) = (n16(b, 0), n16(b, 2), n16(b, 4));
        let (extended, layout) = (format & 1 != 0, format >> 1 & 7);
        if format >> 5 != 0 || layout > CHUNKS || !matches!(mode >> 12, 1 | 2 | 4 | 6 | 8 | 10 | 12) {
            return Ok(None);
        }
        let b = if extended { f.near(at, 64, AHEAD)? } else { b };
        let mut i = Inode { number, in_metabox, mode, attributes: if count == 0 { 0 } else { 12 + 4 * (count - 1) }, ..Inode::default() };
        // The high bits of the first block are where the number of links would be, if it is 1.
        let single = !extended && format >> 4 & 1 != 0 && !i.is(4);
        let high = if extended || single { n16(b, 6) } else { 0 };
        let low = n32(b, 16);
        let size;
        if extended {
            (size, i.owner, i.group, i.time, i.nanoseconds, i.links) = (n64(b, 8), n32(b, 24), n32(b, 28), n64(b, 32) as i64, n32(b, 40), n32(b, 44));
        } else {
            (size, i.owner, i.group) = (n32(b, 8), n16(b, 24), n16(b, 26));
            (i.time, i.nanoseconds) = ((p.sb.epoch as i64).wrapping_add(n32(b, 12) as i64), p.sb.nanoseconds);
            i.links = if single { 1 } else { n16(b, 6) };
        }
        if size >> 63 != 0 {
            return Ok(None);
        }
        i.device = low;
        let none = low == 0xffff_ffff && (high == 0xffff || !(extended || single));
        i.plan = Plan {
            bits: p.sb.bits, padded: p.sb.features & 1, layout, size, at,
            body: at + if extended { 64 } else { 32 } + i.attributes,
            start: if layout == CHUNKS { low } else if none && layout == PLAIN { u64::MAX } else { low | high << 32 },
            devices: p.sb.devices, slots: p.sb.slots, ..Plan::default()
        };
        // Only with this feature are there more blocks than 32 bits can say.
        if p.sb.features & LARGE == 0 && matches!(layout, PLAIN | INLINE) && i.plan.start != u64::MAX {
            i.plan.start = low;
        }
        Ok(Some(i))
    }

    /// The first four bits of the mode.
    pub fn is(&self, kind: u64) -> bool {
        self.mode >> 12 == kind
    }

    pub fn value(&self, path: Vec<u8>) -> Fields {
        let mut v = vec![("name", Say::Text(path))];
        if self.is(8) {
            v.push(("size", Say::Int(self.plan.size)));
        }
        v.extend([("mode", self.mode & 0o7777), ("uid", self.owner), ("gid", self.group)].map(|(k, n)| (k, Say::Int(n))));
        v.push(("mtime", Say::Num(self.time.into())));
        if self.nanoseconds != 0 {
            v.push(("mtime_ns", Say::Int(self.nanoseconds)));
        }
        let word = match self.mode >> 12 {
            1 => "fifo",
            2 => "chardev",
            4 => "directory",
            6 => "blockdev",
            8 => "regular",
            10 => "symlink",
            _ => "socket",
        };
        v.extend([("typeflag", Say::Word(word)), ("inode", Say::Int(self.number))]);
        if self.is(2) || self.is(6) {
            let d = self.device;
            v.push(("rdev", Say::Ints(vec![d >> 8 & 0xfff, d & 0xff | d >> 12 & 0xfff00])));
        }
        v
    }

    /// All attributes, sorted by name, and whether they are right.
    pub fn attributes(&self, p: &Places) -> Result<(Vec<(Vec<u8>, Say)>, bool), Miss> {
        let (mut out, mut right) = (Vec::new(), true);
        let Some(f) = (if self.in_metabox { p.metabox } else { Some(p.disk) }) else { return Ok((out, false)) };
        if self.attributes <= 12 {
            return Ok((out, self.attributes == 0));
        }
        let start = self.plan.body - self.attributes;
        let b = match f.get(start, self.attributes) {
            Err(Miss::Cut) => return Ok((out, false)),
            b => b?,
        };
        let shared = usize::from(b[4]);
        let mut at = 12 + 4 * shared;
        let far = if p.sb.compat & SHARED_IN_METABOX != 0 { p.metabox } else { Some(p.disk) };
        let mut miss = false;
        for i in 0..shared {
            let place = p.sb.shared.saturating_mul(p.sb.block()).saturating_add(n32(b, 12 + 4 * i) * 4);
            match far.map_or(Err(Miss::Cut), |f| shared_one(f, p, place)) {
                Err(Miss::Need) => miss = true,
                Ok(Some(x)) => out.push(x),
                _ => right = false,
            }
        }
        if miss {
            return Err(Miss::Need);
        }
        while at + 4 <= b.len() {
            let Some((one, n)) = b.get(at..).and_then(|b| entry(p, b)) else { return Ok((out, false)) };
            out.push(one);
            at += n as usize;
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok((out, right))
    }
}

fn shared_one(f: &File, p: &Places, place: u64) -> Result<Option<(Vec<u8>, Say)>, Miss> {
    let h = f.near(place, 4, 1024)?;
    let n = 4 + u64::from(h[0]) + n16(h, 2);
    Ok(entry(p, f.get(place, n)?).map(|x| x.0))
}

/// One attribute, and how many bytes it takes.
fn entry(p: &Places, b: &[u8]) -> Option<((Vec<u8>, Say), u64)> {
    let (length, index, size) = (usize::from(*b.first()?), *b.get(1)?, n16(b, 2));
    let name = b.get(4..4 + length)?;
    let value = b.get(4 + length..4 + length + size as usize)?;
    let (index, more) = if index & 0x80 != 0 { p.prefixes.get(usize::from(index & 0x7f)).map(|(i, m)| (*i, &m[..]))? } else { (index, &[][..]) };
    let name = [PREFIXES.get(usize::from(index)).filter(|p| !p.is_empty())?.as_bytes(), more, name].concat();
    let value = if size > LONGEST { Say::Int(size) } else { Say::Bytes(value.to_vec()) };
    Some(((name, value), up(4 + length as u64 + size, 4)))
}
