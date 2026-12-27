//! Which bytes of its header and trailer a member was read from (spec/fields.md).

use super::*;
use pparse_sdk::Want;
use pparse_sdk::fields::{Record, window, within};

const R_HEAD: u64 = 1;
const R_TAIL: u64 = 2;

pub fn fields<'a>(asked: &'a Asked<'a>, input: &'a Input<'a>) -> Fields<'a> {
    let (1, "stream", Some(member)) = (asked.depth, asked.kind, asked.span) else { return Fields::Unknown };
    // A name or a comment can be long: the second time, all that one request may have is read.
    let whole = asked.get("crc32").is_some() && member.length >= 18;
    let ask = |most, note| {
        let head = within(input.span, member.offset, member.length.min(most)).map(|r| Want::Bytes(R_HEAD, r));
        let tail = within(input.span, member.offset + member.length.max(8) - 8, 8).filter(|_| whole).map(|r| Want::Bytes(R_TAIL, r));
        Fields::Ask(head.into_iter().chain(tail).collect(), note)
    };
    let Some((at, d)) = window(input, R_HEAD) else { return if asked.note.is_empty() { ask(HEADER_WINDOW, vec![0]) } else { Fields::Unknown } };
    let h = match parse_header(d) {
        Parse::Ok(h) => h,
        Parse::More if asked.note == [0] && member.length > HEADER_WINDOW => return ask(MAX_HEADER - HEADER_WINDOW - 16, vec![1]),
        _ => return Fields::Unknown,
    };
    let mut r = Record::new(asked, at, d);
    r.plain("magic", 0, 2);
    r.plain("method", 2, 1);
    r.number("flags", "flags", 3, 1);
    r.number("mtime", "mtime", 4, 4);
    r.number("xfl", "xfl", 8, 1);
    r.number("os", "os", 9, 1);
    if let Some((a, b)) = h.extra {
        r.plain("extra length", a - 2, 2);
        r.raw("extra", "extra", a, b - a);
    }
    for (key, place) in [("name", h.name), ("comment", h.comment)] {
        if let Some((a, b)) = place {
            r.raw(key, key, a, b - a);
        }
    }
    if h.header_crc_ok.is_some() {
        r.put("header crc", h.len - 2, 2, asked.path("header_crc_ok"));
    }
    if let Some((at, d)) = window(input, R_TAIL) {
        r = r.go_on(at, d);
        r.number("crc32", "crc32", 0, 4);
        r.number("isize", "isize", 4, 4);
    }
    Fields::Are(r.out)
}
