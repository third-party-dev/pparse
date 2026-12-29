//! LZO1X, as SquashFS, UBIFS and JFFS2 have it: one stream, which ends with a mark. Also the variant of Linux with runs of zeros ("lzo-rle").
//!
//! Written from `Documentation/staging/lzo.rst` of Linux, which describes the bytes, and not from the reference library, which is GPL.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;
use pparse_codec::{Decoder, Error, Next, Out, Progress, Reader, malformed, put, truncated, unsupported};

/// The furthest that a copy can reach back is 16384 + 16384 + 16383.
const WINDOW: usize = 48 << 10;
/// Of output in one call.
const PIECE: u64 = 1 << 18;

const CUT: Error = truncated("the data ends inside an LZO stream");
const LONG: Error = malformed("an LZO stream makes more than it should");

#[derive(Clone, Default, Debug)]
pub struct Lzo {
    most: Option<u64>,
    begun: bool,
    done: bool,
    /// With runs of zeros.
    runs: bool,
    /// Literals that the last instruction copied, 4 for 4 or more: it says what the numbers below 16 mean.
    state: u8,
    made: u64,
    /// What is still to do of the last instruction, in this order: a copy (zeros if the distance is 0), then literals.
    distance: u64,
    copy: u64,
    literal: u64,
}

/// What an instruction asks for, and its size.
struct Step {
    used: usize,
    distance: u64,
    copy: u64,
    literal: u64,
    state: u8,
}

enum Read {
    Step(Step),
    More(usize),
    End(usize),
}

impl Lzo {
    /// `most`: so much it may make, if somebody knows.
    pub fn new(most: Option<u64>) -> Lzo {
        Lzo { most, ..Lzo::default() }
    }

    fn instruction(&self, b: &[u8]) -> Result<Read, Error> {
        let Some(&t) = b.first() else { return Ok(Read::More(1)) };
        let op = u64::from(t);
        // A length of `bits` bits; if they are 0, it goes on in the bytes behind: each zero is 255, and another one ends it.
        let length = |bits: u32| -> Option<(u64, usize)> {
            let most = (1u64 << bits) - 1;
            if op & most != 0 {
                return Some((op & most, 1));
            }
            let zeros = b[1..].iter().position(|c| *c != 0)?;
            Some((most + 255 * zeros as u64 + u64::from(b[1 + zeros]), 2 + zeros))
        };
        // The bytes of a length can be many, so what is asked for grows with what there is.
        let longer = Ok(Read::More(b.len() * 2 + 2));
        let copy = |used, distance, copy, literal: u64| Ok(Read::Step(Step { used, distance, copy, literal, state: literal as u8 }));
        let word = |at: usize| Some(u64::from(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?])));
        match t {
            0..16 if self.state == 0 => {
                let Some((n, used)) = length(4) else { return longer };
                Ok(Read::Step(Step { used, distance: 0, copy: 0, literal: n + 3, state: 4 }))
            }
            0..16 => {
                let Some(h) = b.get(1) else { return Ok(Read::More(2)) };
                let near = (u64::from(*h) << 2) + (op >> 2) + 1;
                if self.state == 4 { copy(2, near + 2048, 3, op & 3) } else { copy(2, near, 2, op & 3) }
            }
            16..32 => {
                let Some(w) = word(1) else { return Ok(Read::More(3)) };
                if self.runs && t & 8 != 0 && w >> 2 == 0x3fff {
                    let Some(x) = b.get(3) else { return Ok(Read::More(4)) };
                    return copy(4, 0, (u64::from(*x) << 3 | op & 7) + 4, w & 3);
                }
                let Some((n, used)) = length(3) else { return longer };
                let Some(w) = word(used) else { return Ok(Read::More(used + 2)) };
                let distance = 16384 + ((op & 8) << 11) + (w >> 2);
                match (distance, n, w & 3) {
                    (16384, 1, 0) => Ok(Read::End(used + 2)),
                    (16384, ..) => Err(malformed("the mark at the end of an LZO stream is not valid")),
                    _ => copy(used + 2, distance, n + 2, w & 3),
                }
            }
            32..64 => {
                let Some((n, used)) = length(5) else { return longer };
                let Some(w) = word(used) else { return Ok(Read::More(used + 2)) };
                copy(used + 2, (w >> 2) + 1, n + 2, w & 3)
            }
            64.. => {
                let Some(h) = b.get(1) else { return Ok(Read::More(2)) };
                let n = if t < 128 { 3 + (op >> 5 & 1) } else { 5 + (op >> 5 & 3) };
                copy(2, (u64::from(*h) << 3) + (op >> 2 & 7) + 1, n, op & 3)
            }
        }
    }

    /// The first byte can be a number of literals, and before it can be a version.
    fn begin(&mut self, b: &[u8]) -> Result<Option<usize>, Error> {
        let used = match b {
            [17, 0, ..] => 0,
            [17, 1, ..] => {
                self.runs = true;
                2
            }
            [17, _, ..] => return Err(unsupported("an LZO stream has a version that is not known")),
            [] | [17] => return Ok(None),
            _ => 0,
        };
        let Some(&first) = b.get(used) else { return Ok(None) };
        self.begun = true;
        if first <= 17 {
            return Ok(Some(used));
        }
        self.literal = u64::from(first) - 17;
        self.state = self.literal.min(4) as u8;
        self.made = self.literal;
        Ok(Some(used + 1))
    }
}

impl Decoder for Lzo {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        let more = |used, n| if last { Err(CUT) } else { Ok((used, Next::More(n))) };
        let mut at = 0;
        out.set_window(WINDOW);
        let before = out.fresh();
        if !self.begun {
            match self.begin(data)? {
                Some(used) => at = used,
                None => return more(0, 3),
            }
        }
        while !self.done {
            if self.most.is_some_and(|m| self.made > m) {
                return Err(LONG);
            }
            let room = PIECE.saturating_sub((out.fresh() - before) as u64);
            if room == 0 {
                return Ok((at, Next::Again));
            }
            if self.copy > 0 {
                let n = self.copy.min(room);
                if self.distance == 0 {
                    out.fill(0, n as usize);
                } else if !out.copy(self.distance as usize, n as usize) {
                    return Err(malformed("an LZO copy reaches back before the stream"));
                }
                self.copy -= n;
                continue;
            }
            let rest = &data[at..];
            if self.literal > 0 {
                let n = self.literal.min(room).min(rest.len() as u64);
                if n == 0 {
                    return more(at, 1);
                }
                out.extend(&rest[..n as usize]);
                at += n as usize;
                self.literal -= n;
                continue;
            }
            match self.instruction(rest)? {
                Read::More(n) => return more(at, n),
                Read::End(used) => {
                    at += used;
                    self.done = true;
                }
                Read::Step(s) => {
                    at += s.used;
                    (self.distance, self.copy, self.literal, self.state) = (s.distance, s.copy, s.literal, s.state);
                    self.made = self.made.saturating_add(s.copy + s.literal);
                }
            }
        }
        Ok((at, Next::Done))
    }

    fn save(&self, w: &mut Vec<u8>) {
        w.extend_from_slice(&[self.begun.into(), self.done.into(), self.runs.into(), self.state]);
        for n in [self.made, self.distance, self.copy, self.literal] {
            put(w, n);
        }
    }

    fn load(&mut self, r: &mut Reader) -> Option<()> {
        (self.begun, self.done, self.runs, self.state) = (r.u8()? == 1, r.u8()? == 1, r.u8()? == 1, r.u8()?);
        (self.made, self.distance, self.copy, self.literal) = (r.u64()?, r.u64()?, r.u64()?, r.u64()?);
        Some(())
    }
}
