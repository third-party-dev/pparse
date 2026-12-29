//! The header and what its tables lead to. A number that leads out of the file is `None`; bytes that the file should have and doesn't are missing.

use alloc::vec::Vec;
use pparse_android::joined;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

pub const HEADER: u64 = 112;
/// A text that is longer is not read.
const LONGEST: u64 = 1 << 20;
const PARAMETERS: u64 = 255;
/// Arrays and annotations in one another.
const DEEPEST: u32 = 16;

#[derive(Clone, Copy, Default, Debug)]
pub struct Table {
    pub count: u64,
    pub at: u64,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Tables {
    pub size: u64,
    pub strings: Table,
    pub types: Table,
    pub protos: Table,
    pub fields: Table,
    pub methods: Table,
    pub classes: Table,
}

type Maybe<T> = Result<Option<T>, Miss>;

/// The value inside, or leave with `None`.
macro_rules! some {
    ($e:expr) => {
        match $e {
            Some(v) => v,
            None => return Ok(None),
        }
    };
}
pub(crate) use some;

impl Tables {
    pub fn read(b: &[u8]) -> Tables {
        let n = |at: usize| b.get(at..at + 4).map_or(0, |b| u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])));
        let table = |at| Table { count: n(at), at: n(at + 4) };
        Tables { size: n(32), strings: table(56), types: table(64), protos: table(72), fields: table(80), methods: table(88), classes: table(96) }
    }

    pub fn number(&self, f: &File, at: u64, length: u64) -> Maybe<u64> {
        if at.saturating_add(length) <= self.size { f.number(at, length, false).map(Some) } else { Ok(None) }
    }

    fn row(&self, f: &File, t: Table, i: u64, step: u64, at: u64, length: u64) -> Maybe<u64> {
        if i < t.count { self.number(f, t.at + i * step + at, length) } else { Ok(None) }
    }

    /// A number of a variable length, and the place behind it.
    pub fn leb(&self, f: &File, at: u64) -> Maybe<(u64, u64)> {
        let mut n = 0;
        for i in 0..5 {
            let b = some!(self.number(f, at + i, 1)?);
            n |= (b & 127) << (7 * i);
            if b < 128 {
                return Ok(Some((n & 0xffff_ffff, at + i + 1)));
            }
        }
        Ok(None)
    }

    /// Text number `i`, where it is and how long it is there.
    pub fn text_at(&self, f: &File, i: u64) -> Maybe<(Vec<u8>, u64, u64)> {
        let start = some!(self.row(f, self.strings, i, 4, 0, 4)?);
        // How many units of UTF-16 it has, none of which needs more than three bytes.
        let (units, at) = some!(self.leb(f, start)?);
        let most = (3 * units + 1).min(self.size - at);
        if most > LONGEST {
            return Ok(None);
        }
        let mut n = 64;
        loop {
            let have = most.min(n);
            let b = f.around(at, have)?;
            if let Some(end) = b.iter().position(|c| *c == 0) {
                // A zero in the text is written as two bytes.
                let mut text = joined(&b[..end]);
                while let Some(i) = text.windows(2).position(|c| c == [0xc0, 0x80]) {
                    text.splice(i..i + 2, [0]);
                }
                return Ok(Some((text, start, at - start + end as u64 + 1)));
            }
            if have == most {
                return Ok(None);
            }
            n *= 8;
        }
    }

    pub fn text(&self, f: &File, i: u64) -> Maybe<Vec<u8>> {
        Ok(self.text_at(f, i)?.map(|t| t.0))
    }

    pub fn kind(&self, f: &File, i: u64) -> Maybe<Vec<u8>> {
        let text = some!(self.row(f, self.types, i, 4, 0, 4)?);
        self.text(f, text)
    }

    /// The types of a list.
    pub fn list(&self, f: &File, at: u64) -> Maybe<Vec<Vec<u8>>> {
        let mut out = Vec::new();
        if at != 0 {
            let n = some!(self.number(f, at, 4)?);
            if n > PARAMETERS {
                return Ok(None);
            }
            for i in 0..n {
                let i = some!(self.number(f, at + 4 + 2 * i, 2)?);
                out.push(some!(self.kind(f, i)?));
            }
        }
        Ok(Some(out))
    }

    /// `(name, type)` of a field.
    pub fn field(&self, f: &File, i: u64) -> Maybe<(Vec<u8>, Vec<u8>)> {
        let (kind, name) = (some!(self.row(f, self.fields, i, 8, 2, 2)?), some!(self.row(f, self.fields, i, 8, 4, 4)?));
        Ok(Some((some!(self.text(f, name)?), some!(self.kind(f, kind)?))))
    }

    /// `(name, type)` of a method, the type as in `(ILjava/lang/String;)V`.
    pub fn method(&self, f: &File, i: u64) -> Maybe<(Vec<u8>, Vec<u8>)> {
        let (proto, name) = (some!(self.row(f, self.methods, i, 8, 2, 2)?), some!(self.row(f, self.methods, i, 8, 4, 4)?));
        let (back, list) = (some!(self.row(f, self.protos, proto, 12, 4, 4)?), some!(self.row(f, self.protos, proto, 12, 8, 4)?));
        let mut kind = Vec::from(&b"("[..]);
        kind.extend(some!(self.list(f, list)?).concat());
        kind.push(b')');
        kind.extend(some!(self.kind(f, back)?));
        Ok(Some((some!(self.text(f, name)?), kind)))
    }
}

/// A value that a static field begins with.
#[derive(Debug, PartialEq)]
pub enum Constant {
    Null,
    Bool(bool),
    Int(i64),
    Float(u32),
    Double(u64),
    Text(Vec<u8>),
    Type(Vec<u8>),
    /// An array, an annotation, a method and so on, which are not shown.
    Other,
}

/// The value at `at`, and the place behind it.
pub fn constant(t: &Tables, f: &File, at: u64, depth: u32) -> Maybe<(Constant, u64)> {
    let head = some!(t.number(f, at, 1)?);
    let (kind, n) = (head & 31, (head >> 5) + 1);
    let at = at + 1;
    let bits = 8 * n as u32;
    let number = |f: &File| t.number(f, at, n);
    let long = |n: u64| (n << (64 - bits)) as i64 >> (64 - bits);
    let c = match kind {
        0x00 | 0x02 | 0x04 | 0x06 => Constant::Int(long(some!(number(f)?))),
        0x03 => Constant::Int(some!(number(f)?) as i64),
        // What is left out of a number with a point are its last bytes.
        0x10 if n <= 4 => Constant::Float((some!(number(f)?) as u32) << (32 - bits)),
        0x11 => Constant::Double(some!(number(f)?) << (64 - bits)),
        0x17 => Constant::Text(some!(t.text(f, some!(number(f)?))?)),
        0x18 => Constant::Type(some!(t.kind(f, some!(number(f)?))?)),
        0x1e => return Ok(Some((Constant::Null, at))),
        0x1f => return Ok(Some((Constant::Bool(n == 2), at))),
        0x15 | 0x16 | 0x19 | 0x1a | 0x1b => Constant::Other,
        0x1c | 0x1d if depth < DEEPEST => {
            let (mut count, mut at) = some!(t.leb(f, at)?);
            if kind == 0x1d {
                (count, at) = some!(t.leb(f, at)?);
            }
            for _ in 0..count {
                if kind == 0x1d {
                    at = some!(t.leb(f, at)?).1;
                }
                at = some!(constant(t, f, at, depth + 1)?).1;
            }
            return Ok(Some((Constant::Other, at)));
        }
        _ => return Ok(None),
    };
    Ok(Some((c, at + n)))
}

/// How many units of 16 bits an instruction has.
fn units(code: u8) -> usize {
    match code {
        0x18 => 5,
        0xfa | 0xfb => 4,
        0x03 | 0x06 | 0x09 | 0x14 | 0x17 | 0x1b | 0x24..=0x26 | 0x2a..=0x2c | 0x6e..=0x72 | 0x74..=0x78 | 0xfc | 0xfd => 3,
        0x02 | 0x05 | 0x08 | 0x13 | 0x15 | 0x16 | 0x19 | 0x1a | 0x1c | 0x1f | 0x20 | 0x22 | 0x23 | 0x29 | 0x2d..=0x3d | 0x44..=0x6d | 0x90..=0xaf | 0xd0..=0xe2 | 0xfe | 0xff => 2,
        _ => 1,
    }
}

/// Data of arrays in code: `(place in the code, bytes of an item, items)`.
pub fn arrays(code: &[u8]) -> Vec<(usize, usize, usize)> {
    let u = |i: usize| code.get(2 * i..2 * i + 2).map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])));
    let mut out = Vec::new();
    let mut at = 0;
    while 2 * at < code.len() {
        at += match u(at) {
            0x0100 => 4 + 2 * u(at + 1),
            0x0200 => 2 + 4 * u(at + 1),
            0x0300 => {
                let (width, count) = (u(at + 1), u(at + 2) | u(at + 3) << 16);
                let size = width.saturating_mul(count);
                if size > code.len().saturating_sub(2 * at + 8) {
                    return out;
                }
                out.push((2 * at + 8, width, count));
                4 + size.div_ceil(2)
            }
            n => units(n as u8),
        };
    }
    out
}
