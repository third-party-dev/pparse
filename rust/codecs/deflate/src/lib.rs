//! Resumable inflate (RFC 1951, with the RFC 1950 zlib wrapper as an option) for `no_std`.
//!
//! * Input arrives in slices of any size, including one byte at a time; output goes to a caller
//!   buffer of any size, including one byte. Neither bound changes the decoded bytes.
//! * Exact positions: `bits_in()` is the number of input bits used so far (a whole number of bytes
//!   minus the unused low bits of the last byte read); `bytes_out()` the output bytes produced.
//! * Memory is bounded: the 32 KiB window, the code tables, and a few words.
//! * Checkpoints: at a block boundary (`at_block_boundary()`) the decoder state is the input bit
//!   position and the window; `Inflater::resume` rebuilds a decoder from them.
//! * The decoder never uses more input than it needs: bytes are pulled one at a time, when a bit is
//!   wanted, so after `Status::Done` the first unused input byte is exactly where the stream ended.
//! * Far from the ends of the input and the output, `fast` decodes with tables. It gives back the whole
//!   bytes that it has not used, and leaves what is rare or wrong to the code that goes bit by bit, so
//!   nobody can tell from the outside, or from what `save` writes, which of the two has run.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;

pub const WINDOW: usize = 32768;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// A bare deflate stream.
    Raw,
    /// RFC 1950: two header bytes before and an Adler-32 after.
    Zlib,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    BadBlockType,
    BadStoredLength,
    BadCodeLengths,
    BadCode,
    BadDistance,
    BadZlibHeader,
    UnsupportedDictionary,
    BadChecksum,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// All the input given is used; call again with more.
    NeedInput,
    /// The output buffer is full; call again with room.
    OutputFull,
    /// The stream is complete (and its trailer, for zlib).
    Done,
    /// Only with `set_stop_at_boundary`: a non-final block just ended, the next block header has not
    /// been read; a checkpoint can be taken now (`at_block_boundary`, `save`).
    Boundary,
    Failed(Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub consumed: usize,
    pub produced: usize,
    pub status: Status,
}

#[derive(Clone)]
struct Huffman {
    /// Number of codes of each length 0..=15.
    count: [u16; 16],
    /// Symbols ordered by code.
    symbol: [u16; 288],
}

impl Huffman {
    fn new() -> Huffman {
        Huffman { count: [0; 16], symbol: [0; 288] }
    }

    /// Builds from code lengths, as zlib does: over-subscribed sets and incomplete ones are errors,
    /// except an empty set and (when `allow_single`) a lone code of length 1 (RFC 1951 permits it for
    /// the literal and distance codes, not for the code-length code).
    fn build(&mut self, lengths: &[u8], allow_single: bool) -> Result<(), Error> {
        self.count = [0; 16];
        for &l in lengths {
            self.count[l as usize] += 1;
        }
        let mut left: i32 = 1;
        for len in 1..16 {
            left <<= 1;
            left -= self.count[len] as i32;
            if left < 0 {
                return Err(Error::BadCodeLengths);
            }
        }
        let total: u32 = self.count[1..].iter().map(|c| *c as u32).sum();
        if left > 0 && total > 0 && !(allow_single && total == 1 && self.count[1] == 1) {
            return Err(Error::BadCodeLengths);
        }
        let mut offs = [0u16; 16];
        for len in 1..15 {
            offs[len + 1] = offs[len] + self.count[len];
        }
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                self.symbol[offs[l as usize] as usize] = sym as u16;
                offs[l as usize] += 1;
            }
        }
        Ok(())
    }
}

/// Bits that index a [`Table`].
const LOOKUP: u32 = 10;
/// The most that a symbol of `fast` takes: a length and a distance, with 5 and 13 extra bits.
const MOST_BITS: u32 = 2 * LOOKUP + 18;
const MOST_OUT: usize = 258;

/// For the next bits of the input, `symbol << 4 | length` of the code that they begin with; 0 if it is longer than `LOOKUP`, or none.
type Table = [u16; 1 << LOOKUP];

fn table(h: &Huffman, out: &mut Table) {
    out.fill(0);
    let (mut code, mut index) = (0u32, 0usize);
    for len in 1..=LOOKUP {
        for _ in 0..h.count[len as usize] {
            // Codes are written from their first bit on.
            let first = (code.reverse_bits() >> (32 - len)) as usize;
            for e in out.iter_mut().skip(first).step_by(1 << len) {
                *e = h.symbol[index] << 4 | len as u16;
            }
            code += 1;
            index += 1;
        }
        code <<= 1;
    }
}

/// Bits accumulated for the code being decoded: the code so far, how many bits, and the
/// canonical-decode cursors (all zero between symbols).
#[derive(Clone, Copy, Default)]
struct Partial {
    code: i32,
    first: i32,
    index: i32,
    len: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sym {
    LitLen,
    Dist,
}

#[derive(Clone, Copy)]
enum State {
    ZHeader,
    BlockHeader,
    StoredAlign,
    StoredLen,
    Stored(u32),
    DynCounts,
    DynCodeLens(u8),
    DynLengths,
    DynRepeat(u16),
    /// Decoding a literal/length symbol.
    Code,
    LenExtra(u16),
    DistCode(u16),
    DistExtra(u16, u16),
    /// Copying `len` bytes from `dist` back.
    Copy(u16, u16),
    ZTrailer(u8),
    Done,
    Failed(Error),
}

const LBASE: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEXT: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289,
    16385, 24577,
];
const DEXT: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
const CL_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];


pub struct Inflater {
    format: Format,
    state: State,
    /// Bits read but not yet used, least significant first.
    acc: u64,
    nbits: u32,
    /// Bits of the first byte to discard (after `resume`).
    skip: u8,
    bytes_in: u64,
    bytes_out: u64,
    last: bool,
    partial: Partial,
    lit: Box<Huffman>,
    dist: Box<Huffman>,
    cl: Box<Huffman>,
    /// Those of `lit` and `dist`, if they were made for this block.
    tables: Option<Box<[Table; 2]>>,
    tables_fit: bool,
    window: Box<[u8; WINDOW]>,
    /// Valid bytes in the window (up to WINDOW) and the next write position.
    wlen: usize,
    wpos: usize,
    hlit: usize,
    hdist: usize,
    hclen: usize,
    cl_lens: [u8; 19],
    lens: Box<[u8; 320]>,
    nlens: usize,
    adler_a: u32,
    adler_b: u32,
    zsum: u32,
    fixed_block: bool,
    stop_at_boundary: bool,
    boundary_pending: bool,
}

impl Inflater {
    pub fn new(format: Format) -> Inflater {
        Inflater {
            format,
            state: if format == Format::Zlib { State::ZHeader } else { State::BlockHeader },
            acc: 0,
            nbits: 0,
            skip: 0,
            bytes_in: 0,
            bytes_out: 0,
            last: false,
            partial: Partial::default(),
            lit: Box::new(Huffman::new()),
            dist: Box::new(Huffman::new()),
            cl: Box::new(Huffman::new()),
            tables: None,
            tables_fit: false,
            window: Box::new([0; WINDOW]),
            wlen: 0,
            wpos: 0,
            hlit: 0,
            hdist: 0,
            hclen: 0,
            cl_lens: [0; 19],
            lens: Box::new([0; 320]),
            nlens: 0,
            adler_a: 1,
            adler_b: 0,
            zsum: 0,
            fixed_block: false,
            stop_at_boundary: false,
            boundary_pending: false,
        }
    }

    /// A raw-deflate decoder positioned at a block boundary: `bit_offset` bits of the first input byte
    /// it will be given are already used, and `window` is the last up to 32 KiB of output. Positions
    /// it reports (`bits_in`, `bytes_out`) count from this point.
    pub fn resume(window: &[u8], bit_offset: u8) -> Inflater {
        let mut i = Inflater::new(Format::Raw);
        let w = if window.len() > WINDOW { &window[window.len() - WINDOW..] } else { window };
        i.window[..w.len()].copy_from_slice(w);
        i.wlen = w.len();
        i.wpos = w.len() % WINDOW;
        i.skip = bit_offset & 7;
        i
    }

    /// Input bits used so far, counted from the first byte given.
    pub fn bits_in(&self) -> u64 {
        self.bytes_in * 8 - self.nbits as u64
    }

    /// Input bytes given so far.
    pub fn bytes_in(&self) -> u64 {
        self.bytes_in
    }

    pub fn bytes_out(&self) -> u64 {
        self.bytes_out
    }

    pub fn is_done(&self) -> bool {
        matches!(self.state, State::Done)
    }

    /// At the start of a block header (a point a checkpoint can be taken): the byte holding the next
    /// bit, counted from the first byte given, and how many bits of it are used.
    pub fn at_block_boundary(&self) -> Option<(u64, u8)> {
        if !matches!(self.state, State::BlockHeader) || self.nbits >= 8 {
            return None;
        }
        if self.nbits == 0 {
            Some((self.bytes_in, 0))
        } else {
            Some((self.bytes_in - 1, (8 - self.nbits) as u8))
        }
    }

    /// The last up to 32 KiB of output, oldest first.
    pub fn window_bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(self.wlen);
        if self.wlen < WINDOW {
            v.extend_from_slice(&self.window[..self.wlen]);
        } else {
            v.extend_from_slice(&self.window[self.wpos..]);
            v.extend_from_slice(&self.window[..self.wpos]);
        }
        v
    }

    /// Makes `inflate` return `Status::Boundary` after each non-final block.
    pub fn set_stop_at_boundary(&mut self, on: bool) {
        self.stop_at_boundary = on;
    }

    /// The whole decoder state, for a later `load` (a plugin keeps it in a message).
    pub fn save(&self, o: &mut Vec<u8>) {
        let (tag, a, b) = match self.state {
            State::ZHeader => (0u8, 0u32, 0u32),
            State::BlockHeader => (1, 0, 0),
            State::StoredAlign => (2, 0, 0),
            State::StoredLen => (3, 0, 0),
            State::Stored(n) => (4, n, 0),
            State::DynCounts => (5, 0, 0),
            State::DynCodeLens(i) => (6, i as u32, 0),
            State::DynLengths => (7, 0, 0),
            State::DynRepeat(s) => (8, s as u32, 0),
            State::Code => (9, 0, 0),
            State::LenExtra(s) => (10, s as u32, 0),
            State::DistCode(l) => (11, l as u32, 0),
            State::DistExtra(l, s) => (12, l as u32, s as u32),
            State::Copy(l, d) => (13, l as u32, d as u32),
            State::ZTrailer(i) => (14, i as u32, 0),
            State::Done => (15, 0, 0),
            State::Failed(_) => (16, 0, 0),
        };
        o.push(if self.format == Format::Zlib { 1 } else { 0 });
        o.push(tag);
        o.extend_from_slice(&a.to_le_bytes());
        o.extend_from_slice(&b.to_le_bytes());
        o.extend_from_slice(&self.acc.to_le_bytes());
        o.extend_from_slice(&self.nbits.to_le_bytes());
        o.push(self.skip);
        o.extend_from_slice(&self.bytes_in.to_le_bytes());
        o.extend_from_slice(&self.bytes_out.to_le_bytes());
        o.push(self.last as u8 | (self.fixed_block as u8) << 1 | (self.boundary_pending as u8) << 2);
        for v in [self.partial.code, self.partial.first, self.partial.index] {
            o.extend_from_slice(&v.to_le_bytes());
        }
        o.extend_from_slice(&self.partial.len.to_le_bytes());
        for v in [self.hlit, self.hdist, self.hclen, self.nlens] {
            o.extend_from_slice(&(v as u16).to_le_bytes());
        }
        o.extend_from_slice(&self.cl_lens);
        o.extend_from_slice(&self.lens[..self.nlens]);
        for v in [self.adler_a, self.adler_b, self.zsum] {
            o.extend_from_slice(&v.to_le_bytes());
        }
        o.extend_from_slice(&(self.wlen as u32).to_le_bytes());
        o.extend_from_slice(&(self.wpos as u32).to_le_bytes());
        o.extend_from_slice(&self.window[..self.wlen.min(WINDOW)]);
    }

    /// Restores a state written by `save`; `None` if the bytes are not one.
    pub fn load(b: &[u8]) -> Option<Inflater> {
        struct R<'a>(&'a [u8]);
        impl<'a> R<'a> {
            fn take(&mut self, n: usize) -> Option<&'a [u8]> {
                if self.0.len() < n {
                    return None;
                }
                let (h, t) = self.0.split_at(n);
                self.0 = t;
                Some(h)
            }
            fn u8(&mut self) -> Option<u8> {
                Some(self.take(1)?[0])
            }
            fn u16(&mut self) -> Option<u16> {
                Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
            }
            fn u32(&mut self) -> Option<u32> {
                Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
            }
            fn i32(&mut self) -> Option<i32> {
                Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
            }
            fn u64(&mut self) -> Option<u64> {
                Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
            }
        }
        let mut r = R(b);
        let format = match r.u8()? {
            0 => Format::Raw,
            1 => Format::Zlib,
            _ => return None,
        };
        let mut i = Inflater::new(format);
        let tag = r.u8()?;
        let (a, bb) = (r.u32()?, r.u32()?);
        i.state = match tag {
            0 => State::ZHeader,
            1 => State::BlockHeader,
            2 => State::StoredAlign,
            3 => State::StoredLen,
            4 => State::Stored(a),
            5 => State::DynCounts,
            6 if a <= 19 => State::DynCodeLens(a as u8),
            7 => State::DynLengths,
            8 if (16..=18).contains(&a) => State::DynRepeat(a as u16),
            9 => State::Code,
            10 if a < 29 => State::LenExtra(a as u16),
            11 if a <= 258 => State::DistCode(a as u16),
            12 if a <= 258 && bb < 30 => State::DistExtra(a as u16, bb as u16),
            13 if a <= 258 && (1..=WINDOW as u32).contains(&bb) => State::Copy(a as u16, bb as u16),
            14 if a <= 4 => State::ZTrailer(a as u8),
            15 => State::Done,
            _ => return None,
        };
        i.acc = r.u64()?;
        i.nbits = r.u32()?;
        i.skip = r.u8()?;
        i.bytes_in = r.u64()?;
        i.bytes_out = r.u64()?;
        let flags = r.u8()?;
        i.last = flags & 1 != 0;
        i.fixed_block = flags & 2 != 0;
        i.boundary_pending = flags & 4 != 0;
        i.partial = Partial { code: r.i32()?, first: r.i32()?, index: r.i32()?, len: r.u32()? };
        i.hlit = r.u16()? as usize;
        i.hdist = r.u16()? as usize;
        i.hclen = r.u16()? as usize;
        i.nlens = r.u16()? as usize;
        if i.nbits > 40 || i.skip > 7 || i.hlit > 286 || i.hdist > 30 || i.hclen > 19 || i.nlens > 320 || i.partial.len > 15 {
            return None;
        }
        i.cl_lens.copy_from_slice(r.take(19)?);
        i.lens[..i.nlens].copy_from_slice(r.take(i.nlens)?);
        i.adler_a = r.u32()? % 65521;
        i.adler_b = r.u32()? % 65521;
        i.zsum = r.u32()?;
        i.wlen = r.u32()? as usize;
        i.wpos = r.u32()? as usize;
        if i.wlen > WINDOW || i.wpos >= WINDOW {
            return None;
        }
        i.window[..i.wlen].copy_from_slice(r.take(i.wlen)?);
        match i.state {
            State::Code | State::LenExtra(_) | State::DistCode(_) | State::DistExtra(..) | State::Copy(..) => {
                if i.fixed_block {
                    i.fixed_tables();
                } else {
                    if i.hlit + i.hdist > i.nlens {
                        return None;
                    }
                    let lens = i.lens.clone();
                    i.lit.build(&lens[..i.hlit], true).ok()?;
                    i.dist.build(&lens[i.hlit..i.hlit + i.hdist], true).ok()?;
                }
            }
            State::DynLengths | State::DynRepeat(_) => {
                let l = i.cl_lens;
                i.cl.build(&l, true).ok()?;
            }
            _ => {}
        }
        Some(i)
    }

    /// Reads `n` (at most 32) bits, if the input has them; otherwise keeps what it could read.
    fn need(&mut self, n: u32, input: &[u8], ipos: &mut usize) -> bool {
        while self.nbits < n {
            let Some(&b) = input.get(*ipos) else { return false };
            *ipos += 1;
            self.bytes_in += 1;
            if self.skip > 0 {
                self.acc |= ((b >> self.skip) as u64) << self.nbits;
                self.nbits += 8 - self.skip as u32;
                self.skip = 0;
            } else {
                self.acc |= (b as u64) << self.nbits;
                self.nbits += 8;
            }
        }
        true
    }

    fn take(&mut self, n: u32) -> u32 {
        let v = (self.acc & ((1u64 << n) - 1)) as u32;
        self.acc >>= n;
        self.nbits -= n;
        v
    }

    /// Decodes one symbol with canonical codes, a bit at a time, resumable.
    fn decode(&mut self, which: Sym, input: &[u8], ipos: &mut usize) -> Result<Option<u16>, Error> {
        loop {
            if self.partial.len >= 15 {
                self.partial = Partial::default();
                return Err(Error::BadCode);
            }
            if !self.need(1, input, ipos) {
                return Ok(None);
            }
            let bit = self.take(1) as i32;
            let h = match which {
                Sym::LitLen => &*self.lit,
                Sym::Dist => &*self.dist,
            };
            let p = &mut self.partial;
            p.code |= bit;
            p.len += 1;
            let count = h.count[p.len as usize] as i32;
            if p.code - count < p.first {
                let s = h.symbol[(p.index + (p.code - p.first)) as usize];
                self.partial = Partial::default();
                return Ok(Some(s));
            }
            p.index += count;
            p.first += count;
            p.first <<= 1;
            p.code <<= 1;
        }
    }

    fn decode_cl(&mut self, input: &[u8], ipos: &mut usize) -> Result<Option<u16>, Error> {
        loop {
            if self.partial.len >= 15 {
                self.partial = Partial::default();
                return Err(Error::BadCode);
            }
            if !self.need(1, input, ipos) {
                return Ok(None);
            }
            let bit = self.take(1) as i32;
            let h = &*self.cl;
            let p = &mut self.partial;
            p.code |= bit;
            p.len += 1;
            let count = h.count[p.len as usize] as i32;
            if p.code - count < p.first {
                let s = h.symbol[(p.index + (p.code - p.first)) as usize];
                self.partial = Partial::default();
                return Ok(Some(s));
            }
            p.index += count;
            p.first += count;
            p.first <<= 1;
            p.code <<= 1;
        }
    }

    fn put(&mut self, out: &mut [u8], opos: &mut usize, b: u8) {
        out[*opos] = b;
        *opos += 1;
        self.window[self.wpos] = b;
        self.wpos = (self.wpos + 1) % WINDOW;
        if self.wlen < WINDOW {
            self.wlen += 1;
        }
        self.bytes_out += 1;
        if self.format == Format::Zlib {
            self.adler_a = (self.adler_a + b as u32) % 65521;
            self.adler_b = (self.adler_b + self.adler_a) % 65521;
        }
    }

    /// Output that `out` has already: the window and the checksum follow in one go.
    fn follow(&mut self, new: &[u8]) {
        self.bytes_out += new.len() as u64;
        let tail = &new[new.len().saturating_sub(WINDOW)..];
        self.wpos = (self.wpos + new.len() - tail.len()) % WINDOW;
        let first = tail.len().min(WINDOW - self.wpos);
        self.window[self.wpos..self.wpos + first].copy_from_slice(&tail[..first]);
        self.window[..tail.len() - first].copy_from_slice(&tail[first..]);
        self.wpos = (self.wpos + tail.len()) % WINDOW;
        self.wlen = (self.wlen + tail.len()).min(WINDOW);
        if self.format == Format::Zlib {
            // So many bytes can be added up before the sums have to be reduced.
            for part in new.chunks(5552) {
                for b in part {
                    self.adler_a += *b as u32;
                    self.adler_b += self.adler_a;
                }
                self.adler_a %= 65521;
                self.adler_b %= 65521;
            }
        }
    }

    /// Whole symbols of a block, while there is input and room for the longest one. It stops before one that `run` has to look at.
    fn fast(&mut self, input: &[u8], ipos: &mut usize, out: &mut [u8], opos: &mut usize) {
        // A saved state can come from anybody: only one that this code leaves behind goes on here.
        let usual = self.nbits < 8 && self.acc >> self.nbits == 0 && self.skip == 0 && self.partial.len == 0;
        if !usual || input.len() - *ipos < 16 || out.len() - *opos < MOST_OUT {
            return;
        }
        let mut tables = self.tables.take().unwrap_or_else(|| Box::new([[0; 1 << LOOKUP]; 2]));
        if !self.tables_fit {
            table(&self.lit, &mut tables[0]);
            table(&self.dist, &mut tables[1]);
            self.tables_fit = true;
        }
        let (begin, from) = (*ipos, *opos);
        let (mut at, mut o) = (begin, from);
        let (mut acc, mut nbits) = (self.acc, self.nbits);
        while out.len() - o >= MOST_OUT {
            if nbits < MOST_BITS {
                let Some(next) = input.get(at..).and_then(|i| i.first_chunk::<8>()) else { break };
                // As many whole bytes as fit into 56 bits.
                let n = (56 - nbits) / 8;
                acc |= (u64::from_le_bytes(*next) & ((1 << (8 * n)) - 1)) << nbits;
                nbits += 8 * n;
                at += n as usize;
            }
            let e = tables[0][acc as usize & ((1 << LOOKUP) - 1)];
            let (s, len) = (e >> 4, e as u32 & 15);
            if len == 0 || s == 256 || s > 285 {
                break;
            }
            if s < 256 {
                out[o] = s as u8;
                o += 1;
                acc >>= len;
                nbits -= len;
                continue;
            }
            // Until all of it is known to be right, the bits stay where they are.
            let (s, mut used) = (s as usize - 257, len);
            let extra = LEXT[s] as u32;
            let length = LBASE[s] as usize + ((acc >> used) as usize & ((1 << extra) - 1));
            used += extra;
            let e = tables[1][(acc >> used) as usize & ((1 << LOOKUP) - 1)];
            let (s, len) = ((e >> 4) as usize, e as u32 & 15);
            if len == 0 || s > 29 {
                break;
            }
            used += len;
            let extra = DEXT[s] as u32;
            let dist = DBASE[s] as usize + ((acc >> used) as usize & ((1 << extra) - 1));
            used += extra;
            let new = o - from;
            if dist > self.wlen + new {
                break;
            }
            // From the window what is older than this call.
            let old = dist.saturating_sub(new).min(length);
            for i in 0..old {
                out[o + i] = self.window[(self.wpos + WINDOW - (dist - new) + i) % WINDOW];
            }
            if old < length {
                let (src, to) = (o + old - dist, o + old);
                if dist >= length - old {
                    out.copy_within(src..src + length - old, to);
                } else {
                    for i in 0..length - old {
                        out[to + i] = out[src + i];
                    }
                }
            }
            o += length;
            acc >>= used;
            nbits -= used;
        }
        // Whole bytes that are not used go back, as if they had not been read.
        let back = nbits / 8;
        nbits -= 8 * back;
        self.acc = acc & ((1 << nbits) - 1);
        self.nbits = nbits;
        *ipos = at - back as usize;
        self.bytes_in += (*ipos - begin) as u64;
        *opos = o;
        self.follow(&out[from..o]);
        self.tables = Some(tables);
    }

    fn fixed_tables(&mut self) {
        let mut l = [0u8; 288];
        for (i, v) in l.iter_mut().enumerate() {
            *v = match i {
                0..=143 => 8,
                144..=255 => 9,
                256..=279 => 7,
                _ => 8,
            };
        }
        let _ = self.lit.build(&l, true);
        let _ = self.dist.build(&[5u8; 32], true);
    }

    fn fail(&mut self, e: Error) -> Status {
        self.state = State::Failed(e);
        Status::Failed(e)
    }

    /// Decodes as much as the input and the output room allow.
    pub fn inflate(&mut self, input: &[u8], out: &mut [u8]) -> Progress {
        let mut ipos = 0usize;
        let mut opos = 0usize;
        let status = self.run(input, &mut ipos, out, &mut opos);
        Progress { consumed: ipos, produced: opos, status }
    }

    fn run(&mut self, input: &[u8], ipos: &mut usize, out: &mut [u8], opos: &mut usize) -> Status {
        loop {
            match self.state {
                State::Done => return Status::Done,
                State::Failed(e) => return Status::Failed(e),
                State::ZHeader => {
                    if !self.need(16, input, ipos) {
                        return Status::NeedInput;
                    }
                    let h = self.take(16);
                    let (cmf, flg) = (h & 0xff, h >> 8);
                    if cmf & 0x0f != 8 || (cmf >> 4) > 7 || ((cmf << 8) | flg) % 31 != 0 {
                        return self.fail(Error::BadZlibHeader);
                    }
                    if flg & 0x20 != 0 {
                        return self.fail(Error::UnsupportedDictionary);
                    }
                    self.state = State::BlockHeader;
                }
                State::BlockHeader => {
                    if self.stop_at_boundary && self.boundary_pending {
                        self.boundary_pending = false;
                        return Status::Boundary;
                    }
                    if !self.need(3, input, ipos) {
                        return Status::NeedInput;
                    }
                    self.last = self.take(1) == 1;
                    match self.take(2) {
                        0 => self.state = State::StoredAlign,
                        1 => {
                            self.fixed_block = true;
                            self.tables_fit = false;
                            self.fixed_tables();
                            self.state = State::Code;
                        }
                        2 => {
                            self.fixed_block = false;
                            self.tables_fit = false;
                            self.state = State::DynCounts;
                        }
                        _ => return self.fail(Error::BadBlockType),
                    }
                }
                State::StoredAlign => {
                    let drop = self.nbits % 8;
                    self.take(drop);
                    self.state = State::StoredLen;
                }
                State::StoredLen => {
                    if !self.need(32, input, ipos) {
                        return Status::NeedInput;
                    }
                    let v = self.take(32);
                    let (len, nlen) = (v & 0xffff, v >> 16);
                    if len != (!nlen & 0xffff) {
                        return self.fail(Error::BadStoredLength);
                    }
                    self.state = State::Stored(len);
                }
                State::Stored(mut left) => {
                    // The accumulator is byte aligned and holds no whole byte here, or only a few.
                    while left > 0 {
                        // Whole bytes in one go.
                        let n = (left as usize).min(out.len() - *opos).min(input.len() - *ipos);
                        if self.nbits == 0 && self.skip == 0 && n > 0 {
                            out[*opos..*opos + n].copy_from_slice(&input[*ipos..*ipos + n]);
                            self.follow(&out[*opos..*opos + n]);
                            *opos += n;
                            *ipos += n;
                            self.bytes_in += n as u64;
                            left -= n as u32;
                            continue;
                        }
                        if *opos == out.len() {
                            self.state = State::Stored(left);
                            return Status::OutputFull;
                        }
                        if !self.need(8, input, ipos) {
                            self.state = State::Stored(left);
                            return Status::NeedInput;
                        }
                        let b = self.take(8) as u8;
                        self.put(out, opos, b);
                        left -= 1;
                    }
                    self.state = self.after_block();
                }
                State::DynCounts => {
                    if !self.need(14, input, ipos) {
                        return Status::NeedInput;
                    }
                    self.hlit = self.take(5) as usize + 257;
                    self.hdist = self.take(5) as usize + 1;
                    self.hclen = self.take(4) as usize + 4;
                    if self.hlit > 286 || self.hdist > 30 {
                        return self.fail(Error::BadCodeLengths);
                    }
                    self.cl_lens = [0; 19];
                    self.state = State::DynCodeLens(0);
                }
                State::DynCodeLens(mut i) => {
                    while (i as usize) < self.hclen {
                        if !self.need(3, input, ipos) {
                            self.state = State::DynCodeLens(i);
                            return Status::NeedInput;
                        }
                        self.cl_lens[CL_ORDER[i as usize]] = self.take(3) as u8;
                        i += 1;
                    }
                    let lens = self.cl_lens;
                    if self.cl.build(&lens, false).is_err() {
                        return self.fail(Error::BadCodeLengths);
                    }
                    self.nlens = 0;
                    self.partial = Partial::default();
                    self.state = State::DynLengths;
                }
                State::DynLengths => {
                    while self.nlens < self.hlit + self.hdist {
                        match self.decode_cl(input, ipos) {
                            Err(e) => return self.fail(e),
                            Ok(None) => return Status::NeedInput,
                            Ok(Some(s)) if s < 16 => {
                                self.lens[self.nlens] = s as u8;
                                self.nlens += 1;
                            }
                            Ok(Some(s)) => {
                                self.state = State::DynRepeat(s);
                                break;
                            }
                        }
                    }
                    if matches!(self.state, State::DynLengths) {
                        let (nl, nd) = (self.hlit, self.hdist);
                        if self.lens[256] == 0 {
                            return self.fail(Error::BadCodeLengths);
                        }
                        let lens = self.lens.clone();
                        if self.lit.build(&lens[..nl], true).is_err() || self.dist.build(&lens[nl..nl + nd], true).is_err() {
                            return self.fail(Error::BadCodeLengths);
                        }
                        self.partial = Partial::default();
                        self.state = State::Code;
                    }
                }
                State::DynRepeat(s) => {
                    let (bits, base) = match s {
                        16 => (2, 3),
                        17 => (3, 3),
                        _ => (7, 11),
                    };
                    if !self.need(bits, input, ipos) {
                        return Status::NeedInput;
                    }
                    let n = self.take(bits) as usize + base;
                    let v = if s == 16 {
                        if self.nlens == 0 {
                            return self.fail(Error::BadCodeLengths);
                        }
                        self.lens[self.nlens - 1]
                    } else {
                        0
                    };
                    if self.nlens + n > self.hlit + self.hdist {
                        return self.fail(Error::BadCodeLengths);
                    }
                    for _ in 0..n {
                        self.lens[self.nlens] = v;
                        self.nlens += 1;
                    }
                    self.state = State::DynLengths;
                }
                State::Code => {
                    self.fast(input, ipos, out, opos);
                    if *opos == out.len() {
                        return Status::OutputFull;
                    }
                    match self.decode(Sym::LitLen, input, ipos) {
                        Err(e) => return self.fail(e),
                        Ok(None) => return Status::NeedInput,
                        Ok(Some(s)) if s < 256 => self.put(out, opos, s as u8),
                        Ok(Some(256)) => self.state = self.after_block(),
                        Ok(Some(s)) if s <= 285 => self.state = State::LenExtra(s - 257),
                        Ok(Some(_)) => return self.fail(Error::BadCode),
                    }
                }
                State::LenExtra(s) => {
                    let eb = LEXT[s as usize] as u32;
                    if !self.need(eb, input, ipos) {
                        return Status::NeedInput;
                    }
                    let len = LBASE[s as usize] + self.take(eb) as u16;
                    self.state = State::DistCode(len);
                }
                State::DistCode(len) => match self.decode(Sym::Dist, input, ipos) {
                    Err(e) => return self.fail(e),
                    Ok(None) => return Status::NeedInput,
                    Ok(Some(s)) if s < 30 => self.state = State::DistExtra(len, s),
                    Ok(Some(_)) => return self.fail(Error::BadCode),
                },
                State::DistExtra(len, s) => {
                    let eb = DEXT[s as usize] as u32;
                    if !self.need(eb, input, ipos) {
                        return Status::NeedInput;
                    }
                    let d = DBASE[s as usize] as usize + self.take(eb) as usize;
                    if d > self.wlen {
                        return self.fail(Error::BadDistance);
                    }
                    self.state = State::Copy(len, d as u16);
                }
                State::Copy(mut len, dist) => {
                    while len > 0 {
                        if *opos == out.len() {
                            self.state = State::Copy(len, dist);
                            return Status::OutputFull;
                        }
                        let b = self.window[(self.wpos + WINDOW - dist as usize) % WINDOW];
                        self.put(out, opos, b);
                        len -= 1;
                    }
                    self.state = State::Code;
                }
                State::ZTrailer(mut i) => {
                    if i == 0 {
                        let drop = self.nbits % 8;
                        self.take(drop);
                    }
                    while i < 4 {
                        if !self.need(8, input, ipos) {
                            self.state = State::ZTrailer(i);
                            return Status::NeedInput;
                        }
                        self.zsum = (self.zsum << 8) | self.take(8);
                        i += 1;
                    }
                    if self.zsum != (self.adler_b << 16 | self.adler_a) {
                        return self.fail(Error::BadChecksum);
                    }
                    self.state = State::Done;
                }
            }
        }
    }

    fn after_block(&mut self) -> State {
        if !self.last {
            self.boundary_pending = true;
            State::BlockHeader
        } else if self.format == Format::Zlib {
            State::ZTrailer(0)
        } else {
            State::Done
        }
    }
}

/// Decompresses everything: a convenience for tests and small inputs.
pub fn inflate_all(format: Format, input: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let mut inf = Inflater::new(format);
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    let mut pos = 0;
    loop {
        let p = inf.inflate(&input[pos..], &mut buf);
        pos += p.consumed;
        out.extend_from_slice(&buf[..p.produced]);
        if out.len() > limit {
            return Err(Error::BadCode);
        }
        match p.status {
            Status::Done => return Ok(out),
            Status::Failed(e) => return Err(e),
            Status::NeedInput if pos >= input.len() => return Err(Error::BadCode),
            _ => {}
        }
    }
}
