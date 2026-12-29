//! Which bytes of its header an entry was read from (spec/fields.md).

use super::*;
use pparse_sdk::fields::{Record, window, within};

pub fn fields<'a>(asked: &'a Asked<'a>, input: &'a Input<'a>) -> Fields<'a> {
    let (1, "entry", Some(at)) = (asked.depth, asked.kind, asked.int("header_offset")) else { return Fields::Unknown };
    let Some(range) = within(input.span, at, LONGEST) else { return Fields::Unknown };
    let Some((_, b)) = window(input, 1) else { return Fields::read(range, vec![]) };
    let Some(h) = Head::parse(b) else { return Fields::Unknown };
    let from = h.kind.length();
    let size = h.data() + if h.file_type() == SYMLINK { h.size.min(MAX_LINK) } else { 0 };
    // The header says how much there is to read.
    let Some(whole) = within(input.span, at, size) else { return Fields::Unknown };
    // What was read can go on into the next member.
    let Some(b) = b.get(..whole.length as usize) else { return Fields::read(whole, vec![]) };
    let mut r = Record::new(asked, whole, b);
    r.put("magic", 0, h.kind.mark().len(), asked.path("format"));
    for (key, at, n) in h.kind.fields() {
        let same = h.kind.number(&b[*at..*at + *n]).and_then(|n| asked.same(key, n));
        // The kind of file and the permissions are one number.
        r.put(key, *at, *n, if *key == "mode" { asked.path("mode") } else { same });
    }
    let name = until_zero(&b[from as usize..(from + h.name) as usize]).len();
    r.raw("name", "name", from as usize, name);
    if h.file_type() == SYMLINK {
        let from = h.data() as usize;
        r.raw("linkname", "linkname", from, b.get(from..).map_or(0, |b| until_zero(b).len()));
    }
    Fields::Are(r.out)
}
