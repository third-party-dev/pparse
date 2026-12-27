//! zstd (RFC 8878): frames after each other, skippable ones, and dictionaries.
//!
//! If a block is damaged and the frame says how long it is, the rest of the frame is a hole and decoding goes on with the next one.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod bits;
mod block;
mod tables;

use alloc::sync::Arc;
use alloc::vec::Vec;
use block::{Entropy, KINDS, Past};
use pparse_codec::{Decoder, Error, MAX_WINDOW, Next, Out, Progress, Reader, malformed, put, truncated, unsupported};
use pparse_digest::Xxh64;
use tables::{Fse, Huffman};

pub const MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];
const DICTIONARY: [u8; 4] = [0x37, 0xa4, 0x30, 0xec];
const MAX_BLOCK: usize = 128 << 10;

#[derive(Debug)]
pub struct Dictionary {
    id: u32,
    entropy: Entropy,
    data: Vec<u8>,
}

impl Dictionary {
    /// One made by `zstd --train`, or any other bytes, which are then data to refer to.
    pub fn new(b: &[u8]) -> Option<Dictionary> {
        let mut entropy = Entropy { repeat: [1, 4, 8], ..Entropy::default() };
        let Some(b) = b.strip_prefix(&DICTIONARY) else { return Some(Dictionary { id: 0, entropy, data: b.to_vec() }) };
        let (id, mut b) = b.split_first_chunk()?;
        let (h, used) = Huffman::read(b)?;
        entropy.huffman = Some(h);
        b = &b[used..];
        for i in [1, 2, 0] {
            let (t, used) = Fse::read(b, KINDS[i].0, KINDS[i].1)?;
            entropy.fse[i] = Some(t);
            b = b.get(used..)?;
        }
        let mut r = Reader::new(b);
        for d in &mut entropy.repeat {
            *d = r.u32()?;
        }
        let data = b[r.pos..].to_vec();
        entropy.repeat.iter().all(|d| *d != 0 && *d as usize <= data.len()).then_some(Dictionary { id: u32::from_le_bytes(*id), entropy, data })
    }
}

#[derive(Clone, Default, Debug)]
struct Frame {
    window: usize,
    size: Option<u64>,
    made: u64,
    /// The hash so far, if the frame ends with one.
    hash: Option<Xxh64>,
    entropy: Entropy,
    /// The last block was read.
    ended: bool,
    /// The reason why blocks are passed over, and how many were.
    lost: Option<(Error, u64)>,
}

#[derive(Clone, Default, Debug)]
pub struct Zstd {
    dictionary: Option<Arc<Dictionary>>,
    frame: Option<Frame>,
    /// Frames begun, of any kind.
    frames: u64,
    /// Of a skippable frame.
    skip: u64,
    buffer: Vec<u8>,
}

impl Zstd {
    pub fn with(dictionary: Dictionary) -> Zstd {
        Zstd { dictionary: Some(Arc::new(dictionary)), ..Zstd::default() }
    }

    fn header(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        let more = |n: usize| if last && data.len() < n { Err(truncated("the data ends inside the header of a zstd frame")) } else { Ok((0, Next::More(n))) };
        if data.is_empty() {
            return if !last { Ok((0, Next::More(1))) } else if self.frames > 0 { Ok((0, Next::Done)) } else { Err(truncated("there is no data")) };
        }
        let known = |m: &[u8; 4]| data.iter().zip(m).all(|(a, b)| a == b);
        let skippable = data[0] & 0xf0 == 0x50 && known(&[data[0], 0x2a, 0x4d, 0x18]);
        if !skippable && !known(&MAGIC) {
            // What follows the last frame is for the caller, who knows how much was used.
            return if self.frames > 0 { Ok((0, Next::Done)) } else { Err(malformed("it does not begin like a zstd frame")) };
        }
        let mut r = Reader { data, pos: 4 };
        if skippable {
            let Some(n) = (if data.len() < 4 { None } else { r.u32() }) else { return more(8) };
            self.skip = n.into();
            self.frames += 1;
            return Ok((8, Next::Again));
        }
        let Some(d) = (if data.len() < 4 { None } else { r.u8() }) else { return more(5) };
        let single = d & 0x20 != 0;
        let id_size = [0, 1, 2, 4][usize::from(d & 3)];
        let size_size = [usize::from(single), 2, 4, 8][usize::from(d >> 6)];
        let whole = 5 + usize::from(!single) + id_size + size_size;
        if data.len() < whole {
            return more(whole);
        }
        if d & 8 != 0 {
            return Err(unsupported("the zstd frame has a reserved bit set"));
        }
        let window = if single {
            None
        } else {
            let b = r.u8().unwrap_or(0);
            let base = 1u64 << (10 + (b >> 3));
            Some(base + base / 8 * u64::from(b & 7))
        };
        let id = r.le(id_size).unwrap_or(0) as u32;
        let size = (size_size > 0).then(|| r.le(size_size).unwrap_or(0) + if size_size == 2 { 256 } else { 0 });
        let window = window.or(size).unwrap_or(0);
        if window > MAX_WINDOW as u64 {
            return Err(unsupported("the zstd frame needs a window of more than 128 MiB"));
        }
        let dictionary = self.dictionary.as_deref();
        if id != 0 && dictionary.is_none_or(|d| d.id != id) {
            return Err(unsupported(if dictionary.is_none() { "the zstd frame needs a dictionary" } else { "the zstd frame needs another dictionary" }));
        }
        out.set_window(window as usize);
        self.frames += 1;
        self.frame = Some(Frame {
            window: window as usize,
            size,
            hash: (d & 4 != 0).then(Xxh64::default),
            entropy: dictionary.map_or(Entropy { repeat: [1, 4, 8], ..Entropy::default() }, |d| d.entropy.clone()),
            ..Frame::default()
        });
        Ok((whole, Next::Again))
    }
}

impl Frame {
    /// One block. `Ok(None)` if more is needed: so many bytes.
    fn block(&mut self, data: &[u8], dictionary: &[u8], buffer: &mut Vec<u8>, out: &mut Out) -> Result<Result<usize, usize>, Error> {
        let &[a, b, c, ref rest @ ..] = data else { return Ok(Err(3)) };
        let head = u32::from_le_bytes([a, b, c, 0]);
        let (kind, size) = (head >> 1 & 3, (head >> 3) as usize);
        let max = self.window.min(MAX_BLOCK);
        let stored = if kind == 1 { 1 } else { size };
        if kind == 3 || stored > MAX_BLOCK {
            self.lost = None;
            return Err(malformed("the header of a zstd block is not valid"));
        }
        let Some(body) = rest.get(..stored) else { return Ok(Err(3 + stored)) };
        self.ended = head & 1 != 0;
        if let Some((_, blocks)) = &mut self.lost {
            *blocks += 1;
            return Ok(Ok(3 + stored));
        }
        let start = out.len();
        let done = if kind != 2 && size > max {
            Err(malformed("a zstd block is longer than its window"))
        } else if kind == 0 {
            out.extend(body);
            Ok(())
        } else if kind == 1 {
            out.fill(a_byte(body), size);
            Ok(())
        } else {
            let past = Past { window: self.window, made: self.made, dictionary };
            block::decode(body, &mut self.entropy, &past, max, buffer, out)
        };
        let made = self.made + (out.len() - start) as u64;
        let done = done.and_then(|()| if self.size.is_some_and(|n| made > n) { Err(malformed("a zstd frame is longer than it says")) } else { Ok(()) });
        if let Err(e) = done {
            out.truncate(start);
            if self.size.is_none() {
                return Err(e);
            }
            self.lost = Some((e, 1));
            return Ok(Ok(3 + stored));
        }
        self.made = made;
        if let Some(h) = &mut self.hash {
            h.update(out.since(start));
        }
        Ok(Ok(3 + stored))
    }

    fn end(&mut self, data: &[u8]) -> Result<Result<(usize, Option<(u64, Error)>), usize>, Error> {
        let used = if self.hash.is_some() { 4 } else { 0 };
        let Some(sum) = data.get(..used) else { return Ok(Err(used)) };
        if let Some((e, blocks)) = self.lost {
            // The size in the header may be damaged too.
            let n = self.size.unwrap_or(0) - self.made;
            return if n <= blocks * MAX_BLOCK as u64 { Ok(Ok((used, Some((n, e))))) } else { Err(e) };
        }
        if self.size.is_some_and(|n| n != self.made) {
            return Err(malformed("a zstd frame is shorter than it says"));
        }
        if self.hash.is_some_and(|h| h.finish() as u32 != Reader::new(sum).u32().unwrap_or(0)) {
            return Err(malformed("the checksum of a zstd frame is wrong"));
        }
        Ok(Ok((used, None)))
    }
}

fn a_byte(b: &[u8]) -> u8 {
    b.first().copied().unwrap_or(0)
}

impl Decoder for Zstd {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        if self.skip > 0 {
            if data.is_empty() {
                return if last { Err(truncated("the data ends inside a skippable zstd frame")) } else { Ok((0, Next::More(1))) };
            }
            let n = self.skip.min(data.len() as u64);
            self.skip -= n;
            return Ok((n as usize, Next::Again));
        }
        let Some(f) = &mut self.frame else { return self.header(data, last, out) };
        let cut = |f: &Frame, n| if last { Err(f.lost.map_or(truncated("the data ends inside a zstd frame"), |l| l.0)) } else { Ok((0, Next::More(n))) };
        if !f.ended {
            let dictionary = self.dictionary.as_ref().map_or(&[][..], |d| &d.data);
            return match f.block(data, dictionary, &mut self.buffer, out)? {
                Ok(used) => Ok((used, Next::Again)),
                Err(n) => cut(f, n),
            };
        }
        match f.end(data)? {
            Err(n) => cut(f, n),
            Ok((used, hole)) => {
                self.frame = None;
                Ok((used, hole.map_or(Next::Again, |(n, e)| Next::Hole(n, e))))
            }
        }
    }

    fn boundary(&self) -> bool {
        self.frame.is_none() && self.skip == 0
    }

    fn save(&self, w: &mut Vec<u8>) {
        put(w, self.frames);
        put(w, self.skip);
        let Some(f) = &self.frame else { return w.push(0) };
        w.push(1 | u8::from(f.ended) << 1 | u8::from(f.size.is_some()) << 2 | u8::from(f.hash.is_some()) << 3 | u8::from(f.lost.is_some()) << 4);
        put(w, f.window as u64);
        put(w, f.size.unwrap_or(0));
        put(w, f.made);
        put(w, f.lost.map_or(0, |l| l.1));
        if let Some(h) = &f.hash {
            w.extend_from_slice(&h.save());
        }
        f.entropy.repeat.iter().for_each(|d| put(w, (*d).into()));
        w.push(f.entropy.huffman.is_some().into());
        if let Some(h) = &f.entropy.huffman {
            h.save(w);
        }
        for t in &f.entropy.fse {
            w.push(t.is_some().into());
            if let Some(t) = t {
                t.save(w);
            }
        }
    }

    fn load(&mut self, r: &mut Reader) -> Option<()> {
        (self.frames, self.skip) = (r.u64()?, r.u64()?);
        let flags = r.u8()?;
        self.frame = None;
        if flags == 0 {
            return Some(());
        }
        let mut f = Frame { ended: flags & 2 != 0, window: r.size()?, size: Some(r.u64()?).filter(|_| flags & 4 != 0), made: r.u64()?, ..Frame::default() };
        let blocks = r.u64()?;
        f.lost = (flags & 16 != 0).then_some((malformed("a zstd block is damaged"), blocks));
        if flags & 8 != 0 {
            f.hash = Some(Xxh64::load(&r.array()?));
        }
        for d in &mut f.entropy.repeat {
            *d = r.u64()? as u32;
        }
        if r.u8()? == 1 {
            f.entropy.huffman = Some(Huffman::load(r)?);
        }
        for t in &mut f.entropy.fse {
            if r.u8()? == 1 {
                *t = Some(Fse::load(r)?);
            }
        }
        (f.window <= MAX_WINDOW).then(|| self.frame = Some(f))
    }
}
