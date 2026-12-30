//! The compressions that only JFFS2 has: rtime, and an arithmetic code ("rubin") with chances that are fixed or in front of the data. They pack pieces of a few KiB.
//!
//! rtime: a byte, and how many bytes follow that are the same as those after the last place with this byte. The words here are ours; what the bytes mean is from the code of Linux and U-Boot.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;
use pparse_codec::{Decoder, Error, Fault, Next, Out, Progress, Reader, malformed, put, truncated};

/// JFFS2 packs a page at a time, of 64 KiB at most.
const INPUT: usize = 1 << 20;
const OUTPUT: usize = 4 << 20;

const CUT: Error = truncated("the data ends inside an rtime stream");
const LONG: Error = (Fault::Limit, "a stream of rtime or rubin is larger than those of JFFS2");

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub enum Format {
    #[default]
    Rtime,
    /// The chances of the eight bits are the first eight bytes.
    Dynamic,
    /// They are those of machine code for MIPS.
    Mips,
}

#[derive(Clone, Default, Debug)]
pub struct Rtime {
    format: Format,
    done: bool,
}

impl Rtime {
    pub fn new(format: Format) -> Rtime {
        Rtime { format, done: false }
    }
}

fn rtime(b: &[u8], out: &mut Out) -> Result<(), Error> {
    let mut last = [0usize; 256];
    let mut made = 0;
    for pair in b.chunks(2) {
        let &[c, n] = pair else { return Err(CUT) };
        out.push(c);
        made += 1;
        let from = core::mem::replace(&mut last[usize::from(c)], made);
        // It never gets here with a distance of 0: `from` is before the byte that was just made.
        if n > 0 && !out.copy(made - from, usize::from(n)) {
            return Err(malformed("an rtime stream refers to something that is not there"));
        }
        made += usize::from(n);
        if made > OUTPUT {
            return Err(LONG);
        }
    }
    Ok(())
}

const HALF: u32 = 1 << 15;

/// Of `whole` cases, a bit is 0 in `zero`.
fn rubin(b: &[u8], zero: [u32; 8], whole: u32, out: &mut Out) -> Result<(), Error> {
    let end = b.len() * 8;
    let mut at = 0;
    let mut bit = || {
        let x = b.get(at / 8).map_or(0, |c| u32::from(c >> (7 - at % 8) & 1));
        at += 1;
        (x, at)
    };
    let (mut low, mut range, mut code, mut used) = (0u32, 2 * HALF, 0u32, 0);
    for _ in 0..16 {
        (code, used) = { let (x, at) = bit(); (code << 1 | x, at) };
    }
    let mut made = 0;
    // The writer cuts off up to 7 bits.
    while used <= end + 7 {
        let mut byte = 0;
        for (i, z) in zero.iter().enumerate() {
            while low >= HALF || low + range <= HALF {
                if used > end + 64 {
                    return Ok(());
                }
                low = (low & (HALF - 1)) << 1;
                range <<= 1;
                let (x, at) = bit();
                code = (code & (HALF - 1)) << 1 | x;
                used = at;
            }
            let part = (z * range / whole).max(1).min(range - 1);
            if code >= low + part {
                low += part;
                range -= part;
                byte |= 1 << i;
            } else {
                range = part;
            }
        }
        out.push(byte);
        made += 1;
        if made > OUTPUT {
            return Err(LONG);
        }
    }
    Ok(())
}

impl Decoder for Rtime {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        if self.done {
            return Ok((0, Next::Done));
        }
        if data.len() > INPUT {
            return Err(LONG);
        }
        // It is small, so all of it is there before it begins.
        if !last {
            return Ok((0, Next::More(data.len() * 2 + 4096)));
        }
        match self.format {
            Format::Rtime => rtime(data, out)?,
            Format::Dynamic => {
                let Some((head, rest)) = data.split_first_chunk::<8>() else { return Err(CUT) };
                rubin(rest, head.map(|n| 256 - u32::from(n)), 256, out)?
            }
            Format::Mips => rubin(data, [277, 249, 290, 267, 229, 341, 212, 241].map(|n| 1043 - n), 1043, out)?,
        }
        self.done = true;
        Ok((data.len(), Next::Done))
    }
    fn save(&self, w: &mut Vec<u8>) {
        put(w, self.done.into());
    }
    fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.done = u64::from_le_bytes(r.array()?) != 0;
        Some(())
    }
}
