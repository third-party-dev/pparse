//! An entry set: what a directory says of one file, in 3 to 19 entries of 32 bytes. The first has the attributes and times, the second the place and the length, the others the name.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::{dos_attributes, dos_time, unix_time, utf16};

pub const FILE: u8 = 0x85;
const STREAM: u8 = 0xc0;
const NAME: u8 = 0xc1;
/// The bit that a deleted entry doesn't have.
pub const IN_USE: u8 = 0x80;

/// All entries of a set, one after another. There is always the first.
pub struct Set<'a>(pub &'a [u8]);

/// Does the entry `e` belong to the set that `first` begins?
pub fn goes_on(first: u8, e: u8) -> bool {
    e & 0x40 != 0 && (e ^ first) & IN_USE == 0
}

fn number(b: &[u8], at: usize, n: usize) -> u64 {
    b[at..at + n].iter().rev().fold(0, |v, x| v << 8 | u64::from(*x))
}

impl<'a> Set<'a> {
    /// How many entries the first one says.
    pub fn count(first: &[u8]) -> usize {
        usize::from(first[1]) + 1
    }
    pub fn deleted(&self) -> bool {
        self.0[0] & IN_USE == 0
    }
    fn entries(&self) -> impl Iterator<Item = &'a [u8]> + use<'a> {
        self.0.chunks_exact(32)
    }
    fn stream(&self) -> Option<&'a [u8]> {
        self.entries().nth(1).filter(|e| e[0] | IN_USE == STREAM)
    }
    /// All entries are there, and are those that the checksum was made of. To delete a file, only the bits for "in use" are taken away.
    pub fn whole(&self) -> bool {
        let sum = self.0.iter().enumerate().filter(|(i, _)| !matches!(i, 2 | 3)).fold(0u16, |s, (i, x)| s.rotate_right(1).wrapping_add(u16::from(if i % 32 == 0 { x | IN_USE } else { *x })));
        self.0.len() == Self::count(self.0) * 32 && self.stream().is_some() && u64::from(sum) == number(self.0, 2, 2)
    }
    pub fn name(&self) -> Vec<u8> {
        let n = self.stream().map_or(0, |e| usize::from(e[3]));
        let mut units = self.entries().skip(2).filter(|e| e[0] | IN_USE == NAME).flat_map(|e| e[2..].chunks_exact(2)).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>();
        units.truncate(n);
        utf16(&units)
    }
    pub fn is_dir(&self) -> bool {
        self.0[4] & 0x10 != 0
    }
    pub fn first(&self) -> u64 {
        self.stream().map_or(0, |e| number(e, 20, 4))
    }
    pub fn size(&self) -> u64 {
        self.stream().map_or(0, |e| number(e, 24, 8))
    }
    /// What was written of it. The rest reads as zeros.
    pub fn valid(&self) -> u64 {
        self.stream().map_or(0, |e| number(e, 8, 8))
    }
    /// Its clusters lie in a row, and the table says nothing of them.
    pub fn in_a_row(&self) -> bool {
        self.stream().is_some_and(|e| e[1] & 2 != 0)
    }

    pub fn value(&self, path: Vec<u8>) -> Fields {
        let b = self.0;
        let mut v = vec![("name", Say::Text(path))];
        if !self.is_dir() {
            v.push(("size", Say::Int(self.size())));
            if self.valid() < self.size() {
                v.push(("valid_size", Say::Int(self.valid())));
            }
        }
        time(&mut v, ["mtime", "mtime_ns"], number(b, 12, 4), b[21], b[23]);
        time(&mut v, ["atime", "atime_ns"], number(b, 16, 4), 0, b[24]);
        time(&mut v, ["crtime", "crtime_ns"], number(b, 8, 4), b[20], b[22]);
        v.extend([("typeflag", Say::Word(if self.is_dir() { "directory" } else { "regular" })), ("inode", Say::Int(self.first()))]);
        v.extend(dos_attributes(b[4]));
        v
    }
}

/// `tens`: hundredths of a second to add, up to 199. `zone`: quarters of an hour east of UTC in 7 bits, if the highest bit is set. Without it, the time is only text.
fn time(to: &mut Fields, [key, rest]: [&'static str; 2], stamp: u64, tens: u8, zone: u8) {
    let (date, time, tens) = ((stamp >> 16) as u16, stamp as u16, tens.min(199));
    let (y, m, d) = (1980 + i64::from(date >> 9), i64::from(date >> 5 & 15), i64::from(date & 31));
    let (h, min, s) = (i64::from(time >> 11), i64::from(time >> 5 & 63), i64::from(time & 31) * 2);
    let real = (1..=12).contains(&m) && d > 0 && h < 24 && min < 60 && s < 60;
    if zone & 0x80 == 0 || !real {
        to.extend(dos_time(date, Some(time), tens).map(|t| (key, Say::Text(t))));
        return;
    }
    let quarters = i64::from((zone << 1) as i8 >> 1);
    to.push((key, Say::Num(i128::from(unix_time(y, m, d, h, min, s) + i64::from(tens / 100) - quarters * 900))));
    if tens % 100 != 0 {
        to.push((rest, Say::Int(u64::from(tens % 100) * 10_000_000)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_with_a_zone() {
        // 2024-05-01 12:30:08, and one second and a half.
        let stamp = 0x58a1_63c4;
        let get = |zone| {
            let mut v = Vec::new();
            time(&mut v, ["t", "ns"], stamp, 150, zone);
            v
        };
        assert!(matches!(get(0x80)[..], [("t", Say::Num(1_714_566_609)), ("ns", Say::Int(500_000_000))]));
        assert!(matches!(get(0x88)[0], (_, Say::Num(1_714_559_409))));
        assert!(matches!(get(0xfc)[0], (_, Say::Num(1_714_570_209))));
        assert!(matches!(&get(0x08)[..], [("t", Say::Text(t))] if t == b"2024-05-01 12:30:09.50"));
    }
}
