//! Does a compressed stream begin at a hit (spec/hunting.md, "judge")? Where it ends is only known when it is decoded, so the end is open. What can be
//! checked is the header, and the beginning of the first block.

use alloc::vec;
use pparse_digest::crc32;
use pparse_sdk::Judged;
use pparse_sdk::look::{Look, Seen, no, part, u32_le};
use pparse_sdk::msg::Input;

pub fn judge(tag: &str, start: u64, input: &Input) -> Judged {
    let look = Look::new(input);
    let Some(b) = look.at(0) else { return look.read(&[(start, 32)]) };
    let seen = |checked: usize, evidence| look.is(Seen { start, end: None, exact: false, checked: checked as u64, evidence, variant: None });
    let (known, checked) = match tag {
        "xz" => (xz(b), 12),
        "zstd" => (zstd(b), 9),
        "lz4" => (lz4(b), 7),
        // One block has 8 MiB at most before packing, and a little more after it if that did not help.
        "lz4-legacy" => (u32_le(b, 4).map(|n| n > 0 && n < (8 << 20) + (8 << 20) / 255 + 16), 8),
        // The kind of the next chunk: compressed, stored, or one to skip.
        "snappy" => (part(b, 10).map(|[kind, a, b, c]: [u8; 4]| match kind {
            0 | 1 => u32::from_le_bytes([a, b, c, 0]) >= 4 && u32::from_le_bytes([a, b, c, 0]) < 1 << 17,
            k => k >= 0x80,
        }), 14),
        "bzip2-empty" => (part(b, 10).map(|n: [u8; 4]| n == [0; 4]), 14),
        // The mark has the first block in it. Then come its checksum, a bit, and the place of the first byte, below 900,000.
        _ => (part(b, 14).map(|[a, b, c, _]: [u8; 4]| (u32::from_be_bytes([a, b, c, 0]) >> 7) & 0xff_ffff < 900_000), 18),
    };
    match known {
        Some(true) if tag == "bzip2-empty" => look.is(Seen { start, end: Some(start + 14), exact: true, checked: 14, evidence: vec!["header", "end-mark"], variant: None }),
        Some(true) => seen(checked, vec!["header"]),
        Some(false) => no(),
        // The space ends in the header. The mark alone says enough only if it is long.
        None if matches!(tag, "xz" | "snappy" | "bzip2") => seen(b.len(), vec!["header", "cut"]),
        None => no(),
    }
}

/// The flags and their checksum.
fn xz(b: &[u8]) -> Option<bool> {
    let flags: [u8; 2] = part(b, 6)?;
    Some(flags[0] == 0 && flags[1] < 16 && crc32(&flags) == u32_le(b, 8)?)
}

/// The header of a frame, and that of its first block.
fn zstd(b: &[u8]) -> Option<bool> {
    let flags = *b.get(4)?;
    let single = flags & 0x20 != 0;
    let size = match flags >> 6 {
        0 => usize::from(single),
        n => 1 << n,
    };
    let at = 5 + usize::from(!single) + [0, 1, 2, 4][usize::from(flags & 3)] + size;
    let [x, y, z] = part(b, at)?;
    let block = u32::from_le_bytes([x, y, z, 0]);
    // A block of a repeated byte has the length after decoding there. None has more than 128 KiB.
    Some(block >> 1 & 3 != 3 && block >> 3 <= 128 << 10 && (single || b[5] >> 3 <= 21))
}

/// The flags, the size of blocks, and the checksum of both.
fn lz4(b: &[u8]) -> Option<bool> {
    let [flags, size] = part(b, 4)?;
    let n = 2 + if flags & 8 != 0 { 8 } else { 0 } + if flags & 1 != 0 { 4 } else { 0 };
    let sum = *b.get(4 + n)?;
    Some(flags & 0xc2 == 0x40 && size & 0x8f == 0 && size >> 4 >= 4 && (xxh32(&b[4..4 + n]) >> 8) as u8 == sum)
}

/// xxHash of fewer than 16 bytes, with the seed 0.
fn xxh32(b: &[u8]) -> u32 {
    const P: [u32; 5] = [0x9e37_79b1, 0x85eb_ca77, 0xc2b2_ae3d, 0x27d4_eb2f, 0x1656_67b1];
    let mut h = P[4].wrapping_add(b.len() as u32);
    let (words, rest) = b.as_chunks::<4>();
    for w in words {
        h = h.wrapping_add(u32::from_le_bytes(*w).wrapping_mul(P[2])).rotate_left(17).wrapping_mul(P[3]);
    }
    for x in rest {
        h = h.wrapping_add(u32::from(*x).wrapping_mul(P[4])).rotate_left(11).wrapping_mul(P[0]);
    }
    h = (h ^ h >> 15).wrapping_mul(P[1]);
    h = (h ^ h >> 13).wrapping_mul(P[2]);
    h ^ h >> 16
}
