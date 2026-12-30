//! Which block of the flash has which block of which volume.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

use crate::head::*;

/// Blocks that are looked at, and how many without a header end the image.
const BLOCKS: u64 = 1 << 17;
const GAP: u64 = 256;
/// Bytes of copies that are compared with their checksum.
const COPIED: u64 = 8 << 20;
/// Of blocks of a volume that lie in a row: the first number, its place, and how many.
const RUN: usize = 3;

const NO_UBI: &str = "there is no erase block of UBI at the start";
const ONE: &str = "there is only one erase block, so nobody knows how large it is";
const NO_TABLE: &str = "the table of the volumes is missing, so they have no names, and their sizes are those of what is there";
const DAMAGED: &str = "some erase blocks have a damaged header, and what is in them is missing";
const LIMIT: &str = "the image has more erase blocks than are looked at";
const LOST: &str = "blocks of the volume are missing";
const UPDATING: &str = "the volume was being replaced, and is not complete";

pub struct Ubi;

/// The size of an erase block: a power of two. A block between the first one and the next can have no header.
pub fn block_size(f: &File, first: &Ec) -> Result<Option<u64>, Miss> {
    let is = |at| match f.up_to(at, LENGTH) {
        Ok(b) => Ok(Ec::parse(b).is_some_and(|e| e.fits(first))),
        Err(m) => Err(m),
    };
    let mut miss = false;
    for size in (11..=24).map(|n| 1u64 << n).filter(|n| *n > first.data) {
        for at in [size, 3 * size] {
            match is(at) {
                Ok(false) => {}
                Ok(true) if !miss => return Ok(Some(size)),
                _ => miss = true,
            }
        }
    }
    if miss { Err(Miss::Need) } else { Ok(None) }
}

/// How many blocks the image has, if there are at most `most`: up to the last one that begins as the first does.
pub fn count(f: &File, first: &Ec, size: u64, most: u64) -> Result<Option<u64>, Miss> {
    let (mut count, mut miss) = (0, false);
    for i in 0..f.end().div_ceil(size) {
        if i >= most {
            return if miss { Err(Miss::Need) } else { Ok(None) };
        }
        if !miss && i - count >= GAP {
            break;
        }
        match f.up_to(i * size, LENGTH).map(Ec::parse) {
            Ok(Some(e)) if !e.fits(first) => break,
            Ok(e) => count = if e.is_some() { i + 1 } else { count },
            Err(_) => miss = true,
        }
    }
    if miss { Err(Miss::Need) } else { Ok(Some(count)) }
}

/// A block that a volume has, and where its bytes are.
#[derive(Clone, Copy)]
struct Have {
    at: u64,
    vid: Vid,
}

struct Scan {
    /// By volume and by the number of the block in it.
    blocks: BTreeMap<(u64, u64), Have>,
    /// The number of blocks up to the last one with a header, and how many of them belong to nothing, or can't be read.
    count: u64,
    free: u64,
    damaged: u64,
    erased: (u64, u64),
    old: u64,
}

impl Scan {
    fn new(f: &File, first: &Ec, size: u64) -> Result<Scan, Miss> {
        let mut s = Scan { blocks: BTreeMap::new(), count: 0, free: 0, damaged: 0, erased: (first.count, first.count), old: 0 };
        let mut twice: Vec<((u64, u64), Have)> = Vec::new();
        let (mut miss, mut copied) = (false, 0);
        for i in 0..(f.end().div_ceil(size)).min(BLOCKS) {
            // More and more are asked for at once.
            if i - s.count >= if miss { s.count.max(GAP) } else { GAP } {
                break;
            }
            let at = i * size;
            let b = match f.up_to(at, LENGTH) {
                Err(_) => {
                    miss = true;
                    let _ = f.up_to(at + first.vid, LENGTH);
                    continue;
                }
                Ok(b) => b,
            };
            let Some(e) = Ec::parse(b) else {
                s.damaged += u64::from(!b.iter().all(|b| *b == 0xff));
                continue;
            };
            if !e.fits(first) {
                // Another image begins here.
                break;
            }
            s.count = i + 1;
            s.erased = (s.erased.0.min(e.count), s.erased.1.max(e.count));
            let b = match f.up_to(at + first.vid, LENGTH) {
                Err(_) => {
                    miss = true;
                    continue;
                }
                Ok(b) => b,
            };
            if b.iter().all(|b| *b == 0xff) {
                s.free += 1;
                continue;
            }
            let Some(vid) = Vid::parse(b) else {
                s.damaged += 1;
                continue;
            };
            if vid.volume > LAYOUT {
                continue;
            }
            let have = Have { at: at + first.data, vid };
            let key = (vid.volume, vid.number);
            if let Some(old) = s.blocks.insert(key, have) {
                s.old += 1;
                twice.push((key, old));
            }
        }
        if miss {
            return Err(Miss::Need);
        }
        // Blocks behind the last one of the image count for nothing.
        for (key, old) in twice {
            let Some(now) = s.blocks.get(&key).copied() else { continue };
            let (new, old) = if old.vid.order > now.vid.order { (old, now) } else { (now, old) };
            // A copy that wasn't finished: the one before it counts.
            let n = new.vid.size.min(size - first.data);
            let whole = !new.vid.copy || copied + n > COPIED || {
                copied += n;
                match f.up_to(new.at, n) {
                    Err(_) => {
                        miss = true;
                        true
                    }
                    Ok(b) => crc(b) == new.vid.crc,
                }
            };
            s.blocks.insert(key, if whole { new } else { old });
        }
        if miss { Err(Miss::Need) } else { Ok(s) }
    }
}

/// The records of the volumes, from the first copy of the table that is right.
fn records(f: &File, s: &Scan, data: u64, size: u64) -> Result<Option<Vec<Option<Record>>>, Miss> {
    for n in 0..2 {
        let Some(have) = s.blocks.get(&(LAYOUT, n)) else { continue };
        let count = VOLUMES.min((size - data) / RECORD);
        let b = f.up_to(have.at, count * RECORD)?;
        let all: Vec<_> = b.chunks_exact(RECORD as usize).map(Record::parse).collect();
        if all.len() as u64 == count && all.iter().all(Result::is_ok) {
            return Ok(Some(all.into_iter().flatten().collect()));
        }
    }
    Ok(None)
}

impl Table for Ubi {
    const ID: &'static str = "ubi";

    fn read(f: &File) -> Result<Layout, Stop> {
        let Some(first) = Ec::parse(f.up_to(0, LENGTH)?) else { return bad(NO_UBI) };
        let mut out = Layout { root: vec![("version", Say::Int(1))], ..Layout::default() };
        let Some(size) = block_size(f, &first)? else {
            out.root.push(("image", Say::Int(first.image)));
            out.errors.push((ErrorCode::Truncated, ONE));
            return Ok(out);
        };
        let s = Scan::new(f, &first, size)?;
        let table = records(f, &s, first.data, size)?;
        let whole = size - first.data;
        out.root.extend([
            ("image", Say::Int(first.image)),
            ("block_size", Say::Int(size)),
            ("data_size", Say::Int(whole)),
            ("blocks", Say::Int(s.count)),
            ("free", Say::Int(s.free)),
            ("old", Say::Int(s.old)),
            ("damaged", Say::Int(s.damaged)),
            ("erased", Say::Ints(vec![s.erased.0, s.erased.1])),
        ]);
        out.end = Some((s.count * size).min(f.end()));
        if s.count >= BLOCKS {
            out.errors.push((ErrorCode::Limit, LIMIT));
        }
        if s.damaged > 0 {
            out.errors.push((ErrorCode::Malformed, DAMAGED));
        }
        if table.is_none() {
            out.errors.push((ErrorCode::Malformed, NO_TABLE));
        }
        let table = table.unwrap_or_default();
        let named = table.iter().rposition(Option::is_some).map_or(0, |i| i as u64 + 1);
        let seen = s.blocks.range(..(INTERNAL, 0)).next_back().map_or(0, |(k, _)| k.0 + 1);
        for id in 0..named.max(seen).min(VOLUMES) {
            let record = table.get(id as usize).cloned().flatten();
            let mine: Vec<(u64, Have)> = s.blocks.range((id, 0)..(id + 1, 0)).map(|(k, h)| (k.1, *h)).collect();
            if record.is_none() && (mine.is_empty() || !table.is_empty()) {
                // A place without a volume, perhaps with blocks of one that was deleted.
                out.items.push(Item::unused(id));
                continue;
            }
            out.items.push(volume(id, record, &mine, whole, size));
        }
        Ok(out)
    }

    fn map(ask: &Ask, _: &[File]) -> Result<Vec<Place>, Stop> {
        let (each, runs) = (ask.int("block").max(1), ask.ints("runs"));
        let (step, fixed) = (ask.int("step"), ask.int("static") != 0);
        let (mut out, mut at) = (Vec::new(), ask.offset);
        // The first run that ends behind the place.
        let runs: Vec<&[u64]> = runs.chunks_exact(RUN).collect();
        let mut i = runs.partition_point(|r| r[0].saturating_add(r[2]) <= at / each);
        while at < ask.size() && out.len() < 1024 {
            let (number, skip) = (at / each, at % each);
            let (length, from) = match runs.get(i) {
                Some(r) if r[0] <= number => {
                    if number + 1 >= r[0] + r[2] {
                        i += 1;
                    }
                    (each - skip, Src::File(0, r[1] + (number - r[0]) * step + skip))
                }
                next => {
                    let end = next.map_or(ask.size(), |r| r[0].saturating_mul(each));
                    (end.saturating_sub(at), if fixed { Src::Missing(ErrorCode::Malformed, LOST.into()) } else { Src::Ones })
                }
            };
            let length = length.min(ask.size() - at);
            if length == 0 {
                break;
            }
            add_place(&mut out, Place { length, from });
            at += length;
        }
        Ok(out)
    }
}

fn volume(id: u64, record: Option<Record>, mine: &[(u64, Have)], whole: u64, step: u64) -> Item {
    let last = mine.last();
    let fixed = record.as_ref().map_or(last.is_some_and(|l| l.1.vid.fixed), |r| r.fixed);
    let pad = record.as_ref().map_or(last.map_or(0, |l| l.1.vid.pad), |r| r.pad).min(whole - 1);
    let each = whole - pad;
    // A static volume has as many bytes as were put into it, and any other as many blocks as it was made for.
    let blocks = match (&record, last) {
        (_, Some(l)) if fixed => l.1.vid.blocks,
        (Some(r), _) => if fixed { 0 } else { r.blocks },
        (None, l) => l.map_or(0, |l| l.0 + 1),
    };
    let mut size = blocks.saturating_mul(each);
    if fixed && blocks > 0 {
        let end = mine.iter().find(|m| m.0 == blocks - 1).map_or(each, |m| m.1.vid.size.min(each));
        size = size - each + end;
    }
    let mine: Vec<&(u64, Have)> = mine.iter().filter(|m| m.0 < blocks).collect();
    let mut runs: Vec<u64> = Vec::new();
    for (number, have) in mine.iter().map(|m| (m.0, m.1)) {
        let at = have.at;
        if let [.., first, place, n] = &mut runs[..]
            && *first + *n == number
            && *place + *n * step == at
        {
            *n += 1;
            continue;
        }
        runs.extend([number, at, 1]);
    }
    let mut value = vec![("index", Say::Int(id))];
    if let Some(r) = &record {
        value.push(("name", Say::Text(r.name.clone())));
    }
    value.extend([("type", Say::Word(if fixed { "static" } else { "dynamic" })), ("size", Say::Int(size)), ("blocks", Say::Int(blocks)), ("written", Say::Int(mine.len() as u64))]);
    if record.as_ref().is_some_and(|r| r.grows) {
        value.push(("grows", Say::Yes));
    }
    let mut item = Item::made(value, Made { length: size, name: "volume", params: vec![("block", Say::Int(each)), ("step", Say::Int(step)), ("static", Say::Int(fixed.into())), ("runs", Say::Ints(runs))] });
    if size == 0 {
        item = Item::part(item.value, Some((0, 0)));
    }
    if record.is_some_and(|r| r.updating) {
        item.error(ErrorCode::Malformed, UPDATING);
    }
    if fixed && (mine.len() as u64) < blocks {
        item.error(ErrorCode::Malformed, LOST);
    }
    item
}
