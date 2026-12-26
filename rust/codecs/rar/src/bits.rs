//! Bits, the highest of a byte first, and Huffman codes in them.

use alloc::vec;
use alloc::vec::Vec;
use pparse_codec::{Error, malformed};

/// The next bits of some bytes. Reads zeros behind the end of the data: whoever reads has to look at `at` now and then.
pub struct Bits<'a> {
    pub data: &'a [u8],
    pub at: usize,
}

impl Bits<'_> {
    /// The next bits, at the top; 57 of them are right.
    fn peek(&self) -> u64 {
        let rest = self.data.get(self.at / 8..).unwrap_or(&[]);
        let mut b = [0; 8];
        match rest.first_chunk::<8>() {
            Some(f) => b = *f,
            None => b[..rest.len()].copy_from_slice(rest),
        }
        u64::from_be_bytes(b) << (self.at % 8)
    }

    /// At most 32.
    pub fn bits(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek() >> (64 - n);
        self.at += n as usize;
        v as u32
    }

    pub fn symbol(&mut self, t: &Table) -> usize {
        let field = (self.peek() >> 48) as u32;
        let entry = t.quick[(field >> (16 - t.bits)) as usize];
        if entry != 0 {
            self.at += (entry >> 16) as usize;
            return (entry & 0xffff) as usize;
        }
        let n = (t.bits as usize + 1..15).find(|n| field < t.limit[*n]).unwrap_or(15);
        self.at += n;
        let place = t.first[n] + (field.wrapping_sub(t.limit[n - 1]) >> (16 - n)) as usize;
        t.symbols.get(place).or(t.symbols.first()).copied().unwrap_or(0).into()
    }

    pub fn over(&self) -> bool {
        self.at > self.data.len() * 8
    }
}

/// A canonical code.
#[derive(Clone, Default)]
pub struct Table {
    /// Length << 16 | symbol by the next `bits` bits; 0 if the code is longer.
    quick: Vec<u32>,
    bits: u32,
    /// The first 16 bits that are no code of at most so many bits.
    limit: [u32; 16],
    /// Where the symbols with so many bits begin.
    first: [usize; 16],
    symbols: Vec<u16>,
}

impl Table {
    pub fn new(lengths: &[u8], bits: u32) -> Result<Table, Error> {
        let mut count = [0u32; 16];
        lengths.iter().for_each(|n| count[usize::from(*n & 15)] += 1);
        count[0] = 0;
        let mut t = Table { quick: vec![0; 1 << bits], bits, limit: [0; 16], first: [0; 16], symbols: vec![0; lengths.len()] };
        let mut upper = 0;
        for n in 1..16 {
            upper += count[n];
            t.limit[n] = upper << (16 - n);
            t.first[n] = t.first[n - 1] + count[n - 1] as usize;
            upper <<= 1;
        }
        if upper > 65536 {
            return Err(malformed("a Huffman code has too many symbols"));
        }
        let mut next = t.first;
        for (symbol, n) in lengths.iter().enumerate().filter(|(_, n)| **n > 0) {
            let n = usize::from(*n);
            let place = next[n];
            next[n] += 1;
            t.symbols[place] = symbol as u16;
            if n as u32 <= bits {
                let code = t.limit[n - 1] + (((place - t.first[n]) as u32) << (16 - n));
                let from = (code >> (16 - bits)) as usize;
                t.quick[from..from + (1 << (bits as usize - n))].fill((n as u32) << 16 | symbol as u32);
            }
        }
        Ok(t)
    }

    /// The code that code lengths are written with.
    pub fn of_lengths(b: &mut Bits) -> Result<Table, Error> {
        let mut lengths = [0; 20];
        let mut i = 0;
        while i < 20 {
            let n = b.bits(4);
            if n == 15 {
                let zeros = b.bits(4);
                if zeros > 0 {
                    i += zeros as usize + 2;
                    continue;
                }
            }
            lengths[i] = n as u8;
            i += 1;
        }
        Table::new(&lengths, 7)
    }
}

/// Read code lengths, which are added to the ones that are there.
pub fn read_lengths(b: &mut Bits, lengths: &mut [u8]) -> Result<(), Error> {
    let code = Table::of_lengths(b)?;
    let mut i = 0;
    while i < lengths.len() {
        let symbol = b.symbol(&code);
        if symbol < 16 {
            lengths[i] = (lengths[i] + symbol as u8) & 15;
            i += 1;
            continue;
        }
        let n = if symbol % 2 == 0 { 3 + b.bits(3) } else { 11 + b.bits(7) } as usize;
        let end = (i + n).min(lengths.len());
        let v = match (symbol < 18, i) {
            (true, 0) => return Err(malformed("a Huffman table repeats nothing")),
            (true, _) => lengths[i - 1],
            _ => 0,
        };
        lengths[i..end].fill(v);
        i = end;
    }
    Ok(())
}
