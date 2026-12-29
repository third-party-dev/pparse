//! How to know a UDF volume: the parser of it needs that, and so do those of what else can be on the same disk.

/// The size of a sector of the marks at the start, wherever blocks are not larger, and where they begin.
pub const SECTOR: u64 = 2048;
pub const AREA: u64 = 32768;
/// The block of the anchor that every disk has.
pub const FIRST: u64 = 256;
/// The size of a tag, and the kind of an anchor.
pub const TAG: usize = 16;
pub const ANCHOR: u64 = 2;

fn n16(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 2).map_or(0, |b| u64::from(b[0]) | u64::from(b[1]) << 8)
}

/// The kind of the descriptor in `b`, if its tag is one.
pub fn tag(b: &[u8]) -> Option<u64> {
    let t = b.get(..TAG)?;
    let sum = t.iter().enumerate().filter(|(i, _)| *i != 4).fold(0u8, |s, (_, x)| s.wrapping_add(*x));
    (sum == t[4] && matches!(n16(t, 2), 2 | 3)).then(|| n16(t, 0))
}

/// Is the checksum of what follows the tag right?
pub fn right(b: &[u8]) -> bool {
    let crc = |b: &[u8]| b.iter().fold(0u16, |c, x| (0..8).fold(c ^ u16::from(*x) << 8, |c, _| if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 }));
    b.get(TAG..TAG + n16(b, 10) as usize).is_some_and(|d| u64::from(crc(d)) == n16(b, 8))
}

/// Do the marks at the start, whose first byte is `b[0]`, name a UDF volume? Then whether ISO 9660 is there as well.
pub fn is_marked(b: &[u8]) -> Option<bool> {
    let marks = || b.chunks(SECTOR as usize).filter_map(|b| b.get(1..6)).take_while(|b| matches!(*b, b"CD001" | b"BEA01" | b"NSR02" | b"NSR03" | b"TEA01" | b"BOOT2" | b"CDW02" | [0, 0, 0, 0, 0]));
    marks().any(|m| m.starts_with(b"NSR")).then(|| marks().any(|m| m == b"CD001"))
}

/// Is it an anchor for block `n`?
pub fn is_anchor(b: &[u8], n: u64) -> bool {
    tag(b) == Some(ANCHOR) && n16(b, 12) | n16(b, 14) << 16 == n && right(b)
}

