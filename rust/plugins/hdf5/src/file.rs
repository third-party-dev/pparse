//! The parts everything else is made of: addresses, checksums, object headers and their messages.

use alloc::collections::BTreeSet;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::{Miss, Reads};

/// Why something cannot be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum E {
    /// More of the file has to be read first.
    Need,
    /// The file ends before it.
    Cut,
    Bad(ErrorCode, &'static str),
}

pub type Res<T> = Result<T, E>;

impl From<Miss> for E {
    fn from(m: Miss) -> E {
        match m {
            Miss::Need => E::Need,
            Miss::Cut => E::Cut,
        }
    }
}

pub fn bad<T>(message: &'static str) -> Res<T> {
    Err(E::Bad(ErrorCode::Malformed, message))
}

pub fn unsupported<T>(message: &'static str) -> Res<T> {
    Err(E::Bad(ErrorCode::Unsupported, message))
}

pub fn limit<T>(message: &'static str) -> Res<T> {
    Err(E::Bad(ErrorCode::Limit, message))
}

/// No structure (a header's block, a node, a heap) is larger than this.
const MAX_BLOCK: u64 = 32 << 20;
const MAX_MESSAGES: usize = 1 << 16;
/// What is read of an object header at first.
const HEADER: u64 = 1024;

/// How the file writes addresses and lengths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sizes {
    /// Addresses count from here (the start of the superblock).
    pub base: u64,
    pub o: u64,
    pub l: u64,
}

pub struct File<'r> {
    pub r: &'r Reads,
    pub sizes: Sizes,
    checked: RefCell<BTreeSet<u64>>,
    /// A checksum did not match.
    pub damaged: Cell<bool>,
}

/// Bytes read from the front.
pub struct Cur<'a> {
    pub d: &'a [u8],
    pub at: usize,
}

impl<'a> Cur<'a> {
    pub fn new(d: &'a [u8]) -> Self {
        Cur { d, at: 0 }
    }
    pub fn take(&mut self, n: u64) -> Res<&'a [u8]> {
        let end = usize::try_from(n).ok().and_then(|n| self.at.checked_add(n));
        let Some(b) = end.and_then(|e| self.d.get(self.at..e)) else { return bad("a structure ends early") };
        self.at += b.len();
        Ok(b)
    }
    /// Little endian, of at most 8 bytes.
    pub fn u(&mut self, n: u64) -> Res<u64> {
        Ok(uint(self.take(n)?))
    }
    /// Up to a NUL, which is left out.
    pub fn text(&mut self) -> Res<&'a [u8]> {
        let rest = &self.d[self.at.min(self.d.len())..];
        let Some(n) = rest.iter().position(|b| *b == 0) else { return bad("a name has no end") };
        self.at += n + 1;
        Ok(&rest[..n])
    }
    pub fn left(&self) -> usize {
        self.d.len() - self.at.min(self.d.len())
    }
}

pub fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).rev().fold(0, |n, b| n << 8 | *b as u64)
}

/// Jenkins' lookup3 (`hashlittle`), the checksum of everything newer than HDF5 1.8.
pub fn lookup3(data: &[u8]) -> u32 {
    let mut a = 0xdead_beef_u32.wrapping_add(data.len() as u32);
    let (mut b, mut c) = (a, a);
    let word = |d: &[u8], i: usize| (0..4).fold(0, |n, k| n | (d.get(i + k).copied().unwrap_or(0) as u32) << (8 * k));
    let mut d = data;
    while d.len() > 12 {
        a = a.wrapping_add(word(d, 0));
        b = b.wrapping_add(word(d, 4));
        c = c.wrapping_add(word(d, 8));
        a = a.wrapping_sub(c) ^ c.rotate_left(4);
        c = c.wrapping_add(b);
        b = b.wrapping_sub(a) ^ a.rotate_left(6);
        a = a.wrapping_add(c);
        c = c.wrapping_sub(b) ^ b.rotate_left(8);
        b = b.wrapping_add(a);
        a = a.wrapping_sub(c) ^ c.rotate_left(16);
        c = c.wrapping_add(b);
        b = b.wrapping_sub(a) ^ a.rotate_left(19);
        a = a.wrapping_add(c);
        c = c.wrapping_sub(b) ^ b.rotate_left(4);
        b = b.wrapping_add(a);
        d = &d[12..];
    }
    if d.is_empty() {
        return c;
    }
    a = a.wrapping_add(word(d, 0));
    b = b.wrapping_add(word(d, 4));
    c = c.wrapping_add(word(d, 8));
    c = (c ^ b).wrapping_sub(b.rotate_left(14));
    a = (a ^ c).wrapping_sub(c.rotate_left(11));
    b = (b ^ a).wrapping_sub(a.rotate_left(25));
    c = (c ^ b).wrapping_sub(b.rotate_left(16));
    a = (a ^ c).wrapping_sub(c.rotate_left(4));
    b = (b ^ a).wrapping_sub(a.rotate_left(14));
    (c ^ b).wrapping_sub(b.rotate_left(24))
}

impl<'r> File<'r> {
    pub fn new(r: &'r Reads, sizes: Sizes) -> Self {
        File { r, sizes, checked: RefCell::default(), damaged: Cell::new(false) }
    }

    /// The place in the file of an address, `None` for the undefined one.
    pub fn place(&self, address: u64) -> Res<Option<u64>> {
        if address == u64::MAX >> (64 - 8 * self.sizes.o) {
            return Ok(None);
        }
        match self.sizes.base.checked_add(address) {
            Some(at) if at < 1 << 62 => Ok(Some(at)),
            _ => bad("an address is out of range"),
        }
    }

    pub fn addr(&self, c: &mut Cur) -> Res<Option<u64>> {
        self.place(c.u(self.sizes.o)?)
    }

    /// An address that has to be there.
    pub fn to(&self, c: &mut Cur) -> Res<u64> {
        self.addr(c)?.map_or_else(|| bad("an address is missing"), Ok)
    }

    pub fn len(&self, c: &mut Cur) -> Res<u64> {
        c.u(self.sizes.l)
    }

    pub fn get(&self, at: u64, length: u64) -> Res<&'r [u8]> {
        if length > MAX_BLOCK {
            return limit("a structure is larger than 32 MiB");
        }
        Ok(self.r.get(at, length)?)
    }

    /// `length` bytes, asking for more at once.
    pub fn near(&self, at: u64, length: u64, ahead: u64) -> Res<&'r [u8]> {
        let b = self.r.near(at, length, ahead)?;
        if (b.len() as u64) < length { Err(E::Cut) } else { Ok(b) }
    }

    /// A structure that ends in a checksum over what is before it, without the checksum.
    pub fn sealed(&self, at: u64, length: u64, signature: &[u8]) -> Res<&'r [u8]> {
        let all = self.get(at, length)?;
        if length < 4 || !all.starts_with(signature) {
            return bad("a structure does not have its signature");
        }
        let (body, sum) = all.split_at(all.len() - 4);
        if self.checked.borrow_mut().insert(at) && lookup3(body) as u64 != uint(sum) {
            self.damaged.set(true);
        }
        Ok(body)
    }
}

pub struct Message {
    pub kind: u64,
    flags: u64,
    /// Where its body is.
    pub at: u64,
    pub body: Vec<u8>,
}

/// The messages of the object header at a place, in order, without those that only lead to more of the header.
pub fn messages(f: &File, at: u64) -> Res<Vec<Message>> {
    let mut all = raw(f, at)?;
    for m in all.iter_mut().filter(|m| m.flags & 2 != 0 && matches!(m.kind, 1 | 3 | 5 | 0xb)) {
        (m.at, m.body) = shared(f, m.kind, &m.body)?;
    }
    Ok(all)
}

/// The same, with shared messages as they are.
fn raw(f: &File, at: u64) -> Res<Vec<Message>> {
    let head = f.near(at, 16, HEADER)?;
    let new = head.starts_with(b"OHDR");
    let mut blocks = Vec::new();
    let (mut most, mut skip) = (MAX_MESSAGES, 0);
    if new {
        if head[4] != 2 {
            return unsupported("an object header of an unknown version");
        }
        let flags = head[5];
        skip = if flags & 4 != 0 { 2 } else { 0 };
        let width = 1 << (flags & 3);
        let from = 6 + if flags & 0x20 != 0 { 16 } else { 0 } + if flags & 0x10 != 0 { 4 } else { 0 };
        let size = f.r.near(at + from, width, HEADER)?;
        if (size.len() as u64) < width {
            return Err(E::Cut);
        }
        let size = uint(size);
        if size > MAX_BLOCK {
            return limit("an object header is larger than 32 MiB");
        }
        let body = f.sealed(at, from + width + size + 4, b"OHDR")?;
        blocks.push((at + from + width, &body[(from + width) as usize..]));
    } else if head[0] == 1 {
        most = uint(&head[2..4]) as usize;
        blocks.push((at + 16, f.get(at + 16, uint(&head[8..12]))?));
    } else {
        return bad("there is no object header");
    }
    let mut out = Vec::new();
    let mut seen = BTreeSet::from([at]);
    let (mut i, mut count) = (0, 0);
    while let Some((start, block)) = blocks.get(i).copied() {
        i += 1;
        let mut c = Cur::new(block);
        // What is left when no message fits is a gap.
        while c.left() >= if new { 4 + skip } else { 8 } && count < most {
            let kind = c.u(if new { 1 } else { 2 })?;
            let size = c.u(2)?;
            let flags = c.u(1)?;
            c.take(if new { skip as u64 } else { 3 })?;
            let from = start + c.at as u64;
            let body = c.take(size)?;
            count += 1;
            if count > MAX_MESSAGES {
                return limit("an object header has more than 65536 messages");
            }
            if kind == 0x10 {
                let mut c = Cur::new(body);
                let (to, length) = (f.to(&mut c)?, f.len(&mut c)?);
                if !seen.insert(to) {
                    return bad("an object header leads back to itself");
                }
                blocks.push(if new { (to + 4, f.sealed(to, length, b"OCHK")?.get(4..).unwrap_or(&[])) } else { (to, f.get(to, length)?) });
            } else if kind != 0 {
                out.push(Message { kind, flags, at: from, body: body.to_vec() });
            }
        }
    }
    Ok(out)
}

/// A message that says where the real one is: in the header of another object.
pub fn shared(f: &File, kind: u64, body: &[u8]) -> Res<(u64, Vec<u8>)> {
    let mut c = Cur::new(body);
    let (version, place) = (c.u(1)?, c.u(1)?);
    match version {
        1 => drop(c.take(6)?),
        2 => {}
        3 if place == 2 => {}
        3 => return unsupported("a message is in the table of shared messages"),
        _ => return bad("a shared message has an unknown version"),
    }
    let to = f.to(&mut c)?;
    // It cannot lead on: the messages of that header are taken as they are.
    let own = raw(f, to)?.into_iter().find(|m| m.kind == kind && m.flags & 2 == 0);
    own.map_or_else(|| bad("a shared message is not where it should be"), |m| Ok((m.at, m.body)))
}
