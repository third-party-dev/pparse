//! What the judge steps of formats have in common (spec/hunting.md, "judge"): reads that stay inside the space, and a candidate that ends at its end at
//! the latest.

use alloc::vec::Vec;
use pparse_msg::hunt::{Candidate, End, Verdict};
use pparse_msg::{Input, Range};

use crate::context::Judged;

/// The space of a hit, and what was read of it.
pub struct Look<'a, 'i> {
    input: &'a Input<'i>,
    /// Where the space ends.
    pub to: u64,
}

/// What is known of a candidate.
pub struct Seen {
    pub start: u64,
    /// Where it ends, if anything says so. It may lie behind the space.
    pub end: Option<u64>,
    /// The bytes at the end were read and are right.
    pub exact: bool,
    pub checked: u64,
    pub evidence: Vec<&'static str>,
    pub variant: Option<&'static str>,
}

pub fn no() -> Judged {
    Judged::Is(Verdict::No)
}

pub fn undecided(why: &'static str) -> Judged {
    Judged::Is(Verdict::Undecided(why))
}

impl<'a, 'i> Look<'a, 'i> {
    pub fn new(input: &'a Input<'i>) -> Self {
        Look { input, to: input.span.offset.saturating_add(input.span.length) }
    }

    /// Ask for (place, length), each cut at the end of the space. The answers are [`Look::at`] 0, 1, ...; a step has to ask for all that it needs, since a
    /// judge keeps nothing between steps.
    pub fn read(&self, parts: &[(u64, u64)]) -> Judged {
        let range = |&(at, n): &(u64, u64)| Range { source: self.input.span.source, offset: at.min(self.to), length: n.min(self.to - at.min(self.to)) };
        Judged::Read(parts.iter().enumerate().map(|(i, p)| (i as u64 + 1, range(p))).collect())
    }

    /// The bytes of the read number `n`, from 0; `None` before it was asked for. They are fewer than asked for only if the space ends.
    pub fn at(&self, n: usize) -> Option<&'i [u8]> {
        self.input.windows.iter().find(|w| w.request == n as u64 + 1).map(|w| w.data)
    }

    /// The reads so far, as (place, bytes).
    pub fn all(&self) -> impl Iterator<Item = (u64, &'i [u8])> {
        self.input.windows.iter().map(|w| (w.range.offset, w.data))
    }

    /// A candidate. One that is longer than the space goes up to its end and is `cut`.
    pub fn is(&self, s: Seen) -> Judged {
        let Seen { start, end, exact, checked, mut evidence, variant } = s;
        let most = self.to.saturating_sub(start);
        let cut = end.is_some_and(|e| e > self.to);
        if cut && !evidence.contains(&"cut") {
            evidence.push("cut");
        }
        let length = end.map_or(most, |e| e.min(self.to).saturating_sub(start));
        if length == 0 {
            return no();
        }
        let end = match end {
            None => End::Open,
            Some(_) if exact && !cut => End::Exact,
            Some(_) => End::Claimed,
        };
        Judged::Is(Verdict::Candidate(Candidate { start, length, end, checked: checked.min(length), part: false, evidence, variant }))
    }
}

/// `N` bytes at a place in a header, if they are there.
pub fn part<const N: usize>(d: &[u8], at: usize) -> Option<[u8; N]> {
    d.get(at..at.checked_add(N)?)?.try_into().ok()
}

pub fn u32_le(d: &[u8], at: usize) -> Option<u32> {
    part(d, at).map(u32::from_le_bytes)
}

pub fn u64_le(d: &[u8], at: usize) -> Option<u64> {
    part(d, at).map(u64::from_le_bytes)
}
