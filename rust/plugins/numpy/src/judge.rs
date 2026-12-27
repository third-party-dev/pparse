//! Is a hit of the magic an array (spec/hunting.md, "judge")? The header says how long it is.

use alloc::string::String;
use alloc::vec;
use pparse_sdk::Judged;
use pparse_sdk::look::{Look, Seen, no, part};
use pparse_sdk::msg::Input;

use crate::literal::{MAX, elements, header};
use crate::{PREFIX, layout};

/// Real headers have 118 bytes, and more only for types with many fields.
const NEAR: u64 = 64 << 10;
const FIRST: &str = "{'descr': ";

pub fn judge(start: u64, input: &Input) -> Judged {
    let look = Look::new(input);
    let Some(b) = look.at(0) else { return look.read(&[(start, PREFIX)]) };
    let Some([major, minor, l0, l1, l2, l3]) = part(b, 6) else { return no() };
    let (from, length) = match (major, minor) {
        (1, 0) => (10, u64::from(u16::from_le_bytes([l0, l1]))),
        (2 | 3, 0) => (12, u64::from(u32::from_le_bytes([l0, l1, l2, l3]))),
        _ => return no(),
    };
    // `{'descr': ` is there in all of them.
    let Some(h) = look.at(1) else { return look.read(&[(start, PREFIX), (start + from, length.min(NEAR))]) };
    if !h.starts_with(&b"{'"[..h.len().min(2)]) || h.is_empty() {
        return no();
    }
    let seen = |end, checked, evidence| look.is(Seen { start, end, exact: false, checked, evidence, variant: None });
    if (h.len() as u64) < length {
        return seen(None, from + h.len() as u64, if length > NEAR { vec!["header"] } else { vec!["header", "cut"] });
    }
    // Before version 3 it is Latin-1, and the names of types and numbers are ASCII in both.
    let text = if major < 3 { h.iter().map(|b| *b as char).collect::<String>() } else { String::from_utf8_lossy(h).into_owned() };
    let Some(h) = header(&text, major < 3).filter(|_| text.ends_with('\n')) else {
        // Cut in its header, with something else behind it: the mark and this can't be chance.
        return if text.starts_with(FIRST) { seen(None, from + FIRST.len() as u64, vec!["header", "damaged"]) } else { no() };
    };
    let Some(l) = layout(&h.descr) else { return no() };
    // Objects are a pickle, whose end the parser finds.
    let end = match l.size.filter(|_| !l.objects) {
        None => None,
        Some(size) => match elements(&h.shape).and_then(|n| n.checked_mul(size)).filter(|n| *n <= MAX) {
            Some(n) => (start + from + length).checked_add(n),
            None => return no(),
        },
    };
    // The pickle of objects says where it ends, if there is one. Of a type that is not known, nobody can say how large it is.
    let pickled = match look.at(2) {
        Some(b) => l.objects && b == [0x80],
        None if l.objects => return look.read(&[(start, PREFIX), (start + from, length.min(NEAR)), (start + from + length, 1)]),
        None => false,
    };
    seen(end, from + length, if end.is_none() && !pickled { vec!["header", "no-end"] } else { vec!["header"] })
}
