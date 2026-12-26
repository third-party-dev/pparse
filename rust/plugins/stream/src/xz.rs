//! The index of an xz file, read from its end: where the blocks are and how long each is, without decoding any.
//!
//! A file whose end is not as it should be has no blocks here: then it is decoded from its beginning.

use alloc::vec::Vec;
use pparse_digest::crc32;
use pparse_sdk::cbor::Value;
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;

/// Bytes of what is around the blocks and the index, at either end.
const ENDS: u64 = 12;
/// How much of the end is read at first, and at most.
pub const TAIL: u64 = 1 << 16;
const MAX_TAIL: u64 = 4 << 20;
/// With more blocks than this, the data is decoded as a whole.
const MAX_BLOCKS: u64 = 1 << 10;

#[derive(Clone, Copy)]
pub struct Block {
    /// In the file, with its padding.
    pub at: u64,
    pub stored: u64,
    pub plain: u64,
    /// The number of its checksum.
    pub check: u8,
    /// The source with its bytes; 0 before it is there.
    pub source: u64,
}

pub enum Found {
    /// So much of the end is needed.
    Tail(u64),
    Blocks(Vec<Block>),
}

fn number(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0;
    for i in 0..9 {
        let c = *b.get(*at)?;
        *at += 1;
        v |= u64::from(c & 0x7f) << (7 * i);
        if c < 0x80 {
            return Some(v);
        }
    }
    None
}

/// The blocks of a file of one stream, of which this is the end. `None` if it has to be decoded to know.
pub fn index(tail: &[u8], length: u64) -> Option<Found> {
    let at = tail.len().checked_sub(ENDS as usize)?;
    let f = &tail[at..];
    if f[10..] != *b"YZ" || crc32(&f[4..10]).to_le_bytes() != f[..4] {
        return None;
    }
    let size = (u64::from(u32::from_le_bytes([f[4], f[5], f[6], f[7]])) + 1) * 4;
    let start = length.checked_sub(ENDS + size).filter(|n| *n >= ENDS && size + ENDS <= MAX_TAIL)?;
    let Some(from) = at.checked_sub(size as usize) else { return Some(Found::Tail(size + ENDS)) };
    let (b, crc) = tail[from..at].split_at(size as usize - 4);
    if b.first() != Some(&0) || crc32(b).to_le_bytes() != crc {
        return None;
    }
    let mut pos = 1;
    let count = number(b, &mut pos).filter(|n| *n <= MAX_BLOCKS)?;
    let (mut blocks, mut to, mut total) = (Vec::new(), ENDS, 0u64);
    for _ in 0..count {
        let stored = number(b, &mut pos)?.checked_next_multiple_of(4)?;
        let plain = number(b, &mut pos)?;
        blocks.push(Block { at: to, stored, plain, check: f[9], source: 0 });
        to = to.checked_add(stored).filter(|n| *n <= start)?;
        total = total.checked_add(plain).filter(|n| *n < 1 << 60)?;
    }
    (to == start && b[pos..].iter().all(|b| *b == 0)).then_some(Found::Blocks(blocks))
}

/// The derive request for one block.
pub fn derive(id: u64, span: Span, b: Block) -> PReq {
    let params = PV::map(alloc::vec![("format", PV::Str("xz-block")), ("check", PV::int(b.check.into())), ("name", PV::Str("xz-block"))]);
    PReq::Derive { id, codec: "lzma", params, inputs: alloc::vec![Span { source: span.source, offset: span.offset + b.at, length: b.stored }] }
}

/// The blocks as the state has them.
pub fn encode(blocks: &[Block]) -> PV {
    PV::List(blocks.iter().flat_map(|b| [b.at, b.stored, b.plain, b.check.into(), b.source]).map(PV::int).collect())
}

pub fn decode(l: &[Value]) -> Option<Vec<Block>> {
    let n: Vec<u64> = l.iter().map(|v| if let Value::Int(n) = v { u64::try_from(*n).ok() } else { None }).collect::<Option<_>>()?;
    Some(n.chunks_exact(5).map(|b| Block { at: b[0], stored: b[1], plain: b[2], check: b[3] as u8, source: b[4] }).collect())
}
