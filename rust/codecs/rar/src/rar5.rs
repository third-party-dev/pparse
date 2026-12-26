//! Version 5: LZ77 with Huffman codes, in blocks.
//!
//! ```text
//! block:  u8 flags   bits 0-2 the valid bits of the last byte - 1, 3-5 the bytes of the size - 1, 6 the last block of the file,
//!                    7 tables follow
//!         u8 check   0x5a ^ flags ^ each byte of the size
//!         size, then so many bytes: [tables], symbols
//! symbol: < 256 a byte; 256 a filter; 257 the last match again; 258.. a match at one of the last four distances; 262.. a match
//! ```

use crate::bits::{Bits, Table, read_lengths};
use crate::filters::{ARM, DELTA};
use crate::{Filter, Run, Step};
use alloc::vec::Vec;
use pparse_codec::{Error, Reader, malformed, put, put_bytes, unsupported};

const MAIN: usize = 306;
const DISTANCE: usize = MAIN + 64;
const LOW: usize = DISTANCE + 16;
const ALL: usize = LOW + 44;
/// Input that tables, or a symbol, are not longer than.
const TABLES: usize = 2048;
const SYMBOL: usize = 32;
const MAX_FILTER: u32 = 0x40_0000;

#[derive(Clone, Default)]
struct Block {
    /// From where the input is.
    bytes: usize,
    bits: usize,
    last: bool,
    tables: bool,
}

#[derive(Clone, Default)]
pub struct State {
    block: Option<Block>,
    lengths: Vec<u8>,
    main: Table,
    distance: Table,
    low: Table,
    repeat: Table,
    old: [usize; 4],
    length: usize,
}

fn length(b: &mut Bits, slot: usize) -> usize {
    if slot < 8 {
        return 2 + slot;
    }
    let extra = slot / 4 - 1;
    2 + ((4 | slot & 3) << extra) + b.bits(extra as u32) as usize
}

impl State {
    pub fn next_file(&mut self) {
        self.block = None;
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
        let Some(mut block) = self.block.clone() else {
            if run.text.written() >= run.text.end {
                run.skip = true;
                return Ok(Step::Used(0));
            }
            let size = data.first().map_or(1, |f| usize::from(f >> 3 & 7) + 1);
            if size > 3 {
                return Err(malformed("a block has a size that cannot be"));
            }
            let Some(head) = data.get(..2 + size) else {
                return if full { Err(malformed("the file ends before its last block")) } else { Ok(Step::Need(2 + size)) };
            };
            if head.iter().fold(0x5a, |v, b| v ^ b) != 0 {
                return Err(malformed("the check byte of a block is wrong"));
            }
            let bytes = head[2..].iter().rev().fold(0, |v, b| v << 8 | usize::from(*b));
            if (head.len() + bytes) as u64 > run.pack {
                return Err(malformed("a block is longer than its file"));
            }
            let bits = if bytes > 0 { bytes * 8 - 7 + usize::from(head[0] & 7) } else { 0 };
            self.block = Some(Block { bytes, bits, last: head[0] & 0x40 != 0, tables: head[0] & 0x80 != 0 });
            run.bit = 0;
            return Ok(Step::Used(head.len()));
        };
        let here = &data[..data.len().min(block.bytes)];
        let complete = here.len() == block.bytes;
        let mut b = Bits { data: here, at: run.bit };
        if block.tables {
            if !complete && here.len() < TABLES {
                return Ok(Step::Need(block.bytes.min(TABLES)));
            }
            let mut lengths = alloc::vec![0; ALL];
            read_lengths(&mut b, &mut lengths)?;
            if b.at > block.bits {
                return Err(malformed("the Huffman tables are longer than their block"));
            }
            block.tables = false;
            self.lengths = lengths;
            self.build()?;
        } else {
            if self.lengths.is_empty() {
                return Err(malformed("the first block has no Huffman tables"));
            }
            if !complete && here.len() < SYMBOL {
                return Ok(Step::Need(block.bytes.min(SYMBOL)));
            }
        }
        let end = block.bits;
        let safe = if complete { usize::MAX } else { (here.len() - SYMBOL) * 8 + 7 };
        let stop = run.text.end.min(run.text.written() + (1 << 16));
        while b.at < end && b.at <= safe && run.text.written() < stop {
            let symbol = b.symbol(&self.main);
            if symbol < 256 {
                run.text.buf.push(symbol as u8);
            } else {
                self.special(run, &mut b, symbol)?;
            }
        }
        run.check()?;
        let done = b.at >= end;
        let all = run.text.written() >= run.text.end;
        if done || all {
            // What is behind the last byte of the file is not needed.
            if !all && block.last {
                return Err(malformed("the file ends before it is as long as it says"));
            }
            run.skip = !done || block.last;
            let n = if done { block.bytes } else { 0 };
            self.block = None;
            run.bit = 0;
            return Ok(Step::Used(n));
        }
        block.bytes -= b.at / 8;
        block.bits -= b.at / 8 * 8;
        self.block = Some(block);
        Ok(run.used(b.at))
    }

    fn special(&mut self, run: &mut Run, b: &mut Bits, symbol: usize) -> Result<(), Error> {
        match symbol {
            256 => return filter(run, b),
            257 if self.length == 0 => return Ok(()),
            257 => {}
            258..=261 => {
                self.old[..=symbol - 258].rotate_right(1);
                let slot = b.symbol(&self.repeat);
                self.length = length(b, slot);
            }
            _ => {
                let mut n = length(b, symbol - 262);
                let slot = b.symbol(&self.distance);
                let mut d = 1 + slot as u64;
                if slot >= 4 {
                    let extra = slot as u32 / 2 - 1;
                    d = 1 + ((2 | slot as u64 & 1) << extra);
                    if extra >= 4 {
                        d += u64::from(b.bits(extra - 4)) << 4;
                        d += b.symbol(&self.low) as u64;
                    } else {
                        d += u64::from(b.bits(extra));
                    }
                }
                n += usize::from(d > 0x100) + usize::from(d > 0x2000) + usize::from(d > 0x4_0000);
                self.old.rotate_right(1);
                self.old[0] = usize::try_from(d).unwrap_or(usize::MAX);
                self.length = n;
            }
        }
        run.text.copy(self.old[0], self.length)
    }

    pub fn save(&self, w: &mut Vec<u8>) {
        put_bytes(w, &self.lengths);
        self.old.iter().for_each(|d| put(w, *d as u64));
        put(w, self.length as u64);
        put(w, self.block.is_some().into());
        if let Some(b) = &self.block {
            for n in [b.bytes as u64, b.bits as u64, b.last.into(), b.tables.into()] {
                put(w, n);
            }
        }
    }

    pub fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.lengths = r.bytes()?.to_vec();
        if self.lengths.len() == ALL {
            self.build().ok()?;
        }
        for d in &mut self.old {
            *d = r.size()?;
        }
        self.length = r.size()?;
        self.block = None;
        if r.u64()? == 1 {
            self.block = Some(Block { bytes: r.size()?, bits: r.size()?, last: r.u64()? == 1, tables: r.u64()? == 1 });
        }
        Some(())
    }
}

fn filter(run: &mut Run, b: &mut Bits) -> Result<(), Error> {
    let mut number = || (0..=b.bits(2)).fold(0, |v, i| v | b.bits(8) << (8 * i));
    let (start, length) = (number(), number());
    let kind = b.bits(3).into();
    let channels = if kind == DELTA { b.bits(5) + 1 } else { 0 };
    let start = run.text.written() + u64::from(start);
    let before = run.text.filters.last().map_or(0, |f| f.start + f.length);
    if !(4..=MAX_FILTER).contains(&length) || start < before {
        return Err(malformed("a filter is for a part that cannot be"));
    }
    if kind > ARM {
        return Err(unsupported("a filter is of a type that is not known"));
    }
    run.text.filters.push(Filter { start, length: length.into(), kind, args: [channels, 0] });
    Ok(())
}
