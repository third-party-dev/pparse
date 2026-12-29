//! Does a file begin at a hit (spec/hunting.md, "judge")? The tables of the header have to be in it, and the map at its end begins with the header.

use alloc::vec;
use pparse_sdk::Judged;
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::msg::{Input, Range};

use crate::is;
use crate::tables::{HEADER, Tables};

pub fn judge(start: u64, input: &Input) -> Judged {
    let span = input.span;
    let to = span.offset.saturating_add(span.length);
    let read = |id, at: u64, n: u64| (id, Range { source: span.source, offset: at.min(to), length: n.min(to - at.min(to)) });
    let window = |id| input.windows.iter().find(|w| w.request == id).map(|w| w.data);
    let head = read(1, start, HEADER);
    let Some(b) = window(1) else { return Judged::Read(vec![head]) };
    let no = Judged::Is(Verdict::No);
    if !is(b) {
        return no;
    }
    if (b.len() as u64) < HEADER {
        return Judged::Is(Verdict::Undecided("cut"));
    }
    let n = |at: usize| u64::from(u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]));
    let (size, map) = (n(32), n(52));
    let t = Tables::read(b);
    let tables = [(t.strings, 4), (t.types, 4), (t.protos, 12), (t.fields, 8), (t.methods, 8), (t.classes, 32)];
    if size < HEADER || map < HEADER || map + 16 > size || !matches!(n(40), 0x1234_5678 | 0x7856_3412) {
        return no;
    }
    let several = n(36) != HEADER;
    if !several && tables.iter().any(|(t, step)| t.count > 0 && t.at + t.count * step > size) {
        return no;
    }
    let is = |evidence, checked| {
        let cut = to - start < size;
        let (length, end) = if cut { (to - start, End::Open) } else { (size, if several { End::Claimed } else { End::Exact }) };
        Judged::Is(Verdict::Candidate(Candidate { start, length, end, checked, part: false, evidence, variant: None }))
    };
    if several {
        return is(vec!["header"], HEADER);
    }
    if start + map + 16 > to {
        return is(vec!["header", "cut"], HEADER);
    }
    let Some(m) = window(2) else { return Judged::Read(vec![head, read(2, start + map, 16)]) };
    // How many kinds of things there are, and then the first: the header, once, at 0.
    if m.len() < 16 || m[4..6] != [0, 0] || m[8..16] != [1, 0, 0, 0, 0, 0, 0, 0] {
        return no;
    }
    is(vec!["header", "map"], HEADER)
}
