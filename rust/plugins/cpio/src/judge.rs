//! Does an archive begin at a hit (spec/hunting.md, "judge")? The header has to be one, with a name that ends where it says. An archive has no size of its own, so its
//! end is open: the parser goes from member to member up to the last entry. The mark of the oldest variants has only two bytes, so there the next header has to follow, too.

use alloc::vec;
use pparse_sdk::Judged;
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::msg::*;

use crate::head::{Head, Kind, LAST, LONGEST};

const R_HEAD: u64 = 1;
const R_NAME: u64 = 2;
const R_NEXT: u64 = 3;

pub fn judge(start: u64, input: &Input) -> Judged {
    let span = input.span;
    let to = span.offset.saturating_add(span.length);
    let read = |id, at: u64, n: u64| (id, Range { source: span.source, offset: at.min(to), length: n.min(to - at.min(to)) });
    let window = |id| input.windows.iter().find(|w| w.request == id).map(|w| w.data);
    let is = |evidence, checked| Judged::Is(Verdict::Candidate(Candidate { start, length: to - start, end: End::Open, checked, part: false, evidence, variant: None }));
    let head = read(R_HEAD, start, LONGEST);
    let Some(b) = window(R_HEAD) else { return Judged::Read(vec![head]) };
    let no = Judged::Is(Verdict::No);
    let Some(kind) = Kind::of(b) else { return no };
    if (b.len() as u64) < kind.length() {
        return Judged::Is(Verdict::Undecided("cut"));
    }
    let Some(h) = Head::parse(b).filter(|h| h.typeflag().is_some()) else { return no };
    let named = read(R_NAME, start + kind.length(), h.name);
    let Some(name) = window(R_NAME) else { return Judged::Read(vec![head, named]) };
    let weak = matches!(kind, Kind::Little | Kind::Big);
    if (name.len() as u64) < h.name {
        return if weak { no } else { Judged::Is(Verdict::Undecided("cut")) };
    }
    // One zero, at the end. The last entry begins no archive.
    if name.iter().position(|c| *c == 0) != Some(name.len() - 1) || name.starts_with(LAST) {
        return no;
    }
    let next = start.saturating_add(h.next());
    let data = start.saturating_add(h.data());
    if data.saturating_add(h.size) > to {
        return if weak { no } else { is(vec!["header", "cut"], data.min(to) - start) };
    }
    let Some(b) = window(R_NEXT) else { return Judged::Read(vec![head, named, read(R_NEXT, next, LONGEST)]) };
    match Kind::of(b) == Some(kind) {
        true => is(vec!["header", "next"], next - start),
        false if weak => no,
        false => is(vec!["header"], data - start),
    }
}
