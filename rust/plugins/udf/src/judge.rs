//! Is a place in a hunt one where a disc begins?

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::Judged;
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::msg::*;

use crate::tag::{is_anchor, is_marked, n32};
use crate::volume::{AREA, FIRST, SECTOR, SIZES, Sequence};

/// The marks of ISO 9660 that can stand before the one that was found.
const BEFORE: u64 = 8;
/// What is read from that mark on, and how much of the descriptors. All steps together have 256 KiB.
const BEHIND: u64 = 12288;
const VOLUME: u64 = 65536;

pub fn judge(offset: u64, input: &Input) -> Judged {
    let span = input.span;
    let no = Judged::Is(Verdict::No);
    let end = span.offset.saturating_add(span.length);
    let ask = |id, at: u64, n: u64| (id, Range { source: span.source, offset: at.min(end), length: n.min(end - at.min(end)) });
    let window = |id| input.windows.iter().find(|w| w.request == id).map(|w| w.data);
    let from = offset.saturating_sub(BEFORE * SECTOR).max(span.offset);
    let marks = ask(1, from, offset - from + BEHIND);
    let Some(b) = window(1) else { return Judged::Read(vec![marks]) };
    // Before BEA01 there can be the descriptors of ISO 9660, one in each sector.
    let mut first = (offset - from) as usize;
    while first >= SECTOR as usize && b.get(first - SECTOR as usize + 1..).is_some_and(|b| b.starts_with(b"CD001")) {
        first -= SECTOR as usize;
    }
    let Some(start) = (from + first as u64).checked_sub(AREA).filter(|s| *s >= span.offset) else { return no };
    if is_marked(b.get(first..).unwrap_or(&[])).is_none() {
        return no;
    }
    let mut asks = vec![marks];
    asks.extend(SIZES.iter().zip(2..).map(|(s, id)| ask(id, start + FIRST * s, 512)));
    if window(2).is_none() {
        return Judged::Read(asks);
    }
    let Some((size, a)) = SIZES.iter().zip(2..).find_map(|(s, id)| window(id).filter(|b| is_anchor(b, FIRST)).map(|b| (*s, b))) else { return no };
    let places = [(n32(a, 16), n32(a, 20)), (n32(a, 24), n32(a, 28))];
    if window(20).is_none() {
        asks.extend(places.iter().zip(20..).map(|((n, at), id)| ask(id, start + at * size, (*n).min(16 * size).min(VOLUME))));
        return Judged::Read(asks);
    }
    let sequence = |id| {
        let mut s = Sequence::default();
        window(id).unwrap_or(&[]).chunks_exact(size as usize).any(|b| s.take(b).0);
        s
    };
    let Some(s) = [20, 21].into_iter().map(sequence).find(Sequence::whole) else { return no };
    let space = end - start;
    let length = s.end().max(FIRST + 1).max(places.iter().map(|(n, at)| at + n.div_ceil(size)).max().unwrap_or(0)) * size;
    let cut = length > space;
    let mut evidence: Vec<&'static str> = vec!["recognition", "anchor", "volume"];
    evidence.extend(cut.then_some("cut"));
    // Another anchor can follow, but nothing says so.
    Judged::Is(Verdict::Candidate(Candidate { start, length: length.min(space), end: End::Claimed, checked: 512, part: false, evidence, variant: None }))
}
