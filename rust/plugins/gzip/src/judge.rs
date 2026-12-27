//! Is a hit the header of a gzip member (spec/hunting.md, "judge")? Where the member ends is only known when it is decoded, so the end is open, and the
//! parser finds it. The three bytes of the mark are often there by chance: the first block of the data has to make sense, too.

use alloc::vec;
use pparse_sdk::Judged;
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::msg::*;

use crate::{Parse, parse_header};

/// A header with a longer name or comment is not looked at to its end. Program code can look like the beginning of one.
const NEAR: u64 = 4096;

pub fn judge(at: u64, input: &Input) -> Judged {
    let span = input.span;
    let to = span.offset.saturating_add(span.length);
    let Some(w) = input.windows.first() else { return Judged::Read(vec![(1, Range { source: span.source, offset: at, length: NEAR.min(to - at) })]) };
    let (checked, evidence) = match parse_header(w.data) {
        Parse::Bad(_) => return Judged::Is(Verdict::No),
        Parse::More if (w.data.len() as u64) < NEAR => (w.data.len(), vec!["header", "cut"]),
        Parse::More => return Judged::Is(Verdict::Undecided("long-header")),
        Parse::Ok(h) if h.header_crc_ok == Some(false) => return Judged::Is(Verdict::No),
        // RFC 1952 has numbers for the systems from 0 to 13, and 255 for others.
        Parse::Ok(_) if !matches!(w.data.get(9), Some(0..=13 | 255)) => return Judged::Is(Verdict::No),
        Parse::Ok(h) => match block(&w.data[h.len..]) {
            Some(true) => (h.len, vec!["header", "block"]),
            Some(false) => return Judged::Is(Verdict::No),
            None => (h.len, vec!["header", "cut"]),
        },
    };
    Judged::Is(Verdict::Candidate(Candidate { start: at, length: to - at, end: End::Open, checked: checked as u64, part: false, evidence, variant: None }))
}

/// If a deflate block can begin like this; `None` if too little of it is there.
fn block(d: &[u8]) -> Option<bool> {
    let first = *d.first()?;
    Some(match first >> 1 & 3 {
        // Stored: the length, and that with all bits the other way.
        0 => u16::from_le_bytes([*d.get(1)?, *d.get(2)?]) == !u16::from_le_bytes([*d.get(3)?, *d.get(4)?]),
        1 => true,
        // 257 to 286 codes for lengths and 1 to 30 for distances.
        2 => first >> 3 <= 29 && *d.get(1)? & 31 <= 29,
        _ => false,
    })
}
