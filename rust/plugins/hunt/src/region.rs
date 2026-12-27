//! What bytes that belong to no finding look like, from how often each value is in a block (spec/hunting.md, "What nothing explains"). It is a hint for a
//! person and never a format: tensors without a header are only numbers, and other things can have the same counts.
//!
//! A number has its sign and exponent in one byte, which has few values in weights, and the others are nearly even. So F32 has a quarter of its bytes in a
//! narrow band and its mirror image, BF16 half of them, and F16 half of them in a wider one. The limits are from real tensors; how often they are right was
//! measured on others: docs/notes/rust-plans/HUNT-parsers.md in the workspace.

/// The size of a block. The limits hold for this many bytes, and nearly so for a quarter of it.
pub const BLOCK: u64 = 1 << 16;
pub const LEAST: u64 = 1 << 14;
/// Bytes of the counts of one block.
pub const COUNTS: usize = 1024;

pub const NAMES: [&str; 9] = ["filled", "text", "random", "f32", "bf16", "f16", "i8", "i4", "packed"];

type Shares = [f64; 256];

/// How much a row of numbers goes up and down more than one hill does.
fn hills(row: impl Iterator<Item = f64>) -> f64 {
    let (mut last, mut way, mut top) = (0.0, 0.0, 0.0);
    for v in row {
        way += if v > last { v - last } else { last - v };
        top = if v > top { v } else { top };
        last = v;
    }
    (way + last) / 2.0 - top
}

/// The place of the largest.
fn peak(row: &[f64]) -> usize {
    (0..row.len()).fold(0, |best, i| if row[i] > row[best] { i } else { best })
}

/// The place in [`NAMES`] of what a block with these counts, u32 little-endian, resembles.
pub fn resembles(counts: &[u8]) -> Option<usize> {
    let mut p: Shares = [0.0; 256];
    let mut all = 0.0;
    for (p, c) in p.iter_mut().zip(counts.chunks_exact(4)) {
        *p = f64::from(u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        all += *p;
    }
    if all < LEAST as f64 {
        return None;
    }
    p.iter_mut().for_each(|v| *v /= all);
    let sum = |keep: &dyn Fn(usize) -> bool| -> f64 { (0..256).filter(|i| keep(*i)).map(|i| p[i]).sum() };
    let top = p[peak(&p)];
    if top >= 0.999 {
        return Some(0);
    }
    if sum(&|i| matches!(i, 9 | 10 | 13 | 32..=126)) >= 0.97 {
        return Some(1);
    }
    let square: f64 = p.iter().map(|v| (v - 1.0 / 256.0) * (v - 1.0 / 256.0)).sum::<f64>() * 256.0 * all;
    if square <= 400.0 {
        return Some(2);
    }
    // What a value has that nothing makes frequent.
    let mut sorted = p;
    sorted.sort_unstable_by(f64::total_cmp);
    let low = sorted[32..128].iter().sum::<f64>() / 96.0;
    let flat = low * 256.0;
    let band = |i: usize| (0x20..0x40).contains(&(i & 127));
    let more = |from: usize, to: usize| (0..256).filter(|i| (from..to).contains(&(i & 127))).map(|i| p[i] - low).sum::<f64>();
    let (high, middle) = (more(0x38, 0x40), more(0x20, 0x38));
    let in_band = sum(&band);
    let both: f64 = (0..256).filter(|i| band(*i)).map(|i| if p[i] < p[i ^ 128] { p[i] } else { p[i ^ 128] }).sum();
    // As many negative numbers as positive ones, more or less.
    let signs = in_band > 0.0 && both / in_band >= 0.6;
    if signs && (0.18..=0.27).contains(&high) && middle < 0.05 && flat >= 0.58 {
        return Some(3);
    }
    if signs && high >= 0.38 && middle < 0.08 && (0.2..=0.62).contains(&flat) {
        return Some(4);
    }
    let step = |i: usize| i % 8 == 0;
    // The second is F16 made of BF16, whose last bits are zero.
    let halves = high + middle >= 0.36 && middle >= 0.08 && (0.3..=0.68).contains(&flat);
    let coarse = sum(&|i| band(i) || step(i)) >= 0.97 && sum(&|i| band(i) && !step(i)) >= 0.3 && in_band >= 0.45 && 1.0 - in_band >= 0.2;
    if signs && (halves || coarse) {
        return Some(5);
    }
    // From -126 to 126. The ends have more where each row is scaled to them.
    let signed = |i: usize| p[(i + 130) % 256];
    let (mut wide, mut near) = ([0.0; 16], 0.0);
    for i in 0..253 {
        let v = signed(i);
        near = if v > near { v } else { near };
        wide[(i + 2) / 16] += v;
    }
    let mirror: f64 = (0..16).map(|i| if wide[i] > wide[15 - i] { wide[i] - wide[15 - i] } else { 0.0 }).sum();
    let center = peak(&wide);
    // The rows of the counts one by one are rough, but not as rough as code is.
    let mut rough = 0.0;
    for i in 1..253 {
        let d = signed(i) - signed(i - 1);
        rough += if d > 0.0 { d } else { -d };
    }
    if hills(wide.into_iter()) <= 0.03 && mirror <= 0.16 && (6..=9).contains(&center) && wide[center] >= 0.075 && near <= 0.2 && rough / 2.0 - near <= 0.27 {
        return Some(6);
    }
    let (mut left, mut right) = ([0.0; 16], [0.0; 16]);
    for (i, v) in p.iter().enumerate() {
        left[i / 16] += v;
        right[i % 16] += v;
    }
    let nibble = |b: &[f64; 16]| hills(b.iter().copied()) <= 0.05 && (7..=9).contains(&peak(b)) && b[peak(b)] >= 0.09;
    if nibble(&left) && nibble(&right) {
        return Some(7);
    }
    (flat >= 0.78 && top <= 0.03 && square >= 1500.0 && signs).then_some(8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn of(data: &[u8]) -> Option<&'static str> {
        let mut n = [0u32; 256];
        data.iter().for_each(|b| n[*b as usize] += 1);
        resembles(&n.iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>()).map(|i| NAMES[i])
    }

    /// Numbers in the shape of a bell, as weights mostly are.
    fn weights(n: usize, width: f32) -> Vec<f32> {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32 - 0.5
        };
        (0..n).map(|_| (0..12).map(|_| next()).sum::<f32>() * width).collect()
    }

    #[test]
    fn kinds() {
        for width in [0.004, 0.02, 0.1, 0.4] {
            let w = weights(1 << 16, width);
            assert_eq!(of(&w[..1 << 14].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()), Some("f32"), "{width}");
            assert_eq!(of(&w[..1 << 15].iter().flat_map(|v| ((v.to_bits() >> 16) as u16).to_le_bytes()).collect::<Vec<_>>()), Some("bf16"), "{width}");
            let q: Vec<u8> = w.iter().map(|v| (v / width * 25.0) as i8 as u8).collect();
            assert_eq!(of(&q), Some("i8"), "{width}");
            let nibbles: Vec<u8> = w.chunks_exact(2).map(|v| v.iter().fold(0, |b, v| b << 4 | (v / width * 1.8 + 8.0).clamp(0.0, 15.0) as u8)).collect();
            assert_eq!(of(&nibbles), Some("i4"), "{width}");
        }
        assert_eq!(of(&[0; 1 << 16]), Some("filled"));
        assert_eq!(of(&b"a line of text, with words in it\n".repeat(2000)), Some("text"));
        let mut x = 1u32;
        let noise: Vec<u8> = (0..1 << 16).map(|_| { x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (x >> 24) as u8 }).collect();
        assert_eq!(of(&noise), Some("random"));
        assert_eq!(of(&noise[..1000]), None);
        // Small numbers of four bytes, as in tables.
        assert_eq!(of(&(0..1u32 << 14).flat_map(|n| (n % 700).to_le_bytes()).collect::<Vec<_>>()), None);
    }
}
