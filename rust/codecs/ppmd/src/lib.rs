//! PPMd variant H (PPMd7): prediction by the last few bytes, as 7z and RAR 3 use it. The two differ in the arithmetic decoder.
//!
//! The model is a tree of contexts in one block of memory, with offsets for pointers. When the memory is full, the model starts over, so
//! the allocator has to do exactly what the original one (by Dmitry Shkarin, in the public domain) does.
//!
//! ```text
//! context (12 bytes): u16 states, u16 sum of frequencies, u32 where the states are, u32 the context of one byte less
//!                     with one state, that lies at offset 2
//! state (6 bytes):    u8 symbol, u8 frequency, u32 the context that follows, or a place in the text
//! free block (12):    u16 0, u16 units, u32 next, u32 previous; in the lists of free blocks the first four bytes are the next
//! ```
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use pparse_codec::{Decoder, Error, Fault, MAX_WINDOW, Next, Out, Progress, Reader, malformed, put, put_bytes, truncated};

const MAX_ORDER: usize = 64;
const MAX_FREQ: u32 = 124;
const UNIT: usize = 12;
const STATE: usize = 6;
const INDEXES: usize = 38;
const PERIOD_BITS: u32 = 7;
/// Input that no symbol is longer than: a few bytes for each order.
pub const LONGEST: usize = 512;

/// Units of a block, by the number of its list.
static UNITS: [u8; INDEXES] = {
    let mut t = [0; INDEXES];
    let (mut i, mut k) = (0, 0);
    while i < INDEXES {
        k += if i >= 12 { 4 } else { (i >> 2) + 1 };
        t[i] = k as u8;
        i += 1;
    }
    t
};

/// The list whose blocks have at least 1 more unit than the index.
static LIST: [u8; 128] = {
    let mut t = [0; 128];
    let (mut i, mut k) = (0, 0);
    while k < 128 {
        while UNITS[i] as usize <= k {
            i += 1;
        }
        t[k] = i as u8;
        k += 1;
    }
    t
};

static SEE_ROW: [u8; 256] = {
    let mut t = [0, 1, 2].as_slice();
    let mut out = [0; 256];
    let mut i = 0;
    while let [a, rest @ ..] = t {
        out[i] = *a;
        i += 1;
        t = rest;
    }
    let (mut m, mut k) = (3, 1);
    while i < 256 {
        out[i] = m;
        k -= 1;
        if k == 0 {
            m += 1;
            k = m as i32 - 2;
        }
        i += 1;
    }
    out
};

/// The arithmetic decoder.
pub trait Range {
    /// Where in `total` the code is.
    fn threshold(&mut self, total: u32) -> u32;
    fn decode(&mut self, start: u32, size: u32);
    /// A bit that is 0 with a probability of `zero` in 2^14.
    fn bit(&mut self, zero: u32) -> bool;
}

#[derive(Clone, Copy, Default)]
struct See {
    sum: u16,
    shift: u8,
    count: u8,
}

#[derive(Clone, Default)]
pub struct Model {
    mem: Vec<u8>,
    size: usize,
    order: u32,
    /// Nothing is at 0: the memory begins here.
    align: usize,
    free: Vec<u32>,
    text: usize,
    high: usize,
    low: usize,
    units: usize,
    glue: u8,
    fall: u32,
    run: i32,
    first_run: i32,
    before: u32,
    escape: u32,
    flag: usize,
    /// The contexts: of the last symbol, and the longest one.
    min: usize,
    max: usize,
    found: usize,
    bins: Vec<u16>,
    see: Vec<See>,
}

struct Full;

fn high_bits(symbol: u8) -> usize {
    if symbol >= 0x40 { 8 } else { 0 }
}

const BAD: Error = malformed("the data cannot be of this model");

impl Model {
    /// Begin a model with so many bytes of memory.
    pub fn new(size: usize, order: u32) -> Result<Model, Error> {
        if size > MAX_WINDOW {
            return Err((Fault::Limit, "the model needs more memory than is allowed"));
        }
        if size < 2048 || !(2..=MAX_ORDER as u32).contains(&order) {
            return Err(malformed("the model has properties that cannot be"));
        }
        let align = 4 - (size & 3);
        let mut m = Model { mem: vec![0; align + size + UNIT], size, order, align, ..Model::default() };
        m.restart();
        Ok(m)
    }

    /// Begin again, maybe with other properties. What was guessed about escapes stays, as in RAR.
    pub fn renew(&mut self, size: usize, order: u32) -> Result<(), Error> {
        if size == self.size && (2..=MAX_ORDER as u32).contains(&order) {
            self.order = order;
            self.restart();
        } else {
            let escape = self.escape;
            *self = Model { mem: Vec::new(), ..Model::default() };
            *self = Model::new(size, order)?;
            self.escape = escape;
        }
        Ok(())
    }

    /// RAR sets the guess about escapes to the byte that it escapes with.
    pub fn set_escape(&mut self, escape: u8) {
        self.escape = escape.into();
    }

    fn u16(&self, at: usize) -> u32 {
        u32::from(u16::from_le_bytes([self.mem[at], self.mem[at + 1]]))
    }
    fn set16(&mut self, at: usize, v: u32) {
        self.mem[at..at + 2].copy_from_slice(&(v as u16).to_le_bytes());
    }
    fn u32(&self, at: usize) -> usize {
        u32::from_le_bytes([self.mem[at], self.mem[at + 1], self.mem[at + 2], self.mem[at + 3]]) as usize
    }
    fn set32(&mut self, at: usize, v: usize) {
        self.mem[at..at + 4].copy_from_slice(&(v as u32).to_le_bytes());
    }
    fn freq(&self, state: usize) -> u32 {
        self.mem[state + 1].into()
    }
    fn swap(&mut self, a: usize, b: usize) {
        for i in 0..STATE {
            self.mem.swap(a + i, b + i);
        }
    }

    /// Start over with the same properties.
    pub fn restart(&mut self) {
        self.free = vec![0; INDEXES];
        self.text = self.align;
        self.high = self.text + self.size;
        self.units = self.high - self.size / 8 / UNIT * 7 * UNIT;
        self.low = self.units;
        self.glue = 0;
        self.fall = self.order;
        self.first_run = -(self.order.min(12) as i32) - 1;
        self.run = self.first_run;
        self.before = 0;
        self.high -= UNIT;
        let c = self.high;
        (self.min, self.max) = (c, c);
        self.set32(c + 8, 0);
        self.set16(c, 256);
        self.set16(c + 2, 257);
        let states = self.low;
        self.found = states;
        self.low += 128 * UNIT;
        self.set32(c + 4, states);
        for i in 0..256 {
            let s = states + i * STATE;
            self.mem[s] = i as u8;
            self.mem[s + 1] = 1;
            self.set32(s + 2, 0);
        }
        const ESCAPES: [u16; 8] = [0x3cdd, 0x1f3f, 0x59bf, 0x48f3, 0x64a1, 0x5abc, 0x6632, 0x6051];
        self.bins = (0..128 * 64).map(|i| (1 << 14) - ESCAPES[i % 8] / (i as u16 / 64 + 2)).collect();
        self.see = (0..25 * 16).map(|i| See { sum: (5 * (i as u16 / 16) + 10) << (PERIOD_BITS - 4), shift: PERIOD_BITS as u8 - 4, count: 4 }).collect();
        self.flag = 0;
    }

    // Memory.

    fn insert(&mut self, block: usize, list: usize) {
        self.set32(block, self.free[list] as usize);
        self.free[list] = block as u32;
    }

    fn remove(&mut self, list: usize) -> usize {
        let block = self.free[list] as usize;
        self.free[list] = self.u32(block) as u32;
        block
    }

    /// Give back `units` at `at`, in one block or two.
    fn give(&mut self, at: usize, units: usize) {
        let mut i = usize::from(LIST[units - 1]);
        if usize::from(UNITS[i]) != units {
            i -= 1;
            let k = usize::from(UNITS[i]);
            self.insert(at + k * UNIT, units - k - 1);
        }
        self.insert(at, i);
    }

    fn split(&mut self, at: usize, old: usize, new: usize) {
        self.give(at + usize::from(UNITS[new]) * UNIT, usize::from(UNITS[old] - UNITS[new]));
    }

    /// Join free blocks that lie next to each other.
    fn join(&mut self) {
        let head = self.align + self.size;
        let mut n = head;
        self.glue = 255;
        for i in 0..INDEXES {
            let mut next = core::mem::take(&mut self.free[i]) as usize;
            while next != 0 {
                let block = next;
                self.set32(block + 4, n);
                self.set32(n + 8, block);
                n = block;
                next = self.u32(block);
                self.set16(block, 0);
                self.set16(block + 2, UNITS[i].into());
            }
        }
        self.set16(head, 1);
        self.set32(head + 4, n);
        self.set32(n + 8, head);
        if self.low != self.high {
            self.set16(self.low, 1);
        }
        while n != head {
            let mut units = self.u16(n + 2);
            loop {
                let other = n + units as usize * UNIT;
                units += self.u16(other + 2);
                if self.u16(other) != 0 || units >= 0x10000 {
                    break;
                }
                let (before, next) = (self.u32(other + 8), self.u32(other + 4));
                self.set32(before + 4, next);
                self.set32(next + 8, before);
                self.set16(n + 2, units);
            }
            n = self.u32(n + 4);
        }
        n = self.u32(head + 4);
        while n != head {
            let next = self.u32(n + 4);
            let mut units = self.u16(n + 2) as usize;
            while units > 128 {
                self.insert(n, INDEXES - 1);
                units -= 128;
                n += 128 * UNIT;
            }
            self.give(n, units);
            n = next;
        }
    }

    fn alloc_rare(&mut self, list: usize) -> Result<usize, Full> {
        if self.glue == 0 {
            self.join();
            if self.free[list] != 0 {
                return Ok(self.remove(list));
            }
        }
        match (list + 1..INDEXES).find(|i| self.free[*i] != 0) {
            Some(i) => {
                let block = self.remove(i);
                self.split(block, i, list);
                Ok(block)
            }
            None => {
                let size = usize::from(UNITS[list]) * UNIT;
                self.glue = self.glue.wrapping_sub(1);
                if self.units - self.text <= size {
                    return Err(Full);
                }
                self.units -= size;
                Ok(self.units)
            }
        }
    }

    fn alloc(&mut self, list: usize) -> Result<usize, Full> {
        if self.free[list] != 0 {
            return Ok(self.remove(list));
        }
        let size = usize::from(UNITS[list]) * UNIT;
        if size <= self.high - self.low {
            self.low += size;
            return Ok(self.low - size);
        }
        self.alloc_rare(list)
    }

    fn alloc_context(&mut self) -> Result<usize, Full> {
        if self.high != self.low {
            self.high -= UNIT;
            Ok(self.high)
        } else if self.free[0] != 0 {
            Ok(self.remove(0))
        } else {
            self.alloc_rare(0)
        }
    }

    fn shrink(&mut self, old: usize, units: usize, fewer: usize) -> usize {
        let (a, b) = (usize::from(LIST[units - 1]), usize::from(LIST[fewer - 1]));
        if a == b {
            return old;
        }
        if self.free[b] != 0 {
            let new = self.remove(b);
            self.mem.copy_within(old..old + fewer * UNIT, new);
            self.insert(old, a);
            return new;
        }
        self.split(old, a, b);
        old
    }

    // The model.

    /// The state of `symbol` in a context that has it.
    fn state_of(&self, context: usize, symbol: u8) -> usize {
        if self.u16(context) == 1 {
            return context + 2;
        }
        let mut s = self.u32(context + 4);
        while self.mem[s] != symbol {
            s += STATE;
        }
        s
    }

    fn successors(&mut self, skip: bool) -> Result<usize, Full> {
        let mut c = self.min;
        let up = self.u32(self.found + 2);
        let symbol = self.mem[self.found];
        let (mut states, mut n) = ([0usize; MAX_ORDER + 1], 0);
        if !skip {
            states[0] = self.found;
            n = 1;
        }
        loop {
            let suffix = self.u32(c + 8);
            if suffix == 0 {
                break;
            }
            c = suffix;
            let s = self.state_of(c, symbol);
            let next = self.u32(s + 2);
            if next != up {
                c = next;
                if n == 0 {
                    return Ok(c);
                }
                break;
            }
            if n > MAX_ORDER {
                return Err(Full);
            }
            states[n] = s;
            n += 1;
        }
        let up_symbol = self.mem[up];
        let freq = if self.u16(c) == 1 {
            self.freq(c + 2)
        } else {
            let cf = self.freq(self.state_of(c, up_symbol)) - 1;
            let s0 = self.u16(c + 2).wrapping_sub(self.u16(c)).wrapping_sub(cf);
            1 + if 2 * cf <= s0 { u32::from(5 * cf > s0) } else { (2 * cf + 3 * s0 - 1) / (2 * s0).max(1) }
        };
        for s in states[..n].iter().rev() {
            let new = self.alloc_context()?;
            self.set16(new, 1);
            self.mem[new + 2] = up_symbol;
            self.mem[new + 3] = freq as u8;
            self.set32(new + 4, up + 1);
            self.set32(new + 8, c);
            self.set32(s + 2, new);
            c = new;
        }
        Ok(c)
    }

    fn update(&mut self) {
        if self.try_update().is_err() {
            self.restart();
        }
    }

    fn try_update(&mut self) -> Result<(), Full> {
        let symbol = self.mem[self.found];
        let freq = self.freq(self.found);
        let mut next = self.u32(self.found + 2);
        let suffix = self.u32(self.min + 8);
        if freq < MAX_FREQ / 4 && suffix != 0 {
            let c = suffix;
            let mut s = self.state_of(c, symbol);
            if self.u16(c) == 1 {
                if self.mem[s + 1] < 32 {
                    self.mem[s + 1] += 1;
                }
            } else {
                if s != self.u32(c + 4) && self.mem[s + 1] >= self.mem[s - STATE + 1] {
                    self.swap(s, s - STATE);
                    s -= STATE;
                }
                if self.freq(s) < MAX_FREQ - 9 {
                    self.mem[s + 1] += 2;
                    self.set16(c + 2, self.u16(c + 2) + 2);
                }
            }
        }
        if self.fall == 0 {
            let c = self.successors(true)?;
            (self.min, self.max) = (c, c);
            self.set32(self.found + 2, c);
            return Ok(());
        }
        self.mem[self.text] = symbol;
        self.text += 1;
        let mut successor = self.text;
        if self.text >= self.units {
            return Err(Full);
        }
        if next != 0 {
            if next <= successor {
                next = self.successors(false)?;
            }
            self.fall -= 1;
            if self.fall == 0 {
                successor = next;
                self.text -= usize::from(self.max != self.min);
            }
        } else {
            self.set32(self.found + 2, successor);
            next = self.min;
        }
        let ns = self.u16(self.min);
        let freq = self.freq(self.found);
        let s0 = self.u16(self.min + 2).wrapping_sub(ns).wrapping_sub(freq.wrapping_sub(1));
        let mut c = self.max;
        while c != self.min {
            let n = self.u16(c);
            let mut sum;
            if n != 1 {
                if n & 1 == 0 {
                    let units = n as usize / 2;
                    let i = usize::from(LIST[units - 1]);
                    if i != usize::from(LIST[units]) {
                        let new = self.alloc(i + 1)?;
                        let old = self.u32(c + 4);
                        self.mem.copy_within(old..old + units * UNIT, new);
                        self.insert(old, i);
                        self.set32(c + 4, new);
                    }
                }
                sum = self.u16(c + 2);
                sum += u32::from(2 * n < ns) + 2 * u32::from(4 * n <= ns && sum <= 8 * n);
            } else {
                let s = self.alloc(0)?;
                self.mem.copy_within(c + 2..c + 2 + STATE, s);
                self.set32(c + 4, s);
                let f = self.freq(s);
                let f = if f < MAX_FREQ / 4 - 1 { f * 2 } else { MAX_FREQ - 4 };
                self.mem[s + 1] = f as u8;
                sum = f + self.escape + u32::from(ns > 3);
            }
            let mut cf = 2 * freq * (sum + 6);
            let sf = s0.wrapping_add(sum);
            if cf < sf.wrapping_mul(6) {
                cf = 1 + u32::from(cf > sf) + u32::from(cf >= 4 * sf);
                sum += 3;
            } else {
                cf = 4 + [9, 12, 15].iter().map(|k| u32::from(cf >= sf.wrapping_mul(*k))).sum::<u32>();
                sum += cf;
            }
            self.set16(c + 2, sum);
            let s = self.u32(c + 4) + n as usize * STATE;
            self.set32(s + 2, successor);
            self.mem[s] = symbol;
            self.mem[s + 1] = cf as u8;
            self.set16(c, n + 1);
            c = self.u32(c + 8);
        }
        (self.max, self.min) = (next, next);
        Ok(())
    }

    fn rescale(&mut self) {
        let c = self.min;
        let states = self.u32(c + 4);
        let n = self.u16(c) as usize;
        // The one that was found goes to the front.
        self.mem[states..self.found + STATE].rotate_right(STATE);
        let mut s = states;
        let mut escape = self.u16(c + 2).wrapping_sub(self.freq(s));
        let more = u32::from(self.fall != 0);
        let f = (self.freq(s) + 4 + more) >> 1;
        self.mem[s + 1] = f as u8;
        let mut sum = f;
        for _ in 1..n {
            s += STATE;
            escape = escape.wrapping_sub(self.freq(s));
            let f = (self.freq(s) + more) >> 1;
            self.mem[s + 1] = f as u8;
            sum += f;
            let mut to = s;
            while to > states && f > self.freq(to - STATE) {
                to -= STATE;
            }
            self.mem[to..s + STATE].rotate_right(STATE);
        }
        if self.mem[s + 1] == 0 {
            let mut gone = 0;
            while self.mem[s + 1] == 0 && s > states {
                gone += 1;
                s -= STATE;
            }
            escape = escape.wrapping_add(gone as u32);
            let left = n - gone;
            self.set16(c, left as u32);
            let (units, fewer) = (n.div_ceil(2), left.div_ceil(2));
            if left == 1 {
                let (symbol, mut f, next) = (self.mem[states], self.freq(states), self.u32(states + 2));
                loop {
                    f -= f >> 1;
                    escape >>= 1;
                    if escape <= 1 {
                        break;
                    }
                }
                self.insert(states, LIST[units - 1].into());
                self.found = c + 2;
                self.mem[c + 2] = symbol;
                self.mem[c + 3] = f as u8;
                self.set32(c + 4, next);
                return;
            }
            if units != fewer {
                let new = self.shrink(states, units, fewer);
                self.set32(c + 4, new);
            }
        }
        self.set16(c + 2, sum.wrapping_add(escape).wrapping_sub(escape >> 1));
        self.found = self.u32(c + 4);
    }

    fn next_context(&mut self) {
        let c = self.u32(self.found + 2);
        if self.fall == 0 && c > self.text {
            (self.min, self.max) = (c, c);
        } else {
            self.update();
        }
    }

    /// The next byte; `None` is the mark at the end.
    pub fn symbol(&mut self, r: &mut impl Range) -> Result<Option<u8>, Error> {
        let mut c = self.min;
        let mut n = self.u16(c);
        // The symbols that it is not.
        let mut not = [false; 256];
        if n != 1 {
            let mut s = self.u32(c + 4);
            let sum = self.u16(c + 2);
            let count = r.threshold(sum);
            let mut high = self.freq(s);
            if count < high {
                r.decode(0, high);
                self.found = s;
                let symbol = self.mem[s];
                self.before = u32::from(2 * high > sum);
                self.run += self.before as i32;
                self.set16(c + 2, sum + 4);
                self.mem[s + 1] = (high + 4) as u8;
                if high + 4 > MAX_FREQ {
                    self.rescale();
                }
                self.next_context();
                return Ok(Some(symbol));
            }
            self.before = 0;
            for _ in 1..n {
                s += STATE;
                let f = self.freq(s);
                high += f;
                if high <= count {
                    continue;
                }
                r.decode(high - f, f);
                let symbol = self.mem[s];
                self.mem[s + 1] = (f + 4) as u8;
                self.set16(c + 2, sum + 4);
                self.found = s;
                if f + 4 > self.freq(s - STATE) {
                    self.swap(s, s - STATE);
                    self.found = s - STATE;
                    if f + 4 > MAX_FREQ {
                        self.rescale();
                    }
                }
                self.next_context();
                return Ok(Some(symbol));
            }
            if count >= sum {
                return Err(BAD);
            }
            self.flag = high_bits(self.mem[self.found]);
            r.decode(high, sum - high);
            let states = self.u32(c + 4);
            for i in 0..n as usize {
                not[usize::from(self.mem[states + i * STATE])] = true;
            }
        } else {
            let one = c + 2;
            let suffix = self.u32(c + 8);
            self.flag = high_bits(self.mem[self.found]);
            let steps = match self.u16(suffix) {
                1 => 0,
                2 => 2,
                3..=11 => 4,
                _ => 6,
            };
            let index = (self.freq(one) as usize).wrapping_sub(1) * 64 + self.before as usize + steps + self.flag + 2 * high_bits(self.mem[one]) + (self.run >> 26 & 0x20) as usize;
            let bin = u32::from(*self.bins.get(index).ok_or(BAD)?);
            let mean = (bin + (1 << (PERIOD_BITS - 2))) >> PERIOD_BITS;
            if !r.bit(bin) {
                self.bins[index] = (bin + (1 << PERIOD_BITS) - mean) as u16;
                self.found = one;
                let symbol = self.mem[one];
                if self.mem[one + 1] < 128 {
                    self.mem[one + 1] += 1;
                }
                self.before = 1;
                self.run += 1;
                self.next_context();
                return Ok(Some(symbol));
            }
            const ESCAPE: [u8; 16] = [25, 14, 9, 7, 5, 5, 4, 4, 4, 3, 3, 3, 2, 2, 2, 2];
            let bin = bin - mean;
            self.bins[index] = bin as u16;
            self.escape = ESCAPE[(bin >> 10) as usize & 15].into();
            not[usize::from(self.mem[one])] = true;
            self.before = 0;
        }
        loop {
            let masked = n;
            while n == masked {
                self.fall += 1;
                let suffix = self.u32(c + 8);
                if suffix == 0 {
                    self.min = c;
                    return Ok(None);
                }
                c = suffix;
                n = self.u16(c);
            }
            self.min = c;
            let states = self.u32(c + 4);
            let of = |i: usize| states + i * STATE;
            let left = n.wrapping_sub(masked);
            let high: u32 = (0..n as usize).filter(|i| !not[usize::from(self.mem[of(*i)])]).map(|i| self.freq(of(i))).sum();
            let see = if n == 256 {
                None
            } else {
                let more = self.u16(self.u32(c + 8)).wrapping_sub(n);
                let row = usize::from(*SEE_ROW.get(left.wrapping_sub(1) as usize).ok_or(BAD)?);
                Some(row * 16 + usize::from(left < more) + 2 * usize::from(self.u16(c + 2) < 11 * n) + 4 * usize::from(masked > left) + self.flag)
            };
            let escape = match see.map(|i| &mut self.see[i]) {
                None => 1,
                Some(e) => {
                    let v = e.sum >> e.shift;
                    e.sum -= v;
                    u32::from(v.max(1))
                }
            };
            let sum = escape + high;
            let count = r.threshold(sum);
            if count < high {
                let (mut to, mut s) = (0, states);
                for i in 0..n as usize {
                    s = of(i);
                    if !not[usize::from(self.mem[s])] {
                        to += self.freq(s);
                        if to > count {
                            break;
                        }
                    }
                }
                let f = self.freq(s);
                r.decode(to - f, f);
                if let Some(e) = see.map(|i| &mut self.see[i])
                    && u32::from(e.shift) < PERIOD_BITS
                {
                    e.count = e.count.wrapping_sub(1);
                    if e.count == 0 {
                        e.sum <<= 1;
                        e.count = (3u32 << e.shift) as u8;
                        e.shift += 1;
                    }
                }
                self.found = s;
                let symbol = self.mem[s];
                self.set16(c + 2, self.u16(c + 2) + 4);
                self.mem[s + 1] = (f + 4) as u8;
                if f + 4 > MAX_FREQ {
                    self.rescale();
                }
                self.run = self.first_run;
                self.update();
                return Ok(Some(symbol));
            }
            if count >= sum {
                return Err(BAD);
            }
            r.decode(high, sum - high);
            if let Some(e) = see.map(|i| &mut self.see[i]) {
                e.sum = e.sum.wrapping_add(sum as u16);
            }
            for i in 0..n as usize {
                not[usize::from(self.mem[of(i)])] = true;
            }
        }
    }

    pub fn save(&self, w: &mut Vec<u8>) {
        for n in [self.size, self.order as usize, self.text, self.high, self.low, self.units, self.glue.into(), self.fall as usize] {
            put(w, n as u64);
        }
        for n in [self.run as u32, self.before, self.escape, self.flag as u32, self.min as u32, self.max as u32, self.found as u32] {
            put(w, n.into());
        }
        self.free.iter().for_each(|f| put(w, (*f).into()));
        self.bins.iter().for_each(|b| w.extend_from_slice(&b.to_le_bytes()));
        for e in &self.see {
            w.extend_from_slice(&e.sum.to_le_bytes());
            w.extend_from_slice(&[e.shift, e.count]);
        }
        put_bytes(w, &self.mem);
    }

    pub fn read(r: &mut Reader) -> Option<Model> {
        let (size, order) = (r.size()?, r.u64()? as u32);
        let mut m = Model::new(size, order).ok()?;
        for v in [&mut m.text, &mut m.high, &mut m.low, &mut m.units] {
            *v = r.size()?;
        }
        (m.glue, m.fall) = (r.u64()? as u8, r.u64()? as u32);
        (m.run, m.before, m.escape) = (r.u64()? as i32, r.u64()? as u32, r.u64()? as u32);
        for v in [&mut m.flag, &mut m.min, &mut m.max, &mut m.found] {
            *v = r.size()?;
        }
        for f in &mut m.free {
            *f = r.u64()? as u32;
        }
        for b in &mut m.bins {
            *b = r.u16()?;
        }
        for e in &mut m.see {
            *e = See { sum: r.u16()?, shift: r.u8()?, count: r.u8()? };
        }
        let mem = r.bytes()?;
        (mem.len() == m.mem.len()).then(|| m.mem.copy_from_slice(mem))?;
        Some(m)
    }
}

/// The arithmetic decoder of 7z. Past the end of the data it reads zeros.
struct SevenZip<'a> {
    data: &'a [u8],
    at: usize,
    range: u32,
    code: u32,
}

impl SevenZip<'_> {
    fn normalize(&mut self) {
        while self.range < 1 << 24 {
            self.code = self.code << 8 | u32::from(self.data.get(self.at).copied().unwrap_or(0));
            self.at += 1;
            self.range = (self.range << 8).max(1);
        }
    }
}

impl Range for SevenZip<'_> {
    fn threshold(&mut self, total: u32) -> u32 {
        self.range /= total.max(1);
        self.code / self.range.max(1)
    }
    fn decode(&mut self, start: u32, size: u32) {
        self.code = self.code.wrapping_sub(start.wrapping_mul(self.range));
        self.range = self.range.wrapping_mul(size);
        self.normalize();
    }
    fn bit(&mut self, zero: u32) -> bool {
        let bound = (self.range >> 14) * zero;
        let one = self.code >= bound;
        if one {
            self.code -= bound;
            self.range -= bound;
        } else {
            self.range = bound;
        }
        self.normalize();
        one
    }
}

/// The stream that 7z stores.
#[derive(Clone)]
pub struct Ppmd {
    model: Model,
    range: Option<(u32, u32)>,
    left: u64,
}

impl Ppmd {
    /// From the five bytes that describe it, and the length of the text.
    pub fn new(props: &[u8], size: u64) -> Result<Ppmd, Error> {
        let [order, memory @ ..] = props else { return Err(BAD) };
        let memory = u32::from_le_bytes(memory.try_into().map_err(|_| BAD)?) as usize;
        Ok(Ppmd { model: Model::new(memory, (*order).into())?, range: None, left: size })
    }
}

impl Decoder for Ppmd {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        if self.left == 0 {
            return Ok((0, Next::Done));
        }
        let mut r = match (self.range, data) {
            (Some((range, code)), _) => SevenZip { data, at: 0, range, code },
            (None, [0, a, b, c, d, ..]) => SevenZip { data, at: 5, range: !0, code: u32::from_be_bytes([*a, *b, *c, *d]) },
            (None, _) if data.len() < 5 => return if last { Err(truncated("the data ends inside the stream")) } else { Ok((0, Next::More(5))) },
            _ => return Err(BAD),
        };
        let start = out.len();
        let mut next = Next::Again;
        while self.left > 0 && out.len() - start < 1 << 18 {
            if !last && data.len() < r.at + LONGEST {
                next = Next::More(LONGEST);
                break;
            }
            let b = self.model.symbol(&mut r);
            if r.at > data.len() {
                return Err(truncated("the data ends inside the stream"));
            }
            out.push(b?.ok_or(malformed("the stream is shorter than it says"))?);
            self.left -= 1;
        }
        self.range = Some((r.range, r.code));
        Ok((r.at, next))
    }

    fn save(&self, w: &mut Vec<u8>) {
        self.model.save(w);
        let (range, code) = self.range.unwrap_or_default();
        for n in [self.range.is_some().into(), range.into(), code.into(), self.left] {
            put(w, n);
        }
    }

    fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.model = Model::read(r)?;
        let (begun, range, code) = (r.u64()? == 1, r.u64()? as u32, r.u64()? as u32);
        (self.range, self.left) = (begun.then_some((range, code)), r.u64()?);
        Some(())
    }
}
