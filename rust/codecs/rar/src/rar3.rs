//! Version 3, of RAR 2.9 to 4: LZ77 with Huffman codes, or PPMd, in one stream of bits.
//!
//! ```text
//! table:   (at a byte) 1 bit: PPMd
//!   LZ:    1 bit: the code lengths are added to the ones before; the lengths
//!   PPMd:  7 bits of flags (0x20: a new model, with 1 byte: its memory in MB - 1; 0x40: 1 byte: the escape; low 5: the order)
//! symbol:  < 256 a byte; 256 the end of the file or new tables; 257 a filter; 258 the last match again; 259.. a match at one of the
//!          last four distances; 263.. two bytes from near; 271.. a match
//! PPMd:    a byte, but after the escape: 0 new tables, 2 the end, 3 a filter (not supported), 4 a match, 5 a run of the last byte
//! ```

use crate::bits::{Bits, Table, read_lengths};
use crate::filters::WORK;
use crate::{Filter, Run, Step};
use alloc::vec::Vec;
use pparse_codec::{Error, Reader, malformed, put, put_bytes, unsupported};
use pparse_digest::crc32;
use pparse_ppmd::{Model, Range};

const MAIN: usize = 299;
const DISTANCE: usize = MAIN + 60;
const LOW: usize = DISTANCE + 17;
const ALL: usize = LOW + 28;
/// The longest distance that can be written, and a bit more.
pub const REACH: u64 = (4 << 20) + (1 << 19);
const TABLES: usize = 2048;
const SYMBOL: usize = 32;
/// Of PPMd, for an escape and the five symbols behind it.
const ITEM: usize = 1024;

const NEAR: [(u32, u32); 8] = [(0, 2), (4, 2), (8, 3), (16, 4), (32, 5), (64, 6), (128, 6), (192, 6)];

/// What a length begins at, and the bits that are added.
fn length(b: &mut Bits, slot: usize) -> Result<usize, Error> {
    match slot {
        0..8 => Ok(slot),
        8..28 => {
            let extra = slot / 4 - 1;
            Ok(((4 | slot & 3) << extra) + b.bits(extra as u32) as usize)
        }
        _ => Err(malformed("a match has a length that cannot be")),
    }
}

/// As [`length`].
fn distance(slot: usize) -> Result<(usize, u32), Error> {
    match slot {
        0..4 => Ok((slot, 0)),
        4..36 => {
            let extra = slot / 2 - 1;
            // The largest have 16 bits.
            Ok(((2 | slot & 1) << extra, extra as u32))
        }
        36..48 => Ok(((slot - 32) << 16, 16)),
        48..60 => Ok(((slot - 44) << 18, 18)),
        _ => Err(malformed("a match has a distance that cannot be")),
    }
}

/// A program of the virtual machine, by its length and crc32.
#[derive(Clone)]
struct Program {
    print: u64,
    length: u32,
}

/// The arithmetic decoder of PPMd.
#[derive(Clone, Copy, Default)]
struct Coder {
    low: u32,
    range: u32,
    code: u32,
}

struct Ranges<'a> {
    c: Coder,
    data: &'a [u8],
    at: usize,
}

impl Range for Ranges<'_> {
    fn threshold(&mut self, total: u32) -> u32 {
        self.c.range /= total.max(1);
        self.c.code.wrapping_sub(self.c.low).checked_div(self.c.range).unwrap_or(u32::MAX)
    }

    fn decode(&mut self, start: u32, size: u32) {
        let c = &mut self.c;
        c.low = c.low.wrapping_add(start.wrapping_mul(c.range));
        c.range = c.range.wrapping_mul(size);
        loop {
            if (c.low ^ c.low.wrapping_add(c.range)) >= 1 << 24 {
                if c.range >= 0x8000 {
                    break;
                }
                c.range = c.low.wrapping_neg() & 0x7fff;
            }
            c.code = c.code << 8 | u32::from(self.data.get(self.at).copied().unwrap_or(0));
            self.at += 1;
            c.range <<= 8;
            c.low <<= 8;
            // Only damaged data: it would never end.
            if self.at > self.data.len() + 64 {
                break;
            }
        }
    }

    fn bit(&mut self, zero: u32) -> bool {
        let one = self.threshold(1 << 14) >= zero;
        if one { self.decode(zero, (1 << 14) - zero) } else { self.decode(0, zero) }
        one
    }
}

#[derive(Clone)]
pub struct State {
    /// A table comes next.
    fresh: bool,
    /// The end of the file was read.
    ended: bool,
    lengths: Vec<u8>,
    main: Table,
    distance: Table,
    low: Table,
    repeat: Table,
    old: [usize; 4],
    last: (usize, usize),
    last_low: usize,
    low_repeats: u32,
    programs: Vec<Program>,
    program: usize,
    /// The model, once there was one; it is used now if `coder` is there.
    model: Option<Model>,
    coder: Option<Coder>,
    escape: u8,
}

impl Default for State {
    fn default() -> State {
        State {
            fresh: true,
            ended: false,
            lengths: alloc::vec![0; ALL],
            main: Table::default(),
            distance: Table::default(),
            low: Table::default(),
            repeat: Table::default(),
            old: [0; 4],
            last: (0, 0),
            last_low: 0,
            low_repeats: 0,
            programs: Vec::new(),
            program: 0,
            model: None,
            coder: None,
            escape: 2,
        }
    }
}

const CUT: Error = malformed("the file ends before it is as long as it says");

impl State {
    pub fn next_file(&mut self) {
        self.ended = false;
        // The model goes on, but not its stream of bits.
        self.fresh |= self.coder.is_some();
    }

    fn build(&mut self) -> Result<(), Error> {
        let l = &self.lengths;
        self.main = Table::new(&l[..MAIN], 10)?;
        self.distance = Table::new(&l[MAIN..DISTANCE], 7)?;
        self.low = Table::new(&l[DISTANCE..LOW], 7)?;
        self.repeat = Table::new(&l[LOW..], 7)?;
        Ok(())
    }

    pub fn step(&mut self, run: &mut Run, data: &[u8]) -> Result<Step, Error> {
        let full = data.len() as u64 == run.pack;
        let need = |n: usize| (!full && data.len() < n).then_some(Ok(Step::Need(n)));
        let all = run.text.written() >= run.text.end;
        if self.ended && !all {
            return Err(CUT);
        }
        let mut b = Bits { data, at: run.bit };
        if all {
            // The mark at the end says whether the next file has its own tables.
            if !self.ended && !self.fresh && self.coder.is_none() {
                if let Some(n) = need(SYMBOL) {
                    return n;
                }
                if b.symbol(&self.main) == 256 && b.bits(1) == 0 {
                    let fresh = b.bits(1) == 1;
                    self.fresh = fresh && !b.over();
                }
            }
            (run.skip, run.bit) = (true, 0);
            return Ok(Step::Used(0));
        }
        if self.fresh {
            if let Some(n) = need(TABLES) {
                return n;
            }
            b.at = b.at.next_multiple_of(8);
            self.table(&mut b)?;
            return if b.over() { Err(CUT) } else { Ok(run.used(b.at)) };
        }
        let stop = run.text.end.min(run.text.written() + (1 << 16));
        if let Some(coder) = self.coder {
            return match need(ITEM) {
                Some(n) => n,
                None => self.predicted(run, data, coder, full, stop),
            };
        }
        if let Some(n) = need(SYMBOL) {
            return n;
        }
        let safe = if full { usize::MAX } else { (data.len() - SYMBOL) * 8 + 7 };
        let begin = b.at;
        // Behind the end of the data there are only zeros, and not every symbol writes something.
        while run.text.written() < stop && b.at <= safe && !b.over() && !self.fresh && !self.ended {
            let at = b.at;
            let symbol = b.symbol(&self.main);
            match symbol {
                0..256 => run.text.buf.push(symbol as u8),
                256 => {
                    if b.bits(1) == 1 {
                        self.fresh = true;
                    } else {
                        self.fresh = b.bits(1) == 1;
                        // Not at the end, it does nothing.
                        self.ended = run.text.written() >= run.text.end;
                    }
                }
                257 => {
                    let flags = b.bits(8);
                    let n = match flags & 7 {
                        6 => b.bits(8) + 7,
                        7 => b.bits(16),
                        n => n + 1,
                    } as usize;
                    let end = b.at / 8 + n + 2;
                    if !full && end > data.len() {
                        if at == begin {
                            return Ok(Step::Need(end));
                        }
                        b.at = at;
                        break;
                    }
                    if b.at + n * 8 > data.len() * 8 {
                        return Err(CUT);
                    }
                    let code: Vec<u8> = (0..n).map(|_| b.bits(8) as u8).collect();
                    self.filter(run, &code, flags)?;
                }
                _ => self.matched(run, &mut b, symbol)?,
            }
        }
        if b.over() {
            return Err(CUT);
        }
        run.check()?;
        Ok(run.used(b.at))
    }

    fn matched(&mut self, run: &mut Run, b: &mut Bits, symbol: usize) -> Result<(), Error> {
        let (d, n) = match symbol {
            258 if self.last.1 == 0 => return Ok(()),
            258 => self.last,
            259..=262 => {
                self.old[..=symbol - 259].rotate_right(1);
                let slot = b.symbol(&self.repeat);
                (self.old[0], length(b, slot)? + 2)
            }
            _ => {
                let (d, n) = if let Some((from, bits)) = NEAR.get(symbol - 263) {
                    ((from + 1 + b.bits(*bits)) as usize, 2)
                } else {
                    self.far(b, symbol - 271)?
                };
                self.old.rotate_right(1);
                self.old[0] = d;
                (d, n)
            }
        };
        self.last = (d, n);
        run.text.copy(d, n)
    }

    fn far(&mut self, b: &mut Bits, slot: usize) -> Result<(usize, usize), Error> {
        let n = length(b, slot)? + 3;
        let slot = b.symbol(&self.distance);
        let (mut d, extra) = distance(slot)?;
        d += 1;
        if slot > 9 {
            d += (b.bits(extra - 4) << 4) as usize;
            if self.low_repeats > 0 {
                self.low_repeats -= 1;
            } else {
                match b.symbol(&self.low) {
                    16 => self.low_repeats = 15,
                    low => self.last_low = low,
                }
            }
            d += self.last_low;
        } else {
            d += b.bits(extra) as usize;
        }
        Ok((d, n + usize::from(d >= 0x2000) + usize::from(d >= 0x4_0000)))
    }

    fn table(&mut self, b: &mut Bits) -> Result<(), Error> {
        self.fresh = false;
        if b.bits(1) == 1 {
            return self.model(b);
        }
        self.coder = None;
        (self.last_low, self.low_repeats) = (0, 0);
        if b.bits(1) == 0 {
            self.lengths.fill(0);
        }
        read_lengths(b, &mut self.lengths)?;
        self.build()
    }

    fn model(&mut self, b: &mut Bits) -> Result<(), Error> {
        let flags = b.bits(7);
        let memory = if flags & 0x20 != 0 { (b.bits(8) as usize + 1) << 20 } else { 0 };
        let escape = (flags & 0x40 != 0).then(|| b.bits(8) as u8);
        if memory > 0 {
            let order = (flags & 0x1f) + 1;
            let order = if order > 16 { 16 + (order - 16) * 3 } else { order };
            match &mut self.model {
                Some(m) => m.renew(memory, order)?,
                None => self.model = Some(Model::new(memory, order)?),
            }
        }
        let model = self.model.as_mut().ok_or(malformed("there is no PPMd model to go on with"))?;
        if let Some(e) = escape {
            model.set_escape(e);
        }
        self.escape = escape.unwrap_or(2);
        let code = b.bits(32);
        if code == u32::MAX {
            return Err(malformed("the PPMd data begins with what cannot be"));
        }
        self.coder = Some(Coder { low: 0, range: u32::MAX, code });
        Ok(())
    }

    fn predicted(&mut self, run: &mut Run, data: &[u8], coder: Coder, full: bool, stop: u64) -> Result<Step, Error> {
        let model = self.model.as_mut().ok_or(CUT)?;
        let mut r = Ranges { c: coder, data, at: 0 };
        let safe = if full { usize::MAX } else { data.len() - ITEM };
        let mut next = |r: &mut Ranges| model.symbol(r)?.ok_or(malformed("the PPMd data has an end where it cannot be"));
        while run.text.written() < stop && r.at <= safe {
            let symbol = next(&mut r)?;
            if symbol != self.escape {
                run.text.buf.push(symbol);
                continue;
            }
            match next(&mut r)? {
                0 => {
                    (self.fresh, self.coder) = (true, None);
                    break;
                }
                2 => {
                    self.ended = true;
                    break;
                }
                3 => return Err(unsupported("a filter inside PPMd data is not supported")),
                4 => {
                    let d = next(&mut r)? as usize * 65536 + next(&mut r)? as usize * 256 + next(&mut r)? as usize;
                    let n = next(&mut r)? as usize;
                    run.text.copy(d + 2, n + 32)?;
                }
                5 => {
                    let n = next(&mut r)? as usize;
                    run.text.copy(1, n + 4)?;
                }
                _ => run.text.buf.push(symbol),
            }
        }
        // The decoder reads ahead.
        if r.at > data.len() + 8 {
            return Err(CUT);
        }
        run.check()?;
        if self.coder.is_some() {
            self.coder = Some(r.c);
        }
        Ok(Step::Used(r.at.min(data.len())))
    }

    fn filter(&mut self, run: &mut Run, code: &[u8], flags: u32) -> Result<(), Error> {
        let mut b = Bits { data: code, at: 0 };
        let filters = &mut run.text.filters;
        let count = self.programs.len();
        if flags & 0x80 != 0 {
            let n = number(&mut b) as usize;
            if n == 0 {
                filters.clear();
                self.programs.clear();
            }
            self.program = n.saturating_sub(1);
            if self.program > count {
                return Err(malformed("a filter has no program"));
            }
        }
        let known = self.programs.get(self.program).cloned();
        let mut start = u64::from(number(&mut b)) + run.text.base + run.text.buf.len() as u64;
        if flags & 0x40 != 0 {
            start += 258;
        }
        let length = if flags & 0x20 != 0 { number(&mut b) } else { known.as_ref().map_or(0, |p| p.length) };
        let mut args = [0; 7];
        if flags & 0x10 != 0 {
            let mask = b.bits(7);
            for (i, a) in args.iter_mut().enumerate() {
                if mask >> i & 1 == 1 {
                    *a = number(&mut b);
                }
            }
        }
        let print = match known {
            Some(p) => p.print,
            None => {
                let size = number(&mut b);
                if size == 0 || size as usize > code.len() {
                    return Err(malformed("the program of a filter has a size that cannot be"));
                }
                let body: Vec<u8> = (0..size).map(|_| b.bits(8) as u8).collect();
                if body.iter().fold(0, |v, b| v ^ b) != 0 {
                    return Err(malformed("the check byte of a filter's program is wrong"));
                }
                self.programs.push(Program { print: u64::from(size) << 32 | u64::from(crc32(&body)), length: 0 });
                self.program = self.programs.len() - 1;
                self.programs[self.program].print
            }
        };
        self.programs[self.program].length = length;
        if flags & 8 != 0 {
            b.at += number(&mut b) as usize * 8;
        }
        if b.over() {
            return Err(malformed("the description of a filter is cut short"));
        }
        let length = u64::from(length);
        if length > WORK {
            return Err(malformed("a filter is for more than its memory holds"));
        }
        let fits = match filters.last() {
            Some(f) => start >= f.start + f.length || (start, length) == (f.start, f.length),
            None => start >= run.text.emit,
        };
        if !fits {
            return Err(malformed("the parts that filters are for overlap"));
        }
        filters.push(Filter { start, length, kind: print, args: [args[0], args[1]] });
        Ok(())
    }

    pub fn save(&self, w: &mut Vec<u8>) {
        let c = self.coder.unwrap_or_default();
        let old = self.old.map(|d| d as u64);
        for n in [self.fresh.into(), self.ended.into(), self.last.0 as u64, self.last.1 as u64, self.last_low as u64, self.low_repeats.into()] {
            put(w, n);
        }
        old.iter().for_each(|d| put(w, *d));
        for n in [self.program as u64, self.escape.into(), self.coder.is_some().into(), c.low.into(), c.range.into(), c.code.into()] {
            put(w, n);
        }
        put_bytes(w, &self.lengths);
        put(w, self.programs.len() as u64);
        for p in &self.programs {
            put(w, p.print);
            put(w, p.length.into());
        }
        put(w, self.model.is_some().into());
        if let Some(m) = &self.model {
            m.save(w);
        }
    }

    pub fn load(&mut self, r: &mut Reader) -> Option<()> {
        (self.fresh, self.ended) = (r.u64()? == 1, r.u64()? == 1);
        self.last = (r.size()?, r.size()?);
        (self.last_low, self.low_repeats) = (r.size()?, r.u64()? as u32);
        for d in &mut self.old {
            *d = r.size()?;
        }
        (self.program, self.escape) = (r.size()?, r.u64()? as u8);
        let some = r.u64()? == 1;
        let c = Coder { low: r.u64()? as u32, range: r.u64()? as u32, code: r.u64()? as u32 };
        self.coder = some.then_some(c);
        self.lengths = r.bytes()?.to_vec();
        if self.lengths.len() != ALL {
            return None;
        }
        self.build().ok()?;
        self.programs.clear();
        for _ in 0..r.size()? {
            self.programs.push(Program { print: r.u64()?, length: r.u64()? as u32 });
        }
        self.model = if r.u64()? == 1 { Some(Model::read(r)?) } else { None };
        Some(())
    }
}

/// A number in the description of a filter.
fn number(b: &mut Bits) -> u32 {
    match b.bits(2) {
        0 => b.bits(4),
        1 => match b.bits(8) {
            v @ 16.. => v,
            v => 0xffff_ff00 | v << 4 | b.bits(4),
        },
        2 => b.bits(16),
        _ => b.bits(32),
    }
}
