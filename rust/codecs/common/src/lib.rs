//! What the decoders in `codecs/` share. A decoder works on slices: it is given the input it has not used yet, writes to
//! an [`Out`] and says how to go on. `pparse_sdk::codec` runs one as a codec plugin, [`decode_all`] inside a parser.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

/// No window or block may be larger, whatever a header says.
pub const MAX_WINDOW: usize = 128 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The input ends before the stream does.
    Truncated,
    Malformed,
    Unsupported,
    Limit,
}

pub type Error = (Fault, &'static str);

pub const fn truncated(what: &'static str) -> Error {
    (Fault::Truncated, what)
}
pub const fn malformed(what: &'static str) -> Error {
    (Fault::Malformed, what)
}
pub const fn unsupported(what: &'static str) -> Error {
    (Fault::Unsupported, what)
}

/// How a call of [`Decoder::decode`] ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Nothing can be done without this many bytes from where the input was used up to.
    More(usize),
    Again,
    /// As `Again`, but much was done without any output: a plugin ends its step here.
    Pause,
    /// So many bytes of output are lost, for this reason; decoding goes on behind them.
    Hole(u64, Error),
    Done,
}

/// Input used, and how to go on.
pub type Progress = Result<(usize, Next), Error>;

pub trait Decoder: Sized {
    /// Go on with `data`; `last` says that no input follows it. One call makes a limited amount of output, at most a few
    /// megabytes. A decoder that has less than it needs answers [`Next::More`], and an error if `last` is set.
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress;
    /// Whether decoding could begin here with [`Decoder::save`] alone, without the output so far.
    fn boundary(&self) -> bool {
        false
    }
    fn save(&self, w: &mut Vec<u8>);
    fn load(&mut self, r: &mut Reader) -> Option<()>;
}

/// Output with the last `window` bytes of what was made before, for references into it.
#[derive(Clone, Default, Debug)]
pub struct Out {
    /// Made since the last [`Out::take`].
    buf: Vec<u8>,
    /// What was made before that, the oldest byte at `oldest`: a ring once it is as long as `room`, since moving a window of
    /// megabytes along takes time, and room for more than the window takes memory.
    past: Vec<u8>,
    oldest: usize,
    /// At least `window`. It never gets smaller, so that `len` stays right.
    room: usize,
    window: usize,
}

impl Out {
    pub fn new() -> Out {
        Out::default()
    }

    /// Keep so many bytes of output from now on.
    pub fn set_window(&mut self, window: usize) {
        self.window = window;
        if window > self.room {
            // In steps of an eighth or less: a stream of small frames, each with a window a bit larger, would move all of it each time.
            let step = (window.next_power_of_two() >> 4).max(1);
            self.room = window.next_multiple_of(step);
            self.past.rotate_left(self.oldest);
            self.oldest = 0;
        }
    }

    /// Bytes made since the last [`Out::take`].
    pub fn fresh(&self) -> usize {
        self.buf.len()
    }

    /// All that can be referred to.
    pub fn len(&self) -> usize {
        self.past.len() + self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn push(&mut self, b: u8) {
        self.buf.push(b);
    }

    pub fn extend(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(b);
    }

    pub fn fill(&mut self, b: u8, n: usize) {
        self.buf.resize(self.buf.len() + n, b);
    }

    /// The byte `distance` back; the last one is 1. Zero before the beginning.
    pub fn back(&self, distance: usize) -> u8 {
        match self.buf.len().checked_sub(distance) {
            Some(i) => self.buf.get(i).copied().unwrap_or(0),
            None => self.place(distance - self.buf.len()).map_or(0, |i| self.past[i]),
        }
    }

    /// Where the byte is that is `distance` before the first new one.
    fn place(&self, distance: usize) -> Option<usize> {
        let i = self.past.len().checked_sub(distance)? + self.oldest;
        Some(if i >= self.past.len() { i - self.past.len() } else { i })
    }

    /// What was made since a [`Out::len`] taken in the same call.
    pub fn since(&self, start: usize) -> &[u8] {
        self.buf.get(start.saturating_sub(self.past.len())..).unwrap_or(&[])
    }

    pub fn since_mut(&mut self, start: usize) -> &mut [u8] {
        self.buf.get_mut(start.saturating_sub(self.past.len())..).unwrap_or(&mut [])
    }

    pub fn truncate(&mut self, len: usize) {
        self.buf.truncate(len.saturating_sub(self.past.len()));
    }

    /// Copy `length` bytes from `distance` back, which may be more than there are between. False if it is too far.
    pub fn copy(&mut self, distance: usize, length: usize) -> bool {
        if distance == 0 {
            return false;
        }
        let Some(from) = self.buf.len().checked_sub(distance) else { return self.copy_past(distance, length) };
        if distance >= length {
            self.buf.extend_from_within(from..from + length);
        } else {
            self.buf.reserve(length);
            // Each round doubles what can be copied at once.
            let end = self.buf.len() + length;
            while self.buf.len() < end {
                let n = (self.buf.len() - from).min(end - self.buf.len());
                self.buf.extend_from_within(from..from + n);
            }
        }
        true
    }

    /// The same for what begins in what was taken already.
    fn copy_past(&mut self, distance: usize, length: usize) -> bool {
        let before = distance - self.buf.len();
        let Some(from) = self.place(before) else { return false };
        let n = length.min(before);
        let first = n.min(self.past.len() - from);
        self.buf.extend_from_slice(&self.past[from..from + first]);
        self.buf.extend_from_slice(&self.past[..n - first]);
        // The rest begins with the first new byte.
        n == length || self.copy(distance, length - n)
    }

    /// The new output, which goes into the window, too.
    pub fn take(&mut self) -> Vec<u8> {
        let fresh = core::mem::take(&mut self.buf);
        let mut new = &fresh[fresh.len().saturating_sub(self.room)..];
        let free = self.room - self.past.len();
        if free > 0 && !new.is_empty() {
            let (now, rest) = new.split_at(free.min(new.len()));
            let need = self.past.len() + now.len();
            if need > self.past.capacity() {
                // A vector that grows by itself can take twice the window.
                self.past.reserve_exact(need.max(2 * self.past.capacity()).min(self.room) - self.past.len());
            }
            self.past.extend_from_slice(now);
            new = rest;
        }
        // Here the ring is full, or nothing is left.
        let (now, rest) = new.split_at(new.len().min(self.past.len() - self.oldest));
        self.past[self.oldest..self.oldest + now.len()].copy_from_slice(now);
        self.past[..rest.len()].copy_from_slice(rest);
        if !new.is_empty() {
            self.oldest = if rest.is_empty() { self.oldest + now.len() } else { rest.len() };
            if self.oldest == self.past.len() {
                self.oldest = 0;
            }
        }
        fresh
    }

    /// The window, once everything has been taken.
    pub fn save(&self, w: &mut Vec<u8>) {
        let n = self.window.min(self.past.len());
        w.reserve_exact(n + 1024);
        put(w, self.window as u64);
        put(w, n as u64);
        let from = self.place(n).unwrap_or(0);
        let first = n.min(self.past.len() - from);
        w.extend_from_slice(&self.past[from..from + first]);
        w.extend_from_slice(&self.past[..n - first]);
    }

    pub fn load(r: &mut Reader) -> Option<Out> {
        let window = r.size()?;
        let past = r.bytes()?.to_vec();
        let mut out = Out { room: past.len(), past, ..Out::default() };
        out.set_window(window);
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against a list of all that was ever made.
    #[test]
    fn the_window_is_what_was_made_last() {
        let mut seed = 1u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        for _ in 0..200 {
            let (mut out, mut all, mut taken, mut window) = (Out::new(), Vec::new(), 0, 0);
            for _ in 0..300 {
                match next(10) {
                    0 => {
                        window = [0, 1, 7, 64, 100, 1000][next(6)];
                        out.set_window(window);
                    }
                    1 | 2 => {
                        assert_eq!(out.take(), all[taken..]);
                        taken = all.len();
                        let mut saved = Vec::new();
                        out.save(&mut saved);
                        let mut r = Reader::new(&saved);
                        assert_eq!(r.size(), Some(window));
                        let kept = r.bytes().unwrap();
                        assert!(all.ends_with(kept) && kept.len() <= window);
                        if next(3) == 0 {
                            out = Out::load(&mut Reader::new(&saved)).unwrap();
                        }
                    }
                    3 => {
                        let b: Vec<u8> = (0..next(150)).map(|_| next(256) as u8).collect();
                        out.extend(&b);
                        all.extend(&b);
                    }
                    4 => {
                        let (start, was) = (out.len(), all.len());
                        out.fill(7, 20);
                        all.resize(was + 20, 7);
                        assert_eq!(out.since(start), &all[was..]);
                        out.truncate(start + 5);
                        all.truncate(was + 5);
                    }
                    5 => {
                        out.push(9);
                        all.push(9);
                    }
                    _ => {
                        let (distance, length) = (1 + next(300), next(200));
                        if distance > out.len() {
                            assert!(!out.copy(distance, length));
                            assert_eq!(out.back(distance), 0);
                            continue;
                        }
                        assert_eq!(out.back(distance), all[all.len() - distance]);
                        assert!(out.copy(distance, length));
                        for _ in 0..length {
                            all.push(all[all.len() - distance]);
                        }
                    }
                }
                assert_eq!(out.fresh(), all.len() - taken);
            }
        }
    }
}

pub fn put(w: &mut Vec<u8>, n: u64) {
    w.extend_from_slice(&n.to_le_bytes());
}

pub fn put_bytes(w: &mut Vec<u8>, b: &[u8]) {
    put(w, b.len() as u64);
    w.extend_from_slice(b);
}

/// Reads numbers and bytes from a slice; `None` past its end.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Reader { data, pos: 0 }
    }

    pub fn left(&self) -> usize {
        self.data.len() - self.pos
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let b = self.data.get(self.pos..self.pos.checked_add(n)?)?;
        self.pos += n;
        Some(b)
    }

    pub fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    /// A little-endian number of `n` bytes, at most 8.
    pub fn le(&mut self, n: usize) -> Option<u64> {
        Some(self.take(n)?.iter().rev().fold(0, |v, b| v << 8 | u64::from(*b)))
    }

    pub fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    pub fn size(&mut self) -> Option<usize> {
        self.u64()?.try_into().ok()
    }

    /// As [`put_bytes`] writes them.
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.size()?;
        self.take(n)
    }

    /// An LEB128 number of at most `bits` bits. `Ok(None)` if the data ends in it, an error if it is too long.
    pub fn varint(&mut self, bits: u32) -> Result<Option<u64>, ()> {
        let mut v = 0u64;
        for i in 0..bits.div_ceil(7) {
            let Some(b) = self.data.get(self.pos + i as usize) else { return Ok(None) };
            let part = u64::from(b & 0x7f);
            if 7 * i + (64 - part.leading_zeros()) > bits {
                return Err(());
            }
            v |= part << (7 * i);
            if b & 0x80 == 0 {
                self.pos += i as usize + 1;
                return Ok(Some(v));
            }
        }
        Err(())
    }
}

/// Decode a stream that is in memory. The output so far comes with an error; a hole counts as one. More output than `limit`
/// is a [`Fault::Limit`]. Returns the input that was used too.
pub fn decode_all<D: Decoder>(mut d: D, data: &[u8], limit: usize) -> (Vec<u8>, Result<usize, Error>) {
    let (mut out, mut made, mut pos) = (Out::new(), Vec::new(), 0);
    loop {
        let r = d.decode(&data[pos..], true, &mut out);
        made.append(&mut out.take());
        if made.len() > limit {
            made.truncate(limit);
            return (made, Err((Fault::Limit, "it is longer than it should be")));
        }
        match r {
            Ok((used, next)) => {
                pos += used;
                match next {
                    Next::Again | Next::Pause => {}
                    Next::Done => return (made, Ok(pos)),
                    Next::Hole(_, e) => return (made, Err(e)),
                    Next::More(_) => return (made, Err(truncated("the data ends inside the stream"))),
                }
            }
            Err(e) => return (made, Err(e)),
        }
    }
}
