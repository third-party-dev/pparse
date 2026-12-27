//! Does a message of this schema begin at a hit (spec/hunting.md, "judge")? The fields of the root message follow one another. The first thing that cannot
//! be the next one is behind the end: a field that the message does not have, one of another type, or one that is there already and may be there once. So of
//! two models in a row each has its own end. Nothing marks the end, so it is a claim.

use alloc::vec;
use alloc::vec::Vec;
use pparse_protodesc::{Field, Type};
use pparse_protodesc::wire::{EGROUP, LEN, SGROUP, VARINT, Varint, varint};
use pparse_sdk::Judged;
use pparse_sdk::look::{Look, Seen, no};
use pparse_sdk::msg::Input;

use crate::{Protobuf, is_onnx, size_of};

/// What is read: from the start, and then where the walk is. Large fields are passed over.
const PIECES: [u64; 7] = [4 << 10, 4 << 10, 8 << 10, 8 << 10, 8 << 10, 16 << 10, 32 << 10];
/// So much of a field has to be there to say if it fits.
const ENOUGH: u64 = 512;
/// Fields that have to be right, and how many of them there have to be for each that the schema doesn't have: a later version of the format can have more.
const LEAST: u64 = 5;
const OTHERS: u64 = 8;
const DEEP: u32 = 8;
const FIELDS: u64 = 4096;
const GRAPH: u32 = 7;
const OPSETS: u32 = 8;

fn right_wire(f: &Field, wire: u8) -> bool {
    wire == f.kind.wire() || wire == LEN && f.repeated && f.kind.packs()
}

enum Next {
    /// The number of a field, and all bytes of it.
    Field(u32, u64),
    /// It goes on behind the space.
    Cut(u32),
    End,
    More,
}

/// Fields that the schema has, at any depth, and that are right, and those that it doesn't have.
#[derive(Default, Clone, Copy)]
struct Tally {
    known: u64,
    others: u64,
}

fn is_text(b: &[u8], whole: bool) -> bool {
    let right = match core::str::from_utf8(b) {
        Ok(_) => true,
        Err(e) => !whole && e.error_len().is_none(),
    };
    right && b.iter().all(|c| *c >= 32 && *c != 127 || matches!(c, 9 | 10 | 13 | 27))
}

impl Protobuf {
    /// Count what is in a value of `f`. It is false if anything in it can't be. If it is not `whole`, more would follow behind `b`.
    fn count(&self, f: &Field, b: &[u8], whole: bool, depth: u32, n: &mut Tally) -> bool {
        n.known += 1;
        let Some(m) = f.message.filter(|_| f.kind == Type::Message) else {
            return f.kind != Type::String || is_text(b, whole);
        };
        if depth == 0 {
            return true;
        }
        let mut at = 0;
        while at < b.len() && n.known + n.others < FIELDS {
            let (tag, used) = match varint(&b[at..]) {
                Varint::Is(v, used) => (v, used),
                Varint::More => return !whole,
                Varint::Bad => return false,
            };
            let (Ok(number), wire) = (u32::try_from(tag >> 3), (tag & 7) as u8) else { return false };
            let inner = self.schema.messages[m].field(number);
            if number == 0 || inner.is_some_and(|f| !right_wire(f, wire)) {
                return false;
            }
            at += used;
            let mut length = match (size_of(wire), wire) {
                (Some(n), _) => n,
                (_, VARINT | LEN) => match varint(&b[at..]) {
                    Varint::Is(v, used) => {
                        at += used;
                        if wire == LEN { v } else { 0 }
                    }
                    Varint::More => return !whole,
                    Varint::Bad => return false,
                },
                _ => return false,
            };
            let left = (b.len() - at) as u64;
            let all = length <= left;
            if !all && whole {
                return false;
            }
            length = length.min(left);
            let body = &b[at..at + length as usize];
            match inner {
                Some(f) if wire == LEN && !self.count(f, body, all, depth - 1, n) => return false,
                Some(_) if wire == LEN => {}
                Some(_) => n.known += 1,
                None => n.others += 1,
            }
            at += length as usize;
        }
        true
    }

    /// The field at the start of `b`, of which `there` bytes are in the space.
    fn next_field(&self, b: &[u8], there: u64, seen: &[u32], n: &mut Tally) -> Next {
        // What is there of a field's head goes up to the end of the space: it is cut.
        let more = |got: usize, number| if got as u64 >= there { Next::Cut(number) } else { Next::More };
        if there == 0 {
            return Next::End;
        }
        let Some(root) = self.schema.root.map(|r| &self.schema.messages[r]) else { return Next::End };
        let (tag, used) = match varint(b) {
            Varint::Is(v, used) => (v, used),
            Varint::More if b.len() < 10 => return more(b.len(), 0),
            _ => return Next::End,
        };
        let (Ok(number), wire) = (u32::try_from(tag >> 3), (tag & 7) as u8) else { return Next::End };
        let Some(f) = root.field(number).filter(|_| !matches!(wire, SGROUP | EGROUP)) else { return Next::End };
        if !right_wire(f, wire) || (!f.repeated && seen.contains(&number)) {
            return Next::End;
        }
        if let Some(size) = size_of(wire) {
            n.known += 1;
            return if used as u64 + size <= there { Next::Field(number, used as u64 + size) } else { Next::Cut(number) };
        }
        let (length, long) = match varint(&b[used..]) {
            Varint::Is(v, long) => (v, long),
            Varint::More if b.len() - used < 10 => return more(b.len(), number),
            _ => return Next::End,
        };
        let head = (used + long) as u64;
        if wire == VARINT {
            n.known += 1;
            return Next::Field(number, head);
        }
        let body = &b[used + long..];
        let inside = &body[..body.len().min(usize::try_from(length).unwrap_or(usize::MAX))];
        let left = there - head;
        if (inside.len() as u64) < length.min(ENOUGH).min(left) {
            return Next::More;
        }
        let mut more = *n;
        if !self.count(f, inside, inside.len() as u64 == length, DEEP, &mut more) {
            return Next::End;
        }
        *n = more;
        if length > left { Next::Cut(number) } else { Next::Field(number, head + length) }
    }

    pub(crate) fn judged(&self, start: u64, input: &Input) -> Judged {
        let look = Look::new(input);
        let parts: Vec<(u64, &[u8])> = look.all().collect();
        if parts.is_empty() {
            return look.read(&[(start, PIECES[0])]);
        }
        let (mut at, mut seen, mut n) = (start, Vec::new(), Tally::default());
        // Up to where it was read. The rest of a long field is only proven by the field behind it.
        let mut read = start;
        let (cut, open) = loop {
            let rest = parts.iter().rev().find(|(from, d)| *from <= at && at < from + d.len() as u64).map_or(&[][..], |(from, d)| &d[(at - from) as usize..]);
            match self.next_field(rest, look.to - at, &seen, &mut n) {
                Next::Field(number, length) => {
                    read = at + length.min(rest.len() as u64);
                    at += length;
                    if !seen.contains(&number) {
                        seen.push(number);
                    }
                }
                Next::Cut(number) => {
                    read = at + (rest.len() as u64).min(PIECES[0]);
                    at = look.to;
                    seen.push(number);
                    break (true, false);
                }
                Next::End => break (false, false),
                Next::More if parts.len() < PIECES.len() && parts.last().is_none_or(|p| p.0 != at) => {
                    let mut ask: Vec<(u64, u64)> = parts.iter().map(|(from, d)| (*from, d.len() as u64)).collect();
                    ask.push((at, PIECES[parts.len()]));
                    return look.read(&ask);
                }
                Next::More => break (false, true),
            }
        };
        let onnx = is_onnx(&self.schema) && !(seen.contains(&GRAPH) && (cut || open || seen.contains(&OPSETS)));
        if n.known < LEAST || n.others * OTHERS > n.known || onnx {
            return no();
        }
        look.is(Seen { start, end: (!open).then_some(at), exact: false, checked: read - start, evidence: if cut { vec!["fields", "cut"] } else { vec!["fields"] }, variant: None })
    }
}
