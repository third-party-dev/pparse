//! Which program has its header at a hit (spec/hunting.md, "judge")? The file begins with `MZ`, and 60 bytes behind that is where the header is. It ends
//! behind the last section or the signatures, whichever is later.

use alloc::vec;
use pparse_sdk::Judged;
use pparse_sdk::look::{Look, Seen, no, part, u32_le};
use pparse_sdk::msg::Input;

/// The program for DOS that is before the header is short.
const BEFORE: u64 = 4096;
const BEHIND: u64 = 8192;

pub fn judge(hit: u64, input: &Input) -> Judged {
    let look = Look::new(input);
    let from = hit.saturating_sub(BEFORE).max(input.span.offset);
    // Together, since the header can be inside of the 64 bytes.
    let Some(b) = look.at(0) else { return look.read(&[(from, hit - from + BEHIND)]) };
    let at = (hit - from) as usize;
    let start = b[..at].windows(2).enumerate().rev().find(|(i, w)| *w == b"MZ" && u32_le(b, i + 60) == Some((at - i) as u32)).map(|(i, _)| i);
    let Some(start) = start else { return no() };
    let h = &b[at..];
    let start = from + start as u64;
    let place = hit - start;
    let word = |at| part(h, at).map(|b| u64::from(u16::from_le_bytes(b)));
    let long = |at| u32_le(h, at).map(u64::from);
    let seen = |end: Option<u64>, checked, evidence| look.is(Seen { start, end: end.map(|e| start.saturating_add(e)), exact: false, checked: place + checked, evidence, variant: None });
    let (Some(sections), Some(size), Some(headers)) = (word(6), word(20), long(84)) else { return seen(None, h.len() as u64, vec!["header", "cut"]) };
    let table = 24 + size as usize;
    // Bytes of a segment, and where they are, for each section.
    let mut end = headers;
    for i in 0..sections as usize {
        let (Some(size), Some(at)) = (long(table + 40 * i + 16), long(table + 40 * i + 20)) else {
            return if (h.len() as u64) < BEHIND { seen(None, h.len() as u64, vec!["header", "cut"]) } else { seen(None, 24, vec!["header"]) };
        };
        if size > 0 {
            end = end.max(at + size);
        }
    }
    // The signatures are the only directory with a place in the file.
    let directory = match word(24) {
        Some(0x10b) => 24 + 96 + 4 * 8,
        _ => 24 + 112 + 4 * 8,
    };
    if directory + 8 <= table {
        if let (Some(at @ 1..), Some(size)) = (long(directory), long(directory + 4)) {
            end = end.max(at + size);
        }
    }
    let checked = table as u64 + 40 * sections;
    if end <= place + 24 { seen(None, checked, vec!["header"]) } else { seen(Some(end), checked, vec!["header", "sections"]) }
}
