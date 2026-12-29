//! Does such a file begin at a hit (spec/hunting.md, "judge")? The pool of texts has to be right, and the chunk behind it one that belongs there.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::Judged;
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::msg::{Input, Range};

const HEAD: u64 = 40;

fn number(b: &[u8], at: usize, n: usize) -> u64 {
    b.get(at..at + n).map_or(0, |b| b.iter().rev().fold(0, |n, b| n << 8 | u64::from(*b)))
}

/// `first`: the size of the header; `next`: the types that can follow the pool.
pub fn judge(start: u64, input: &Input, first: u64, next: &[u64]) -> Judged {
    let span = input.span;
    let to = span.offset.saturating_add(span.length);
    let read = |id, at: u64, n: u64| (id, Range { source: span.source, offset: at.min(to), length: n.min(to - at.min(to)) });
    let window = |id| input.windows.iter().find(|w| w.request == id).map(|w| w.data);
    let head = read(1, start, HEAD);
    let Some(b) = window(1) else { return Judged::Read(vec![head]) };
    if (b.len() as u64) < first + 28 {
        return Judged::Is(Verdict::Undecided("cut"));
    }
    let size = number(b, 4, 4);
    let pool = first as usize;
    let (texts, styles, flags, start_texts) = (number(b, pool + 8, 4), number(b, pool + 12, 4), number(b, pool + 16, 4), number(b, pool + 20, 4));
    let length = number(b, pool + 4, 4);
    let right = number(b, pool, 2) == 1 && number(b, pool + 2, 2) == 28 && length >= 28 && size % 4 == 0 && length % 4 == 0 && first + length + 8 <= size
        && flags & !0x101 == 0 && 28 + 4 * (texts + styles) <= length && (start_texts <= length && start_texts >= 28 || texts == 0);
    if !right {
        return Judged::Is(Verdict::No);
    }
    let cut = to - start < size;
    let is = |evidence: Vec<&'static str>, checked| {
        let (length, end) = if cut { (to - start, End::Open) } else { (size, End::Exact) };
        Judged::Is(Verdict::Candidate(Candidate { start, length, end, checked, part: false, evidence, variant: None }))
    };
    let behind = first + length;
    if start + behind + 8 > to {
        return is(vec!["header", "cut"], first + 28);
    }
    let Some(b) = window(2) else { return Judged::Read(vec![head, read(2, start + behind, 8)]) };
    let (kind, head, length) = (number(b, 0, 2), number(b, 2, 2), number(b, 4, 4));
    if !next.contains(&kind) || head < 8 || head > length || behind + length > size {
        return Judged::Is(Verdict::No);
    }
    is(vec!["header", "next"], behind + 8)
}
