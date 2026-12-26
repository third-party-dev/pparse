//! Finding a zip archive's central directory from the end of the file: what a format built on zip needs
//! to recognise its own archives in a probe. Reading the archive is the `zip` plugin's work.

use alloc::vec::Vec;

/// How much of the end of a file the end records can be in: the end record with the longest comment,
/// the zip64 locator and the zip64 record.
pub const TAIL: u64 = 65535 + 22 + 20 + 56;

pub fn u16_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?) as u64)
}

pub fn u32_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?) as u64)
}

pub fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

/// Where the end of central directory record is in the tail of a file; `None` if there is none.
pub fn find_eocd(tail: &[u8]) -> Option<usize> {
    let last = tail.len().checked_sub(22)?;
    let is_record = |i: &usize| tail[*i..].starts_with(b"PK\x05\x06");
    let fits = |i: &usize| i + 22 + u16_at(tail, i + 20).unwrap_or(0) as usize == tail.len();
    // A comment length that does not match: take the last signature anyway.
    (0..=last).rev().find(|i| is_record(i) && fits(i)).or_else(|| (0..=last).rev().find(is_record))
}

/// The central directory as (offset, length), from the last bytes of a file, which begin at `from`.
/// It ends where the end records begin, so data in front of the archive does not matter.
pub fn directory(tail: &[u8], from: u64) -> Option<(u64, u64)> {
    let i = find_eocd(tail)?;
    let (mut end, mut size) = (i, u32_at(tail, i + 12)?);
    if i >= 20 && tail[i - 20..].starts_with(b"PK\x06\x07") {
        end = i.checked_sub(20 + 56)?;
        if !tail[end..].starts_with(b"PK\x06\x06") {
            return None;
        }
        size = u64_at(tail, end + 40)?;
    }
    let end = from + end as u64;
    Some((end.checked_sub(size)?, size))
}

/// The member names of (the beginning of) a central directory.
pub fn names(mut dir: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    while dir.starts_with(b"PK\x01\x02") {
        let len = |at| u16_at(dir, at).map(|n| n as usize);
        let (Some(n), Some(e), Some(c)) = (len(28), len(30), len(32)) else { break };
        let Some(name) = dir.get(46..46 + n) else { break };
        out.push(name);
        dir = dir.get(46 + n + e + c..).unwrap_or(&[]);
    }
    out
}
