//! Finds tags in bytes (spec/hunting.md, "sweep"), all of them in one pass. No I/O: the caller has a function that reads.
//!
//! Each pattern has two bytes beside each other that have to be there, its *anchor*. The data is looked through once for anchors,
//! two bytes at a time in a table of 65,536 bits, and only where one is found the whole pattern and its checks are tried.
//! Shapes have no pattern and are not looked for yet.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::{format, vec};
use pparse_msg::Identification;
use pparse_msg::hunt::{Check, Need, Number, Pattern, Test};

/// How much of a range one reply covers at most.
pub const WORK: u64 = 67_108_864;
/// How far from its pattern a check can read: 4,096 bytes before it, and a number of 8 bytes at 4,096 behind it.
const NEAR: u64 = 4096;
const BEHIND: u64 = NEAR + 8;
/// Bytes that are looked through at a time.
const BLOCK: u64 = 1 << 18;
/// If a block has more hits than this, it is tried again in smaller pieces, so that memory stays bounded.
const MANY: usize = 65_536;

/// A tag of an entry, with bytes of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnTag {
    pub name: String,
    pub bytes: Vec<u8>,
    /// As long as `bytes`; empty is all bits.
    pub mask: Vec<u8>,
    pub at: Option<u64>,
    pub align: u64,
    pub checks: Vec<Check>,
}

/// The tags of an entry: its own, or else one for each signature of `magic` that is long enough to be one.
pub fn tags_of(i: &Identification) -> Vec<OwnTag> {
    if let Some(tags) = &i.tags {
        return tags
            .iter()
            .filter_map(|t| {
                let Pattern::Bytes { bytes, mask } = t.pattern else { return None };
                Some(OwnTag { name: t.name.to_string(), bytes: bytes.to_vec(), mask: mask.unwrap_or_default().to_vec(), at: t.at, align: t.align, checks: t.checks.clone() })
            })
            .collect();
    }
    if !i.supersedes.is_empty() {
        return Vec::new();
    }
    let strong = |b: &[u8]| b.len() >= 4 && b.iter().filter(|c| **c != 0).count() >= 3;
    let magic = i.magic.iter().enumerate().filter(|(_, (_, b))| strong(b));
    magic.map(|(n, (at, b))| OwnTag { name: format!("magic-{n}"), bytes: b.to_vec(), mask: Vec::new(), at: Some(*at), align: 1, checks: Vec::new() }).collect()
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
    /// Sorted by entry and name.
    tags: Vec<(String, OwnTag)>,
    /// A bit for each pair of bytes that is an anchor.
    pairs: Vec<u64>,
    /// (pair, tag, place of the pair in the pattern), sorted.
    anchors: Vec<(u16, u32, u8)>,
}

/// How rarely a byte is seen in ordinary files, roughly: the anchor should be rare.
fn rare(b: u8) -> u32 {
    match b {
        0 => 0,
        1 | 255 => 2,
        2..=31 | b' ' | b'a'..=b'z' => 4,
        b'0'..=b'9' => 5,
        _ => 6,
    }
}

impl Matcher {
    pub fn new(mut tags: Vec<(String, OwnTag)>) -> Self {
        // A pattern of one byte or a mask of another length can't come from a manifest. Such a tag finds nothing.
        tags.retain(|(_, t)| t.bytes.len() >= 2 && t.bytes.len() <= 255 && (t.mask.is_empty() || t.mask.len() == t.bytes.len()) && t.align > 0 && t.checks.len() <= 64);
        tags.sort_by(|a, b| (&a.0, &a.1.name).cmp(&(&b.0, &b.1.name)));
        let (mut pairs, mut anchors) = (vec![0u64; 1024], Vec::new());
        for (n, (_, t)) in tags.iter().enumerate() {
            let full = |k: usize| t.mask.get(k).is_none_or(|m| *m == 255);
            let score = |k: &usize| [*k, k + 1].iter().map(|k| if full(*k) { 100 + rare(t.bytes[*k]) } else { 0 }).sum::<u32>();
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
        Matcher { tags, pairs, anchors }
    }

    /// The entry and the name of a tag that was hit.
    pub fn tag(&self, n: u32) -> (&str, &str) {
        self.tags.get(n as usize).map_or(("", ""), |(e, t)| (e.as_str(), t.name.as_str()))
    }

    /// The entry, the name and the number of checks of a tag.
    pub fn about(&self, n: u32) -> (&str, &str, usize) {
        let (entry, name) = self.tag(n);
        (entry, name, self.tags.get(n as usize).map_or(0, |(_, t)| t.checks.len()))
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
            let anchors = &self.anchors[self.anchors.partition_point(|a| a.0 < pair)..];
            for (_, n, k) in anchors.iter().take_while(|a| a.0 == pair) {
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
        out[first..].sort_unstable();
        true
    }

    /// The hits in `range`, sorted, and where to go on: after `max` hits, all of the last offset included, or after `work` bytes.
    /// `read` gives the bytes from an offset on, up to a length, and fewer where the source ends.
    pub fn sweep(&self, mut read: impl FnMut(u64, u64) -> Vec<u8>, space: Bounds, range: Bounds, align: u64, max: usize, work: u64) -> (Vec<Hit>, Option<u64>) {
        let (mut hits, mut pos, mut size) = (Vec::new(), range.from, BLOCK);
        let end = range.to.min(range.from.saturating_add(work.max(1)));
        while pos < end {
            let to = end.min(pos.saturating_add(BLOCK));
            let low = pos.saturating_sub(NEAR).max(space.from).min(pos);
            let data = read(low, to.saturating_add(BEHIND).min(space.to.max(to)) - low);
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
    /// If the tag is at `offset`: the bits of the checks that passed, and of those that could not be tried.
    fn fits(&self, data: &[u8], at: u64, offset: u64, space: Bounds, align: u64) -> Option<(u64, u64)> {
        if let Some(before) = self.at {
            let start = offset.checked_sub(before)?.checked_sub(space.from)?;
            if start % align != 0 || start % self.align != 0 {
                return None;
            }
        }
        let i = usize::try_from(offset.checked_sub(at)?).ok()?;
        let here = data.get(i..i.checked_add(self.bytes.len())?)?;
        if offset < space.from || offset + self.bytes.len() as u64 > space.to {
            return None;
        }
        let same = if self.mask.is_empty() { here == self.bytes } else { here.iter().zip(&self.bytes).zip(&self.mask).all(|((h, b), m)| (h ^ b) & m == 0) };
        if !same {
            return None;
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
