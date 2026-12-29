//! Finds tags in bytes (spec/hunting.md, "sweep"), all of them in one pass. No I/O: the caller has a function that reads.
//!
//! Each pattern has two bytes beside each other that have to be there, its *anchor*. The data is looked through once for anchors,
//! two bytes at a time in a table of 65,536 bits, and only where one is found the whole pattern and its checks are tried.
//! A shape has no pattern: it is tried at every place where it could start.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::{format, vec};
use pparse_msg::Identification;
use pparse_msg::hunt::{Check, Need, Number, Pattern, Shape, Test};

/// How much of a range one reply covers at most.
pub const WORK: u64 = 67_108_864;
/// How far from its pattern a check can read: 4,096 bytes before it, and a number of 8 bytes at 4,096 behind it.
const NEAR: u64 = 4096;
const BEHIND: u64 = NEAR + 8;
/// The same for a shape: the last vtable that it allows.
const SHAPED: u64 = 65_532 + 2048;
/// Bytes that are looked through at a time.
const BLOCK: u64 = 1 << 18;
/// If a block has more hits than this, it is tried again in smaller pieces, so that memory stays bounded.
const MANY: usize = 65_536;

/// A tag of an entry, with bytes of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnTag {
    pub name: String,
    /// Empty for a shape.
    pub bytes: Vec<u8>,
    /// As long as `bytes`; empty is all bits.
    pub mask: Vec<u8>,
    pub at: Option<u64>,
    pub align: u64,
    pub checks: Vec<Check>,
    pub shape: Option<Shape>,
    /// Of an entry that names others in `supersedes`: its hits come first at an offset.
    pub before: bool,
}

/// The tags of an entry: its own, or else one for each signature of `magic` that is long enough to be one.
pub fn tags_of(i: &Identification) -> Vec<OwnTag> {
    let before = !i.supersedes.is_empty();
    if let Some(tags) = &i.tags {
        return tags
            .iter()
            .map(|t| {
                let (bytes, mask, shape) = match t.pattern {
                    Pattern::Bytes { bytes, mask } => (bytes.to_vec(), mask.unwrap_or_default().to_vec(), None),
                    Pattern::Shape(s) => (Vec::new(), Vec::new(), Some(s)),
                };
                OwnTag { name: t.name.to_string(), bytes, mask, at: t.at, align: t.align, checks: t.checks.clone(), shape, before }
            })
            .collect();
    }
    if before {
        return Vec::new();
    }
    let strong = |b: &[u8]| b.len() >= 4 && b.iter().filter(|c| **c != 0).count() >= 3;
    let magic = i.magic.iter().enumerate().filter(|(_, (_, b))| strong(b));
    magic.map(|(n, (at, b))| OwnTag { name: format!("magic-{n}"), bytes: b.to_vec(), mask: Vec::new(), at: Some(*at), align: 1, checks: Vec::new(), shape: None, before }).collect()
}

/// A tag that was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hit {
    /// Of the first byte of the pattern.
    pub offset: u64,
    /// Which one: see [`Matcher::tag`].
    pub tag: u32,
    /// A bit for each check that passed, and for each that could not be tried.
    pub passed: u64,
    pub unknown: u64,
}

/// What is searched: offsets in a source, `to` not included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub from: u64,
    pub to: u64,
}

/// A set of tags to look for.
pub struct Matcher {
    /// Sorted: those of entries that supersede others first, then by entry and name.
    tags: Vec<(String, OwnTag)>,
    /// A bit for each pair of bytes that is an anchor.
    pairs: Vec<u64>,
    /// (pair, tag, place of the pair in the pattern), sorted.
    anchors: Vec<(u16, u32, u8)>,
    /// Where those of a pair begin in `anchors`, and one more for the end.
    begins: Vec<u32>,
    /// The tags with a shape.
    shapes: Vec<u32>,
}

/// How rarely a byte is seen in ordinary files, roughly: the anchor should be rare. Zeros are the most by far, and less than half of a byte says little.
fn rare(b: u8, mask: u8) -> u32 {
    let all = match b {
        0 => 3,
        1 | 255 => 8,
        2..=31 | b' ' | b'a'..=b'z' => 10,
        b'0'..=b'9' => 11,
        _ => 12,
    };
    all * mask.count_ones()
}

impl Matcher {
    pub fn new(mut tags: Vec<(String, OwnTag)>) -> Self {
        // A pattern of one byte or a mask of another length can't come from a manifest. Such a tag finds nothing.
        tags.retain(|(_, t)| t.shape.is_some() || t.bytes.len() >= 2 && t.bytes.len() <= 255 && (t.mask.is_empty() || t.mask.len() == t.bytes.len()) && t.align > 0 && t.checks.len() <= 64);
        tags.sort_by(|a, b| (!a.1.before, &a.0, &a.1.name).cmp(&(!b.1.before, &b.0, &b.1.name)));
        let shapes = (0..tags.len()).filter(|n| tags[*n].1.shape.is_some()).map(|n| n as u32).collect();
        let (mut pairs, mut anchors) = (vec![0u64; 1024], Vec::new());
        for (n, (_, t)) in tags.iter().enumerate().filter(|(_, (_, t))| t.shape.is_none()) {
            let score = |k: &usize| [*k, k + 1].iter().map(|k| rare(t.bytes[*k], t.mask.get(*k).copied().unwrap_or(255))).sum::<u32>();
            let Some(k) = (0..t.bytes.len() - 1).max_by_key(score) else { continue };
            let masks = [k, k + 1].map(|k| t.mask.get(k).copied().unwrap_or(255));
            let (want, mask) = (u16::from_le_bytes([t.bytes[k], t.bytes[k + 1]]), u16::from_le_bytes(masks));
            let all = if mask == u16::MAX { want..=want } else { 0..=u16::MAX };
            for pair in all.filter(|p| (p ^ want) & mask == 0) {
                pairs[usize::from(pair >> 6)] |= 1 << (pair & 63);
                anchors.push((pair, n as u32, k as u8));
            }
        }
        anchors.sort_unstable();
        let mut begins = vec![0u32; 65_537];
        for (pair, ..) in &anchors {
            begins[usize::from(*pair) + 1] += 1;
        }
        for n in 1..begins.len() {
            begins[n] += begins[n - 1];
        }
        Matcher { tags, pairs, anchors, begins, shapes }
    }

    /// The entry and the name of a tag that was hit.
    pub fn tag(&self, n: u32) -> (&str, &str) {
        self.tags.get(n as usize).map_or(("", ""), |(e, t)| (e.as_str(), t.name.as_str()))
    }

    /// Where a tag is in its format; 0 for one that can be anywhere.
    pub fn place(&self, n: u32) -> u64 {
        self.tags.get(n as usize).and_then(|(_, t)| t.at).unwrap_or(0)
    }

    /// The entry, the name and the number of checks of a tag.
    pub fn about(&self, n: u32) -> (&str, &str, usize) {
        let (entry, name) = self.tag(n);
        (entry, name, self.tags.get(n as usize).map_or(0, |(_, t)| t.checks.len()))
    }

    /// If a tag fits bytes that are all `v`. A shape never does.
    pub fn all(&self, v: u8) -> bool {
        self.tags.iter().any(|(_, t)| t.shape.is_none() && t.bytes.iter().enumerate().all(|(i, b)| (b ^ v) & t.mask.get(i).copied().unwrap_or(255) == 0))
    }

    pub fn is_empty(&self) -> bool {
        self.tags.is_empty()
    }

    /// Append the hits whose pattern starts in `starts`, sorted. `data` are the bytes from `at` on. It gives up (false) after `most` hits.
    fn block(&self, data: &[u8], at: u64, space: Bounds, starts: Bounds, align: u64, most: usize, out: &mut Vec<Hit>) -> bool {
        let first = out.len();
        let from = (starts.from - at) as usize;
        let to = ((starts.to - at) as usize).saturating_add(255).min(data.len());
        let Some(part) = data.get(from..to) else { return true };
        for (i, w) in part.windows(2).enumerate() {
            let pair = u16::from_le_bytes([w[0], w[1]]);
            if self.pairs[usize::from(pair >> 6)] >> (pair & 63) & 1 == 0 {
                continue;
            }
            let i = from + i;
            let [low, high] = [0, 1].map(|n| self.begins[usize::from(pair) + n] as usize);
            for (_, n, k) in &self.anchors[low..high] {
                let Some(start) = i.checked_sub(usize::from(*k)).filter(|s| *s >= from) else { continue };
                let offset = at + start as u64;
                if offset >= starts.to {
                    continue;
                }
                let t = &self.tags[*n as usize].1;
                if let Some((passed, unknown)) = t.fits(data, at, offset, space, align) {
                    if out.len() - first >= most {
                        out.truncate(first);
                        return false;
                    }
                    out.push(Hit { offset, tag: *n, passed, unknown });
                }
            }
        }
        if !self.shapes.is_empty() {
            let offset = space.from + (starts.from - space.from).next_multiple_of(4);
            let (from, to) = ((offset - at) as usize, ((starts.to - at) as usize).saturating_add(3).min(data.len()));
            for (n, w) in data.get(from..to).unwrap_or_default().chunks_exact(4).enumerate() {
                // Almost every place fails at the first number.
                let root = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
                if root & 0xffff_0003 != 0 || root == 0 {
                    continue;
                }
                let (i, offset) = (from + 4 * n, offset + 4 * n as u64);
                if table(&data[i..], root as usize, space.to - offset) && (offset - space.from) % align == 0 {
                    if out.len() - first + self.shapes.len() > most {
                        out.truncate(first);
                        return false;
                    }
                    out.extend(self.shapes.iter().map(|n| Hit { offset, tag: *n, passed: 0, unknown: 0 }));
                }
            }
        }
        out[first..].sort_unstable();
        true
    }

    /// The hits in `range`, sorted, and where to go on: after `max` hits, all of the last offset included, or after `work` bytes.
    /// `read` gives the bytes from an offset on, up to a length, and fewer where the source ends.
    pub fn sweep(&self, mut read: impl FnMut(u64, u64) -> Vec<u8>, space: Bounds, range: Bounds, align: u64, max: usize, work: u64) -> (Vec<Hit>, Option<u64>) {
        let (mut hits, mut pos, mut size) = (Vec::new(), range.from, BLOCK);
        let end = range.to.min(range.from.saturating_add(work.max(1)));
        let behind = if self.shapes.is_empty() { BEHIND } else { SHAPED };
        while pos < end {
            let to = end.min(pos.saturating_add(BLOCK));
            let low = pos.saturating_sub(NEAR).max(space.from).min(pos);
            let data = read(low, to.saturating_add(behind).min(space.to.max(to)) - low);
            if (data.len() as u64) <= pos - low {
                return (hits, None);
            }
            while pos < to {
                let part = Bounds { from: pos, to: to.min(pos.saturating_add(size)) };
                if !self.block(&data, low, space, part, align, MANY.max(self.tags.len()), &mut hits) {
                    size = (size / 4).max(1);
                    continue;
                }
                if max > 0 && hits.len() >= max {
                    let last = hits[max - 1].offset;
                    hits.truncate(hits.partition_point(|h| h.offset <= last));
                    let next = last + 1;
                    return (hits, (next < range.to && next < low + data.len() as u64).then_some(next));
                }
                pos = part.to;
                size = (size * 2).min(BLOCK);
            }
            if low + (data.len() as u64) < to {
                return (hits, None);
            }
        }
        (hits, (pos < range.to).then_some(pos))
    }
}

/// The rest of the shape `flatbuffer` (spec/hunting.md, "Shapes"): the root table at `root`, and its vtable.
fn table(b: &[u8], root: usize, end: u64) -> bool {
    let word = |at: usize| b.get(at..).and_then(|b| b.first_chunk::<2>()).map(|b| usize::from(u16::from_le_bytes(*b)));
    let Some(back) = b.get(root..).and_then(|b| b.first_chunk::<4>()).map(|b| i64::from(i32::from_le_bytes(*b))) else { return false };
    let v = root as i64 - back;
    if back == 0 || !(4..=65_532).contains(&v) || v % 2 != 0 {
        return false;
    }
    let v = v as usize;
    let (Some(size), Some(length)) = (word(v), word(v + 2)) else { return false };
    if !(6..=2048).contains(&size) || size % 2 != 0 || length < 4 || (v < root + length && root < v + size) || (v + size).max(root + length) as u64 > end {
        return false;
    }
    let field = |at: usize| matches!(word(at), Some(n) if n == 0 && at + 2 < v + size || (4..length).contains(&n));
    if !(v + 4..v + size).step_by(2).all(field) {
        return false;
    }
    // No two are at the same place.
    let mut seen = [0u64; 1024];
    for at in (v + 4..v + size).step_by(2) {
        match word(at) {
            Some(0) if at + 2 < v + size => {}
            Some(n) if (4..length).contains(&n) && seen[n >> 6] >> (n & 63) & 1 == 0 => seen[n >> 6] |= 1 << (n & 63),
            _ => return false,
        }
    }
    true
}

/// How many bytes, and if the first one is the lowest.
fn form(n: Number) -> (usize, bool) {
    match n {
        Number::U8 => (1, true),
        Number::U16Le => (2, true),
        Number::U16Be => (2, false),
        Number::U32Le => (4, true),
        Number::U32Be => (4, false),
        Number::U64Le => (8, true),
        Number::U64Be => (8, false),
    }
}

/// The number `off` bytes from `offset`, if all of it is in the space and was read.
fn number(data: &[u8], at: u64, offset: u64, space: Bounds, off: i64, n: Number) -> Option<u64> {
    let (width, little) = form(n);
    let place = offset.checked_add_signed(off)?;
    if place < space.from || place.checked_add(width as u64)? > space.to {
        return None;
    }
    let i = usize::try_from(place.checked_sub(at)?).ok()?;
    let b = data.get(i..i.checked_add(width)?)?;
    let add = |v: u64, b: &u8| v << 8 | u64::from(*b);
    Some(if little { b.iter().rev().fold(0, add) } else { b.iter().fold(0, add) })
}

impl OwnTag {
    /// If a format that begins where `head` does has this tag. `head` are the first bytes of `length`.
    pub fn begins(&self, head: &[u8], length: u64) -> bool {
        self.fits(head, 0, self.at.unwrap_or(0), Bounds { from: 0, to: length }, 1).is_some()
    }

    /// If the tag is at `offset`: the bits of the checks that passed, and of those that could not be tried.
    fn fits(&self, data: &[u8], at: u64, offset: u64, space: Bounds, align: u64) -> Option<(u64, u64)> {
        let i = usize::try_from(offset.checked_sub(at)?).ok()?;
        let here = data.get(i..i.checked_add(self.bytes.len())?)?;
        // Almost every place fails here.
        let same = if self.mask.is_empty() { here == self.bytes } else { here.iter().zip(&self.bytes).zip(&self.mask).all(|((h, b), m)| (h ^ b) & m == 0) };
        if !same {
            return None;
        }
        if offset < space.from || offset + self.bytes.len() as u64 > space.to {
            return None;
        }
        if let Some(before) = self.at {
            let start = offset.checked_sub(before)?.checked_sub(space.from)?;
            if start % align != 0 || start % self.align != 0 {
                return None;
            }
        }
        let (mut passed, mut unknown) = (0, 0);
        for (n, c) in self.checks.iter().enumerate() {
            let result = number(data, at, offset, space, c.at, c.number).and_then(|v| match &c.test {
                Test::Range(low, high) => Some((low..=high).contains(&&v)),
                Test::In(some) => Some(some.contains(&v)),
                Test::Mask { mask, value } => Some(v & mask == *value),
                Test::Multiple(of) => Some(v.checked_rem(*of) == Some(0)),
                Test::Same { at: other, number: n } => number(data, at, offset, space, *other, *n).map(|o| o == v),
                Test::Fits(more) => Some(i128::from(offset) + i128::from(c.at) + i128::from(v) + i128::from(*more) <= i128::from(space.to)),
            });
            match result {
                Some(true) => passed |= 1 << n,
                Some(false) if c.need == Need::Required => return None,
                Some(false) => {}
                None => unknown |= 1 << n,
            }
        }
        Some((passed, unknown))
    }
}
