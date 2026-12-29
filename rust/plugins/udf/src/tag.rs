//! What all descriptors have in common: tags, names, times and extents.

use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::{unix_time, utf16};
pub use pparse_sdk::udf::{ANCHOR, is_anchor, is_marked, right, tag};

pub fn n16(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 2).map_or(0, |b| u64::from(b[0]) | u64::from(b[1]) << 8)
}
pub fn n32(b: &[u8], at: usize) -> u64 {
    n16(b, at) | n16(b, at + 2) << 16
}
pub fn n64(b: &[u8], at: usize) -> u64 {
    n32(b, at) | n32(b, at + 4) << 32
}

pub const PRIMARY: u64 = 1;
pub const POINTER: u64 = 3;
pub const PARTITION: u64 = 5;
pub const LOGICAL: u64 = 6;
pub const END: u64 = 8;
pub const INTEGRITY: u64 = 9;
pub const FILE_SET: u64 = 256;
pub const IDENTIFIER: u64 = 257;
pub const EXTENTS: u64 = 258;
pub const INDIRECT: u64 = 259;
pub const FILE: u64 = 261;
pub const EXTENDED: u64 = 266;

/// Text whose first byte says how large its characters are. `None`: it says something else.
pub fn text(b: &[u8]) -> Option<Vec<u8>> {
    let (first, b) = b.split_first()?;
    let units = match first {
        8 | 254 => b.iter().map(|c| u16::from(*c)).collect::<Vec<_>>(),
        16 | 255 => b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect(),
        _ => return None,
    };
    Some(utf16(&units))
}

/// Text in a field whose last byte says how much of it is used.
pub fn field(b: &[u8]) -> Option<Vec<u8>> {
    let used = usize::from(*b.last()?).min(b.len() - 1);
    text(&b[..used]).filter(|t| !t.is_empty())
}

/// Twelve bytes. Without a zone it is the time of a clock that nobody knows, and stays text.
pub fn time(to: &mut Fields, key: &'static str, ns: &'static str, b: &[u8]) {
    let (y, zone) = (n16(b, 2) as u16 as i16, (n16(b, 0) << 4) as u16 as i16 >> 4);
    let [mo, d, h, mi, s, a, c, e] = b[4..12] else { return };
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 || a > 99 || c > 99 || e > 99 {
        return;
    }
    let known = n16(b, 0) >> 12 == 0 || (-1440..=1440).contains(&zone);
    if !known {
        to.push((key, Say::Text(alloc::format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}").into_bytes())));
        return;
    }
    let zone = if n16(b, 0) >> 12 == 0 { 0 } else { i64::from(zone) };
    let t = unix_time(y.into(), mo.into(), d.into(), h.into(), mi.into(), s.into()) - zone * 60;
    to.push((key, Say::Num(t.into())));
    let part = (u64::from(a) * 10_000 + u64::from(c) * 100 + u64::from(e)) * 1000;
    if part > 0 {
        to.push((ns, Say::Int(part)));
    }
}

/// A place in a partition, as the logical volume numbers them.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct At {
    pub block: u64,
    pub part: u64,
}

impl At {
    pub fn id(self) -> u64 {
        self.part << 32 | self.block
    }
    pub fn of(id: u64) -> At {
        At { block: id & 0xffff_ffff, part: id >> 32 }
    }
}

/// An extent with 16 bytes: its length, and where it is.
pub fn long(b: &[u8], at: usize) -> (u64, At) {
    (n32(b, at), At { block: n32(b, at + 4), part: n16(b, at + 8) })
}
