//! Android's resource files: binary XML and the table of resources. Both are made of chunks (`type`, size of the header, size), and have their texts in pools.
//! For the plugins `axml`, `arsc` and `apk`. Format notes: docs/formats/FORMAT-android-resources.md.
//!
//! Sizes and places in such files are often wrong on purpose. Everything here stays in its chunk, and a text or a value that is not there is an answer.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

pub mod config;
pub mod judge;
pub mod package;
pub mod table;
pub mod xml;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::pool::{PV, Pool};
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

/// The number of a text that isn't there.
pub const NONE: u64 = 0xffff_ffff;
/// A text that is longer is not read.
const LONGEST: u64 = 1 << 20;

pub const POOL: u64 = 1;
pub const TABLE: u64 = 2;
pub const XML: u64 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chunk {
    pub at: u64,
    pub kind: u64,
    pub head: u64,
    pub size: u64,
}

impl Chunk {
    pub fn end(&self) -> u64 {
        self.at + self.size
    }

    /// The chunk at `at`, which ends at `end` or before; `None` if its sizes can't be right.
    pub fn read(f: &File, at: u64, end: u64) -> Result<Option<Chunk>, Miss> {
        let (kind, head, size) = (f.number(at, 2, false)?, f.number(at + 2, 2, false)?, f.number(at + 4, 4, false)?);
        Ok((head >= 8 && head <= size && size <= end.saturating_sub(at)).then_some(Chunk { at, kind, head, size }))
    }

    /// A number in it.
    pub fn number(&self, f: &File, at: u64, length: u64) -> Result<Option<u64>, Miss> {
        if at + length <= self.size { f.number(self.at + at, length, false).map(Some) } else { Ok(None) }
    }
}

/// A pool of texts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Strings {
    chunk: Chunk,
    pub count: u64,
    utf8: bool,
    start: u64,
}

impl Strings {
    pub fn read(f: &File, chunk: Chunk) -> Result<Strings, Miss> {
        let n = |at| Ok(chunk.number(f, at, 4)?.unwrap_or(0));
        Ok(Strings { chunk, count: n(8)?, utf8: n(16)? & 0x100 != 0, start: n(20)? })
    }

    pub fn numbers(&self) -> [u64; 7] {
        [self.chunk.at, self.chunk.kind, self.chunk.head, self.chunk.size, self.count, self.utf8.into(), self.start]
    }

    pub fn from_numbers(n: [u64; 7]) -> Strings {
        Strings { chunk: Chunk { at: n[0], kind: n[1], head: n[2], size: n[3] }, count: n[4], utf8: n[5] != 0, start: n[6] }
    }

    /// Text number `i` as UTF-8, if the pool has it.
    pub fn get(&self, f: &File, i: u64) -> Result<Option<Vec<u8>>, Miss> {
        if i >= self.count {
            return Ok(None);
        }
        let Some(offset) = self.chunk.number(f, self.chunk.head + 4 * i, 4)? else { return Ok(None) };
        let mut at = self.start + offset;
        // A length has one unit or two.
        let mut length = || -> Result<Option<u64>, Miss> {
            let unit = if self.utf8 { 1 } else { 2 };
            let bits = 8 * unit - 1;
            let Some(first) = self.chunk.number(f, at, unit)? else { return Ok(None) };
            at += unit;
            if first >> bits == 0 {
                return Ok(Some(first));
            }
            let second = self.chunk.number(f, at, unit)?;
            at += unit;
            Ok(second.map(|n| (first & ((1 << bits) - 1)) << (8 * unit) | n))
        };
        let Some(mut n) = length()? else { return Ok(None) };
        if self.utf8 {
            // The first counts characters.
            match length()? {
                Some(bytes) => n = bytes,
                None => return Ok(None),
            }
        } else {
            n *= 2;
        }
        if n > LONGEST || at + n > self.chunk.size {
            return Ok(None);
        }
        let b = f.around(self.chunk.at + at, n)?;
        Ok(Some(if self.utf8 { joined(b) } else { utf16(b) }))
    }
}

/// Android writes a character above U+FFFF into a pool of UTF-8 as the two halves that it has in UTF-16, of three bytes each.
pub fn joined(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while let Some(c) = b.get(i) {
        if let (0xed, Some([_, h @ 0xa0..=0xaf, l, 0xed, m @ 0xb0..=0xbf, n])) = (c, b.get(i..i + 6)) {
            let bits = |x: &u8| u32::from(x & 63);
            let code = 0x10000 + ((bits(h) & 15) << 16 | bits(l) << 10 | (bits(m) & 15) << 6 | bits(n));
            if let Some(c) = char::from_u32(code) {
                out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                i += 6;
                continue;
            }
        }
        out.push(*c);
        i += 1;
    }
    out
}

/// UTF-8. Half of a pair, which no text should have, is written as three bytes and so isn't UTF-8.
fn utf16(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    for c in char::decode_utf16(b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]))) {
        match c {
            Ok(c) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            Err(e) => {
                let n = e.unpaired_surrogate();
                out.extend([0xe0 | (n >> 12) as u8, 0x80 | (n >> 6 & 63) as u8, 0x80 | (n & 63) as u8]);
            }
        }
    }
    out
}

/// A value with its type.
#[derive(Clone, Debug, PartialEq)]
pub enum Scalar {
    Null,
    Text(Vec<u8>),
    /// A text that its pool doesn't have.
    Lost,
    Int(i64),
    Bool(bool),
    Float(u32),
    /// `reference` or `attribute`, and the number of the resource.
    Link(&'static str, u64),
    /// A dimension or a fraction, with its unit.
    Measure(&'static str, f64, &'static str),
    Color(u32),
    Other(u64, u64),
}

const UNITS: [&str; 6] = ["px", "dp", "sp", "pt", "in", "mm"];

impl Scalar {
    pub fn read(f: &File, strings: &Strings, kind: u64, data: u64) -> Result<Scalar, Miss> {
        let n = data as u32;
        // A signed mantissa of 24 bits, which has 0, 7, 15 or 23 bits behind the point.
        let number = f64::from(n as i32 >> 8) / f64::from(1u32 << [0, 7, 15, 23][(n >> 4 & 3) as usize]);
        let unit = (n & 15) as usize;
        Ok(match kind {
            0 => Scalar::Null,
            1 | 7 if n == 0 => Scalar::Null,
            1 | 7 => Scalar::Link("reference", data),
            2 | 8 => Scalar::Link("attribute", data),
            3 => strings.get(f, data)?.map_or(Scalar::Lost, Scalar::Text),
            4 => Scalar::Float(n),
            5 if unit < UNITS.len() => Scalar::Measure("dimension", number, UNITS[unit]),
            6 if unit < 2 => Scalar::Measure("fraction", number, ["own", "parent"][unit]),
            0x12 => Scalar::Bool(n != 0),
            0x1c..=0x1f => Scalar::Color(n),
            0x11 => Scalar::Int(i64::from(n)),
            0x10..=0x1f => Scalar::Int(i64::from(n as i32)),
            _ => Scalar::Other(kind, data),
        })
    }

    /// What it takes of what a file may show.
    pub fn cost(&self) -> u64 {
        if let Scalar::Text(t) = self { 16 + t.len() as u64 } else { 16 }
    }

    pub fn value(&self, pool: &mut Pool) -> PV {
        match self {
            Scalar::Null | Scalar::Lost => PV::Null,
            Scalar::Text(t) => pool.text(t),
            Scalar::Int(n) => PV::Int(i128::from(*n)),
            Scalar::Bool(b) => PV::Bool(*b),
            Scalar::Float(b) => PV::Float32(*b),
            Scalar::Link(what, id) => PV::map(vec![(what, PV::int(*id))]),
            Scalar::Measure(what, n, unit) => PV::map(vec![(what, PV::Float64(n.to_bits())), ("unit", PV::Str(unit))]),
            Scalar::Color(n) => {
                let mut text = vec![b'#'];
                text.extend((0..8).rev().map(|i| b"0123456789abcdef"[(n >> (4 * i) & 15) as usize]));
                PV::map(vec![("color", pool.text(&text))])
            }
            Scalar::Other(kind, data) => PV::map(vec![("type", PV::int(*kind)), ("data", PV::int(*data))]),
        }
    }
}

/// How much a file of `length` bytes may show: many places can lead to the same long text.
pub fn allowance(length: u64) -> u64 {
    (64 << 20) + length.saturating_mul(8)
}

pub const TOO_MUCH: &str = "the file shows the same values again and again; the rest is not read";

static ATTRIBUTES: &str = include_str!("attributes.txt");

/// The name of one of Android's own attributes.
pub fn attribute(id: u64) -> Option<&'static str> {
    if id >> 16 != 0x0101 {
        return None;
    }
    let mut next = 0;
    for line in ATTRIBUTES.lines() {
        match line.strip_prefix('@') {
            Some(n) => next = u64::from_str_radix(n, 16).ok()?,
            None if next == id => return Some(line),
            None => next += 1,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!([0x01010000, 0x01010003, 0x0101021b, 0x01019999, 0x7f010000].map(attribute), [Some("theme"), Some("name"), Some("versionCode"), None, None]);
    }

    #[test]
    fn half_a_pair_is_no_text() {
        assert_eq!(utf16(&[0x41, 0, 0x3d, 0xd8, 0x00, 0xde]), "A\u{1f600}".as_bytes());
        assert_eq!(joined(b"A\xed\xa0\xbd\xed\xb8\x80\xed\xa0\xbd"), b"A\xf0\x9f\x98\x80\xed\xa0\xbd");
        assert!(core::str::from_utf8(&utf16(&[0x3d, 0xd8, 0x41, 0])).is_err());
    }
}
