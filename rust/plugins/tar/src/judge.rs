//! Does an archive begin at a hit of `ustar` (spec/hunting.md, "judge")? The checksum of the first header decides. An archive has no size of its own, so its end is
//! open: the parser goes from member to member, and the hunt goes on behind the last.

use alloc::vec;
use pparse_sdk::Judged;
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::msg::*;

use crate::{checksum_ok, octal, round_up};

const BLOCK: u64 = 512;
const R_HEAD: u64 = 1;
const R_NEXT: u64 = 2;

/// `start` is that of the header.
pub fn judge(start: u64, input: &Input) -> Judged {
    let span = input.span;
    let to = span.offset.saturating_add(span.length);
    let read = |id, at: u64, n: u64| (id, Range { source: span.source, offset: at.min(to), length: n.min(to - at.min(to)) });
    let window = |id| input.windows.iter().find(|w| w.request == id).map(|w| w.data);
    let Some(h) = window(R_HEAD) else { return Judged::Read(vec![read(R_HEAD, start, BLOCK)]) };
    if h.len() < BLOCK as usize {
        return Judged::Is(Verdict::Undecided("cut"));
    }
    let Some(size) = octal(&h[124..136]).filter(|_| checksum_ok(h)) else { return Judged::Is(Verdict::No) };
    // Links, devices and folders have no data, whatever their size says.
    let data = if (b'1'..=b'6').contains(&h[156]) { 0 } else { size };
    let end = start.saturating_add(BLOCK).saturating_add(round_up(data));
    let mut evidence = vec!["header"];
    let mut checked = BLOCK;
    if end > to || data > to {
        evidence.push("cut");
    } else {
        let Some(next) = window(R_NEXT) else { return Judged::Read(vec![read(R_HEAD, start, BLOCK), read(R_NEXT, end, 2 * BLOCK)]) };
        checked = end - start;
        if next.get(257..262) == Some(b"ustar") {
            evidence.push("next");
        } else if next.len() as u64 == 2 * BLOCK && next.iter().all(|b| *b == 0) {
            evidence.push("end-blocks");
        }
    }
    Judged::Is(Verdict::Candidate(Candidate { start, length: to - start, end: End::Open, checked, part: false, evidence, variant: None }))
}
