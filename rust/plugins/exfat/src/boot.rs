//! The boot region: a sector that says where everything is, ten more, and one with their checksum.

use pparse_sdk::fs::Link;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

pub const MARK: &[u8] = b"EXFAT   ";
/// The first table has the media byte and ones.
pub const FIRST_ROWS: &[u8] = &[0xf8, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Boot {
    pub sector: u64,
    /// Bytes of a cluster.
    pub cluster: u64,
    /// Bytes, from the start: the table and its length, the first cluster, the end.
    pub table: u64,
    pub table_size: u64,
    pub data: u64,
    pub end: u64,
    /// How many clusters there are. The first one has the number 2.
    pub clusters: u64,
    pub root_cluster: u64,
    pub serial: u64,
    pub flags: u64,
    /// 2 for TexFAT.
    pub tables: u64,
    /// 1 is the only one that there is.
    pub revision: u64,
}

fn number(b: &[u8], at: usize, n: usize) -> u64 {
    b[at..at + n].iter().rev().fold(0, |v, x| v << 8 | u64::from(*x))
}

impl Boot {
    /// `None` if the numbers can't be those of an exFAT volume.
    pub fn parse(b: &[u8]) -> Option<Boot> {
        if b.len() < 512 || b[3..11] != *MARK || b[11..64].iter().any(|x| *x != 0) || b[510..512] != [0x55, 0xaa] {
            return None;
        }
        let (sector, per) = (u32::from(b[108]), u32::from(b[109]));
        let tables = u64::from(b[110]);
        if !(9..=12).contains(&sector) || per > 25 - sector || !(1..=2).contains(&tables) {
            return None;
        }
        let (length, table, table_size, data, clusters, root) = (number(b, 72, 8), number(b, 80, 4), number(b, 84, 4), number(b, 88, 4), number(b, 92, 4), number(b, 96, 4));
        let bytes = |n: u64| n.checked_mul(1 << sector);
        let end = bytes(length).filter(|n| *n <= i64::MAX as u64)?;
        let fits = table >= 24 && data >= table + table_size * tables && data + (clusters << per) <= length && (clusters + 2) * 4 <= table_size << sector;
        if !fits || !(2..clusters + 2).contains(&root) {
            return None;
        }
        Some(Boot {
            sector: 1 << sector, cluster: 1 << (sector + per), table: table << sector, table_size: table_size << sector, data: data << sector, end, clusters, root_cluster: root, serial: number(b, 100, 4),
            flags: number(b, 106, 2), tables, revision: number(b, 105, 1),
        })
    }

    pub fn numbers(&mut self) -> [&mut u64; 12] {
        [
            &mut self.sector, &mut self.cluster, &mut self.table, &mut self.table_size, &mut self.data, &mut self.end, &mut self.clusters, &mut self.root_cluster, &mut self.serial, &mut self.flags, &mut self.tables,
            &mut self.revision,
        ]
    }

    /// Where a cluster is.
    pub fn place(&self, n: u64) -> Option<u64> {
        (2..self.clusters + 2).contains(&n).then(|| self.data + (n - 2) * self.cluster)
    }

    pub fn link(&self, f: &File, n: u64) -> Result<Link, Miss> {
        let v = match f.number(self.table + n * 4, 4, false) {
            // Nothing is there on a disk that is cut.
            Err(Miss::Cut) => 0,
            v => v?,
        };
        Ok(if v == 0xffff_ffff { Link::End } else if self.place(v).is_some() { Link::Next(v) } else { Link::Not })
    }
}

/// These bytes of the boot sector change while the volume is in use, and count neither for the checksum nor for the copy.
fn changes(at: usize) -> bool {
    matches!(at, 106 | 107 | 112)
}

/// Is the checksum of a boot region right? It has 12 sectors, and the last one is full of the checksum.
pub fn right(region: &[u8]) -> bool {
    let (b, sums) = region.split_at(region.len() / 12 * 11);
    let sum = b.iter().enumerate().filter(|(i, _)| !changes(*i)).fold(0u32, |s, (_, x)| s.rotate_right(1).wrapping_add(u32::from(*x)));
    !sums.is_empty() && sums.chunks_exact(4).all(|c| *c == sum.to_le_bytes())
}

pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).enumerate().all(|(i, (x, y))| x == y || changes(i))
}
