//! Is a hit of the mark a module in bytecode (spec/hunting.md, "judge")? Its sections follow one another by their lengths, and none is there twice. What
//! cannot be another section is behind the end.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::Judged;
use pparse_sdk::look::{Look, Seen, no};
use pparse_sdk::msg::Input;

use crate::tables::{IR, PROPERTIES, R, STRING, header};
use crate::{MAGIC, MOST_PRODUCER, NEWEST};

const STEPS: usize = 7;

pub fn judge(start: u64, input: &Input) -> Judged {
    let look = Look::new(input);
    let parts: Vec<(u64, &[u8])> = look.all().collect();
    let Some((_, b)) = parts.first() else { return look.read(&[(start, MOST_PRODUCER)]) };
    let mut r = R { b, at: MAGIC.len() };
    let Some(version) = r.varint() else { return no() };
    if version > NEWEST {
        return no();
    }
    let Some(name) = b[r.at..].iter().position(|b| *b == 0) else { return no() };
    if core::str::from_utf8(&b[r.at..r.at + name]).is_err() {
        return no();
    }
    let mut at = (r.at + name + 1) as u64;
    let mut found = 0u32;
    let last = if version >= 5 { PROPERTIES } else { IR };
    let complete = |found: u32| (STRING..=IR).chain([last]).all(|id| found >> id & 1 == 1);
    let seen = |end: Option<u64>, checked, evidence| look.is(Seen { start, end: end.map(|e| start.saturating_add(e)), exact: false, checked, evidence, variant: None });
    loop {
        let from = start.saturating_add(at);
        if from >= look.to {
            return if complete(found) { seen(Some(at), at, vec!["sections"]) } else { seen(Some(at), at, vec!["sections", "cut"]) };
        }
        let rest = parts.iter().rev().find(|(place, d)| *place <= from && from < place + d.len() as u64).map_or(&[][..], |(place, d)| &d[(from - place) as usize..]);
        match header(rest, at) {
            Ok(Some(h)) if found >> h.id & 1 == 0 => {
                found |= 1 << h.id;
                let next = at.saturating_add(h.start as u64).saturating_add(h.length);
                if start.saturating_add(next) > look.to {
                    return seen(Some(next), at, vec!["sections", "cut"]);
                }
                at = next;
            }
            Ok(None) if parts.last().is_none_or(|p| p.0 != from) => {
                if parts.len() == STEPS {
                    return seen(None, at, vec!["sections"]);
                }
                let mut ask: Vec<(u64, u64)> = parts.iter().map(|(place, d)| (*place, d.len() as u64)).collect();
                ask.push((from, 4096));
                return look.read(&ask);
            }
            _ if complete(found) => return seen(Some(at), at, vec!["sections"]),
            _ if found == 0 => return no(),
            _ => return seen(None, at, vec!["sections", "damaged"]),
        }
    }
}
