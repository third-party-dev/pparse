//! For formats that lead from one place of a file to another: write the parsing as if the file were in memory, and
//! run it again when more of it is there.
//!
//! [`Reads::get`] gives bytes that were read, or [`Miss::Need`] and remembers what to ask for. The parser goes
//! on with whatever does not depend on it, so that one request asks for much, then returns [`Reads::ask`].

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::cell::RefCell;
use pparse_cbor::Value;
use pparse_msg::{EndState, Input, Range, Window};

use crate::live::Flow;
use crate::pool::{PReq, PV, Pool, StateReader};

/// Why bytes are not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss {
    /// They have not been read yet.
    Need,
    /// The file ends before them.
    Cut,
}

/// Is this window shorter than what was asked for although its source goes on? Then there is a hole, such as the part of a disk that isn't here, and asking again gives the same.
pub fn hole(input: &Input, w: &Window) -> bool {
    let n = w.data.len() as u64;
    let goes_on = input.ends.iter().any(|e| e.source == w.range.source && matches!(e.end, EndState::Final(end) if end > w.range.offset + n));
    n < w.range.length && w.range.length <= input.budget.bytes && goes_on
}

#[derive(Default)]
pub struct Reads {
    /// By offset: how much was asked for, and what there was.
    have: BTreeMap<u64, (u64, Vec<u8>)>,
    longest: u64,
    size: u64,
    /// Where the bytes end, once that is known.
    end: Option<u64>,
    need: RefCell<BTreeMap<u64, u64>>,
}

impl Reads {
    /// The ranges that begin at or before `offset` and may reach it, from the last one back.
    fn around(&self, offset: u64) -> impl Iterator<Item = (&u64, &(u64, Vec<u8>))> {
        self.have.range(..=offset).rev().take_while(move |(at, _)| at.saturating_add(self.longest) >= offset)
    }

    fn put(&mut self, offset: u64, asked: u64, data: &[u8]) {
        self.size += data.len() as u64;
        // The next piece of a range that was too long for one window, or that began in one: the longest such range.
        let joins = |(at, (n, data)): &(&u64, &(u64, Vec<u8>))| at.checked_add(*n) == Some(offset) && data.len() as u64 == *n;
        let first = self.around(offset).filter(joins).map(|(at, _)| *at).last();
        if let Some((n, before)) = first.and_then(|at| self.have.get_mut(&at)) {
            before.extend_from_slice(data);
            *n += asked;
            self.longest = self.longest.max(*n);
            return;
        }
        if self.have.get(&offset).is_none_or(|(n, _)| *n < asked) {
            self.longest = self.longest.max(asked);
            self.have.insert(offset, (asked, data.to_vec()));
        }
    }

    /// Take the windows that answer the request `id`, and what the input says about the end of the node's source.
    /// What is read ends before `end` in any case.
    pub fn take(&mut self, input: &Input, id: u64, end: u64) {
        self.take_from(input, id, end, input.span.source);
    }

    /// [`Reads::take`] for bytes of another source, such as one made by a codec.
    pub fn take_from(&mut self, input: &Input, id: u64, end: u64, source: u64) {
        let known = input.ends.iter().find(|e| e.source == source).and_then(|e| if let EndState::Final(n) = e.end { Some(n) } else { None });
        self.end = Some(self.end.unwrap_or(end).min(known.unwrap_or(end)));
        for w in input.windows.iter().filter(|w| w.request == id && w.range.source == source) {
            // What is asked for fits into a step, so only the end of the source makes a window short.
            if (w.data.len() as u64) < w.range.length {
                self.end = self.end.map(|e| e.min(w.range.offset + w.data.len() as u64));
            }
            self.put(w.range.offset, w.range.length, w.data);
        }
    }

    /// Where the bytes end, as far as that is known.
    pub fn end(&self) -> u64 {
        self.end.unwrap_or(u64::MAX)
    }

    /// Up to `length` bytes at `offset`, fewer only where the file ends.
    pub fn up_to(&self, offset: u64, length: u64) -> Result<&[u8], Miss> {
        self.near(offset, length, length)
    }

    /// As [`Reads::up_to`], but ask for `ahead` bytes if they are not there.
    pub fn near(&self, offset: u64, length: u64, ahead: u64) -> Result<&[u8], Miss> {
        let end = offset.checked_add(length).ok_or(Miss::Cut)?.min(self.end());
        if offset >= end {
            return Ok(&[]);
        }
        if let Some((at, (_, data))) = self.around(offset).find(|(at, (asked, _))| *at + asked >= end) {
            let from = ((offset - at) as usize).min(data.len());
            return Ok(&data[from..data.len().min((end - at) as usize)]);
        }
        let mut need = self.need.borrow_mut();
        let n = need.entry(offset).or_insert(0);
        *n = (end - offset).max(ahead.min(self.end() - offset)).max(*n);
        Err(Miss::Need)
    }

    pub fn get(&self, offset: u64, length: u64) -> Result<&[u8], Miss> {
        let b = self.up_to(offset, length)?;
        if (b.len() as u64) < length { Err(Miss::Cut) } else { Ok(b) }
    }

    /// Little endian, of at most 8 bytes.
    pub fn uint(&self, offset: u64, length: u64) -> Result<u64, Miss> {
        Ok(self.get(offset, length)?.iter().rev().fold(0, |n, b| n << 8 | *b as u64))
    }

    /// Is something asked for that is not there?
    pub fn waits(&self) -> bool {
        !self.need.borrow().is_empty()
    }

    /// The request for it, as much as one step takes: the rest is asked for again when the parser misses it.
    pub fn request(&self, input: &Input, id: u64) -> PReq {
        self.request_from(input, id, input.span.source)
    }

    /// [`Reads::request`] for bytes of another source.
    pub fn request_from(&self, input: &Input, id: u64, source: u64) -> PReq {
        self.request_within(input.budget.bytes.max(1), id, source)
    }

    /// The same with at most `room` bytes.
    pub fn request_within(&self, mut room: u64, id: u64, source: u64) -> PReq {
        let mut ranges: Vec<Range> = Vec::new();
        for (mut offset, length) in core::mem::take(&mut *self.need.borrow_mut()) {
            let end = offset + length;
            if let Some(there) = self.around(offset).map(|(at, (asked, _))| at + asked).max() {
                offset = offset.max(there.min(end - 1));
            }
            // Not what the range before it asks for already.
            if let Some(r) = ranges.last() {
                offset = offset.max(r.offset + r.length);
            }
            if offset < end && room > 0 {
                let length = (end - offset).min(room);
                room -= length;
                ranges.push(Range { source, offset, length });
            }
        }
        PReq::Bytes { id, ranges }
    }

    /// Ask for it.
    pub fn ask(&self, input: &Input, id: u64) -> Flow {
        Flow::Wait(alloc::vec![self.request(input, id)])
    }

    /// How many bytes are kept.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Forget what was read.
    pub fn clear(&mut self) {
        self.have.clear();
        (self.longest, self.size) = (0, 0);
        self.need.borrow_mut().clear();
    }

    pub fn encode(&self, pool: &mut Pool) -> PV {
        let mut out = alloc::vec![self.end.map_or(PV::Null, PV::int)];
        out.extend(self.have.iter().flat_map(|(at, (asked, data))| [PV::int(*at), PV::int(*asked), pool.chunks(data)]));
        PV::List(out)
    }

    pub fn decode(v: &Value) -> Option<Reads> {
        let Value::List(items) = v else { return None };
        let int = |v: &Value| if let Value::Int(n) = v { u64::try_from(*n).ok() } else { None };
        // An empty list is a node that has not read anything.
        let Some((end, items)) = items.split_first() else { return Some(Reads::default()) };
        let mut out = Reads { end: int(end), ..Reads::default() };
        for c in items.chunks_exact(3) {
            let mut data = Vec::new();
            let Value::List(chunks) = &c[2] else { return None };
            for b in chunks {
                let Value::Bytes(b) = b else { return None };
                data.extend_from_slice(b);
            }
            let (at, asked) = (int(&c[0])?, int(&c[1])?);
            out.size += data.len() as u64;
            out.longest = out.longest.max(asked);
            out.have.insert(at, (asked, data));
        }
        Some(out)
    }

    /// The next item of a state, written by [`Reads::encode`].
    pub fn read(r: &mut StateReader) -> Option<Reads> {
        Reads::decode(r.list_value()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pparse_cbor::Value;
    use pparse_msg::{Budget, Fixed, NodeRef, SourceEnd, Span, Window};

    /// Any reads, in any order, end after a few requests with the bytes that are there.
    #[test]
    fn every_read_is_answered() {
        let file: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut seed = 1u64;
        let mut rnd = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for budget in [1, 7, 300, 1 << 20] {
            let mut r = Reads::default();
            let mut asked: Vec<Range> = Vec::new();
            for round in 0..if budget == 1 { 30 } else { 600 } {
                let wants: Vec<_> = (0..1 + rnd(4)).map(|_| (rnd(5200), rnd(if budget == 1 { 40 } else { 900 }), rnd(700))).collect();
                for step in 0.. {
                    assert!(step < 20_000, "asks for ever");
                    let windows = asked
                        .iter()
                        .map(|a| {
                            let from = (a.offset as usize).min(file.len());
                            Window { request: 1, range: *a, data: &file[from..(from + a.length as usize).min(file.len())] }
                        })
                        .collect();
                    let input = Input {
                        node: NodeRef { id: 1, generation: 0 },
                        span: Span { source: 1, offset: 0, length: 5000 },
                        fixed: Fixed::Digest(&[0; 32]),
                        state: Value::Null,
                        live: false,
                        save: false,
                        windows,
                        replies: Vec::new(),
                        ends: if round % 2 == 0 { Vec::new() } else { alloc::vec![SourceEnd { source: 1, end: EndState::Final(5000) }] },
                        budget: Budget { substeps: 1, ops: 1, bytes: budget },
                        inputs: Vec::new(),
                    };
                    r.take(&input, 1, u64::MAX);
                    let mut all = true;
                    for (at, n, ahead) in &wants {
                        let from = (*at as usize).min(file.len());
                        match r.near(*at, *n, *ahead) {
                            Ok(b) => assert_eq!(b, &file[from..(from + *n as usize).min(file.len())]),
                            Err(m) => {
                                assert_eq!(m, Miss::Need);
                                all = false;
                            }
                        }
                    }
                    asked.clear();
                    if all {
                        break;
                    }
                    let PReq::Bytes { ranges, .. } = r.request(&input, 1) else { panic!() };
                    assert!(!ranges.is_empty() && ranges.iter().map(|r| r.length).sum::<u64>() <= budget);
                    asked = ranges;
                }
                if rnd(20) == 0 {
                    r.clear();
                }
            }
        }
    }
}
