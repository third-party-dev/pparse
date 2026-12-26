//! bzip2: blocks of up to 900 kB, each Huffman coded, move-to-front coded and sorted (Burrows-Wheeler), at any bit.
//!
//! A block is decoded once all of it is there. A damaged one ends the stream with an error, although the next could be found by its magic: nothing
//! says how long the text of a block is, so what follows would get wrong offsets.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use pparse_codec::{Decoder, Error, Next, Out, Progress, Reader, malformed, put, truncated, unsupported};

const BLOCK: u64 = 0x3141_5926_5359;
const END: u64 = 0x1772_4538_5090;
const MAX_BITS: usize = 20;
/// Codes of up to so many bits are looked up at once.
const QUICK: usize = 10;
const GROUP: usize = 50;
/// How much output one call makes.
const PIECE: usize = 4 << 20;
/// No block of 900 kB needs more: 18002 groups of 50 symbols with 20 bits, and the tables.
const LONGEST: usize = (18002 * GROUP * MAX_BITS) / 8 + 40_000;

/// The checksum: that of zip with the bits the other way round.
static CRC: [u32; 256] = {
    let mut t = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u32) << 24;
        let mut k = 0;
        while k < 8 {
            c = if c >> 31 == 1 { c << 1 ^ 0x04c1_1db7 } else { c << 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

struct Bits<'a> {
    b: &'a [u8],
    /// The next byte, and the bits that were taken from the ones before it.
    at: usize,
    word: u64,
    have: u32,
}

/// The input ends.
struct Short;

impl<'a> Bits<'a> {
    fn new(b: &'a [u8], bit: u32) -> Bits<'a> {
        let mut s = Bits { b, at: 0, word: 0, have: 0 };
        s.fill();
        s.have = s.have.saturating_sub(bit);
        s
    }

    fn fill(&mut self) {
        while self.have <= 56 {
            let Some(b) = self.b.get(self.at) else { return };
            self.word = self.word << 8 | u64::from(*b);
            (self.at, self.have) = (self.at + 1, self.have + 8);
        }
    }

    /// At most 32.
    fn take(&mut self, n: u32) -> Result<u32, Short> {
        if self.have < n {
            self.fill();
            if self.have < n {
                return Err(Short);
            }
        }
        self.have -= n;
        Ok((self.word >> self.have) as u32 & ((1u64 << n) - 1) as u32)
    }

    /// Bits that were taken.
    fn used(&self) -> usize {
        self.at * 8 - self.have as usize
    }
}

/// A Huffman code: canonical, the shortest codes first.
struct Code {
    /// For the next [`QUICK`] bits: the symbol and its length, or 0.
    quick: Vec<u16>,
    /// By length: the first code that is too large for it, with the bits above the longest shifted out, and what to add to get the place in `order`.
    limit: [i64; MAX_BITS + 2],
    base: [i64; MAX_BITS + 2],
    order: Vec<u16>,
}

impl Code {
    fn new(lengths: &[u8]) -> Code {
        let mut c = Code { quick: vec![0; 1 << QUICK], limit: [0; MAX_BITS + 2], base: [0; MAX_BITS + 2], order: Vec::new() };
        let mut code = 0i64;
        for n in 1..=MAX_BITS {
            c.base[n] = c.order.len() as i64 - code;
            for (s, _) in lengths.iter().enumerate().filter(|(_, l)| **l as usize == n) {
                if n <= QUICK {
                    let from = (code as usize) << (QUICK - n);
                    let to = (from + (1 << (QUICK - n))).min(1 << QUICK);
                    c.quick.get_mut(from..to).into_iter().flatten().for_each(|q| *q = (s as u16) << 5 | n as u16);
                }
                c.order.push(s as u16);
                code += 1;
            }
            c.limit[n] = code;
            code <<= 1;
        }
        c
    }

    fn next(&self, b: &mut Bits) -> Result<Option<u16>, Short> {
        if b.have < MAX_BITS as u32 {
            b.fill();
        }
        if b.have >= QUICK as u32 {
            let q = self.quick[(b.word >> (b.have - QUICK as u32)) as usize & ((1 << QUICK) - 1)];
            if q != 0 {
                b.have -= u32::from(q & 31);
                return Ok(Some(q >> 5));
            }
        }
        let mut code = 0i64;
        for n in 1..=MAX_BITS {
            code = code << 1 | i64::from(b.take(1)?);
            if code < self.limit[n] {
                return Ok(usize::try_from(code + self.base[n]).ok().and_then(|i| self.order.get(i)).copied());
            }
        }
        Ok(None)
    }
}

/// A block that is being written out.
#[derive(Clone)]
struct Block {
    /// The sorted text: a byte, and above it where the next one is.
    text: Vec<u32>,
    at: u32,
    left: usize,
    /// How often the last byte came one after the other, and the repeats of it still to write.
    run: u8,
    last: u8,
    repeat: u16,
    crc: u32,
    stored: u32,
    /// Bits of input.
    used: usize,
    made: u64,
}

enum Fail {
    Short,
    Bad(Error),
}

impl From<Short> for Fail {
    fn from(_: Short) -> Fail {
        Fail::Short
    }
}

const fn bad<T>(what: &'static str) -> Result<T, Fail> {
    Err(Fail::Bad(malformed(what)))
}

/// A block behind its magic.
fn block(b: &mut Bits, size: usize) -> Result<Block, Fail> {
    let stored = b.take(32)?;
    if b.take(1)? == 1 {
        return Err(Fail::Bad(unsupported("the block is randomised, as bzip2 did it before 1.0")));
    }
    let start = b.take(24)?;
    let rows = b.take(16)?;
    let mut used = Vec::with_capacity(256);
    for i in (0..16).filter(|i| rows >> (15 - i) & 1 == 1) {
        let row = b.take(16)?;
        used.extend((0..16).filter(|j| row >> (15 - j) & 1 == 1).map(|j| (i * 16 + j) as u8));
    }
    let symbols = used.len() + 2;
    let (tables, groups) = (b.take(3)? as usize, b.take(15)? as usize);
    if used.is_empty() || !(2..=6).contains(&tables) || groups == 0 {
        return bad("a block has a damaged header");
    }
    let mut order = [0, 1, 2, 3, 4, 5];
    let mut selectors = Vec::with_capacity(groups);
    for _ in 0..groups {
        let mut n = 0;
        while b.take(1)? == 1 {
            n += 1;
            if n >= tables {
                return bad("a block has a damaged header");
            }
        }
        order[..=n].rotate_right(1);
        selectors.push(order[0]);
    }
    let mut codes = Vec::with_capacity(tables);
    for _ in 0..tables {
        let mut n = b.take(5)?;
        let mut lengths = Vec::with_capacity(symbols);
        for _ in 0..symbols {
            loop {
                if !(1..=MAX_BITS as u32).contains(&n) {
                    return bad("a block has a damaged table of codes");
                }
                if b.take(1)? == 0 {
                    break;
                }
                n = if b.take(1)? == 0 { n + 1 } else { n - 1 };
            }
            lengths.push(n as u8);
        }
        codes.push(Code::new(&lengths));
    }
    let mut text: Vec<u32> = Vec::with_capacity(size);
    let mut counts = [0u32; 256];
    let (mut run, mut weight) = (0usize, 1usize);
    'all: for s in selectors {
        for _ in 0..GROUP {
            let Some(symbol) = codes[s].next(b)? else { return bad("a block has a code that is not in its table") };
            if symbol < 2 {
                run += weight << symbol;
                weight <<= 1;
                if run > size {
                    return bad("a block is longer than the stream says");
                }
                continue;
            }
            if run > 0 {
                if text.len() + run > size {
                    return bad("a block is longer than the stream says");
                }
                let first = used[0];
                counts[first as usize] += run as u32;
                text.resize(text.len() + run, first.into());
                (run, weight) = (0, 1);
            }
            let place = symbol as usize - 1;
            if place == symbols - 2 {
                break 'all;
            }
            if text.len() >= size {
                return bad("a block is longer than the stream says");
            }
            used[..=place].rotate_right(1);
            counts[used[0] as usize] += 1;
            text.push(used[0].into());
        }
        if run >= size {
            return bad("a block is longer than the stream says");
        }
    }
    if start as usize >= text.len() {
        return bad("a block begins outside itself");
    }
    // How many of the text are before each byte: then where each one is followed.
    let mut before = 0;
    for c in &mut counts {
        (*c, before) = (before, before + *c);
    }
    for i in 0..text.len() {
        let c = (text[i] & 255) as usize;
        text[counts[c] as usize] |= (i as u32) << 8;
        counts[c] += 1;
    }
    let at = text[start as usize] >> 8;
    Ok(Block { left: text.len(), text, at, run: 0, last: 0, repeat: 0, crc: !0, stored, used: b.used(), made: 0 })
}

impl Block {
    /// Up to `n` bytes. False at the end.
    fn write(&mut self, out: &mut Out, n: usize) -> bool {
        let start = out.len();
        let mut crc = self.crc;
        loop {
            if self.repeat > 0 {
                out.fill(self.last, self.repeat.into());
                for _ in 0..self.repeat {
                    crc = crc << 8 ^ CRC[(crc >> 24) as usize ^ self.last as usize];
                }
                (self.repeat, self.run) = (0, 0);
            }
            if self.left == 0 || out.len() - start >= n {
                break;
            }
            let x = self.text[self.at as usize];
            (self.at, self.left) = (x >> 8, self.left - 1);
            let b = x as u8;
            if self.run == 4 {
                (self.repeat, self.run) = (b.into(), 0);
                continue;
            }
            self.run = if b == self.last && self.run > 0 { self.run + 1 } else { 1 };
            self.last = b;
            crc = crc << 8 ^ CRC[(crc >> 24) as usize ^ b as usize];
            out.push(b);
        }
        self.crc = crc;
        self.made += (out.len() - start) as u64;
        self.left > 0
    }
}

#[derive(Clone, Default)]
pub struct Bzip2 {
    /// Of the stream that is being read: blocks have so many times 100 kB. 0 before a header.
    level: u8,
    /// Bits of the next byte that belong to what was before it.
    bit: u8,
    crc: u32,
    /// Streams that ended.
    streams: u64,
    /// Of the block that begins here: bytes that were written.
    made: u64,
    /// Not saved: it is decoded again.
    block: Option<Block>,
}

impl Bzip2 {
    fn header(&mut self, data: &[u8], last: bool) -> Progress {
        if self.streams > 0 && data.is_empty() && last {
            return Ok((0, Next::Done));
        }
        if data.len() < 4 && !last {
            return Ok((0, Next::More(4)));
        }
        let level = match data {
            [b'B', b'Z', b'h', n @ b'1'..=b'9', ..] => n - b'0',
            _ if data.len() < 4 && b"BZh".starts_with(&data[..data.len().min(3)]) => return Err(truncated("the data ends inside the header")),
            // What follows the last stream is not looked at, as bzip2 does it.
            _ if self.streams > 0 => return Ok((0, Next::Done)),
            _ => return Err(malformed("it does not begin like a bzip2 stream")),
        };
        (self.level, self.bit, self.crc) = (level, 0, 0);
        Ok((4, Next::Again))
    }
}

impl Decoder for Bzip2 {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        if self.level == 0 {
            return self.header(data, last);
        }
        let short = || {
            if last {
                Err(truncated("the data ends inside a block"))
            } else if data.len() > LONGEST {
                Err(malformed("a block does not end"))
            } else {
                Ok((0, Next::More(data.len() * 2 + 32)))
            }
        };
        if self.block.is_none() {
            let mut b = Bits::new(data, self.bit.into());
            let (Ok(high), Ok(low)) = (b.take(24), b.take(24)) else { return short() };
            match u64::from(high) << 24 | u64::from(low) {
                BLOCK => match block(&mut b, self.level as usize * 100_000) {
                    Ok(x) => self.block = Some(x),
                    Err(Fail::Short) => return short(),
                    Err(Fail::Bad(e)) => return Err(e),
                },
                END => {
                    let Ok(crc) = b.take(32) else { return short() };
                    if crc != self.crc {
                        return Err(malformed("the stream does not have the checksum that is stored with it"));
                    }
                    self.level = 0;
                    self.streams += 1;
                    return Ok((b.used().div_ceil(8), Next::Again));
                }
                _ => return Err(malformed("there is no block where one should be")),
            }
        }
        let Some(b) = &mut self.block else { return Ok((0, Next::Again)) };
        // Written already, before the state was saved.
        while b.made < self.made {
            let start = out.len();
            let more = b.write(out, (self.made - b.made).min(PIECE as u64) as usize);
            out.truncate(start);
            if !more {
                break;
            }
        }
        let more = b.write(out, PIECE);
        self.made = b.made;
        if more {
            return Ok((0, Next::Again));
        }
        let (crc, stored, used) = (!b.crc, b.stored, b.used);
        self.crc = self.crc.rotate_left(1) ^ stored;
        (self.block, self.made) = (None, 0);
        self.bit = (used % 8) as u8;
        if crc != stored {
            return Err(malformed("a block does not have the checksum that is stored with it"));
        }
        Ok((used / 8, Next::Again))
    }

    fn boundary(&self) -> bool {
        self.block.is_none()
    }

    fn save(&self, w: &mut Vec<u8>) {
        w.extend_from_slice(&[self.level, self.bit]);
        for n in [self.crc.into(), self.streams, self.made] {
            put(w, n);
        }
    }

    fn load(&mut self, r: &mut Reader) -> Option<()> {
        (self.level, self.bit) = (r.u8()?, r.u8()?);
        (self.crc, self.streams, self.made, self.block) = (r.u64()? as u32, r.u64()?, r.u64()?, None);
        (self.level < 10 && self.bit < 8).then_some(())
    }
}
