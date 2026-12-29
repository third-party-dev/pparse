//! Which bytes of its records an entry was read from: its local header, its descriptor and its record in the directory (spec/fields.md).

use super::*;
use pparse_sdk::Want;
use pparse_sdk::fields::{Record, window, within};

const R_LOCAL: u64 = 1;
const R_TAIL: u64 = 2;
const R_REC: u64 = 3;
const R_DESC: u64 = 4;
const R_SCAN: u64 = 5;
/// A record with a name, extra fields and a comment that are not very long.
const RECORD: u64 = 4096;
/// The end record with a comment as long as it can be, and the locator before it.
const END: u64 = 22 + 0xFFFF + 20;

pub fn fields<'a>(asked: &'a Asked<'a>, input: &'a Input<'a>) -> Fields<'a> {
    match (asked.depth, asked.kind) {
        (0, _) => end(asked, input),
        (1, "entry") => entry(asked, input),
        _ => Fields::Unknown,
    }
}

fn tail(span: Span) -> Option<Range> {
    let n = END.min(span.length);
    within(span, span.offset + span.length - n, n)
}

/// The archive itself: its end record.
fn end<'a>(asked: &'a Asked<'a>, input: &'a Input<'a>) -> Fields<'a> {
    let Some(range) = tail(input.span) else { return Fields::Unknown };
    let Some((at, d)) = window(input, R_TAIL) else { return Fields::Ask(vec![Want::Bytes(R_TAIL, range)], vec![]) };
    let Some(i) = find_eocd(d) else { return Fields::Unknown };
    let mut r = Record::new(asked, at, d);
    r.plain("signature", i, 4);
    r.plain("disk", i + 4, 2);
    r.plain("disk of the directory", i + 6, 2);
    r.plain("entries on this disk", i + 8, 2);
    r.number("entries", "entries", i + 10, 2);
    r.plain("directory size", i + 12, 4);
    r.plain("directory offset", i + 16, 4);
    r.plain("comment length", i + 20, 2);
    r.plain("comment", i + 22, u16_at(d, i + 20).unwrap_or(0) as usize);
    Fields::Are(r.out)
}

/// The local header is found by its offset. The record in the directory is found by what stands in the middle of it and in no other one: that offset, and right
/// behind it the name. The note is where it is.
fn entry<'a>(asked: &'a Asked<'a>, input: &'a Input<'a>) -> Fields<'a> {
    let span = input.span;
    let (Some(lo), Some(name)) = (asked.int("local_offset"), asked.raw("name")) else { return Fields::Unknown };
    let local_at = span.offset.checked_add(lo).and_then(|at| within(span, at, RECORD));
    let desc = || {
        let has = asked.int("flags").unwrap_or(0) & 8 != 0;
        let at = asked.int("data_offset")?.checked_add(asked.int("compressed_size")?)?.checked_add(span.offset)?;
        within(span, at, 24).filter(|_| has)
    };
    let records = |rec: Option<Range>| {
        let l = [(R_LOCAL, local_at), (R_DESC, desc()), (R_REC, rec)];
        l.into_iter().filter_map(|(id, r)| Some(Want::Bytes(id, r?))).collect::<Vec<_>>()
    };
    if let Some(reply) = input.replies.iter().find(|r| r.id == R_SCAN) {
        let rec = if let ReplyResult::Scan(Some(at)) = reply.result { at.checked_sub(42).and_then(|at| within(span, at, RECORD)) } else { None };
        return Fields::Ask(records(rec), vec![1]);
    }
    if let Some((at, d)) = window(input, R_TAIL) {
        let place = find_eocd(d).and_then(|i| {
            let (size, off) = (u32_at(d, i + 12)?, u32_at(d, i + 16)?);
            // With zip64 the numbers are somewhere else; the directory is what lies between the entry and the end.
            let from = if off == 0xFFFF_FFFF || size == 0xFFFF_FFFF { local_at?.offset } else { (at.offset + i as u64).checked_sub(size)? };
            within(span, from, at.offset + i as u64 - from)
        });
        let Some(range) = place else { return Fields::Ask(records(None), vec![1]) };
        let mut pattern = u32::try_from(lo).unwrap_or(0xFFFF_FFFF).to_le_bytes().to_vec();
        pattern.extend_from_slice(name);
        return Fields::Ask(vec![Want::Scan(R_SCAN, pattern, range)], vec![]);
    }
    if asked.note.is_empty() {
        return match tail(span) {
            Some(r) => Fields::Ask(vec![Want::Bytes(R_TAIL, r)], vec![]),
            None => Fields::Unknown,
        };
    }
    let none = Range { source: span.source, offset: span.offset, length: 0 };
    let mut r = Record::new(asked, none, &[]);
    if let Some((at, d)) = window(input, R_LOCAL).filter(|(_, d)| d.starts_with(b"PK\x03\x04") && d.len() >= 30) {
        r = r.go_on(at, d);
        r.plain("signature", 0, 4);
        r.plain("version needed", 4, 2);
        shared(&mut r, 6);
        let (n, e) = (u16_at(d, 26).unwrap_or(0) as usize, u16_at(d, 28).unwrap_or(0) as usize);
        r.plain("name length", 26, 2);
        r.plain("extra length", 28, 2);
        r.raw("name", "name", 30, n);
        extra(&mut r, 30 + n, e, [22, 18, usize::MAX]);
    }
    if let Some((at, d)) = window(input, R_DESC) {
        r = r.go_on(at, d);
        let i = if d.starts_with(b"PK\x07\x08") { 4 } else { 0 };
        let wide = u64_at(d, i + 4) == asked.int("compressed_size") && u64_at(d, i + 12) == asked.int("uncompressed_size");
        let (size, same) = if wide { (8, true) } else { (4, u32_at(d, i + 4) == asked.int("compressed_size") && u32_at(d, i + 8) == asked.int("uncompressed_size")) };
        if same && u32_at(d, i) == asked.int("crc32") {
            r.plain("signature of the descriptor", 0, i);
            r.number("crc32", "crc32", i, 4);
            r.number("compressed size", "compressed_size", i + 4, size);
            r.number("uncompressed size", "uncompressed_size", i + 4 + size, size);
        }
    }
    if let Some((at, d)) = window(input, R_REC).filter(|(_, d)| d.starts_with(b"PK\x01\x02") && d.len() >= 46) {
        let (n, e, c) = (u16_at(d, 28).unwrap_or(0) as usize, u16_at(d, 30).unwrap_or(0) as usize, u16_at(d, 32).unwrap_or(0) as usize);
        if d.get(46..46 + n) == Some(name) {
            r = r.go_on(at, d);
            r.plain("signature in the directory", 0, 4);
            r.plain("version made by", 4, 2);
            r.plain("version needed", 6, 2);
            shared(&mut r, 8);
            r.plain("name length", 28, 2);
            r.plain("extra length", 30, 2);
            r.plain("comment length", 32, 2);
            r.plain("disk", 34, 2);
            r.plain("internal attributes", 36, 2);
            r.plain("external attributes", 38, 4);
            r.number("local offset", "local_offset", 42, 4);
            r.raw("name", "name", 46, n);
            extra(&mut r, 46 + n, e, [24, 20, 42]);
            r.plain("comment", 46 + n + e, c);
        }
    }
    if r.out.is_empty() { Fields::Unknown } else { Fields::Are(r.out) }
}

/// What both records have in the same order, from the flags on.
fn shared<'a>(r: &mut Record<'_, 'a>, at: usize) {
    r.number("flags", "flags", at, 2);
    r.number("method", "method", at + 2, 2);
    r.number("time", "mod_time", at + 4, 2);
    r.number("date", "mod_date", at + 6, 2);
    r.number("crc32", "crc32", at + 8, 4);
    r.number("compressed size", "compressed_size", at + 12, 4);
    r.number("uncompressed size", "uncompressed_size", at + 16, 4);
}

/// The extra fields. The one of zip64 has the numbers that are all ones in the record, in this order; `places` says where they are there.
fn extra<'a>(r: &mut Record<'_, 'a>, from: usize, len: usize, places: [usize; 3]) {
    let mut at = from;
    while at + 4 <= from + len {
        let (Some(id), Some(n)) = (u16_at(r.data, at), u16_at(r.data, at + 2)) else { return };
        let n = n as usize;
        if at + 4 + n > from + len {
            break;
        }
        if id == 1 {
            r.plain("zip64 extra field", at, 4);
            let mut o = at + 4;
            for (key, name, place) in [("uncompressed_size", "uncompressed size", places[0]), ("compressed_size", "compressed size", places[1]), ("local_offset", "local offset", places[2])] {
                if place != usize::MAX && u32_at(r.data, place) == Some(0xFFFF_FFFF) && o + 8 <= at + 4 + n {
                    r.number(name, key, o, 8);
                    o += 8;
                }
            }
        } else {
            r.plain("extra field", at, 4 + n);
        }
        at += 4 + n;
    }
}
