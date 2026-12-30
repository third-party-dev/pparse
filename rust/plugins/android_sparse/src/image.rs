//! The chunks of an image, and where the bytes of the partition are.

use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

pub const MARK: &[u8] = b"\x3a\xff\x26\xed\x01\x00";
pub const HEAD: u64 = 28;
/// Of a chunk.
const OWN: u64 = 12;
/// Chunks of one file.
const CHUNKS: usize = 1 << 17;
/// What is read at once where the chunks are short.
const AHEAD: u64 = 1 << 16;
/// Pieces that one question gets.
const MOST: usize = 4096;

const NONE: &str = "this is no sparse image";
const OTHER: &str = "one of the volumes is no sparse image";
const CUT: &str = "the image ends before its last chunk does";
const CHUNK: &str = "a chunk that can't be one: what comes behind it is missing";
const BLOCKS: &str = "the chunks have another number of blocks than the header says";
const MANY: &str = "there are more chunks than what is read";
const LOST: &str = "no chunk that could be read has these bytes";

/// What a run of blocks is. In a number, a place is behind it, `place << 3 | kind`.
pub const UNSET: u64 = 0;
pub const ZEROS: u64 = 1;
pub const ONES: u64 = 2;
/// The bytes are there, or the 4 bytes that repeat.
pub const RAW: u64 = 3;
pub const FILL: u64 = 4;
const GONE: u64 = 5;

pub struct Head {
    pub minor: u64,
    pub head: u64,
    pub own: u64,
    pub block: u64,
    pub blocks: u64,
    pub chunks: u64,
    pub sum: u64,
}

fn n(b: &[u8], at: usize, length: usize) -> u64 {
    b[at..at + length].iter().rev().fold(0, |n, b| n << 8 | u64::from(*b))
}

impl Head {
    pub fn parse(b: &[u8]) -> Option<Head> {
        if b.len() < HEAD as usize || !b.starts_with(MARK) {
            return None;
        }
        let h = Head { minor: n(b, 6, 2), head: n(b, 8, 2), own: n(b, 10, 2), block: n(b, 12, 4), blocks: n(b, 16, 4), chunks: n(b, 20, 4), sum: n(b, 24, 4) };
        (h.head >= HEAD && h.own >= OWN && h.block > 0 && h.block.is_multiple_of(4)).then_some(h)
    }
}

/// A chunk at `at`: its blocks, what they are, and where the next one begins. `None` if it can't be one.
pub fn chunk(f: &File, h: &Head, at: u64, ahead: u64) -> Result<Option<(u64, u64, u64)>, Miss> {
    let b = f.near(at, h.own, ahead.max(h.own + 4))?;
    let (kind, blocks, total) = (n(b, 0, 2), n(b, 4, 4), n(b, 8, 4));
    let data = at + h.own;
    let have = total.checked_sub(h.own);
    let run = match (kind, have) {
        (0xcac1, Some(have)) if have == blocks * h.block => data << 3 | RAW,
        (0xcac2, Some(4)) => match f.get(data, 4)? {
            [0, 0, 0, 0] => ZEROS,
            [0xff, 0xff, 0xff, 0xff] => ONES,
            _ => data << 3 | FILL,
        },
        (0xcac3, Some(0)) => UNSET,
        // A checksum of all that comes before it.
        (0xcac4, Some(4)) => return Ok(Some((0, UNSET, at + total))),
        _ => return Ok(None),
    };
    Ok(Some((blocks, run, at + total)))
}

/// The first numbers of what is kept of a file: the next chunk, how many are left, the bytes so far, and what is wrong. Then come the runs, each with its length and what it is.
const FIRST: usize = 4;
const FINE: u64 = 0;
const WRONG: [(ErrorCode, &str); 4] = [(ErrorCode::Malformed, CHUNK), (ErrorCode::Truncated, CUT), (ErrorCode::Limit, MANY), (ErrorCode::Malformed, BLOCKS)];

/// Read the chunks of a file, on from where the last call was.
fn chunks(f: &File, h: &Head, kept: &mut Vec<u64>) -> Result<(), Miss> {
    if kept.is_empty() {
        kept.extend([h.head, h.chunks, 0, FINE]);
    }
    let mut ahead = AHEAD;
    while kept[1] > 0 && kept[3] == FINE {
        let at = kept[0];
        let found = match chunk(f, h, at, ahead) {
            Err(Miss::Cut) => {
                kept[3] = 2;
                break;
            }
            c => c?,
        };
        let Some((blocks, run, next)) = found else {
            kept[3] = 1;
            break;
        };
        ahead = if next - at < AHEAD { AHEAD } else { 0 };
        // More than what the header says isn't given.
        let length = (blocks * h.block).min(h.blocks * h.block - kept[2]);
        if length < blocks * h.block {
            kept[3] = 4;
        }
        // One that isn't there as a whole is given as far as it goes.
        if next > f.end() && kept[3] == FINE {
            kept[3] = 2;
        }
        (kept[0], kept[1], kept[2]) = (next, kept[1] - 1, kept[2] + length);
        let last = kept.len();
        if last > FIRST && run & 7 < RAW && kept[last - 1] == run {
            kept[last - 2] += length;
        } else if length > 0 {
            if last > FIRST + 2 * CHUNKS {
                kept[3] = 3;
                break;
            }
            kept.extend([length, run]);
        }
    }
    let size = h.blocks * h.block;
    if kept[2] != size {
        if kept[3] == FINE {
            kept[3] = 4;
        }
        // What the chunks don't have is missing, and not empty.
        if kept[2] < size {
            let rest = size - kept[2];
            kept.extend([rest, GONE]);
            kept[2] = size;
        }
    }
    Ok(())
}

/// Some bytes: how many, of which file, and what they are.
type Run = [u64; 3];

/// Lay `b` over `a`: what `b` doesn't say stays.
fn over(a: &[Run], b: &[Run]) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    let (mut i, mut j, mut x, mut y) = (0, 0, 0, 0);
    let cut = |r: &Run, from: u64, n: u64| [n, r[1], if r[2] & 7 == RAW { r[2] + (from << 3) } else if r[2] & 7 == FILL { r[2] & !(3 << 61) | (((r[2] >> 61) + from) & 3) << 61 } else { r[2] }];
    while i < a.len() || j < b.len() {
        let left = |r: Option<&Run>, x: u64| r.map_or(u64::MAX, |r| r[0] - x);
        let n = left(a.get(i), x).min(left(b.get(j), y));
        let run = match (a.get(i), b.get(j)) {
            (Some(r), None) => cut(r, x, n),
            (Some(r), Some(s)) if matches!(s[2] & 7, UNSET | GONE) && r[2] & 7 != UNSET => cut(r, x, n),
            (_, Some(s)) => cut(s, y, n),
            _ => break,
        };
        match out.last_mut() {
            Some(l) if l[2] == run[2] && run[2] & 7 < RAW => l[0] += n,
            _ => out.push(run),
        }
        (x, y) = (x + n, y + n);
        if a.get(i).is_some_and(|r| r[0] == x) {
            (i, x) = (i + 1, 0);
        }
        if b.get(j).is_some_and(|r| r[0] == y) {
            (j, y) = (j + 1, 0);
        }
    }
    out
}

pub struct Sparse;

impl Table for Sparse {
    const ID: &'static str = "android_sparse";
    const WALKS: bool = true;

    fn walk(files: &[File], kept: &mut [Vec<u64>]) -> Result<Layout, Stop> {
        let mut heads = Vec::new();
        let mut miss = None;
        for (i, f) in files.iter().enumerate() {
            let b = f.up_to(0, 4096);
            match b.map(Head::parse) {
                Ok(Some(h)) => {
                    miss = miss.or(chunks(f, &h, &mut kept[i]).err());
                    heads.push(h);
                }
                Ok(None) if i == 0 && f.end() < HEAD => return Err(Miss::Cut.into()),
                Ok(None) => return bad(if i == 0 { NONE } else { OTHER }),
                Err(e) => miss = Some(e),
            }
        }
        if let Some(m) = miss {
            return Err(m.into());
        }
        let runs = |i: usize| kept[i][FIRST..].chunks_exact(2).map(|r| [r[0], i as u64, r[1]]).filter(|r| r[0] > 0).collect::<Vec<Run>>();
        let mut all = runs(0);
        for i in 1..files.len() {
            all = over(&all, &runs(i));
        }
        let h = &heads[0];
        let size: u64 = all.iter().map(|r| r[0]).sum();
        let unset: u64 = all.iter().filter(|r| r[2] == UNSET).map(|r| r[0]).sum();
        let mut l = Layout::default();
        l.root.extend([("version", Say::Text([b"1.", h.minor.to_string().as_bytes()].concat())), ("size", Say::Int(size)), ("block_size", Say::Int(h.block)), ("chunks", Say::Int(heads.iter().map(|h| h.chunks).sum())), ("unset", Say::Int(unset))]);
        if h.sum > 0 {
            l.root.push(("checksum", Say::Int(h.sum)));
        }
        let mut wrong: Vec<u64> = kept.iter().map(|k| k[3]).filter(|w| *w != FINE).collect();
        wrong.sort_unstable();
        wrong.dedup();
        l.errors.extend(wrong.iter().map(|w| WRONG[*w as usize - 1]));
        let made = Made { length: size, name: "android-sparse", params: vec![("runs", Say::Ints(all.concat()))] };
        l.items.push(Item::made(vec![("index", Say::Int(0)), ("size", Say::Int(size))], made.clone()));
        l.items.push(Item::whole(made));
        if kept[0][3] == FINE || kept[0][3] == 4 {
            l.end = Some(kept[0][0]);
        }
        Ok(l)
    }

    fn map(ask: &Ask, _: &[File]) -> Result<Vec<Place>, Stop> {
        let (mut at, to, mut out) = (0, ask.offset.saturating_add(ask.length), Vec::new());
        for r in ask.ints("runs").chunks_exact(3) {
            let (from, end) = (at, at + r[0]);
            at = end;
            if end <= ask.offset {
                continue;
            }
            if from >= to || out.len() >= MOST {
                break;
            }
            let skip = ask.offset.saturating_sub(from);
            let (length, file, place) = (r[0] - skip, r[1] as usize, r[2] << 3 >> 6);
            let src = match r[2] & 7 {
                RAW => Src::File(file, place + skip),
                ZEROS | UNSET => Src::Zeros,
                ONES => Src::Ones,
                FILL => {
                    // The 4 bytes are only once in the file, so each of them is a piece.
                    let first = (r[2] >> 61) + skip;
                    let mut done = 0;
                    while done < length && out.len() < MOST {
                        let i = (first + done) & 3;
                        let n = (4 - i).min(length - done);
                        out.push(Place { length: n, from: Src::File(file, place + i) });
                        done += n;
                    }
                    if done < length {
                        break;
                    }
                    continue;
                }
                _ => Src::Missing(ErrorCode::Malformed, LOST.into()),
            };
            add_place(&mut out, Place { length, from: src });
        }
        Ok(out)
    }
}
