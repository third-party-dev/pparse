//! Does a track of data begin at a hit (spec/hunting.md, "judge")? Its sectors count, so the last one that is in the right place says where it ends.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::Judged;
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::msg::*;

use crate::sector::{HEAD, LONGEST, SIZES, head};

/// Places of one step.
const LOOKS: u64 = 32;

pub fn judge(hit: u64, input: &Input) -> Judged {
    let span = input.span;
    let to = span.offset.saturating_add(span.length);
    let no = Judged::Is(Verdict::No);
    let ask = |id, at: u64| (id, Range { source: span.source, offset: at.min(to), length: HEAD.min(to - at.min(to)) });
    // The number of a request is that of the sector, and 1. In the first step, the numbers 2 and 3 are for both sizes.
    let at = |id: u64| input.windows.iter().find(|w| w.request == id).and_then(|w| head(w.data));
    if input.windows.is_empty() {
        return Judged::Read(vec![ask(1, hit), ask(2, hit + SIZES[0]), ask(3, hit + SIZES[1])]);
    }
    let Some((first, mode)) = at(1).filter(|(_, m)| *m <= 2) else { return no };
    let is = |id: u64, n: u64| at(id).is_some_and(|(m, _)| m == first + n as i64);
    let begins = input.windows.len() == 3 && input.windows.iter().any(|w| w.request == 3 && w.range.offset == (hit + SIZES[1]).min(to));
    let size = if begins {
        let Some(s) = SIZES.iter().zip(2..).find(|(_, id)| is(*id, 1)).map(|(s, _)| *s) else { return no };
        s
    } else {
        // Where the second request was says how large a sector is.
        let Some(w) = input.windows.iter().find(|w| w.request > 1) else { return no };
        (w.range.offset - hit) / (w.request - 1)
    };
    let most = ((to - hit) / size).min(LONGEST);
    if most < 2 {
        return no;
    }
    let grid = |low: u64, high: u64| {
        let step = (high - low).div_ceil(LOOKS).max(1);
        let mut n = (0..).map(|i| low + i * step).take_while(|n| *n < high).chain([high]).flat_map(|n| [n, n + 1]).chain([0, 1]).collect::<Vec<_>>();
        n.sort_unstable();
        n.dedup();
        Judged::Read(n.into_iter().map(|n| ask(n + 1, hit + n * size)).collect())
    };
    if begins {
        return grid(1, most - 1);
    }
    // One sector can be damaged, but not two in a row.
    let mut places = input.windows.iter().map(|w| w.request - 1).collect::<Vec<_>>();
    places.sort_unstable();
    let fine = |n: u64| is(n + 1, n) || is(n + 2, n + 1);
    let whole = |n: &u64| places.contains(&(n + 1)) || *n + 1 >= most;
    let known = places.iter().copied().filter(|n| *n < most && whole(n)).collect::<Vec<_>>();
    let last = match known.iter().position(|n| !fine(*n)) {
        Some(i) => {
            let (low, high) = (known[i.saturating_sub(1)], known[i]);
            if high - low > 1 {
                return grid(low, high);
            }
            low
        }
        None => known.last().copied().unwrap_or(0),
    };
    let length = (last + 1) * size;
    let variant = if mode == 2 { "mode2" } else if mode == 1 { "mode1" } else { "mode0" };
    Judged::Is(Verdict::Candidate(Candidate { start: hit, length, end: End::Exact, checked: 2 * size, part: false, evidence: vec!["sync", "sequence"], variant: Some(variant.into()) }))
}
