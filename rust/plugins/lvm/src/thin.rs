//! What says on the disk itself where the bytes of a volume are: the superblocks of RAID, the tables of thin pools, and the lists of the old snapshots.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use pparse_sdk::disk::Src;
use pparse_sdk::msg::ErrorCode;

use crate::map::{Area, LOST, Map, No, SECTOR, Segment};
use crate::volume::{u32_, u64_};

/// The blocks of a pool's tables.
const BLOCK: u64 = 4096;
const POOL: u64 = 27022010;
const LEVELS: usize = 12;
/// What the checksums of a pool are mixed with.
const OF_SUPER: u32 = 160774;
const OF_NODE: u32 = 121107;
/// The tables of a snapshot that are read for one question, which has 1 MiB in all.
const LISTS: u64 = 960 << 10;

const NO_POOL: &str = "the thin pool has no tables";
const OTHER_CHUNK: &str = "the thin pool has chunks of another size than what LVM says";
const NO_DEVICE: &str = "the thin pool doesn't know this volume";
pub const SPENT: &str = "the snapshot isn't valid any more: there was no room for what has changed";
const LONG: &str = "the snapshot has more changes than what is read";

fn is<T>(message: &str) -> Result<T, No> {
    Err(No::Is(Src::Missing(ErrorCode::Malformed, message.into())))
}

/// CRC-32C.
fn crc(b: &[u8]) -> u32 {
    let step = |crc: u32, x: &u8| (0..8).fold(crc ^ u32::from(*x), |c, _| c >> 1 ^ if c & 1 == 1 { 0x82f6_3b78 } else { 0 });
    b.iter().fold(!0, step)
}

fn block(map: &Map, tables: Area, n: u64, salt: u32, deep: usize) -> Result<Vec<u8>, No> {
    let Some(at) = n.checked_mul(BLOCK).filter(|at| at + BLOCK <= map.length(tables)) else { return is(LOST) };
    let b = map.read(tables, at, BLOCK, deep)?;
    if crc(&b[4..]) ^ salt != u32_(&b, 0) || u64_(&b, 8) != n { is(LOST) } else { Ok(b) }
}

/// The entries of a node from `low` up to `high`, which is the first key that is in another one.
#[derive(Debug)]
pub struct Leaf {
    low: u64,
    high: u64,
    entries: Vec<(u64, u64)>,
}

impl Leaf {
    pub fn has(&self, key: u64) -> bool {
        self.low <= key && key < self.high
    }
    /// The value of a key, or the next one that has a value.
    pub fn get(&self, key: u64) -> Result<u64, u64> {
        self.entries.binary_search_by_key(&key, |(k, _)| *k).map(|i| self.entries[i].1).map_err(|i| self.entries.get(i).map_or(self.high, |(k, _)| *k))
    }
}

/// The leaf of a tree that a key is in.
pub fn leaf(map: &Map, tables: Area, root: u64, key: u64, deep: usize) -> Result<Leaf, No> {
    let (mut low, mut high, mut at) = (0, u64::MAX, root);
    for _ in 0..LEVELS {
        let b = block(map, tables, at, OF_NODE, deep)?;
        let (flags, count, most, size) = (u32_(&b, 4), u32_(&b, 16) as usize, u32_(&b, 20) as usize, u32_(&b, 24));
        if size != 8 || count > most || most > (BLOCK as usize - 32) / 16 || !matches!(flags, 1 | 2) {
            return is(LOST);
        }
        let entries: Vec<(u64, u64)> = (0..count).map(|i| (u64_(&b, 32 + 8 * i), u64_(&b, 32 + 8 * (most + i)))).collect();
        if entries.windows(2).any(|w| w[0].0 >= w[1].0) {
            return is(LOST);
        }
        if flags == 2 {
            return Ok(Leaf { low, high, entries });
        }
        let i = entries.partition_point(|(k, _)| *k <= key);
        high = entries.get(i).map_or(high, |(k, _)| high.min(*k));
        let Some(i) = i.checked_sub(1) else { return Ok(Leaf { low, high, entries: Vec::new() }) };
        (low, at) = (low.max(entries[i].0), entries[i].1);
    }
    is(LOST)
}

/// The root of the table of a thin volume.
pub fn device(map: &Map, tables: Area, id: u64, chunk: u64) -> Result<u64, No> {
    let b = map.read(tables, 0, BLOCK, 0)?;
    if u64_(&b, 32) != POOL {
        return is(NO_POOL);
    }
    let b = block(map, tables, 0, OF_SUPER, 0)?;
    if u64::from(u32_(&b, 336)) * SECTOR != chunk {
        return is(OTHER_CHUNK);
    }
    match leaf(map, tables, u64_(&b, 320), id, 0)?.get(id) {
        Ok(root) if root > 0 => Ok(root),
        _ => is(NO_DEVICE),
    }
}

/// How far each disk of a RAID is up to date, from the superblocks that dm-raid writes. Empty: all of them are.
pub fn up_to_date(map: &Map, metas: &[Area]) -> Result<Vec<u64>, No> {
    let (mut heads, mut wait) = (Vec::new(), None);
    for a in metas {
        heads.push(match map.read(*a, 0, SECTOR, 0) {
            Ok(b) if b.starts_with(b"DmRd") => Some((u64_(&b, 16), u64_(&b, 24), u64_(&b, 32))),
            Err(No::Wait(s)) => {
                wait = Some(No::Wait(s));
                None
            }
            _ => None,
        });
    }
    if let Some(w) = wait {
        return Err(w);
    }
    let Some((events, failed, _)) = heads.iter().flatten().max_by_key(|(e, ..)| *e).copied() else { return Ok(Vec::new()) };
    let until = heads.iter().zip(0u32..).map(|(h, i)| match h {
        Some((e, ..)) if *e < events || failed.checked_shr(i).is_some_and(|f| f & 1 == 1) => 0,
        Some((.., recovered)) => recovered.saturating_mul(SECTOR),
        None => u64::MAX,
    });
    let until: Vec<u64> = until.collect();
    Ok(if until.iter().all(|u| *u == u64::MAX) { Vec::new() } else { until })
}

/// How many of the lists of a snapshot are used. They are read ahead, since they are far from each other.
pub fn lists(map: &Map, store: Area, chunk: u64) -> Result<u64, No> {
    let b = map.read(store, 0, SECTOR, 0)?;
    if b[..16].iter().all(|x| *x == 0) {
        return Ok(0);
    }
    if !b.starts_with(b"SnAp") || u32_(&b, 8) != 1 || u64::from(u32_(&b, 12)) * SECTOR != chunk {
        return is(LOST);
    }
    if u32_(&b, 4) != 1 {
        return is(SPENT);
    }
    let (per, length) = (chunk / 16, map.length(store));
    let at = |i: u64| (1 + i * (per + 1)) * chunk;
    let mut i = 0;
    loop {
        if at(i) + chunk > length {
            return Ok(i);
        }
        if (i + 1) * chunk > LISTS {
            return Err(No::Is(Src::Missing(ErrorCode::Limit, LONG.into())));
        }
        // The last one that is in use isn't full.
        match map.read(store, at(i) + chunk - 16, 16, 0) {
            Ok(last) if u64_(&last, 8) == 0 => return Ok(i + 1),
            Ok(_) => i += 1,
            Err(no) => {
                for next in (i + 1..=2 * i + 2).take_while(|n| at(*n) + chunk <= length) {
                    let _ = map.read(store, at(next) + chunk - 16, 16, 0);
                }
                return Err(no);
            }
        }
    }
}

/// The chunks that a snapshot has in its store.
pub fn changes(map: &Map, s: &Segment, deep: usize) -> Result<BTreeMap<u64, u64>, No> {
    let (mut out, mut wait) = (BTreeMap::new(), None);
    let per = s.stripe / 16;
    for i in 0..s.more.min(LISTS / s.stripe) {
        match map.read(s.areas[1], (1 + i * (per + 1)) * s.stripe, s.stripe, deep) {
            Ok(b) => out.extend(b.chunks_exact(16).map(|e| (u64_(e, 0), u64_(e, 8))).take_while(|(_, to)| *to > 0)),
            Err(No::Wait(w)) => wait = Some(No::Wait(w)),
            Err(no) => return Err(no),
        }
    }
    wait.map_or(Ok(out), Err)
}
