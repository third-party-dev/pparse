//! What the root says, and where the partitions are.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::walk::{File, Stop};

use crate::table::*;

/// Partitions of all slots, and extents of all of them.
const PARTITIONS: usize = 4096;
const EXTENTS: u64 = 1 << 17;
/// Pieces that one question gets.
const MOST: usize = 4096;
/// The numbers of files that are none.
const ZEROS: u64 = 1 << 32;
const GONE: u64 = 1 << 33;

const SHORT: &str = "the image ends before the partition does";
const MANY: &str = "there are more partitions, or pieces of them, than what is read";
const EXTENT: &str = "it has extents that are not in the table";
const COW: &str = "a snapshot of an update that was never finished: what it changes is not applied";
const ATTRIBUTES: [(u64, &str); 3] = [(1, "readonly"), (4, "updated"), (8, "disabled")];

/// A name as the device says it: some get the letter of the slot.
fn full(name: &[u8], suffix: bool, slot: u64) -> Vec<u8> {
    let mut out = name.to_vec();
    if suffix {
        out.extend([b'_', b'a' + slot as u8]);
    }
    out
}

/// Which of the files is which device. Only the first one says who it is, so for others it's the size, or their order.
fn devices(files: &[File], m: &Metadata) -> Vec<Option<u64>> {
    let mut left: Vec<usize> = (1..files.len()).collect();
    let mut out = vec![None; m.devices.len()];
    if let Some(d) = out.first_mut() {
        *d = Some(0);
    }
    for (d, to) in m.devices.iter().zip(&mut out).skip(1) {
        if let Some(i) = left.iter().position(|i| files[*i].end() == d.size) {
            *to = Some(left.remove(i) as u64);
        }
    }
    if left.len() >= out.iter().filter(|d| d.is_none()).count() {
        for to in out.iter_mut().filter(|d| d.is_none()) {
            *to = Some(left.remove(0) as u64);
        }
    }
    out
}

pub struct Super;

impl Table for Super {
    const ID: &'static str = "android_super";

    fn read_all(files: &[File]) -> Result<Layout, Stop> {
        let f = &files[0];
        let mut l = Layout::default();
        let shape = Shape::read(f, &mut l.errors)?;
        let slots = Metadata::read(f, &shape, &mut l.errors)?;
        let text = |b: Vec<u8>| Say::Text(b);
        l.root.push(("variant", Say::Word(if shape.slots == 0 { "empty" } else { "super" })));
        l.root.extend(slots.first().map(|(_, m)| ("version", text(format!("10.{}", m.minor).into_bytes()))));
        l.root.extend([("block_size", Say::Int(shape.block)), ("metadata_size", Say::Int(shape.longest)), ("slots", Say::Ints(slots.iter().map(|s| s.0).collect()))]);
        l.items.push(Item::area("table", (0, shape.end().max(shape.start + if shape.slots == 0 { shape.longest } else { 0 }))));
        let Some((slot, first)) = slots.first() else { return Ok(l) };
        let here = devices(files, first);
        let size = first.devices.first().map_or(0, |d| d.size);
        l.root.push(("size", Say::Int(size)));
        l.root.push(("virtual_ab", if first.flags & 1 != 0 { Say::Yes } else { Say::No }));
        let device = |(d, there): (&Device, &Option<u64>)| {
            let mut v = vec![(b"name".to_vec(), text(full(&d.name, d.suffix, *slot))), (b"size".to_vec(), Say::Int(d.size))];
            v.extend(there.is_none().then(|| (b"missing".to_vec(), Say::Yes)));
            Say::Map(v)
        };
        l.root.push(("devices", Say::All(first.devices.iter().zip(&here).map(device).collect())));
        let mut groups: Vec<(Vec<u8>, u64)> = Vec::new();
        // A partition that is the same for several slots is there once.
        let mut all: Vec<(Vec<u8>, Vec<u8>, u64, Option<Vec<Extent>>, Vec<u64>)> = Vec::new();
        let mut budget = EXTENTS;
        for (slot, m) in &slots {
            for (name, suffix, most) in &m.groups {
                let g = (full(name, *suffix, *slot), *most);
                if !groups.contains(&g) && groups.len() < PARTITIONS {
                    groups.push(g);
                }
            }
            for p in &m.partitions {
                let count = p.extents.end - p.extents.start;
                if count > budget || all.len() >= PARTITIONS {
                    l.errors.push((ErrorCode::Limit, MANY));
                    break;
                }
                budget -= count;
                let name = full(&p.name, p.attributes & 2 != 0, *slot);
                let group = m.groups.get(p.group as usize).map_or(Vec::new(), |(n, suffix, _)| full(n, *suffix, *slot));
                let extents = m.extents.get(p.extents.start.min(m.extents.len() as u64) as usize..p.extents.end as usize).map(<[_]>::to_vec);
                match all.iter_mut().find(|a| a.0 == name && a.2 == p.attributes && a.3 == extents) {
                    Some(a) => a.4.push(*slot),
                    None => all.push((name, group, p.attributes, extents, vec![*slot])),
                }
            }
        }
        l.root.push(("groups", Say::All(groups.into_iter().map(|(n, most)| Say::Map(vec![(b"name".to_vec(), text(n)), (b"maximum_size".to_vec(), Say::Int(most))])).collect())));
        let mut used: Vec<(u64, u64)> = vec![(0, shape.end())];
        for ((name, group, attributes, extents, own), index) in all.into_iter().zip(1..) {
            let runs = extents.as_deref().unwrap_or(&[]);
            let mut size = 0u64;
            // Each: its length, the number of the file, and the place there.
            let mut places: Vec<[u64; 3]> = Vec::new();
            let mut lost: Vec<u64> = Vec::new();
            for e in runs {
                let to = match e.at {
                    None => [e.length, ZEROS, 0],
                    Some((d, at)) => match here.get(d as usize).copied().flatten() {
                        Some(file) => [e.length, file, at],
                        None => {
                            lost.push(d);
                            [e.length, GONE + d, 0]
                        }
                    },
                };
                size = size.saturating_add(e.length);
                match places.last_mut() {
                    Some(p) if p[1] == to[1] && (to[1] >= ZEROS || p[2].checked_add(p[0]) == Some(to[2])) => p[0] = p[0].saturating_add(to[0]),
                    _ if to[0] > 0 => places.push(to),
                    _ => {}
                }
            }
            used.extend(places.iter().filter(|p| p[1] == 0).map(|p| (p[2], p[0])));
            let words: Vec<_> = ATTRIBUTES.iter().filter(|(bit, _)| attributes & bit != 0).map(|(_, w)| *w).collect();
            let cow = name.ends_with(b"-cow") || name.ends_with(b"-cow-img");
            let value = vec![("index", Say::Int(index)), ("name", text(name)), ("size", Say::Int(size)), ("group", text(group)), ("slots", Say::Ints(own)), ("attributes", Say::Words(words))];
            let mut item = match places[..] {
                [] => Item::part(value, None),
                [[length, 0, at]] => Item::part(value, Some((at, length))),
                _ => {
                    let names: Vec<Vec<u8>> = first.devices.iter().map(|d| full(&d.name, d.suffix, *slot)).collect();
                    Item::made(value, Made { length: size, name: "android-super", params: vec![("runs", Say::Ints(places.concat())), ("devices", Say::Text(names.join(&b'/')))] })
                }
            };
            if extents.is_none() {
                item.error(ErrorCode::Malformed, EXTENT);
            }
            lost.sort_unstable();
            lost.dedup();
            for d in lost {
                item.said.push((ErrorCode::Truncated, missing("a part of it is", &first.devices.get(d as usize).map_or(Vec::new(), |d| full(&d.name, d.suffix, *slot)))));
            }
            if places.iter().any(|p| files.get(p[1] as usize).is_some_and(|f| p[2].saturating_add(p[0]) > f.end())) && item.made.is_some() {
                item.error(ErrorCode::Truncated, SHORT);
            }
            if cow {
                item.error(ErrorCode::Unsupported, COW);
            }
            l.items.push(item);
        }
        // Those of another slot can lie where one of the first is: one of them is what was there before.
        let mine = |i: &Item| i.value.iter().any(|(k, v)| *k == "slots" && matches!(v, Say::Ints(s) if s.contains(slot)));
        l.overlaps(|i| !mine(i));
        if shape.slots > 0 {
            used.sort_unstable();
            let mut at = 0;
            let size = size.max(shape.end());
            for (from, n) in used.into_iter().chain([(size, 0)]) {
                if from.min(size) > at {
                    l.items.push(Item::area("gap", (at, from.min(size) - at)));
                }
                at = at.max(from.saturating_add(n));
            }
            l.end = Some(size);
        }
        Ok(l)
    }

    fn map(ask: &Ask, _: &[File]) -> Result<Vec<Place>, Stop> {
        let (mut at, to, mut out) = (0u64, ask.offset.saturating_add(ask.length), Vec::new());
        for r in ask.ints("runs").chunks_exact(3) {
            let (from, end) = (at, at.saturating_add(r[0]));
            at = end;
            if end <= ask.offset {
                continue;
            }
            if from >= to || out.len() >= MOST {
                break;
            }
            let skip = ask.offset.saturating_sub(from);
            let src = match r[1] {
                ZEROS => Src::Zeros,
                d if d >= GONE => Src::Missing(ErrorCode::Truncated, missing("these bytes are", ask.text("devices").split('/').nth((d - GONE) as usize).unwrap_or("").as_bytes())),
                file => Src::File(file as usize, r[2] + skip),
            };
            add_place(&mut out, Place { length: r[0] - skip, from: src });
        }
        Ok(out)
    }
}

fn missing(what: &str, name: &[u8]) -> String {
    format!("{what} on the device {}, which is not here (--volumes gives it)", String::from_utf8_lossy(name))
}
