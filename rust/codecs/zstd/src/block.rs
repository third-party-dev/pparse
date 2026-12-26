//! A compressed block: literals and sequences.

use crate::bits::Back;
use crate::tables::{Fse, Huffman};
use alloc::vec::Vec;
use pparse_codec::{Error, Out, malformed};

const LITERAL_LENGTHS: [i16; 36] = [4, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 2, 1, 1, 1, 1, 1, -1, -1, -1, -1];
const MATCH_LENGTHS: [i16; 53] = [
    1, 4, 3, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1, -1, -1,
];
const OFFSETS: [i16; 29] = [1, 1, 1, 1, 1, 1, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1];

/// The smallest length for the codes from 16 and from 32 on, and the bits added to it. Smaller codes are the length itself.
const LITERAL_CODES: [(u32, u32); 20] = [
    (16, 1), (18, 1), (20, 1), (22, 1), (24, 2), (28, 2), (32, 3), (40, 3), (48, 4), (64, 6), (128, 7), (256, 8), (512, 9), (1024, 10), (2048, 11), (4096, 12), (8192, 13), (16384, 14), (32768, 15), (65536, 16),
];
const MATCH_CODES: [(u32, u32); 21] = [
    (35, 1), (37, 1), (39, 1), (41, 1), (43, 2), (47, 2), (51, 3), (59, 3), (67, 4), (83, 4), (99, 5), (131, 7), (259, 8), (515, 9), (1027, 10), (2051, 11), (4099, 12), (8195, 13), (16387, 14), (32771, 15), (65539, 16),
];

/// What a block takes over from the ones before it.
#[derive(Clone, Default, Debug)]
pub struct Entropy {
    pub huffman: Option<Huffman>,
    /// Of literal lengths, offsets and match lengths.
    pub fse: [Option<Fse>; 3],
    pub repeat: [u32; 3],
}

/// The largest logarithm and the number of symbols of the three kinds of codes, in the same order.
pub const KINDS: [(u32, usize); 3] = [(9, 36), (8, 32), (9, 53)];

/// What sequences may refer to.
pub struct Past<'a> {
    pub window: usize,
    /// Output of the frame before the block.
    pub made: u64,
    pub dictionary: &'a [u8],
}

const CUT: Error = malformed("a compressed block is too short for what it says it has");

fn literals<'a>(data: &'a [u8], e: &mut Entropy, max: usize, out: &mut Vec<u8>) -> Result<&'a [u8], Error> {
    let first = *data.first().ok_or(CUT)?;
    let format = first >> 2 & 3;
    let number = |n: usize| data.get(..n).map(|b| b.iter().rev().fold(0u64, |v, b| v << 8 | u64::from(*b))).ok_or(CUT);
    let too_long = malformed("a block has more literals than a block can have");
    if first & 3 < 2 {
        let (head, size) = match format {
            0 | 2 => (1, usize::from(first >> 3)),
            1 => (2, (number(2)? >> 4) as usize),
            _ => (3, (number(3)? >> 4) as usize),
        };
        if size > max {
            return Err(too_long);
        }
        let n = if first & 3 == 0 { size } else { 1 };
        let b = data.get(head..head + n).ok_or(CUT)?;
        if n == size {
            out.extend_from_slice(b);
        } else {
            out.resize(size, b[0]);
        }
        return Ok(&data[head + n..]);
    }
    let (head, bits) = [(3, 10), (3, 10), (4, 14), (5, 18)][usize::from(format)];
    let v = number(head)? >> 4;
    let (size, packed) = ((v & ((1 << bits) - 1)) as usize, (v >> bits) as usize);
    if size > max {
        return Err(too_long);
    }
    let mut b = data.get(head..head + packed).ok_or(CUT)?;
    let rest = &data[head + packed..];
    if first & 3 == 2 {
        let (h, used) = Huffman::read(b).ok_or(malformed("the Huffman table of a block is not valid"))?;
        e.huffman = Some(h);
        b = &b[used..];
    }
    let h = e.huffman.as_ref().ok_or(malformed("a block uses the Huffman table of the one before, and there is none"))?;
    let bad = malformed("the literals of a block are damaged");
    out.reserve(size);
    if format == 0 {
        return if h.decode(b, size, out) { Ok(rest) } else { Err(bad) };
    }
    let (jumps, mut b) = b.split_at_checked(6).ok_or(CUT)?;
    let each = size.div_ceil(4);
    if each * 3 > size {
        return Err(bad);
    }
    for j in jumps.as_chunks::<2>().0 {
        let (one, left) = b.split_at_checked(u16::from_le_bytes(*j).into()).ok_or(CUT)?;
        if !h.decode(one, each, out) {
            return Err(bad);
        }
        b = left;
    }
    if h.decode(b, size - 3 * each, out) { Ok(rest) } else { Err(bad) }
}

fn length(code: u8, small: u8, add: u32, codes: &[(u32, u32)], r: &mut Back) -> usize {
    if code < small {
        return usize::from(code) + add as usize;
    }
    let (base, bits) = codes.get(usize::from(code - small)).copied().unwrap_or((0, 0));
    base as usize + r.read(bits) as usize
}

/// Decode a block's content to `out`, at most `max` bytes.
pub fn decode(data: &[u8], e: &mut Entropy, past: &Past, max: usize, buffer: &mut Vec<u8>, out: &mut Out) -> Result<(), Error> {
    buffer.clear();
    let mut data = literals(data, e, max, buffer)?;
    let mut left = buffer.as_slice();
    let start = out.len();
    let mut take = |n: usize| -> Result<usize, Error> {
        let b = data.get(..n).ok_or(CUT)?;
        data = &data[n..];
        Ok(b.iter().rev().fold(0, |v, b| v << 8 | usize::from(*b)))
    };
    let count = match take(1)? {
        255 => take(2)? + 0x7f00,
        n if n >= 128 => (n - 128) << 8 | take(1)?,
        n => n,
    };
    let too_long = malformed("a block has more output than a block can have");
    if count > 0 {
        let modes = take(1)?;
        if modes & 3 != 0 {
            return Err(malformed("reserved bits of a block are set"));
        }
        for (i, (log, symbols)) in KINDS.into_iter().enumerate() {
            match modes >> (6 - 2 * i) & 3 {
                0 => {
                    let (counts, log): (&[i16], _) = [(&LITERAL_LENGTHS[..], 6), (&OFFSETS[..], 5), (&MATCH_LENGTHS[..], 6)][i];
                    e.fse[i] = Some(Fse::new(counts, log));
                }
                1 => {
                    let symbol = *data.first().ok_or(CUT)?;
                    if usize::from(symbol) >= symbols {
                        return Err(malformed("a block has a code that does not exist"));
                    }
                    e.fse[i] = Some(Fse::one(symbol));
                    data = &data[1..];
                }
                2 => {
                    let (t, used) = Fse::read(data, log, symbols).ok_or(malformed("a table of a block is not valid"))?;
                    e.fse[i] = Some(t);
                    data = data.get(used..).ok_or(CUT)?;
                }
                _ => {}
            }
        }
        let [Some(ll), Some(of), Some(ml)] = &e.fse else { return Err(malformed("a block uses a table of the one before, and there is none")) };
        let bad = malformed("the sequences of a block are damaged");
        let mut r = Back::new(data).ok_or(bad)?;
        let (mut a, mut b, mut c) = (r.read(ll.log) as usize, r.read(of.log) as usize, r.read(ml.log) as usize);
        let rep = &mut e.repeat;
        for i in 0..count {
            let (l, o, m) = (ll.cells[a], of.cells[b], ml.cells[c]);
            let value = (1u64 << o.symbol) + r.read(o.symbol.into());
            let match_length = length(m.symbol, 32, 3, &MATCH_CODES, &mut r);
            let literal_length = length(l.symbol, 16, 0, &LITERAL_CODES, &mut r);
            if i + 1 < count {
                a = l.base as usize + r.read(l.bits.into()) as usize;
                c = m.base as usize + r.read(m.bits.into()) as usize;
                b = o.base as usize + r.read(o.bits.into()) as usize;
            }
            if r.pos < 0 {
                return Err(bad);
            }
            let distance = if value > 3 {
                let d = (value - 3) as u32;
                *rep = [d, rep[0], rep[1]];
                d
            } else {
                let i = value as usize - 1 + usize::from(literal_length == 0);
                let d = if i < 3 { rep[i] } else { rep[0].wrapping_sub(1) };
                if i > 0 {
                    *rep = [d, rep[0], if i == 1 { rep[2] } else { rep[1] }];
                }
                d
            } as usize;
            let (own, rest) = left.split_at_checked(literal_length).ok_or(malformed("a block has fewer literals than its sequences use"))?;
            left = rest;
            if out.len() - start + literal_length + match_length > max {
                return Err(too_long);
            }
            out.extend(own);
            let made = past.made + (out.len() - start) as u64;
            let far = malformed("a block refers to data before the beginning or outside the window");
            let mut n = match_length;
            if distance as u64 > made {
                // The end of the dictionary lies before the frame.
                let back = distance - made as usize;
                let from = past.dictionary.len().checked_sub(back).ok_or(far)?;
                let first = n.min(back);
                out.extend(&past.dictionary[from..from + first]);
                n -= first;
            } else if distance > past.window {
                return Err(far);
            }
            if n > 0 && !out.copy(distance, n) {
                return Err(far);
            }
        }
        if r.pos != 0 {
            return Err(bad);
        }
    } else if !data.is_empty() {
        return Err(malformed("a block goes on after its last part"));
    }
    if out.len() - start + left.len() > max {
        return Err(too_long);
    }
    out.extend(left);
    Ok(())
}
