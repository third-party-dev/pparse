//! What the root says, and which bytes of the package a partition is made of.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::walk::{File, Stop, bad, unsupported};

use crate::manifest::*;

const PARTITIONS: usize = 4096;
/// Pieces of all partitions, and those that one question gets.
const PIECES: usize = 1 << 17;
const MOST: usize = 4096;

/// What a piece is: the bytes as they are, zeros, packed in one of three ways, or nothing.
const RAW: u64 = 0;
const ZERO: u64 = 1;
const PACKED: [(u64, &str, Option<&str>); 3] = [(2, "bzip2", None), (3, "lzma", Some("xz")), (4, "zstd", None)];
const NOTHING: u64 = 5;

const HEADER: &str = "the header is damaged";
const VERSION: &str = "a payload of this version is not read, only one of version 2";
const BLOCK: &str = "the size of a block is damaged";
const DAMAGED: &str = "the manifest is damaged: what is behind the damaged place is missing";
const MANY: &str = "there are more partitions, or operations, than what is read";
const TWICE: &str = "two operations write to the same place";
const LARGE: &str = "an operation has places that cannot be";

/// The pieces of a partition of `size` bytes, each with 5 numbers: length, what it is, place in the file, length there, and how much of the unpacked bytes comes first.
fn pieces(p: &Partition, block: u64, base: u64, size: u64, budget: &mut usize) -> Result<Vec<[u64; 5]>, (ErrorCode, &'static str)> {
    let mut out: Vec<(u64, [u64; 5])> = Vec::new();
    for o in &p.operations {
        let kind = match TYPES.get(o.kind as usize) {
            Some(&"replace") => RAW,
            Some(&"replace_bz") => 2,
            Some(&"replace_xz") => 3,
            Some(&"replace_zstd") => 4,
            _ => ZERO,
        };
        let mut done = 0u64;
        for (first, count) in &o.to {
            let place = first.checked_mul(block).zip(count.checked_mul(block)).filter(|(at, n)| at.checked_add(*n).is_some() && done.checked_add(*n).is_some());
            let Some((at, whole)) = place else { return Err((ErrorCode::Malformed, LARGE)) };
            // The last block can be longer than the partition.
            let n = whole.min(size.saturating_sub(at));
            let data = base.checked_add(o.data.0).ok_or((ErrorCode::Malformed, LARGE))?;
            let mut add = |at: u64, piece: [u64; 5]| {
                if piece[0] > 0 {
                    out.push((at, piece));
                }
            };
            if kind == RAW {
                // What the data doesn't fill is zeros.
                let have = o.data.1.saturating_sub(done).min(n);
                add(at, [have, RAW, data.saturating_add(done), 0, 0]);
                add(at + have, [n - have, ZERO, 0, 0, 0]);
            } else if kind == ZERO {
                add(at, [n, ZERO, 0, 0, 0]);
            } else {
                add(at, [n, kind, data, o.data.1, done]);
            }
            done += whole;
            if out.len() > *budget {
                return Err((ErrorCode::Limit, MANY));
            }
        }
    }
    *budget -= out.len();
    out.sort_by_key(|(at, _)| *at);
    let (mut all, mut at) = (Vec::with_capacity(out.len()), 0);
    for (from, piece) in out {
        if from < at {
            return Err((ErrorCode::Malformed, TWICE));
        }
        if from > at {
            all.push([from - at, NOTHING, 0, 0, 0]);
        }
        at = from + piece[0];
        match all.last_mut() {
            Some(l) if l[1] == piece[1] && (piece[1] == ZERO || piece[1] == RAW && l[2] + l[0] == piece[2]) => l[0] += piece[0],
            _ => all.push(piece),
        }
    }
    if at < size {
        all.push([size - at, NOTHING, 0, 0, 0]);
    }
    Ok(all)
}

/// How many operations of each kind there are, the bytes that they have in the package, and those that they write.
fn counts(p: &Partition, block: u64) -> Say {
    let mut kinds: Vec<(u64, [u64; 3])> = Vec::new();
    for o in &p.operations {
        let i = kinds.iter().position(|k| k.0 == o.kind).unwrap_or_else(|| {
            kinds.push((o.kind, [0; 3]));
            kinds.len() - 1
        });
        // So a manifest can't make as many kinds as it likes.
        if kinds.len() > 64 {
            break;
        }
        let k = &mut kinds[i].1;
        let written = o.to.iter().fold(0u64, |n, t| n.saturating_add(t.1.saturating_mul(block)));
        *k = [k[0] + 1, k[1].saturating_add(o.data.1), k[2].saturating_add(written)];
    }
    let one = |(kind, [count, packed, size]): (u64, [u64; 3])| {
        let word = TYPES.get(kind as usize).map_or(Say::Int(kind), |w| Say::Word(w));
        Say::Map([("type", word), ("count", Say::Int(count)), ("packed_size", Say::Int(packed)), ("size", Say::Int(size))].into_iter().map(|(k, v)| (k.as_bytes().to_vec(), v)).collect())
    };
    Say::All(kinds.into_iter().map(one).collect())
}

/// Those that can be done with the package alone.
fn alone(kind: u64) -> bool {
    matches!(kind, 0 | 1 | 6 | 7 | 8 | 14)
}

pub struct Package;

impl Table for Package {
    const ID: &'static str = "android_ota";

    fn read(f: &File) -> Result<Layout, Stop> {
        let Some(h) = Head::parse(f.get(0, HEAD)?) else { return bad(HEADER) };
        if h.version != 2 {
            return unsupported(VERSION);
        }
        let m = Manifest::read(f, &h)?;
        if !m.right() {
            return bad(BLOCK);
        }
        let base = h.base();
        let mut l = Layout::default();
        // An update of only some partitions can be a full one, too.
        let needs = |p: &Partition| p.operations.iter().any(|o| !alone(o.kind));
        let incremental = m.partitions.iter().any(needs);
        l.root = vec![("variant", Say::Word(if incremental { "incremental" } else { "full" })), ("version", Say::Int(h.version)), ("minor_version", Say::Int(m.minor)), ("block_size", Say::Int(m.block))];
        l.root.extend(m.timestamp.map(|t| ("max_timestamp", Say::Int(t))));
        l.root.extend(m.partial.then_some(("partial", Say::Yes)));
        if !m.groups.is_empty() {
            let one = |g: &Group| Say::Map(vec![(b"name".to_vec(), Say::Text(g.name.clone())), (b"maximum_size".to_vec(), Say::Int(g.size)), (b"partitions".to_vec(), Say::Texts(g.partitions.clone()))]);
            l.root.push(("groups", Say::All(m.groups.iter().take(PARTITIONS).map(one).collect())));
        }
        if m.damaged {
            l.errors.push((ErrorCode::Malformed, DAMAGED));
        }
        if m.partitions.len() > PARTITIONS {
            l.errors.push((ErrorCode::Limit, MANY));
        }
        l.items.push(Item::area("table", (0, HEAD + h.manifest)));
        let mut budget = PIECES;
        for (p, index) in m.partitions.iter().take(PARTITIONS).zip(1..) {
            let written = p.operations.iter().flat_map(|o| &o.to).map(|(at, n)| at.saturating_add(*n).saturating_mul(m.block)).max().unwrap_or(0);
            let size = p.new.as_ref().map_or(written, |n| n.0);
            let mut value = vec![("index", Say::Int(index)), ("name", Say::Text(p.name.clone())), ("size", Say::Int(size)), ("operations", counts(p, m.block))];
            value.extend(p.new.as_ref().filter(|n| !n.1.is_empty()).map(|n| ("sha256", Say::Bytes(n.1.clone()))));
            if let Some((size, sum)) = &p.old {
                value.extend([("old_size", Say::Int(*size)), ("old_sha256", Say::Bytes(sum.clone()))]);
            }
            value.extend((!p.version.is_empty()).then(|| ("version", Say::Text(p.version.clone()))));
            if needs(p) {
                let mut item = Item::part(value, None);
                item.said.push((ErrorCode::Truncated, format!("the update changes the partition {} of the version before, which is not here", String::from_utf8_lossy(&p.name))));
                l.items.push(item);
                continue;
            }
            l.items.push(match pieces(p, m.block, base, size, &mut budget) {
                Ok(all) if size > 0 => match all[..] {
                    [[length, RAW, at, ..]] => Item::part(value, Some((at, length))),
                    _ => Item::made(value, Made { length: size, name: "android-ota", params: vec![("pieces", Say::Ints(all.concat()))] }),
                },
                Ok(_) => Item::part(value, None),
                Err((code, message)) => {
                    let mut item = Item::part(value, None);
                    item.error(code, message);
                    item
                }
            });
        }
        // One that the file ends in is not there, as nothing may follow what is missing.
        let signature = |at: u64, n: u64| (n > 0 && at.checked_add(n).is_some_and(|to| to <= f.end())).then(|| Item::area("signature", (at, n)));
        l.items.extend(signature(HEAD + h.manifest, h.signature));
        l.items.extend(base.checked_add(m.signatures.0).and_then(|at| signature(at, m.signatures.1)));
        let end = base.saturating_add(m.end());
        if end > f.end() {
            l.errors.push((ErrorCode::Truncated, "the file ends before the payload does"));
        }
        l.end = Some(end);
        Ok(l)
    }

    fn map(ask: &Ask, _: &[File]) -> Result<Vec<Place>, Stop> {
        let (mut at, to, mut out) = (0u64, ask.offset.saturating_add(ask.length), Vec::new());
        for p in ask.ints("pieces").chunks_exact(5) {
            let from = at;
            at = at.saturating_add(p[0]);
            if at <= ask.offset {
                continue;
            }
            if from >= to || out.len() >= MOST {
                break;
            }
            let skip = ask.offset.saturating_sub(from);
            let src = match (p[1], PACKED.iter().find(|c| c.0 == p[1])) {
                (_, Some((_, codec, format))) => Src::Packed { codec, format: *format, file: 0, offset: p[2], length: p[3], skip: p[4] + skip },
                (RAW, _) => Src::File(0, p[2].saturating_add(skip)),
                (ZERO, _) => Src::Zeros,
                _ => Src::Missing(ErrorCode::Malformed, "no operation writes these bytes".into()),
            };
            add_place(&mut out, Place { length: p[0] - skip, from: src });
        }
        Ok(out)
    }
}
