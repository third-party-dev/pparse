//! The table, and the chain behind an extended partition.

use alloc::collections::BTreeSet;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Item, Layout, Say, Table};
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, unsupported};

pub const MARK: &[u8] = &[0x55, 0xaa];
/// What tells a table from the rest: the first sector, and the mark of a Linux kernel behind it.
pub const HEAD: u64 = 520;
/// Linux ends a chain after 100 tables.
const CHAIN: usize = 256;
/// The type that says: the table that counts is GPT's.
pub const PROTECTIVE: u8 = 0xee;
/// What is compared to find the size of a sector, and where some file systems have their first bytes.
const WITNESS: u64 = 4096;
const LATER: u64 = 65536;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub status: u8,
    pub kind: u8,
    /// In sectors.
    pub start: u64,
    pub count: u64,
}

impl Row {
    pub fn extended(&self) -> bool {
        matches!(self.kind, 0x05 | 0x0f | 0x85)
    }
    fn end(&self) -> u64 {
        self.start + self.count
    }
}

/// The four rows of a sector with a table.
pub fn rows(b: &[u8]) -> [Row; 4] {
    let n = |at: usize| b.get(at..at + 4).map_or(0, |b| u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])));
    let byte = |at: usize| b.get(at).copied().unwrap_or(0);
    [446, 462, 478, 494].map(|at| Row { status: byte(at), kind: byte(at + 4), start: n(at + 8), count: n(at + 12) })
}

pub fn marked(b: &[u8]) -> bool {
    b.get(510..512) == Some(MARK)
}

/// Is it the boot sector of a file system, or the beginning of a Linux kernel? They end with the same mark.
fn boot_sector(b: &[u8]) -> bool {
    let has = |at: usize, text: &[u8]| b.get(at..at + text.len()) == Some(text);
    let fat = (has(54, b"FAT") || has(82, b"FAT")) && matches!(b[11..13], [0, 2 | 4 | 8 | 16]) && b[13].is_power_of_two();
    fat || has(3, b"NTFS    ") || has(3, b"EXFAT   ") || has(3, b"-FVE-FS-") || has(514, b"HdrS")
}

/// Can the first bytes of a disk be a table with at least one partition?
pub fn plausible(b: &[u8]) -> bool {
    if !marked(b) || boot_sector(b) {
        return false;
    }
    let rows = rows(b);
    let good = |r: &Row| matches!(r.status, 0 | 0x80) && (r.count == 0 || r.kind != 0 && r.start > 0);
    let mut used: Vec<&Row> = rows.iter().filter(|r| r.count > 0 && r.kind != PROTECTIVE).collect();
    used.sort_by_key(|r| r.start);
    rows.iter().all(good) && rows.iter().any(|r| r.count > 0) && used.windows(2).all(|w| w[0].end() <= w[1].start)
}

/// The table does not say how large a sector is. 512 bytes are taken unless only 4096 fit: all partitions are on the disk then, and where the first one would begin with sectors of 512 bytes is nothing, but
/// there is something where it begins with 4096. For an extended partition, that is the mark of the table in it. `read` gives the bytes at a place.
pub fn sector_size<E>(rows: &[Row; 4], length: u64, mut read: impl FnMut(u64, u64) -> Result<Vec<u8>, E>) -> Result<u64, E> {
    let used = || rows.iter().filter(|r| r.count > 0);
    if used().any(|r| r.end() * 4096 > length) {
        return Ok(512);
    }
    if let Some(x) = used().find(|r| r.extended()) {
        let [small, large] = [read(x.start * 512, 512)?, read(x.start * 4096, 512)?];
        return Ok(if !marked(&small) && marked(&large) { 4096 } else { 512 });
    }
    let Some(first) = used().min_by_key(|r| r.start) else { return Ok(512) };
    let there = |b: &[u8]| b.iter().any(|x| *x != 0);
    let [small, later, large] = [read(first.start * 512, WITNESS)?, read(first.start * 512 + LATER, WITNESS)?, read(first.start * 4096, WITNESS)?];
    Ok(if !there(&small) && !there(&later) && there(&large) { 4096 } else { 512 })
}

/// Words for the types that are in use. Several systems took the same number, so it is a guess.
pub fn type_name(kind: u8) -> Option<&'static str> {
    Some(match kind {
        0x01 => "fat12",
        0x04 | 0x06 | 0x0e => "fat16",
        0x05 | 0x0f | 0x85 => "extended",
        0x07 => "ntfs-or-exfat",
        0x0b | 0x0c => "fat32",
        0x11 | 0x14 | 0x16 | 0x17 | 0x1b | 0x1c | 0x1e => "hidden-windows",
        0x27 => "windows-recovery",
        0x39 => "plan9",
        0x41 => "prep-boot",
        0x42 => "windows-dynamic-disk",
        0x63 => "sysv",
        0x81 => "minix",
        0x82 => "linux-swap",
        0x83 => "linux",
        0x84 => "hibernation",
        0x88 => "linux-plaintext",
        0x8e => "linux-lvm",
        0xa5 => "freebsd",
        0xa6 => "openbsd",
        0xa8 => "darwin",
        0xa9 => "netbsd",
        0xab => "darwin-boot",
        0xaf => "hfs",
        0xbe | 0xbf => "solaris",
        0xda => "non-fs-data",
        0xe8 => "luks",
        0xea => "linux-extended-boot",
        0xeb => "befs",
        0xee => "gpt-protective",
        0xef => "efi-system",
        0xfb => "vmfs",
        0xfd => "linux-raid",
        _ => return None,
    })
}

fn say(index: u64, r: &Row) -> Fields {
    let mut v = vec![("index", Say::Int(index)), ("type", Say::Int(r.kind.into()))];
    v.extend(type_name(r.kind).map(|n| ("type_name", Say::Word(n))));
    match r.status {
        0 => {}
        0x80 => v.push(("active", Say::Yes)),
        n => v.push(("status", Say::Int(n.into()))),
    }
    v
}

pub struct Mbr;

impl Table for Mbr {
    fn read(f: &File) -> Result<Layout, Stop> {
        let first = f.get(0, 512)?;
        if !marked(first) {
            return unsupported("the first sector does not end with the mark of a partition table");
        }
        let rows = rows(first);
        // At the end of a disk that is cut there is nothing.
        let size = sector_size(&rows, f.end(), |at, n| if at < f.end() { f.up_to(at, n).map(<[u8]>::to_vec) } else { Ok(Vec::new()) })?;
        let mut l = Layout::default();
        l.items.push(Item::area("table", (446, 66)));
        let mut chains = Vec::new();
        for (i, r) in rows.iter().enumerate() {
            let index = i as u64 + 1;
            let mut item = match r.count {
                0 => Item::unused(index),
                _ if r.extended() => {
                    chains.push((l.items.len(), *r));
                    let mut v = say(index, r);
                    v.extend([("offset", Say::Int(r.start * size)), ("size", Say::Int(r.count * size))]);
                    Item::part(v, None)
                }
                _ => Item::part(say(index, r), Some((r.start * size, r.count * size))),
            };
            if r.count > 0 && !matches!(r.status, 0 | 0x80) {
                item.error(ErrorCode::Malformed, "its first byte is neither 00 nor 80");
            }
            l.items.push(item);
        }
        let mut tables = Vec::new();
        for (at, r) in chains {
            if let Err((code, message)) = chain(f, size, &r, &mut l.items, &mut tables)? {
                l.items[at].error(code, message);
            }
        }
        let parts = l.items.iter().filter(|i| i.part).count() as u64;
        let protective = |i: &Item| i.value.contains(&("type", Say::Int(PROTECTIVE.into())));
        l.overlaps(protective);
        if rows.iter().any(|r| r.count > 0 && r.kind == PROTECTIVE) {
            l.root.push(("variant", Say::Word(if parts > 1 { "hybrid" } else { "protective" })));
        }
        let id = u32::from_le_bytes([first[440], first[441], first[442], first[443]]);
        if id != 0 {
            l.root.push(("signature", Say::Text(alloc::format!("{id:08x}").into_bytes())));
        }
        l.root.extend([("sector_size", Say::Int(size)), ("parts", Say::Int(parts))]);
        if parts == 0 {
            l.errors.push((ErrorCode::Malformed, "the table has no partitions"));
        }
        // Of a disk that is cut, nobody knows what else is on it.
        let cut = |i: &Item| i.at.is_some_and(|(o, n)| o + n > f.end()) || matches!(i.error, Some((ErrorCode::Truncated, _)));
        if l.items.iter().any(cut) {
            return Ok(l);
        }
        if first[..440].iter().any(|b| *b != 0) {
            l.items.push(Item::area("boot", (0, 446)));
        }
        l.items.extend(tables.into_iter().map(|at| Item::area("table", (at, size))));
        l.gaps(f.end());
        Ok(l)
    }
}

/// The logical partitions in an extended one, as Linux finds them: each table has one, and says where the next table is. The inner result is why it ends too early.
fn chain(f: &File, size: u64, outer: &Row, items: &mut Vec<Item>, tables: &mut Vec<u64>) -> Result<Result<(), (ErrorCode, &'static str)>, Miss> {
    let mut seen = BTreeSet::new();
    let mut at = outer.start;
    loop {
        if !seen.insert(at) {
            return Ok(Err((ErrorCode::Malformed, "the chain of its tables comes back to one that it had")));
        }
        if seen.len() > CHAIN {
            return Ok(Err((ErrorCode::Limit, "the chain of its tables is longer than what is read")));
        }
        let b = match f.get(at * size, 512) {
            Err(Miss::Cut) => return Ok(Err((ErrorCode::Truncated, "the disk ends before a table in it"))),
            b => b?,
        };
        if !marked(b) {
            return Ok(Err((ErrorCode::Malformed, "there is no table where the next one should be")));
        }
        tables.push(at * size);
        let rows = rows(b);
        for (i, r) in rows.iter().enumerate().filter(|(_, r)| r.count > 0 && !r.extended()) {
            // The last two are only used by some old systems, and can hold anything.
            let inside = at + r.start >= outer.start && at + r.end() <= outer.end();
            if i < 2 || inside {
                items.push(Item::part(say(items.len() as u64, r), Some(((at + r.start) * size, r.count * size))));
                if !inside && let Some(item) = items.last_mut() {
                    item.error(ErrorCode::Malformed, "it is not inside of the extended partition");
                }
            }
        }
        match rows.iter().find(|r| r.count > 0 && r.extended()) {
            Some(next) => at = outer.start + next.start,
            None => return Ok(Ok(())),
        }
    }
}
