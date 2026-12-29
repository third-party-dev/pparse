//! Is a hit of a tag part of an archive, and where does that begin and end (spec/hunting.md, "judge")? Everything is arithmetic over fields that the
//! file claims, so nothing is believed before the bytes it leads to agree.
//!
//! * `end`, the end record: the directory lies before it, and its size and offset give the start. The end is exact, but claimed if there
//!   is a comment: nothing says that its length is right, and in a cut archive that is a number from foreign bytes.
//! * `local`, the header of a member: its sizes, before the data or behind it, lead to the next one. That is a part, which the hunt puts together with those that it touches.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::Judged;
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::zip::{u16_at, u32_at, u64_at};

const RECORD: u64 = 22;
/// The zip64 record and its locator, which come before the end record.
const Z64: u64 = 56 + 20;
const HEADER: u64 = 30;
const CENTRAL: u64 = 46;
const MAX32: u64 = u32::MAX as u64;

// Request ids.
const R_END: u64 = 1;
const R_DIR: u64 = 2;
const R_FIRST: u64 = 3;
const R_HEAD: u64 = 4;
const R_NAME: u64 = 5;
const R_NEXT: u64 = 6;
const R_DATA: u64 = 7;

/// How much of the data of a member is looked through for its end: at first, and then.
const NEAR: u64 = 8 << 10;
const FAR: u64 = 120 << 10;

struct Space<'a, 'b> {
    input: &'b Input<'a>,
    source: u64,
    from: u64,
    to: u64,
}

impl<'a> Space<'a, '_> {
    /// As much of a range as is there.
    fn read(&self, id: u64, from: u64, length: u64) -> (u64, Range) {
        let from = from.clamp(self.from, self.to);
        (id, Range { source: self.source, offset: from, length: length.min(self.to - from) })
    }

    fn window(&self, id: u64) -> Option<(u64, &'a [u8])> {
        self.input.windows.iter().find(|w| w.request == id).map(|w| (w.range.offset, w.data))
    }
}

fn is(b: &[u8], at: usize, signature: &[u8; 4]) -> bool {
    b.get(at..).is_some_and(|b| b.starts_with(signature))
}

fn no() -> Judged {
    Judged::Is(Verdict::No)
}

fn undecided(why: &'static str) -> Judged {
    Judged::Is(Verdict::Undecided(why))
}

pub fn judge(tag: &str, at: u64, input: &Input) -> Judged {
    let span = input.span;
    let s = Space { input, source: span.source, from: span.offset, to: span.offset.saturating_add(span.length) };
    match tag {
        "end" => end(&s, at),
        "local" => local(&s, at),
        _ => undecided("unavailable"),
    }
}

/// What the end records say: where the directory ends, its size, the offset that it says it has, how many members, and if that is from zip64.
struct Records {
    directory_end: u64,
    size: u64,
    offset: u64,
    members: u64,
    wide: bool,
}

/// From the bytes that begin at `from` and have the end record at `at`.
fn records(b: &[u8], from: u64, at: u64) -> Option<Records> {
    let i = (at - from) as usize;
    let f = |n| u16_at(b, i + n);
    let (disk, first_disk, here, members) = (f(4)?, f(6)?, f(8)?, f(10)?);
    if i >= 20 && is(b, i - 20, b"PK\x06\x07") {
        // As written by everybody: the zip64 record is right before its locator.
        let r = i.checked_sub(Z64 as usize)?;
        let q = |n| u64_at(b, r + n);
        let good = is(b, r, b"PK\x06\x06") && u32_at(b, r + 16)? == 0 && u32_at(b, r + 20)? == 0 && q(24)? == q(32)?
            // The fields of the end record say the same or refer to this one. If not, its bytes are cut and those of something else.
            && (members == 0xffff || members == q(32)?)
            && [(12, 40), (16, 48)].iter().all(|(old, new)| u32_at(b, i + old).is_some_and(|n| n == MAX32 || Some(n) == q(*new)));
        return good.then_some(Records { directory_end: at - Z64, size: q(40)?, offset: q(48)?, members: q(32)?, wide: true });
    }
    let good = disk == 0 && first_disk == 0 && here == members;
    good.then_some(Records { directory_end: at, size: u32_at(b, i + 12)?, offset: u32_at(b, i + 16)?, members, wide: false })
}

fn end(s: &Space, at: u64) -> Judged {
    let Some((from, b)) = s.window(R_END) else {
        // The bytes of the record are asked for again in each step, as nothing else is kept.
        return Judged::Read(vec![around(s, at)]);
    };
    if ((at - from) + RECORD) as usize > b.len() {
        return undecided("cut");
    }
    let i = (at - from) as usize;
    // The zip64 records are before the space, or some of them are.
    let wide = [8, 10].iter().any(|n| u16_at(b, i + n) == Some(0xffff)) || [12, 16].iter().any(|n| u32_at(b, i + n) == Some(MAX32));
    if i < Z64 as usize && from == s.from && (wide || i >= 20 && is(b, i - 20, b"PK\x06\x07")) {
        return undecided("start-missing");
    }
    let Some(r) = records(b, from, at) else { return no() };
    let comment = u16_at(b, i + 20).unwrap_or(0);
    let whole = at + RECORD + comment;
    let to = whole.min(s.to);
    let ends = if comment == 0 { End::Exact } else { End::Claimed };
    let variant = r.wide.then_some("zip64");
    let candidate = |start: u64, part, mut evidence: Vec<&'static str>| {
        evidence.insert(0, "end-record");
        if whole > s.to {
            evidence.push("cut");
        }
        let checked = if ends == End::Exact { to - start } else { at + RECORD - start };
        Judged::Is(Verdict::Candidate(Candidate { start, length: to - start, end: ends, checked, part, evidence, variant }))
    };
    if r.members == 0 {
        return if r.size == 0 && r.offset == 0 { candidate(r.directory_end, false, vec!["empty"]) } else { no() };
    }
    if r.members.checked_mul(CENTRAL).is_none_or(|n| n > r.size) {
        return no();
    }
    // The directory has to be there. That is what tells an end record from four bytes that look like one.
    let Some(directory) = r.directory_end.checked_sub(r.size) else { return no() };
    if directory < s.from {
        // Its first bytes that are there are in the middle of a record, so there is only the end record to go by.
        return Judged::Is(Verdict::Undecided("start-missing"));
    }
    let Some((_, d)) = s.window(R_DIR) else {
        return Judged::Read(vec![around(s, at), s.read(R_DIR, directory, CENTRAL)]);
    };
    if !is(d, 0, b"PK\x01\x02") {
        return no();
    }
    let part = |why| candidate(directory, true, vec!["directory", why]);
    let Some(start) = directory.checked_sub(r.offset).filter(|n| *n >= s.from) else { return part("start-missing") };
    // The offset of the first member in the directory, from the start.
    let member = match u32_at(d, 42) {
        Some(n) if n < MAX32 => start.saturating_add(n),
        _ => start,
    };
    if member >= directory {
        return part("start-wrong");
    }
    let Some((_, m)) = s.window(R_FIRST) else {
        return Judged::Read(vec![around(s, at), s.read(R_DIR, directory, CENTRAL), s.read(R_FIRST, member, 4)]);
    };
    if is(m, 0, b"PK\x03\x04") { candidate(start, false, vec!["directory", "member"]) } else { part("start-wrong") }
}

fn around(s: &Space, at: u64) -> (u64, Range) {
    let from = at.saturating_sub(Z64).max(s.from);
    s.read(R_END, from, at - from + RECORD)
}

fn local(s: &Space, at: u64) -> Judged {
    let head = s.read(R_HEAD, at, HEADER);
    let Some((_, h)) = s.window(R_HEAD) else { return Judged::Read(vec![head]) };
    let f = |n| u16_at(h, n).unwrap_or(0);
    let (Some(packed), Some(size)) = (u32_at(h, 18), u32_at(h, 22)) else { return undecided("cut") };
    if h.len() < HEADER as usize {
        return undecided("cut");
    }
    let (flags, method, name, extra) = (f(6), f(8), f(26), f(28));
    // Methods that PKWARE gives a number, and the one of WinZip for encrypted data.
    if !matches!(method, 0..=10 | 12 | 14 | 16 | 18..=20 | 93..=99) || name == 0 {
        return no();
    }
    let data = at + HEADER + name + extra;
    let part = |ends, length: u64, checked: u64, evidence| Judged::Is(Verdict::Candidate(Candidate { start: at, length, end: ends, checked, part: true, evidence, variant: None }));
    let rest = s.to - at;
    let named = s.read(R_NAME, at + HEADER, name + extra);
    let Some((_, n)) = s.window(R_NAME) else { return Judged::Read(vec![head, named]) };
    if n[..n.len().min(name as usize)].iter().any(|c| *c < 32) {
        return no();
    }
    if data > s.to {
        return part(End::Open, rest, rest, vec!["header", "cut"]);
    }
    let packed = if packed == MAX32 { zip64_size(&n[name as usize..], size == MAX32) } else { Some(packed) };
    // Written as a stream: the sizes come behind the data.
    let late = flags & 8 != 0;
    let Some(packed) = packed.filter(|n| *n > 0 || !late) else {
        let here = s.window(R_DATA);
        if let Some(end) = here.and_then(|(_, b)| behind(b)) {
            let length = data + end - at;
            return part(End::Exact, length, length, vec!["header", "size-later", "next"]);
        }
        let read = here.map_or(0, |(_, b)| b.len() as u64);
        let more = if read == 0 { NEAR } else { FAR };
        return if read < more && data + read < s.to {
            Judged::Read(vec![head, named, s.read(R_DATA, data, more)])
        } else {
            part(End::Open, rest, data - at, vec!["header", "size-later"])
        };
    };
    let Some(next) = data.checked_add(packed).filter(|n| *n <= s.to) else { return part(End::Claimed, rest, rest, vec!["header", "cut"]) };
    let Some((_, b)) = s.window(R_NEXT) else {
        return Judged::Read(vec![head, named, s.read(R_NEXT, next, 28)]);
    };
    // Behind the data of a stream there can be a descriptor, with or without a signature, with sizes of 4 or 8 bytes.
    let skips: &[usize] = if late { &[0, 12, 16, 20, 24] } else { &[0] };
    let goes_on = |n: &&usize| is(b, **n, b"PK\x03\x04") || is(b, **n, b"PK\x01\x02");
    match skips.iter().find(goes_on) {
        Some(n) => {
            let length = next + *n as u64 - at;
            part(End::Exact, length, length, vec!["header", "next"])
        }
        None if b.is_empty() => part(End::Claimed, rest, rest, vec!["header"]),
        None => part(End::Claimed, next - at, data - at, vec!["header"]),
    }
}

/// Where a member ends whose sizes are behind its data: at the header of the next one, if the packed size before that is how far it is.
fn behind(b: &[u8]) -> Option<u64> {
    let next = |p: &usize| b[*p] == b'P' && (is(b, *p, b"PK\x03\x04") || is(b, *p, b"PK\x01\x02"));
    let sized = |p: usize| {
        // The sizes have 4 or 8 bytes each, after the checksum and perhaps a signature.
        [(12, 8), (20, 16)].into_iter().any(|(length, back)| {
            let Some(from) = p.checked_sub(length) else { return false };
            let packed = if length == 12 { u32_at(b, p - back) } else { u64_at(b, p - back) };
            packed == Some(from as u64) || from >= 4 && is(b, from - 4, b"PK\x07\x08") && packed == Some(from as u64 - 4)
        })
    };
    (0..b.len()).filter(next).find(|p| sized(*p)).map(|p| p as u64)
}

/// The packed size from the zip64 field of a member.
fn zip64_size(mut extra: &[u8], both: bool) -> Option<u64> {
    loop {
        let (id, length) = (u16_at(extra, 0)?, u16_at(extra, 2)? as usize);
        if id == 1 {
            return u64_at(extra, if both { 12 } else { 4 }).filter(|_| length >= if both { 16 } else { 8 });
        }
        extra = extra.get(4 + length..)?;
    }
}
