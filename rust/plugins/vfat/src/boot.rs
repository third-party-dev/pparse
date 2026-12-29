//! The boot sector, which says where everything is.

use alloc::vec::Vec;
use pparse_sdk::fs::Link;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

pub const MARK: &[u8] = &[0x55, 0xaa];

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Boot {
    /// 12, 16 or 32.
    pub bits: u64,
    pub sector: u64,
    /// Bytes of a cluster.
    pub cluster: u64,
    /// Bytes, from the start: the first table, one table, the fixed root directory and its length, the first cluster, the end.
    pub table: u64,
    pub tables: u64,
    pub table_size: u64,
    pub root: u64,
    pub root_size: u64,
    pub data: u64,
    pub end: u64,
    /// How many clusters there are. The first one has the number 2.
    pub clusters: u64,
    /// Of FAT32: the first cluster of the root directory, and the sector of the copy.
    pub root_cluster: u64,
    pub copy: u64,
    pub media: u8,
}

fn u16_at(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 2).map_or(0, |b| u64::from(u16::from_le_bytes([b[0], b[1]])))
}

fn u32_at(b: &[u8], at: usize) -> u64 {
    u16_at(b, at) | u16_at(b, at + 2) << 16
}

impl Boot {
    /// `None` if the numbers can't be those of a FAT volume. NTFS and exFAT have zeros in some of these places.
    pub fn parse(b: &[u8]) -> Option<Boot> {
        let (sector, per, reserved, tables, entries) = (u16_at(b, 11), u64::from(*b.get(13)?), u16_at(b, 14), u64::from(b[16]), u16_at(b, 17));
        let media = *b.get(21)?;
        let good = b.len() >= 512 && matches!(sector, 512 | 1024 | 2048 | 4096) && per.is_power_of_two() && reserved > 0 && (1..=4).contains(&tables) && (media == 0xf0 || media >= 0xf8);
        if !good || entries * 32 % sector != 0 {
            return None;
        }
        let total = if u16_at(b, 19) != 0 { u16_at(b, 19) } else { u32_at(b, 32) };
        // Only FAT32 has nothing in the old place for the size of a table.
        let small = u16_at(b, 22);
        let table_size = if small != 0 { small } else { u32_at(b, 36) };
        let data = reserved + tables * table_size + entries * 32 / sector;
        if table_size == 0 || data >= total || (small == 0) != (entries == 0) {
            return None;
        }
        let clusters = (total - data) / per;
        let bits = if small == 0 { 32 } else if clusters < 4085 { 12 } else { 16 };
        // A table that is too short for all clusters is the limit, as in Linux.
        let clusters = clusters.min((table_size * sector * 8 / bits).saturating_sub(2));
        if clusters == 0 {
            return None;
        }
        let root = reserved + tables * table_size;
        Some(Boot {
            bits, sector, cluster: per * sector, table: reserved * sector, tables, table_size: table_size * sector, root: root * sector, root_size: entries * 32, data: data * sector, end: total * sector,
            clusters, root_cluster: if bits == 32 { u32_at(b, 44) } else { 0 }, copy: if bits == 32 { u16_at(b, 50) * sector } else { 0 }, media,
        })
    }

    pub fn numbers(&mut self) -> [&mut u64; 13] {
        [
            &mut self.bits, &mut self.sector, &mut self.cluster, &mut self.table, &mut self.tables, &mut self.table_size, &mut self.root, &mut self.root_size, &mut self.data, &mut self.end, &mut self.clusters,
            &mut self.root_cluster, &mut self.copy,
        ]
    }

    /// Where a cluster is.
    pub fn place(&self, n: u64) -> Option<u64> {
        (2..self.clusters + 2).contains(&n).then(|| self.data + (n - 2) * self.cluster)
    }

    /// The row of a cluster in the first table. Nothing is there on a disk that is cut.
    pub fn row(&self, f: &File, n: u64) -> Result<u64, Miss> {
        let at = self.table + n * self.bits / 8;
        let v = match f.number(at, if self.bits == 32 { 4 } else { 2 }, false) {
            Err(Miss::Cut) => return Ok(0),
            v => v?,
        };
        Ok(match self.bits {
            12 if n % 2 == 1 => v >> 4,
            12 => v & 0xfff,
            32 => v & 0x0fff_ffff,
            _ => v,
        })
    }

    pub fn link(&self, f: &File, n: u64) -> Result<Link, Miss> {
        let v = self.row(f, n)?;
        // Everything from here on ends a chain; the one before it marks a bad cluster.
        let end = (1u64 << self.bits.min(28)) - 8;
        Ok(if v >= end { Link::End } else if self.place(v).is_some() { Link::Next(v) } else { Link::Not })
    }

    /// The first row has the media byte and ones: this is how a table begins.
    pub fn first_row(&self, b: &[u8]) -> bool {
        b.first() == Some(&self.media) && b.get(1) == Some(&0xff) && b.get(2).is_some_and(|x| *x == 0xff || self.bits == 12 && x & 15 == 15)
    }

    /// The serial number and the name in the boot sector.
    pub fn names(&self, b: &[u8]) -> (u64, Vec<u8>) {
        let at = if self.bits == 32 { 66 } else { 38 };
        match b.get(at) {
            Some(0x29) => (u32_at(b, at + 1), trim(&b[at + 5..at + 16])),
            Some(0x28) => (u32_at(b, at + 1), Vec::new()),
            _ => (0, Vec::new()),
        }
    }
}

/// Without the spaces at its end.
pub fn trim(b: &[u8]) -> Vec<u8> {
    let n = b.iter().rposition(|c| !matches!(c, b' ' | 0)).map_or(0, |n| n + 1);
    b[..n].to_vec()
}
