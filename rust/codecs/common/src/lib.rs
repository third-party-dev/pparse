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
    buf: Vec<u8>,
    /// How much of `buf` was taken already.
    taken: usize,
    window: usize,
}

impl Out {
    pub fn new() -> Out {
        Out::default()
    }

    /// Keep so many bytes of output from now on.
    pub fn set_window(&mut self, window: usize) {
        self.window = window;
    }

    /// Bytes made since the last [`Out::take`].
    pub fn fresh(&self) -> usize {
        self.buf.len() - self.taken
    }

    /// All that can be referred to.
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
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
        self.buf.len().checked_sub(distance).and_then(|i| self.buf.get(i)).copied().unwrap_or(0)
    }

    /// What was made since a [`Out::len`] taken in the same call.
    pub fn since(&self, start: usize) -> &[u8] {
        self.buf.get(start..).unwrap_or(&[])
    }

    pub fn since_mut(&mut self, start: usize) -> &mut [u8] {
        self.buf.get_mut(start..).unwrap_or(&mut [])
    }

    pub fn truncate(&mut self, len: usize) {
        self.buf.truncate(len.max(self.taken));
    }

    /// Copy `length` bytes from `distance` back, which may be more than there are between. False if it is too far.
    pub fn copy(&mut self, distance: usize, length: usize) -> bool {
        if distance == 0 || distance > self.buf.len() {
            return false;
        }
        let from = self.buf.len() - distance;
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

    /// The new output; then what is outside the window is dropped, now and then.
    pub fn take(&mut self) -> Vec<u8> {
        let fresh = self.buf[self.taken..].to_vec();
        if self.buf.len() > self.window + self.window.min(32 << 20) + (1 << 16) {
            self.buf.drain(..self.buf.len() - self.window);
        }
        self.taken = self.buf.len();
        fresh
    }

    /// The window, once everything has been taken.
    pub fn save(&self, w: &mut Vec<u8>) {
        put(w, self.window as u64);
        put_bytes(w, &self.buf[self.taken.saturating_sub(self.window)..self.taken]);
    }

    pub fn load(r: &mut Reader) -> Option<Out> {
        let window = r.size()?;
        let buf = r.bytes()?.to_vec();
        Some(Out { taken: buf.len(), buf, window })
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
