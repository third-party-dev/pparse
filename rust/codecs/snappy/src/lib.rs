//! Snappy: one block (`Raw`) and the framing format (`Framed`).
//!
//! A raw block may refer to any earlier byte of its output. Encoders work in pieces of 64 KiB, so only that much is
//! kept for a long block; a reference further back is `unsupported` once the output is longer than [`KEEP`].
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;
use pparse_codec::{Decoder, Next, Out, Progress, Reader, decode_all, malformed, put, truncated, unsupported};
use pparse_digest::crc32c;

/// Of output in one call.
const PIECE: usize = 1 << 18;
const KEEP: usize = 16 << 20;
const STREAM: &[u8] = b"\xff\x06\x00\x00sNaPpY";
const MAX_CHUNK: usize = 65536;

const CUT: pparse_codec::Error = truncated("the data ends inside a snappy block");

#[derive(Clone, Default, Debug)]
pub struct Raw {
    /// Bytes to come; `None` before the length was read.
    left: Option<u64>,
    /// Of the literal being copied.
    literal: u64,
    made: u64,
}

impl Decoder for Raw {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        let mut r = Reader::new(data);
        let start = out.len();
        let more = |used, n| if last { Err(CUT) } else { Ok((used, Next::More(n))) };
        let mut left = match self.left {
            Some(n) => n,
            None => match r.varint(32) {
                Ok(Some(n)) => n,
                Ok(None) => return more(0, data.len() + 1),
                Err(()) => return Err(malformed("the length of the snappy block is not valid")),
            },
        };
        out.set_window(KEEP);
        loop {
            self.left = Some(left);
            let made = (out.len() - start) as u64;
            let used = r.pos;
            if self.literal > 0 {
                let n = (r.left() as u64).min(self.literal).min(PIECE as u64);
                let Some(b) = r.take(n as usize) else { return Err(CUT) };
                out.extend(b);
                self.made += n;
                (self.literal, left) = (self.literal - n, left - n);
                self.left = Some(left);
                if self.literal > 0 && r.left() == 0 {
                    return more(r.pos, 1);
                }
                if out.len() - start >= PIECE {
                    return Ok((r.pos, Next::Again));
                }
                continue;
            }
            if left == 0 {
                return Ok((used, Next::Done));
            }
            if made >= PIECE as u64 {
                return Ok((used, Next::Again));
            }
            let Some(tag) = r.u8() else { return more(used, 1) };
            let size = usize::from(tag >> 2);
            let (length, distance) = match tag & 3 {
                0 => {
                    let extra = size.saturating_sub(59);
                    let Some(n) = r.le(extra) else { return more(used, 1 + extra) };
                    let n = if extra > 0 { n + 1 } else { size as u64 + 1 };
                    if n > left {
                        return Err(malformed("a snappy literal is longer than the block"));
                    }
                    self.literal = n;
                    continue;
                }
                1 => {
                    let Some(low) = r.u8() else { return more(used, 2) };
                    (4 + (size & 7), (usize::from(tag) >> 5) << 8 | usize::from(low))
                }
                kind => {
                    let n = if kind == 2 { 2 } else { 4 };
                    let Some(d) = r.le(n) else { return more(used, 1 + n) };
                    (size + 1, d as usize)
                }
            };
            if length as u64 > left {
                return Err(malformed("a snappy copy is longer than the block"));
            }
            if !out.copy(distance, length) {
                let far = distance != 0 && distance as u64 <= self.made;
                return Err(if far { unsupported("a snappy copy reaches back over 16 MiB") } else { malformed("a snappy copy reaches back before the block") });
            }
            self.made += length as u64;
            left -= length as u64;
        }
    }

    fn save(&self, w: &mut Vec<u8>) {
        put(w, self.left.map_or(0, |n| n + 1));
        put(w, self.literal);
        put(w, self.made);
    }

    fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.left = r.u64()?.checked_sub(1);
        self.literal = r.u64()?;
        self.made = r.u64()?;
        Some(())
    }
}

/// The framing format: chunks of at most 64 KiB, each with a checksum. A chunk whose data is damaged is a hole.
#[derive(Clone, Default, Debug)]
pub struct Framed {
    begun: bool,
}

impl Decoder for Framed {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        let more = |n| if last { Err(truncated("the data ends inside a snappy chunk")) } else { Ok((0, Next::More(n))) };
        if data.is_empty() && last && self.begun {
            return Ok((0, Next::Done));
        }
        let Some(head) = data.get(..4) else { return more(4) };
        let (kind, length) = (head[0], usize::from(head[1]) | usize::from(head[2]) << 8 | usize::from(head[3]) << 16);
        if !self.begun && kind != 0xff {
            return Err(malformed("it does not begin as a snappy stream"));
        }
        // No chunk has such a type, so this is behind the last one: that is for the caller, who knows how much was used.
        if (0x02..0x80).contains(&kind) {
            return Ok((0, Next::Done));
        }
        let Some(body) = data.get(4..4 + length) else { return more(4 + length) };
        let next = match kind {
            0xff if &data[..4 + length] != STREAM => return Err(malformed("the identifier of the snappy stream is not valid")),
            0xff => {
                self.begun = true;
                Next::Again
            }
            0 | 1 => {
                let Some((sum, body)) = body.split_first_chunk::<4>() else { return Err(malformed("a snappy chunk has no checksum")) };
                let mut decoded = Vec::new();
                let mut fine = true;
                if kind == 0 {
                    let (d, end) = decode_all(Raw::default(), body, MAX_CHUNK);
                    fine = end == Ok(body.len());
                    decoded = d;
                }
                let d = if kind == 0 { &decoded[..] } else { body };
                let c = crc32c(d);
                if fine && d.len() <= MAX_CHUNK && c.rotate_right(15).wrapping_add(0xa282_ead8) == u32::from_le_bytes(*sum) {
                    out.extend(d);
                    Next::Again
                } else {
                    let length = if kind == 1 { body.len() as u64 } else { Reader::new(body).varint(32).ok().flatten().unwrap_or(0) };
                    if length == 0 || length > MAX_CHUNK as u64 {
                        return Err(malformed("a snappy chunk is damaged"));
                    }
                    Next::Hole(length, malformed("the data of a snappy chunk does not match its checksum"))
                }
            }
            0x80..=0xfe => Next::Again,
            _ => return Err(unsupported("the snappy stream has a chunk of an unknown kind")),
        };
        Ok((4 + length, next))
    }

    fn boundary(&self) -> bool {
        self.begun
    }

    fn save(&self, w: &mut Vec<u8>) {
        put(w, self.begun.into());
    }

    fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.begun = r.u64()? != 0;
        Some(())
    }
}

/// A raw block of at most `limit` bytes that has to fill `data`.
pub fn decompress(data: &[u8], limit: usize) -> Result<Vec<u8>, pparse_codec::Error> {
    match decode_all(Raw::default(), data, limit) {
        (out, Ok(used)) if used == data.len() => Ok(out),
        (_, Ok(_)) => Err(malformed("there is more data after the snappy block")),
        (_, Err(e)) => Err(e),
    }
}
