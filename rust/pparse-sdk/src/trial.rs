//! For tests of plugins: a judge step over bytes in memory, with the rules of a host (spec/hunting.md, "judge").

use crate::context::{Context, Plugin};
use alloc::string::String;
use alloc::vec::Vec;
use pparse_cbor::{Limits, Value, encode_value};
use pparse_digest::sha256;
use pparse_msg::hunt::{End, Verdict};
use pparse_msg::{Budget, EndState, Fixed, Input, NodeRef, Output, Range, Request, SourceEnd, Status, Window};

/// A fixture and its plain name. Programs are committed encoded, as FILENAME.KEY.xor, so that virus scanners don't stop at them and nobody runs
/// them by accident; tools/xor_fixtures.py makes them. KEY is lowercase hexadecimal; its first byte is for the first byte of the file, and it repeats.
pub fn plain(name: &str, mut data: Vec<u8>) -> (String, Vec<u8>) {
    let Some(rest) = name.strip_suffix(".xor") else {
        return (name.into(), data);
    };
    let (plain, key) = rest.rsplit_once('.').expect("FILENAME.KEY.xor");
    assert!(!plain.is_empty() && key.len() % 2 == 0 && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{name}: a key is lowercase hexadecimal");
    let key: Vec<u8> = (0..key.len() / 2).map(|i| u8::from_str_radix(&key[2 * i..2 * i + 2], 16).unwrap()).collect();
    assert!(key.iter().any(|b| *b != 0), "{name}: a key that is only zeros");
    data.iter_mut().zip(key.iter().cycle()).for_each(|(b, k)| *b ^= k);
    (plain.into(), data)
}

fn encoded(v: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    encode_value(&mut out, v);
    out
}

/// The verdict of `P` on a hit in `data[space.0..space.1]`, encoded, or what it did wrong.
pub fn judge<P: Plugin>(data: &[u8], space: (u64, u64), fixed: &Value, tag: &str, offset: u64) -> Result<Vec<u8>, &'static str> {
    let mut cx = Context::<P>::new();
    let span = Range { source: 1, offset: space.0, length: space.1 - space.0 };
    let digest = sha256(&encoded(fixed));
    let state = Value::List(alloc::vec![Value::Text("judge"), Value::Text(tag), Value::Int(offset.into())]);
    let mut windows: Vec<(u64, Range)> = Vec::new();
    let mut asked = 0;
    for step in 0..8 {
        let input = Input {
            node: NodeRef { id: 1, generation: 0 },
            span,
            fixed: if step == 0 { Fixed::Full { digest: &digest, value: fixed.clone() } } else { Fixed::Digest(&digest) },
            state: state.clone(),
            live: false,
            save: false,
            windows: windows.iter().map(|(id, r)| Window { request: *id, range: *r, data: &data[r.offset as usize..(r.offset + r.length) as usize] }).collect(),
            replies: Vec::new(),
            ends: alloc::vec![SourceEnd { source: 1, end: EndState::Final(space.1) }],
            budget: Budget { substeps: u64::MAX, ops: 1 << 20, bytes: 1 << 24 },
            inputs: Vec::new(),
        };
        let mut bytes = Vec::new();
        input.encode(&mut bytes);
        let at = cx.alloc(bytes.len() as u32);
        cx.input_mut(at, bytes.len() as u32).ok_or("no memory")?.copy_from_slice(&bytes);
        let said = cx.step(at, bytes.len() as u32);
        let reply = cx.arena().slice((said >> 32) as u32, said as u32).ok_or("no output")?;
        let out = Output::decode(reply, &Limits::DEFAULT).map_err(|_| "the output cannot be read")?;
        if out.live || !out.ops.is_empty() {
            return Err("live or ops");
        }
        match out.status {
            Status::Done(_) => {
                let said = encoded(&out.state);
                return match Verdict::decode(&said, &Limits::DEFAULT).map_err(|_| "no verdict")? {
                    Verdict::Candidate(c) if c.length == 0 || c.start < space.0 || c.start.checked_add(c.length).is_none_or(|e| e > space.1) => Err("a candidate outside the space"),
                    _ => Ok(said),
                };
            }
            Status::Wait => {}
            _ => return Err("neither done nor waiting"),
        }
        windows.clear();
        for r in &out.requests {
            let Request::Bytes { id, ranges } = r else { return Err("another request than bytes") };
            for r in ranges {
                if r.source != 1 || r.offset < space.0 || r.offset.checked_add(r.length).is_none_or(|e| e > space.1) {
                    return Err("a read outside the space");
                }
                asked += r.length;
                windows.push((*id, *r));
            }
        }
        if asked > 256 << 10 {
            return Err("too many bytes");
        }
    }
    Err("too many steps")
}

/// The tags of `P` with their places, and as a host does it, those of its magic if it has none.
fn tags<P: Plugin>() -> Vec<(String, u64)> {
    let i = P::manifest().identification;
    match i.tags {
        Some(tags) => tags.iter().map(|t| (t.name.into(), t.at.unwrap_or(0))).collect(),
        None => i.magic.iter().enumerate().map(|(n, m)| (alloc::format!("magic-{n}"), m.0)).collect(),
    }
}

/// A candidate, without what it borrows. `start` counts from where the file was put.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub start: i64,
    pub length: u64,
    pub end: End,
    pub checked: u64,
    /// With a space between them.
    pub evidence: String,
    pub variant: Option<String>,
}

const FRONT: usize = 1003;

/// Buried so that the first byte of a file is at a multiple of 8, for a judge that asks for it.
const FRONT_ALIGNED: usize = 1000;

/// A plugin that gets the fixed state of a profile, with the tags of that profile and their places.
pub struct With<'a> {
    pub fixed: Value<'a>,
    pub tags: Vec<(&'a str, u64)>,
}

/// What `P` says to a hit at `place` of `whole`, which lies between other bytes, `behind` of them behind it.
pub fn buried<P: Plugin>(whole: &[u8], tag: &str, place: usize, behind: usize) -> Option<Found> {
    found::<P>(whole, FRONT, &Value::Null, tag, place, behind)
}

fn found<P: Plugin>(whole: &[u8], front: usize, fixed: &Value, tag: &str, place: usize, behind: usize) -> Option<Found> {
    let data = [&alloc::vec![0x55; front][..], whole, &alloc::vec![0x55; behind]].concat();
    let said = judge::<P>(&data, (0, data.len() as u64), fixed, tag, (front + place) as u64).unwrap_or_else(|e| panic!("{tag}: {e}"));
    match Verdict::decode(&said, &Limits::DEFAULT) {
        Ok(Verdict::Candidate(c)) => Some(Found { start: c.start as i64 - front as i64, length: c.length, end: c.end, checked: c.checked, evidence: c.evidence.join(" "), variant: c.variant.map(Into::into) }),
        _ => None,
    }
}

/// Cut `whole` at every byte behind the hit, with nothing behind it: it must not be called exact, and must not be said to end before the cut. The answer is
/// from which length on it is always a candidate.
pub fn cuts<P: Plugin>(whole: &[u8], tag: &str, place: usize) -> usize {
    cut(whole, place, |whole| buried::<P>(whole, tag, place, 0)).0
}

fn cut(whole: &[u8], place: usize, one: impl Fn(&[u8]) -> Option<Found>) -> (usize, usize) {
    let mut from = whole.len();
    let (mut lost, mut count) = (None, 0);
    for to in (place + 1..whole.len()).rev() {
        match one(&whole[..to]) {
            None => (lost, count) = (lost.or(Some(to)), count + 1),
            Some(f) => {
                assert_ne!(f.end, End::Exact, "cut at {to}: {f:?}");
                assert_eq!(f.start + f.length as i64, to as i64, "cut at {to}: {f:?}");
                if lost.is_none() {
                    from = to;
                }
            }
        }
    }
    (from, count)
}

/// Any bytes: one of the plugin's tags at a place that they choose themselves, in a space that they choose, too. It panics if the judge breaks a rule or
/// answers something else the second time. For fuzzing.
pub fn any<P: Plugin>(data: &[u8]) {
    let tags = tags::<P>();
    any_of::<P>(data, &Value::Null, &tags.iter().map(|(t, at)| (t.as_str(), *at)).collect::<Vec<_>>());
}

fn any_of<P: Plugin>(data: &[u8], fixed: &Value, tags: &[(&str, u64)]) {
    let Some(([tag, from, to, a, b], data)) = data.split_first_chunk() else { return };
    let length = data.len() as u64;
    let (from, to) = (u64::from(*from).min(length), length - u64::from(*to).min(length));
    if from >= to {
        return;
    }
    let Some((tag, place)) = tags.get(usize::from(*tag) % tags.len().max(1)) else { return };
    let offset = from + u64::from(u16::from_le_bytes([*a, *b])) % (to - from);
    // The host answers for a format that would start before the space.
    if offset - from < *place {
        return;
    }
    let one = || judge::<P>(data, (from, to), fixed, tag, offset);
    let said = one().unwrap_or_else(|e| panic!("{tag} at {offset} in {from}..{to}: {e}"));
    assert_eq!(Ok(said), one(), "{tag} at {offset} in {from}..{to}");
}

/// [`any`] with damaged copies of `whole`, as long as `more` says so to the number of rounds. `places` are where hits are in it.
/// It has no `std`, like the plugins that use this crate, so the caller has the clock.
pub fn damaged<P: Plugin>(whole: &[u8], places: &[usize], seed: u64, more: impl Fn(u64) -> bool) {
    damage(whole, places, seed, more, any::<P>);
}

impl With<'_> {
    /// [`buried`] with the fixed state. It is at a multiple of 8, since what is aligned in a file is aligned from its start.
    pub fn buried<P: Plugin>(&self, whole: &[u8], tag: &str, place: usize, behind: usize) -> Option<Found> {
        found::<P>(whole, FRONT_ALIGNED, &self.fixed, tag, place, behind)
    }

    /// As [`cuts`], but the answer is how many of the cut ones are no candidate.
    pub fn cuts<P: Plugin>(&self, whole: &[u8], tag: &str, place: usize) -> usize {
        cut(whole, place, |whole| self.buried::<P>(whole, tag, place, 0)).1
    }

    /// [`damaged`] with it.
    pub fn damaged<P: Plugin>(&self, whole: &[u8], places: &[usize], seed: u64, more: impl Fn(u64) -> bool) {
        damage(whole, places, seed, more, |data| any_of::<P>(data, &self.fixed, &self.tags));
    }
}

fn damage(whole: &[u8], places: &[usize], seed: u64, more: impl Fn(u64) -> bool, any: impl Fn(&[u8])) {
    let mut state = seed | 1;
    let mut next = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n.max(1) as u64) as usize
    };
    let mut round = 0;
    while more(round) {
        let place = places[next(places.len())];
        let head = [next(256) as u8, next(4) as u8, next(4) as u8 * next(64) as u8];
        let mut data = whole.to_vec();
        for _ in 0..next(6) {
            // Near the hit, where the fields are.
            let at = (place + next(100)).saturating_sub(40).min(whole.len() - 1);
            data[at] = [0, 1, 0x7f, 0xff, next(256) as u8][next(5)];
        }
        data.truncate(whole.len() - next(4) * next(whole.len() / 4));
        let offset = (place as u64).saturating_sub(head[1].into()) as u16;
        any(&[&head[..], &offset.to_le_bytes(), &data].concat());
        round += 1;
    }
}
