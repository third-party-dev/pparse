//! Volume descriptors, from sector 16 of a session on, and where the next session begins.

use alloc::vec::Vec;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

pub const SECTOR: u64 = 2048;
/// Sectors before the descriptors.
pub const AREA: u64 = 16;
/// Of the descriptors of one session.
const MOST: u64 = 64;
/// The type of a primary descriptor, the mark, and the version.
pub const MARK: &[u8] = b"\x01CD001\x01";

pub fn n16(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 2).map_or(0, |b| u64::from(b[0]) | u64::from(b[1]) << 8)
}

pub fn n32(b: &[u8], at: usize) -> u64 {
    n16(b, at) | n16(b, at + 2) << 16
}

/// A number that is there twice, in each byte order: what the first says, and whether the other agrees.
pub fn both(b: &[u8], at: usize) -> (u64, bool) {
    let n = n32(b, at);
    (n, b.get(at + 4..at + 8).is_some_and(|b| b.iter().fold(0, |v, x| v << 8 | u64::from(*x)) == n))
}

/// What the descriptors of a session say.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Set {
    /// The first sector of the session, and how many descriptors it has.
    pub start: u64,
    pub count: u64,
    /// The size of a block, and how many blocks the volume has.
    pub block: u64,
    pub blocks: u64,
    /// The root directories by the three kinds of descriptors: block and bytes, or zeros. The numbers of the descriptors.
    pub roots: [(u64, u64); 3],
    pub at: [u64; 3],
    /// The sector of the boot catalog, or 0.
    pub catalog: u64,
    /// The path tables: their size, and the blocks of both.
    pub paths: [u64; 3],
    /// Both byte orders agree, and there is an end.
    pub right: bool,
    pub ended: bool,
}

pub const PRIMARY: usize = 0;
pub const JOLIET: usize = 1;
pub const ENHANCED: usize = 2;
/// Numbers of a set in a state.
const NUMBERS: usize = 19;

impl Set {
    /// The set of the session that begins at sector `start`, if there is one.
    pub fn read(f: &File, start: u64) -> Result<Option<Set>, Miss> {
        let mut s = Set { start, right: true, ..Set::default() };
        for i in 0..MOST {
            let b = match f.around((start + AREA + i) * SECTOR, SECTOR) {
                Err(Miss::Cut) if s.block != 0 => break,
                b => b?,
            };
            if &b[1..6] != b"CD001" {
                break;
            }
            s.count = i + 1;
            let kind = match b[0] {
                0 if b[7..].starts_with(b"EL TORITO SPECIFICATION") => {
                    s.catalog = n32(b, 0x47);
                    continue;
                }
                1 => PRIMARY,
                2 if b[88..91].starts_with(b"%/") && matches!(b[90], b'@' | b'C' | b'E') => JOLIET,
                2 if b[6] == 2 => ENHANCED,
                255 => {
                    s.ended = true;
                    break;
                }
                _ => continue,
            };
            let ((root, a), (length, c)) = (both(b, 158), both(b, 166));
            if s.roots[kind] != (0, 0) {
                continue;
            }
            if kind == PRIMARY {
                let ((blocks, d), (paths, e)) = (both(b, 80), both(b, 132));
                let block = n16(b, 128);
                if !matches!(block, 512 | 1024 | 2048) || b[156] < 34 {
                    return Ok(None);
                }
                (s.block, s.blocks, s.right) = (block, blocks, d && e);
                let table = |at: usize| b[at..at + 4].iter().fold(0, |v, x| v << 8 | u64::from(*x));
                s.paths = [paths, n32(b, 140), table(148)];
            }
            s.right &= a && c;
            (s.roots[kind], s.at[kind]) = ((root, length), start + AREA + i);
        }
        Ok((s.block != 0).then_some(s))
    }

    /// Bytes from the start of the disc to the end of this session. The size counts from the start of the session, but some programs count from the start of the disc.
    pub fn end(&self, disc: u64) -> u64 {
        let (own, all) = (self.start * SECTOR + self.blocks * self.block, self.blocks * self.block);
        if own > disc && self.start > 0 && all > self.start * SECTOR { all } else { own }
    }

    /// Where the session behind this one begins. On a CD, its first sector comes 11,400 or 6,900 sectors later.
    pub fn next(&self, f: &File) -> Result<Option<u64>, Miss> {
        const WINDOW: u64 = 64;
        let size = (self.blocks * self.block).div_ceil(SECTOR);
        let mut found = None;
        let mut need = false;
        for base in [self.start + size, size] {
            for gap in [0, 6900, 11400] {
                let from = base + gap;
                if from <= self.start || from * SECTOR >= f.end() || found.is_some() {
                    continue;
                }
                match f.up_to(from * SECTOR, WINDOW * SECTOR) {
                    // All of them are asked for at once.
                    Err(Miss::Need) => need = true,
                    Err(Miss::Cut) => {}
                    Ok(b) => {
                        let at = b.chunks(SECTOR as usize).position(|b| b.starts_with(MARK)).map(|i| from + i as u64);
                        found = at.and_then(|at| at.checked_sub(AREA)).filter(|s| *s > self.start);
                    }
                }
            }
        }
        if need { Err(Miss::Need) } else { Ok(found) }
    }

    pub fn numbers(&self) -> Vec<u64> {
        let mut n = alloc::vec![self.start, self.count, self.block, self.blocks, self.catalog, self.right.into(), self.ended.into()];
        n.extend(self.roots.iter().flat_map(|(a, b)| [*a, *b]));
        n.extend(self.at);
        n.extend(self.paths);
        n
    }
    pub fn load(n: &[u64]) -> Option<Set> {
        let n: &[u64; NUMBERS] = n.try_into().ok()?;
        if !matches!(n[2], 512 | 1024 | 2048) || [n[0], n[3]].iter().any(|n| *n > u64::from(u32::MAX) + 1) {
            return None;
        }
        let roots = [(n[7], n[8]), (n[9], n[10]), (n[11], n[12])];
        Some(Set { start: n[0], count: n[1], block: n[2], blocks: n[3], catalog: n[4], right: n[5] != 0, ended: n[6] != 0, roots, at: [n[13], n[14], n[15]], paths: [n[16], n[17], n[18]] })
    }
}
