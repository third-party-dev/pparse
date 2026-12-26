//! FSE and Huffman tables.

use crate::bits::{Back, Front};
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, Default)]
pub struct Cell {
    pub base: u16,
    pub symbol: u8,
    pub bits: u8,
}

/// A table, with what it was made from.
#[derive(Clone, Debug)]
pub struct Fse {
    pub log: u32,
    pub cells: Vec<Cell>,
    counts: Vec<i16>,
}

impl Fse {
    /// Always the same symbol.
    pub fn one(symbol: u8) -> Fse {
        Fse { log: 0, cells: vec![Cell { base: 0, symbol, bits: 0 }], counts: Vec::new() }
    }

    /// `counts` add up to `1 << log`, -1 counting as 1.
    pub fn new(counts: &[i16], log: u32) -> Fse {
        let size = 1usize << log;
        let mut cells = vec![Cell::default(); size];
        let mut high = size;
        for (s, c) in counts.iter().enumerate() {
            if *c == -1 {
                high -= 1;
                cells[high].symbol = s as u8;
            }
        }
        let (step, mut at) = ((size >> 1) + (size >> 3) + 3, 0);
        for (s, c) in counts.iter().enumerate() {
            for _ in 0..(*c).max(0) {
                cells[at].symbol = s as u8;
                loop {
                    at = (at + step) & (size - 1);
                    if at < high {
                        break;
                    }
                }
            }
        }
        let mut next: Vec<u32> = counts.iter().map(|c| if *c == -1 { 1 } else { *c as u32 }).collect();
        for c in &mut cells {
            let x = next[c.symbol as usize];
            next[c.symbol as usize] += 1;
            c.bits = (log - x.ilog2()) as u8;
            c.base = ((x << c.bits) - size as u32) as u16;
        }
        Fse { log, cells, counts: counts.to_vec() }
    }

    /// The table that a description at the start of `data` gives, and the bytes that takes. `None` if it is not valid.
    pub fn read(data: &[u8], max_log: u32, symbols: usize) -> Option<(Fse, usize)> {
        let mut r = Front { data, pos: 0 };
        let log = r.read(4)? + 5;
        if log > max_log {
            return None;
        }
        let mut left = 1i32 << log;
        let mut counts: Vec<i16> = Vec::new();
        while left > 0 {
            if counts.len() >= symbols {
                return None;
            }
            // Values up to `left + 1`, the smaller ones with a bit less.
            let bits = (left as u32 + 1).ilog2() + 1;
            let short = (1i32 << bits) - 1 - (left + 1);
            let mut v = r.read(bits - 1)? as i32;
            if v >= short {
                v |= (r.read(1)? as i32) << (bits - 1);
                if v >= 1 << (bits - 1) {
                    v -= short;
                }
            }
            let count = v - 1;
            left -= count.abs();
            counts.push(count as i16);
            if count == 0 {
                loop {
                    let more = r.read(2)?;
                    counts.resize(counts.len() + more as usize, 0);
                    if more < 3 {
                        break;
                    }
                }
            }
        }
        if left < 0 || counts.len() > symbols {
            return None;
        }
        Some((Fse::new(&counts, log), r.pos.div_ceil(8)))
    }

    pub fn save(&self, w: &mut Vec<u8>) {
        w.push(self.log as u8);
        w.push(if self.counts.is_empty() { self.cells[0].symbol } else { self.counts.len() as u8 });
        w.extend(self.counts.iter().flat_map(|c| c.to_le_bytes()));
    }

    pub fn load(r: &mut pparse_codec::Reader) -> Option<Fse> {
        let (log, n) = (u32::from(r.u8()?), r.u8()?);
        if log == 0 {
            return Some(Fse::one(n));
        }
        let counts: Vec<i16> = (0..n).map(|_| r.u16().map(|c| c as i16)).collect::<Option<_>>()?;
        let sum: i32 = counts.iter().map(|c| i32::from(c.abs())).sum();
        (log <= 9 && sum == 1 << log && counts.iter().all(|c| *c >= -1)).then(|| Fse::new(&counts, log))
    }
}

pub const MAX_BITS: u32 = 11;

/// Each entry: the symbol, and its length above it.
#[derive(Clone, Debug)]
pub struct Huffman {
    pub bits: u32,
    pub table: Vec<u16>,
    weights: Vec<u8>,
}

impl Huffman {
    /// From the weights of all symbols but the last, which follows from them.
    pub fn new(weights: &[u8]) -> Option<Huffman> {
        let mut sum = 0u32;
        for w in weights {
            if u32::from(*w) > MAX_BITS {
                return None;
            }
            sum += (1 << w) >> 1;
        }
        if sum == 0 || weights.len() > 255 {
            return None;
        }
        let bits = sum.ilog2() + 1;
        let left = (1 << bits) - sum;
        if bits > MAX_BITS || !left.is_power_of_two() {
            return None;
        }
        let last = left.ilog2() as u8 + 1;
        let mut table = Vec::with_capacity(1 << bits);
        for w in 1..=bits as u8 {
            for (s, _) in weights.iter().chain([&last]).enumerate().filter(|(_, x)| **x == w) {
                let entry = s as u16 | ((bits + 1 - u32::from(w)) as u16) << 8;
                table.resize(table.len() + (1 << (w - 1)), entry);
            }
        }
        (table.len() == 1 << bits).then(|| Huffman { bits, table, weights: weights.to_vec() })
    }

    /// The table that a description at the start of `data` gives, and the bytes that takes.
    pub fn read(data: &[u8]) -> Option<(Huffman, usize)> {
        let (head, rest) = data.split_first()?;
        let head = usize::from(*head);
        if head >= 128 {
            let n = head - 127;
            let packed = rest.get(..n.div_ceil(2))?;
            let weights: Vec<u8> = packed.iter().flat_map(|b| [b >> 4, b & 15]).take(n).collect();
            return Some((Huffman::new(&weights)?, 1 + packed.len()));
        }
        let packed = rest.get(..head)?;
        let (fse, used) = Fse::read(packed, 6, 12)?;
        let mut r = Back::new(&packed[used..])?;
        let mut states = [r.read(fse.log) as usize, r.read(fse.log) as usize];
        if r.pos < 0 {
            return None;
        }
        // Two states in turns, until the bits do not suffice for the next one of the state that is due.
        let mut weights = Vec::new();
        let mut i = 0;
        loop {
            if weights.len() >= 255 {
                return None;
            }
            let c = fse.cells[states[i]];
            weights.push(c.symbol);
            let v = r.read(c.bits.into());
            if r.pos < 0 {
                weights.push(fse.cells[states[1 - i]].symbol);
                break;
            }
            states[i] = c.base as usize + v as usize;
            i = 1 - i;
        }
        Some((Huffman::new(&weights)?, 1 + head))
    }

    pub fn save(&self, w: &mut Vec<u8>) {
        w.push(self.weights.len() as u8);
        w.extend_from_slice(&self.weights);
    }

    pub fn load(r: &mut pparse_codec::Reader) -> Option<Huffman> {
        let n = r.u8()?;
        Huffman::new(r.take(n.into())?)
    }

    /// One stream of `count` symbols. False if it does not end exactly there.
    pub fn decode(&self, data: &[u8], count: usize, out: &mut Vec<u8>) -> bool {
        let Some(mut r) = Back::new(data) else { return false };
        let (bits, end) = (self.bits, out.len() + count);
        let mask = (1u64 << bits) - 1;
        while out.len() + 5 <= end && r.pos >= 56 {
            let w = r.peek(56);
            let mut used = 0;
            let mut five = [0; 5];
            for s in &mut five {
                let e = self.table[(w >> (56 - bits - used) & mask) as usize];
                *s = e as u8;
                used += u32::from(e >> 8);
            }
            r.pos -= used as isize;
            out.extend_from_slice(&five);
        }
        while out.len() < end {
            let e = self.table[r.peek(bits) as usize];
            out.push(e as u8);
            r.pos -= (e >> 8) as isize;
        }
        r.pos == 0
    }
}
