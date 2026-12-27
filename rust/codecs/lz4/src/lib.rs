//! LZ4: raw blocks, frames, the legacy frames of the Linux kernel, and skippable ones.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;
use pparse_codec::{Decoder, Error, Fault, Next, Out, Progress, Reader, malformed, put, truncated, unsupported};
use pparse_digest::{Xxh32, xxh32};

pub const MAGIC: [u8; 4] = [0x04, 0x22, 0x4d, 0x18];
pub const LEGACY: [u8; 4] = [0x02, 0x21, 0x4c, 0x18];
const WINDOW: usize = 64 << 10;
const LEGACY_BLOCK: usize = 8 << 20;
/// No raw block may decode to more: a file made for it can ask for 255 times its size.
const MAX_RAW: usize = 64 << 20;

const CUT: Error = malformed("a block ends inside a sequence");

/// Decode one block to the end of `out`, to at most `most` bytes. `history` is how much of `out` it may refer to.
pub fn block(b: &[u8], out: &mut Out, history: usize, most: usize) -> Result<(), Error> {
    let start = out.len();
    let mut at = 0;
    // A length that goes on after its four bits.
    let length = |at: &mut usize, four: u8| -> Result<usize, Error> {
        let mut n = usize::from(four);
        if four == 15 {
            loop {
                let c = *b.get(*at).ok_or(CUT)?;
                *at += 1;
                n += usize::from(c);
                if c < 255 {
                    break;
                }
            }
        }
        Ok(n)
    };
    loop {
        let token = *b.get(at).ok_or(CUT)?;
        at += 1;
        let n = length(&mut at, token >> 4)?;
        let text = b.get(at..at.saturating_add(n)).ok_or(CUT)?;
        at += n;
        if out.len() - start + n > most {
            return Err(malformed("a block is longer than its frame says"));
        }
        out.extend(text);
        if at == b.len() {
            return Ok(());
        }
        let distance = usize::from(u16::from_le_bytes([b[at], *b.get(at + 1).ok_or(CUT)?]));
        at += 2;
        let n = length(&mut at, token & 15)? + 4;
        let made = out.len() - start;
        if made + n > most {
            return Err(malformed("a block is longer than its frame says"));
        }
        if distance > made + history || !out.copy(distance, n) {
            return Err(malformed("a block refers to before the beginning"));
        }
    }
}

/// One block and nothing around it, as other formats have them.
#[derive(Clone, Default)]
pub struct Raw {
    done: bool,
}

impl Decoder for Raw {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        if self.done {
            return Ok((0, Next::Done));
        }
        if !last {
            return Ok((0, Next::More(data.len() * 2 + 64)));
        }
        if data.is_empty() {
            return Err(truncated("there is no block"));
        }
        self.done = true;
        let made = block(data, out, 0, MAX_RAW);
        // Nothing says how long a block is, so if it ends too early, it was cut.
        made.map(|()| (data.len(), Next::Done)).map_err(|e| if e == CUT { (Fault::Truncated, e.1) } else { e })
    }
    fn save(&self, w: &mut Vec<u8>) {
        w.push(self.done.into());
    }
    fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.done = r.u8()? == 1;
        Some(())
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum At {
    /// A frame, or the end.
    #[default]
    Frame,
    Block,
    LegacyBlock,
    /// So many bytes of a skippable frame.
    Skip,
}

#[derive(Clone, Default)]
pub struct Framed {
    at: At,
    /// Frames that ended.
    frames: u64,
    /// What the header of the frame says.
    independent: bool,
    checked_blocks: bool,
    checked: bool,
    size: Option<u64>,
    most: usize,
    made: u64,
    skip: u64,
    /// Of what the frame has given, if it has a checksum.
    hash: Xxh32,
}

impl Framed {
    fn header(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        if data.is_empty() && last && self.frames > 0 {
            return Ok((0, Next::Done));
        }
        let need = |n: usize| if last { Err(truncated("the data ends inside a header")) } else { Ok((0, Next::More(n))) };
        // What follows the last frame is for the caller, who knows how much was used.
        let other = |m: [u8; 4]| data.iter().zip(m).any(|(a, b)| *a != b);
        if self.frames > 0 && other(MAGIC) && other(LEGACY) && other([data[0] & 0x0f | 0x50, 0x2a, 0x4d, 0x18]) {
            return Ok((0, Next::Done));
        }
        let Some(magic) = data.first_chunk::<4>() else { return need(4) };
        if *magic == LEGACY {
            (self.at, self.frames) = (At::LegacyBlock, self.frames + 1);
            return Ok((4, Next::Again));
        }
        if magic[0] & 0xf0 == 0x50 && magic[1..] == [0x2a, 0x4d, 0x18] {
            let Some(n) = data.get(4..8) else { return need(8) };
            (self.at, self.skip, self.frames) = (At::Skip, u32::from_le_bytes([n[0], n[1], n[2], n[3]]).into(), self.frames + 1);
            return Ok((8, Next::Again));
        }
        if *magic != MAGIC {
            return Err(malformed("it does not begin like an lz4 frame"));
        }
        let Some(&[flags, block]) = data.get(4..6).and_then(|b| b.first_chunk()) else { return need(7) };
        let (sized, dictionary) = (flags & 8 != 0, flags & 1 != 0);
        let n = 6 + if sized { 8 } else { 0 } + if dictionary { 4 } else { 0 };
        if data.len() <= n {
            return need(n + 1);
        }
        if (xxh32(&data[4..n]) >> 8) as u8 != data[n] {
            return Err(malformed("the header of a frame does not have the checksum that is stored with it"));
        }
        if flags >> 6 != 1 || flags & 2 != 0 || block & 0x8f != 0 || block >> 4 < 4 {
            return Err(unsupported("a frame has a version that is not known"));
        }
        if dictionary {
            return Err(unsupported("a frame needs a dictionary"));
        }
        (self.independent, self.checked_blocks, self.checked) = (flags & 0x20 != 0, flags & 0x10 != 0, flags & 4 != 0);
        self.size = sized.then(|| Reader::new(&data[6..14]).u64()).flatten();
        self.most = 1 << (2 * (block >> 4) + 8);
        (self.at, self.made, self.hash) = (At::Block, 0, Xxh32::default());
        out.set_window(if self.independent { 0 } else { WINDOW });
        Ok((n + 1, Next::Again))
    }

    fn block(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        let need = |n: usize| if last { Err(truncated("the data ends inside a frame")) } else { Ok((0, Next::More(n))) };
        let word = |at: usize| data.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let Some(size) = word(0) else { return need(4) };
        if size == 0 {
            let n = if self.checked { 8 } else { 4 };
            if data.len() < n {
                return need(n);
            }
            if self.size.is_some_and(|s| s != self.made) {
                return Err(malformed("a frame does not have the length that it says"));
            }
            if self.checked && word(4) != Some(self.hash.finish()) {
                return Err(malformed("a frame does not have the checksum that is stored with it"));
            }
            (self.at, self.frames) = (At::Frame, self.frames + 1);
            return Ok((n, Next::Again));
        }
        let (stored, size) = (size >> 31 == 1, (size & 0x7fff_ffff) as usize);
        if size > self.most {
            return Err(malformed("a block is longer than its frame says"));
        }
        let end = 4 + size + if self.checked_blocks { 4 } else { 0 };
        if data.len() < end {
            // What there is of it, once no more comes.
            if last && !self.checked_blocks && data.len() > 4 {
                let start = out.len();
                let b = &data[4..data.len().min(4 + size)];
                if stored {
                    out.extend(b);
                } else {
                    let _ = block(b, out, start.min(WINDOW), self.most);
                }
            }
            return need(end);
        }
        let b = &data[4..4 + size];
        if self.checked_blocks && word(4 + size) != Some(xxh32(b)) {
            return Err(malformed("a block does not have the checksum that is stored with it"));
        }
        let start = out.len();
        if stored {
            out.extend(b);
        } else {
            block(b, out, if self.independent { 0 } else { (self.made.min(WINDOW as u64) as usize).min(start) }, self.most)?;
        }
        self.made += (out.len() - start) as u64;
        if self.checked {
            self.hash.update(out.since(start));
        }
        Ok((end, Next::Again))
    }

    /// Blocks of 8 MiB with their length and nothing else; another magic begins the next frame.
    fn legacy(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        if data.is_empty() && last {
            self.at = At::Frame;
            return Ok((0, Next::Again));
        }
        let need = |n: usize| if last { Err(truncated("the data ends inside a frame")) } else { Ok((0, Next::More(n))) };
        let Some(head) = data.first_chunk::<4>() else { return need(4) };
        if *head == LEGACY || *head == MAGIC || (head[0] & 0xf0 == 0x50 && head[1..] == [0x2a, 0x4d, 0x18]) {
            self.at = At::Frame;
            return Ok((0, Next::Again));
        }
        let size = u32::from_le_bytes(*head) as usize;
        if size > LEGACY_BLOCK + LEGACY_BLOCK / 255 + 16 {
            return Err(malformed("a block is longer than a frame of this kind can have"));
        }
        if data.len() < 4 + size {
            return need(4 + size);
        }
        out.set_window(0);
        block(&data[4..4 + size], out, 0, LEGACY_BLOCK)?;
        Ok((4 + size, Next::Again))
    }
}

impl Decoder for Framed {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        match self.at {
            At::Frame => self.header(data, last, out),
            At::Block => self.block(data, last, out),
            At::LegacyBlock => self.legacy(data, last, out),
            At::Skip => {
                let n = self.skip.min(data.len() as u64);
                self.skip -= n;
                if self.skip == 0 {
                    self.at = At::Frame;
                    return Ok((n as usize, Next::Again));
                }
                if last { Err(truncated("the data ends inside a frame")) } else { Ok((n as usize, Next::More(1))) }
            }
        }
    }

    fn boundary(&self) -> bool {
        match self.at {
            At::Frame | At::LegacyBlock => true,
            At::Block => self.independent || self.made == 0,
            At::Skip => false,
        }
    }

    fn save(&self, w: &mut Vec<u8>) {
        w.extend_from_slice(&[self.at as u8, self.independent.into(), self.checked_blocks.into(), self.checked.into(), self.size.is_some().into()]);
        for n in [self.frames, self.size.unwrap_or(0), self.most as u64, self.made, self.skip] {
            put(w, n);
        }
        w.extend_from_slice(&self.hash.save());
    }

    fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.at = [At::Frame, At::Block, At::LegacyBlock, At::Skip].get(usize::from(r.u8()?)).copied()?;
        (self.independent, self.checked_blocks, self.checked) = (r.u8()? == 1, r.u8()? == 1, r.u8()? == 1);
        let sized = r.u8()? == 1;
        self.frames = r.u64()?;
        self.size = Some(r.u64()?).filter(|_| sized);
        (self.most, self.made, self.skip) = (r.size()?, r.u64()?, r.u64()?);
        self.hash = Xxh32::load(&r.array()?);
        Some(())
    }
}
