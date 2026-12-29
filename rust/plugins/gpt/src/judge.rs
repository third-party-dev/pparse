//! Does a disk begin or end at a hit (spec/hunting.md, "judge")? Each of the two headers says where it is itself and where the other one is, in sectors, so both say where the disk begins and ends. How large a sector is
//! shows by the checksum of the rows, which are only right at one place.

use alloc::vec;
use pparse_digest::crc32;
use pparse_sdk::Judged;
use pparse_sdk::disk::{DISC, is_disc};
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::msg::*;

use crate::table::{Head, SECTORS};

/// Rows that are longer are not compared: a judge may not read more.
const LONGEST: u64 = 64 << 10;

pub fn judge(hit: u64, input: &Input) -> Judged {
    let span = input.span;
    let to = span.offset.saturating_add(span.length);
    let window = |id| input.windows.iter().find(|w| w.request == id).map(|w| w.data);
    let ask = |id, at: u64, n: u64| (id, Range { source: span.source, offset: at, length: n.min(to - at.min(to)) });
    let head = ask(1, hit, 512);
    let Some(b) = window(1) else { return Judged::Read(vec![head]) };
    let no = Judged::Is(Verdict::No);
    let Some(h) = Head::parse(b) else { return no };
    let first = h.here == 1 && h.other > h.rows;
    if !first && !(h.other == 1 && h.here > h.rows) || h.length() > LONGEST {
        return no;
    }
    let last = h.here.max(h.other);
    // Where the disk begins and where its rows are, if a sector is this large.
    let place = |size: u64| {
        let start = hit.checked_sub(h.here.checked_mul(size)?).filter(|s| *s >= span.offset)?;
        let rows = start.checked_add(h.rows.checked_mul(size)?)?;
        Some((start, rows, last.checked_add(1)?.checked_mul(size)?))
    };
    let places = SECTORS.map(place);
    let mut asks = vec![head];
    asks.extend(places.iter().zip(2..).filter_map(|(p, id)| p.filter(|p| p.1 < to).map(|p| ask(id, p.1, h.length()))));
    asks.extend(places.iter().zip(4..).filter_map(|(p, id)| p.filter(|p| p.0 + DISC.0 < to).map(|p| ask(id, p.0 + DISC.0, DISC.1))));
    if input.windows.len() < asks.len() {
        return Judged::Read(asks);
    }
    let right = |id| window(id).is_some_and(|b| b.len() as u64 == h.length() && crc32(b) == h.crc);
    let found = places.iter().zip(2..).find_map(|(p, id)| p.filter(|_| right(id)));
    let mut evidence = vec!["header"];
    let (start, _, length) = match found {
        Some(p) => {
            evidence.push("rows");
            p
        }
        // The rows of a disk can be cut or damaged. Without them, only the usual size of a sector is a guess that is worth it.
        None if h.right => match places[0] {
            Some(p) => {
                evidence.push(if p.1.saturating_add(h.length()) > to { "cut" } else { "damaged" });
                p
            }
            None => return Judged::Is(Verdict::Undecided("cut")),
        },
        None => return no,
    };
    if places.iter().zip(4..).any(|(p, id)| p.is_some_and(|p| p.0 == start) && window(id).is_some_and(is_disc)) {
        return no;
    }
    if !h.right {
        evidence.push("damaged");
    }
    let space = to - start;
    let whole = length <= space && h.right && found.is_some();
    if length > space && !evidence.contains(&"cut") {
        evidence.push("cut");
    }
    let end = if whole { End::Exact } else { End::Claimed };
    Judged::Is(Verdict::Candidate(Candidate { start, length: length.min(space), end, checked: (hit + 512 - start).min(length.min(space)), part: false, evidence, variant: None }))
}
