//! Does a disk begin at a hit (spec/hunting.md, "judge")? Its table has to make sense, and where it has an extended partition, there has to be a table, too. The disk ends where the last partition does: the table
//! says nothing of what is behind it.

use alloc::vec;
use alloc::vec::Vec;
use core::convert::Infallible;
use pparse_sdk::Judged;
use pparse_sdk::disk::{DISC, is_disc};
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::msg::*;

use crate::table::{HEAD, PROTECTIVE, marked, plausible, rows, sector_size, type_name};

pub fn judge(start: u64, input: &Input) -> Judged {
    let span = input.span;
    let to = span.offset.saturating_add(span.length);
    let space = to - start.min(to);
    let range = |at: u64, n: u64| Range { source: span.source, offset: start + at.min(space), length: n.min(space - at.min(space)) };
    // The number of a request is its place on the disk.
    let window = |at: u64, n: u64| input.windows.iter().find(|w| w.request == at + 1 && w.range == range(at, n)).map(|w| w.data);
    let Some(b) = window(0, HEAD) else { return Judged::Read(vec![(1, range(0, HEAD))]) };
    if b.len() < 512 || !plausible(b) {
        return Judged::Is(Verdict::No);
    }
    let rows = rows(b);
    // GPT's own header says more, such as how large the disk is.
    if rows.iter().any(|r| r.count > 0 && r.kind == PROTECTIVE) {
        return Judged::Is(Verdict::No);
    }
    // All that is needed is asked for in each step, since a step only has what the last one asked for.
    let mut asks = vec![(1, range(0, HEAD))];
    let mut missing = false;
    let mut read = |at: u64, n: u64| -> Result<Vec<u8>, Infallible> {
        if at >= space {
            return Ok(Vec::new());
        }
        let w = window(at, n);
        missing |= w.is_none();
        if !asks.iter().any(|(id, _)| *id == at + 1) {
            asks.push((at + 1, range(at, n)));
        }
        Ok(w.map(<[u8]>::to_vec).unwrap_or_default())
    };
    let Ok(size) = sector_size(&rows, space, &mut read);
    let extended = rows.iter().find(|r| r.count > 0 && r.extended()).map(|x| x.start * size);
    let Ok(disc) = read(DISC.0, DISC.1).map(|b| is_disc(&b));
    let next = extended.filter(|at| *at < space).map(|at| read(at, 512).unwrap_or_default());
    if missing {
        return Judged::Read(asks);
    }
    if disc {
        return Judged::Is(Verdict::No);
    }
    let mut evidence = vec!["table"];
    match next {
        Some(b) if marked(&b) => evidence.push("chain"),
        Some(_) => return Judged::Is(Verdict::No),
        None => {}
    }
    let length = rows.iter().filter(|r| r.count > 0).map(|r| (r.start + r.count) * size).max().unwrap_or(512);
    // 512 bytes of a program can look like a table by chance, and then all that is behind them would be its disk.
    let mut used = rows.iter().filter(|r| r.count > 0);
    if length > space && (used.clone().all(|r| r.start * size >= space) || used.any(|r| type_name(r.kind).is_none())) {
        return Judged::Is(Verdict::No);
    }
    let end = if length > space {
        evidence.push("cut");
        End::Claimed
    } else {
        End::Exact
    };
    Judged::Is(Verdict::Candidate(Candidate { start, length: length.min(space), end, checked: 512, part: false, evidence, variant: None }))
}
