//! Where an environment begins and ends. It has no mark, only a checksum of all of it, so each size that boards use is tried. That is cheap, since behind the texts there is one value again and again.

use alloc::vec;
use alloc::vec::Vec;
use pparse_digest::Crc32;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

/// The sizes are multiples of this, up to the longest.
const UNIT: u64 = 256;
pub const LONGEST: u64 = 256 << 10;
/// The texts are not longer.
const TEXTS: u64 = 64 << 10;
/// If something else than one value is behind the texts, so much is read.
const READ: u64 = 96 << 10;
/// What is read first. A judge and a probe can ask for 256 KiB in all, and each step asks for all of it again.
const FIRST: u64 = 8 << 10;
/// How far in front of a text the environment can begin.
const BEFORE: u64 = 4 << 10;
/// Where the second copy can begin: at a multiple of one of these, the sizes of erase blocks.
const BLOCKS: [u64; 6] = [1, 4 << 10, 8 << 10, 64 << 10, 128 << 10, 256 << 10];

const NONE: &str = "there is no environment whose checksum is right";

/// One copy: the checksum, for one of two copies a flag, and texts `NAME=VALUE`, each with a zero behind it, and one more at the end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Copy {
    pub at: u64,
    pub size: u64,
    /// 4 or 5, with a flag.
    pub head: u64,
    pub crc: u32,
    pub flag: u8,
}

fn is_name(b: &[u8]) -> bool {
    let n = b.iter().take_while(|c| c.is_ascii_graphic() && **c != b'=').count();
    (1..=64).contains(&n) && b.get(n) == Some(&b'=')
}

/// How long the texts are behind so many bytes, with the two zeros.
fn texts(f: &File, at: u64, head: u64) -> Result<Option<u64>, Miss> {
    for n in [FIRST, TEXTS] {
        let whole = f.up_to(at, n)?;
        let b = whole.get(head as usize..).unwrap_or(&[]);
        if !is_name(b) {
            return Ok(None);
        }
        if let Some(i) = b.windows(2).position(|w| w == [0, 0]) {
            return Ok(Some(i as u64 + 2));
        }
        if (whole.len() as u64) < n {
            break;
        }
    }
    Ok(None)
}

/// The environment that begins here. `whole`: a size to be tried in any case. `deep`: also if there is something behind the texts.
pub fn copy(f: &File, at: u64, head: u64, whole: u64, deep: bool) -> Result<Option<Copy>, Miss> {
    let b = f.up_to(at, FIRST)?;
    if (b.len() as u64) < head {
        return Ok(None);
    }
    let (crc, flag) = (u32::from_le_bytes([b[0], b[1], b[2], b[3]]), b.get(4).copied().unwrap_or(0));
    // Processors that are big endian write it so.
    let right = |n: u32| n == crc || n == crc.swap_bytes();
    let from = at + head;
    let Some(n) = texts(f, at, head)? else { return Ok(None) };
    let space = f.end().saturating_sub(at);
    let sizes = || (1..=LONGEST / UNIT).map(|i| i * UNIT).chain([whole]).filter(|s| *s >= head + n && *s <= space);
    let found = |size| Ok(Some(Copy { at, size, head, crc, flag }));
    // As if the value behind the texts went on to the end.
    let filler = f.up_to(from + n, 1)?.first().copied().unwrap_or(0);
    let mut sum = Crc32::new();
    sum.update(f.up_to(from, n)?);
    let mut done = head + n;
    let block = [filler; UNIT as usize];
    let mut last = None;
    for size in sizes() {
        if size < done {
            // The odd one comes last.
            last = Some(size);
            continue;
        }
        while done < size {
            let n = (size - done).min(UNIT);
            sum.update(&block[..n as usize]);
            done += n;
        }
        if right(sum.value()) {
            return found(size);
        }
    }
    if let Some(size) = last {
        let mut sum = Crc32::new();
        sum.update(f.up_to(from, n)?);
        (head + n..size).for_each(|_| sum.update(&[filler]));
        if right(sum.value()) {
            return found(size);
        }
    }
    // An environment that was changed in its place has the rest of older texts there.
    if !deep {
        return Ok(None);
    }
    let b = &f.up_to(at, READ)?[head as usize..];
    if b[n as usize..].iter().all(|c| *c == filler) {
        return Ok(None);
    }
    let (mut sum, mut done) = (Crc32::new(), 0);
    for size in sizes().filter(|s| *s != whole || s.is_multiple_of(UNIT)) {
        let to = (size - head) as usize;
        if to > b.len() {
            break;
        }
        if to >= done {
            sum.update(&b[done..to]);
            done = to;
            if right(sum.value()) {
                return found(size);
            }
        }
    }
    Ok(None)
}

/// The second copy of one with a flag, if there is nothing between them.
pub fn second(f: &File, c: &Copy) -> Result<Option<Copy>, Miss> {
    if c.head != 5 {
        return Ok(None);
    }
    let (mut last, mut places) = (0, Vec::new());
    for block in BLOCKS {
        let at = (c.at + c.size).next_multiple_of(block);
        // Blocks are counted from the start of the chip, or from that of the first copy.
        for at in [at, c.at + c.size.next_multiple_of(block)] {
            if at <= last {
                continue;
            }
            last = at;
            places.push(at);
        }
    }
    // A look at all of them, at once.
    let heads: Vec<_> = places.iter().map(|at| f.up_to(*at, 72)).collect();
    for (at, head) in places.into_iter().zip(heads) {
        if head?.get(5..).is_some_and(is_name) {
            let blank = |b: &[u8]| b.iter().all(|c| *c == 0xff) || b.iter().all(|c| *c == 0);
            if !blank(f.up_to(c.at + c.size, (at - c.at - c.size).min(256))?) {
                return Ok(None);
            }
            if let Some(o) = copy(f, at, 5, c.size, true)?.filter(|o| o.size == c.size) {
                return Ok(Some(o));
            }
        }
    }
    Ok(None)
}

/// Is there an environment at the start of a file, and nothing else behind it? A chip can begin with one, too. Only some places are looked at, those where the next block of a chip can begin.
pub fn alone(f: &File) -> Result<bool, Miss> {
    let c = match copy(f, 0, 4, f.end(), true)? {
        Some(c) => c,
        None => match copy(f, 0, 5, f.end(), true)? {
            Some(c) => c,
            None => return Ok(false),
        },
    };
    let end = second(f, &c)?.map_or(c.size, |c| c.at + c.size);
    let mut places: Vec<u64> = (0..16).map(|n| end.next_multiple_of(4096) + n * 4096).chain((17..=20).map(|n| end.next_multiple_of(1 << n))).chain([end]).filter(|at| *at < f.end()).collect();
    places.dedup();
    let looks: Vec<_> = places.iter().map(|at| f.up_to(*at, 72)).collect();
    for b in looks {
        let b = b?;
        let blank = b.iter().all(|c| *c == 0xff) || b.iter().all(|c| *c == 0);
        if !blank && !b.get(4..).is_some_and(is_name) && !b.get(5..).is_some_and(is_name) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The environment around a text that is in it, and the end with its second copy.
pub fn around(f: &File, hit: u64) -> Result<Option<(Copy, u64)>, Miss> {
    let from = hit.saturating_sub(BEFORE);
    let b = &f.up_to(from, hit - from + FIRST)?[..(hit - from) as usize];
    // Back over the texts, to the first one or some bytes before it.
    let text = |c: &u8| matches!(c, 0 | b'\t' | b'\n' | b'\r' | 32..=126) || *c >= 0x80;
    let mut first = b.len();
    while first > 0 && text(&b[first - 1]) && !(b[first - 1] == 0 && b.get(first) == Some(&0)) {
        first -= 1;
    }
    // The checksum can look like a text, too, and it can have any byte: so all places from there on, and the usual ones.
    let near = (first as u64 + from..=hit).take(12);
    let usual = (from.div_ceil(512)..=hit / 512).rev().flat_map(|n| [n * 512 + 4, n * 512 + 5]).filter(|t| *t <= hit);
    // And those behind bytes that are no text, since the checksum can look like one.
    let mut tried = Vec::new();
    for t in near.chain(usual).chain(b.iter().enumerate().rev().filter(|(_, c)| **c >= 0x80 || !text(c)).take(8).flat_map(|(i, _)| (1..=6).map(move |n| from + i as u64 + n))) {
        if t < 4 || t > hit || tried.contains(&t) || !is_name(&f.up_to(t, 65)?.to_vec()) {
            continue;
        }
        tried.push(t);
        for head in [5, 4] {
            if t >= head && let Some(c) = copy(f, t - head, head, 0, false)? {
                let end = second(f, &c)?.map_or(c.at + c.size, |c| c.at + c.size);
                return Ok(Some((c, end)));
            }
        }
        if tried.len() >= 32 {
            break;
        }
    }
    // Then with all that is behind the texts, at the first places. There is nothing left to read a second copy with, so that is a finding of its own.
    if let Some(low) = tried.iter().take(4).min() {
        f.up_to(low.saturating_sub(5), READ + BEFORE + 5)?;
        for t in tried.iter().take(4) {
            for head in [5, 4] {
                if *t >= head && let Some(c) = copy(f, t - head, head, 0, true)? {
                    return Ok(Some((c, c.at + c.size)));
                }
            }
        }
    }
    Ok(None)
}

/// Of the environment at the start of a file.
#[derive(Default)]
pub struct Env {
    end: u64,
}

fn list(b: &[u8]) -> Vec<(Vec<u8>, usize, Vec<u8>)> {
    let mut at = 0;
    let mut out = Vec::new();
    for t in b.split(|c| *c == 0) {
        if t.is_empty() {
            break;
        }
        let n = t.iter().position(|c| *c == b'=').unwrap_or(t.len());
        out.push((t[..n].to_vec(), at + (n + 1).min(t.len()), t.get(n + 1..).unwrap_or(&[]).to_vec()));
        at += t.len() + 1;
    }
    out
}

/// Is `a` the one that U-Boot takes? The flag counts up, or is 1 for the right one.
fn newer(a: u8, b: u8) -> bool {
    match (a, b) {
        (255, 0) => false,
        (0, 255) => true,
        _ => a >= b,
    }
}

impl Volume for Env {
    const ID: &'static str = "uboot_env";
    const MESSAGES: &'static [&'static str] = &[NONE];
    const CUT: &'static str = NONE;

    fn new() -> Self {
        Env::default()
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        if self.end > 0 {
            return Ok(None);
        }
        let mut one = None;
        for head in [4, 5] {
            one = one.or(copy(f, 0, head, f.end(), true)?);
        }
        let Some(one) = one else { return bad(NONE) };
        let mut copies = vec![one];
        copies.extend(second(f, &one)?);
        let current = copies.len() - 1;
        let current = if current == 1 && newer(one.flag, copies[1].flag) { 0 } else { current };
        let mut out = vec![
            Give::Set("variant", Say::Word(if one.head == 5 { "redundant" } else { "single" })),
            Give::Set("size", Say::Int(one.size)),
            Give::Set("copies", Say::Int(copies.len() as u64)),
            Give::Set("current", Say::Int(current as u64)),
        ];
        let mut read = Vec::new();
        for (i, c) in copies.iter().enumerate() {
            let mut value: Fields = vec![("area", Say::Word("copy")), ("index", Say::Int(i as u64)), ("crc32", Say::Int(u64::from(c.crc)))];
            value.extend((c.head == 5).then_some(("flag", Say::Int(u64::from(c.flag)))));
            out.push(Give::Node(Node { value, ..Node::area("copy", c.at, c.size) }));
            read.push(list(f.up_to(c.at + c.head, (c.size - c.head).min(TEXTS))?));
        }
        let own = copies[current];
        let give = |name: Vec<u8>, at: u64, text: &[u8]| Give::Node(Node { kind: Some("property"), value: vec![("name", Say::Text(name)), ("text", Say::Text(text.to_vec()))], data: Some(vec![Piece::Disk(at, text.len() as u64)]), ..Node::default() });
        for (name, at, text) in &read[current] {
            out.push(give(name.clone(), own.at + own.head + *at as u64, text));
        }
        // What is different in the other copy is what was there before.
        if let (Some(old), Some(c)) = (read.get(1 - current.min(1)).filter(|_| copies.len() > 1), copies.get(1 - current.min(1))) {
            for (name, at, text) in old.iter().filter(|(n, _, t)| !read[current].iter().any(|(a, _, b)| (a, b) == (n, t))) {
                out.push(give([b"[old]/", &name[..]].concat(), c.at + c.head + *at as u64, text));
            }
        }
        self.end = copies.iter().map(|c| c.at + c.size).max().unwrap_or(0);
        Ok(Some(out))
    }

    fn used(&self, _: u64) -> u64 {
        self.end
    }

    fn save(&self, to: &mut Saver) {
        to.int(self.end);
    }

    fn load(from: &mut Loader) -> Option<Self> {
        Some(Env { end: from.int()? })
    }
}
