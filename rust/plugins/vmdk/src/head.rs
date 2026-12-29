//! The header of an extent that grows, and where the file ends by its tables.

use alloc::vec::Vec;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

pub const MARK: &[u8] = b"KDMV";
/// Formats of VMware's servers, which are only named.
pub const COWD: &[u8] = b"COWD\x01\0\0\0";
pub const SESPARSE: &[u8] = b"\xbe\xba\xfe\xca\0\0\0\0\x01\0\0\0\x02\0\0\0";
pub const SECTOR: u64 = 512;
/// The first table is at the end of the file, where a second header says its place.
const AT_END: u64 = u64::MAX;
/// What comes at the end then: a mark, that header, and a sector of zeros.
pub const FOOT: u64 = 3 * SECTOR;

pub fn u32_(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 4).map_or(0, |b| u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])))
}
pub fn u64_(b: &[u8], at: usize) -> u64 {
    u32_(b, at) | u32_(b, at + 4) << 32
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Head {
    pub version: u64,
    /// The bytes of the disk, or of the part of it that is in this file, and those of a grain.
    pub size: u64,
    pub grain: u64,
    /// The entries of a table of the second level.
    pub entries: u64,
    /// The first table and its copy, in bytes from the start of the file; 0 for none.
    pub first: u64,
    pub copy: u64,
    /// Offset and length of the descriptor.
    pub text: (u64, u64),
    pub overhead: u64,
    pub dirty: bool,
    pub zeros: bool,
    pub packed: bool,
    pub marks: bool,
    /// The place of the first table is only at the end.
    pub at_end: bool,
}

/// Is this sector the mark in front of the second header?
pub fn is_foot(b: &[u8]) -> bool {
    u64_(b, 0) == 1 && u32_(b, 8) == 0 && u32_(b, 12) == 3
}

impl Head {
    pub fn parse(b: &[u8]) -> Option<Head> {
        if !b.starts_with(MARK) || b.len() < 79 {
            return None;
        }
        let bytes = |at| u64_(b, at).checked_mul(SECTOR).filter(|n| *n <= i64::MAX as u64);
        let (version, flags, first) = (u32_(b, 4), u32_(b, 8), u64_(b, 56));
        let at_end = first == AT_END;
        let h = Head {
            version,
            size: bytes(12)?,
            grain: bytes(20)?,
            entries: u32_(b, 44),
            first: if at_end { 0 } else { bytes(56)? },
            copy: if flags & 2 != 0 { bytes(48)? } else { 0 },
            text: (bytes(28)?, bytes(36)?),
            overhead: bytes(64)?,
            dirty: b[72] != 0,
            zeros: flags & 4 != 0,
            packed: flags & 1 << 16 != 0,
            marks: flags & 1 << 17 != 0,
            at_end,
        };
        // What a program that takes the file for text would have changed.
        let lines = flags & 1 == 0 || b[73..77] == *b"\n \r\n";
        let right = matches!(version, 1..=3) && lines && (SECTOR..=32 << 20).contains(&h.grain) && (1..=4096).contains(&h.entries);
        (right && (at_end || h.first > 0 || h.copy > 0)).then_some(h)
    }

    /// The header, with the place of the first table from the end of the file if it is there. `false`: nothing says where it is.
    pub fn read(f: &File) -> Result<Option<(Head, bool)>, Miss> {
        let Some(h) = Head::parse(f.up_to(0, SECTOR)?) else { return Ok(None) };
        if !h.at_end {
            return Ok(Some((h, true)));
        }
        let Some(from) = f.end().checked_sub(FOOT) else { return Ok(Some((h, false))) };
        let b = f.get(from, FOOT)?;
        let second = Head::parse(&b[SECTOR as usize..]).filter(|s| is_foot(b) && !s.at_end && (s.size, s.grain, s.entries) == (h.size, h.grain, h.entries));
        Ok(Some(second.map_or((h, false), |s| (Head { text: h.text, at_end: true, ..s }, true))))
    }

    /// How much of the disk one table of the second level is for, and how many there are.
    pub fn covers(&self) -> u64 {
        self.grain * self.entries
    }
    pub fn tables(&self) -> u64 {
        self.size.div_ceil(self.covers())
    }
    pub fn first(&self) -> u64 {
        if self.first > 0 { self.first } else { self.copy }
    }

    /// Where the last thing ends that the tables name, if there are at most so many of them. The file begins at `base`.
    pub fn end(&self, f: &File, base: u64, most: u64) -> Result<Option<u64>, Miss> {
        let n = self.tables();
        if n > most {
            return Ok(None);
        }
        let mut end = self.first().saturating_add(n * 4).max(self.overhead).max(self.text.0 + self.text.1);
        let first: Vec<u64> = f.up_to(base.saturating_add(self.first()), n * 4)?.chunks_exact(4).map(|e| u32_(e, 0) * SECTOR).collect();
        let (mut last, mut need) = ((0, 0), false);
        for (t, at) in first.iter().zip(0..).filter(|(t, _)| **t > 0) {
            end = end.max(t + self.entries * 4);
            match f.up_to(base.saturating_add(*t), self.entries * 4) {
                Ok(b) => last = b.chunks_exact(4).zip(0..).map(|(e, i)| (u32_(e, 0), at * self.entries + i)).chain([last]).max().unwrap_or(last),
                Err(Miss::Need) => need = true,
                Err(m) => return Err(m),
            }
        }
        if need {
            return Err(Miss::Need);
        }
        let (at, i) = (last.0 * SECTOR, last.1);
        if last.0 > 1 {
            end = end.max(if !self.packed {
                // The last grain of the disk can be shorter.
                at + self.grain.min(self.size.saturating_sub(i * self.grain))
            } else if self.marks {
                (at + 12 + u32_(f.up_to(base.saturating_add(at), 12)?, 8)).next_multiple_of(SECTOR)
            } else {
                at + 1
            });
        }
        Ok(Some(end))
    }
}
