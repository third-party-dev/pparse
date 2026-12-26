//! The filters undone. Version 3 has programs for a virtual machine; as in libarchive, only the five standard ones are known.

use crate::Filter;
use alloc::vec;
use alloc::vec::Vec;
use pparse_codec::{Error, malformed, unsupported};

pub const DELTA: u64 = 0;
const E8: u64 = 1;
const E8E9: u64 = 2;
pub const ARM: u64 = 3;

/// The memory of the virtual machine that data can be in.
pub const WORK: u64 = 0x3c000;

pub fn undo5(f: &Filter, data: &mut Vec<u8>, at: u32) -> Result<(), Error> {
    match f.kind {
        DELTA => *data = delta(data, f.args[0] as usize),
        E8 | E8E9 => {
            let mut i = 0;
            while i + 4 < data.len() {
                let op = data[i];
                i += 1;
                if op != 0xe8 && (op != 0xe9 || f.kind != E8E9) {
                    continue;
                }
                let offset = (i as u32).wrapping_add(at) & 0xff_ffff;
                let a = le(&data[i..]);
                if a >> 31 == 1 {
                    if a.wrapping_add(offset) >> 31 == 0 {
                        data[i..i + 4].copy_from_slice(&a.wrapping_add(0x100_0000).to_le_bytes());
                    }
                } else if a.wrapping_sub(0x100_0000) >> 31 == 1 {
                    data[i..i + 4].copy_from_slice(&a.wrapping_sub(offset).to_le_bytes());
                }
                i += 4;
            }
        }
        _ => {
            for (i, b) in data.chunks_exact_mut(4).enumerate().filter(|(_, b)| b[3] == 0xeb) {
                let a = u32::from_le_bytes([b[0], b[1], b[2], 0]).wrapping_sub((i as u32 * 4).wrapping_add(at) / 4);
                b[..3].copy_from_slice(&a.to_le_bytes()[..3]);
            }
        }
    }
    Ok(())
}

/// `kind` is the length of the program and its crc32.
pub fn undo3(f: &Filter, data: &mut Vec<u8>, at: u32) -> Result<(), Error> {
    let half = data.len() as u64 <= WORK / 2;
    let channels = f.args[0] as usize;
    match f.kind {
        0x1d_0e06_077d if half && (1..=128).contains(&channels) => *data = delta(data, channels),
        0xd8_bc85_e701 if half && (1..=128).contains(&channels) => *data = audio(data, channels),
        0x95_1c2c_5dc8 if half && channels <= data.len() && data.len() >= 3 && f.args[1] <= 2 => *data = rgb(data, channels, f.args[1] as usize),
        0x35_ad57_6887 | 0x39_3cd7_e57e if data.len() > 4 => x86(data, at, f.kind == 0x39_3cd7_e57e),
        0x1d_0e06_077d | 0xd8_bc85_e701 | 0x95_1c2c_5dc8 | 0x35_ad57_6887 | 0x39_3cd7_e57e => return Err(malformed("a filter has parameters that cannot be")),
        _ => return Err(unsupported("a filter is a program that is not one of the standard ones")),
    }
    Ok(())
}

fn le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// Each channel is stored apart, as differences.
fn delta(data: &[u8], channels: usize) -> Vec<u8> {
    let mut out = vec![0; data.len()];
    let mut src = data.iter();
    for c in 0..channels {
        let mut v = 0u8;
        for o in out.iter_mut().skip(c).step_by(channels) {
            v = v.wrapping_sub(*src.next().unwrap_or(&0));
            *o = v;
        }
    }
    out
}

fn x86(data: &mut [u8], at: u32, e9: bool) {
    let mut i = 0;
    while i + 5 <= data.len() {
        if data[i] != 0xe8 && (data[i] != 0xe9 || !e9) {
            i += 1;
            continue;
        }
        let current = at.wrapping_add(i as u32 + 1);
        let a = le(&data[i + 1..]);
        if a >> 31 == 1 {
            if current >= a.wrapping_neg() {
                data[i + 1..i + 5].copy_from_slice(&a.wrapping_add(0x100_0000).to_le_bytes());
            }
        } else if a < 0x100_0000 {
            data[i + 1..i + 5].copy_from_slice(&a.wrapping_sub(current).to_le_bytes());
        }
        i += 5;
    }
}

/// Each of three channels is predicted from the pixel before and the row above.
fn rgb(data: &[u8], stride: usize, first: usize) -> Vec<u8> {
    let mut out = vec![0u8; data.len()];
    let mut src = data.iter();
    for c in 0..3 {
        let mut v = 0u8;
        for j in (c..data.len()).step_by(3) {
            if let Some(p) = j.checked_sub(stride) {
                let (up, corner) = (i32::from(out.get(p + 3).copied().unwrap_or(0)), i32::from(out[p]));
                let left = i32::from(v);
                let (a, b, c) = ((up - corner).abs(), (left - corner).abs(), (up - corner + left - corner).abs());
                if a > b || a > c {
                    v = if b <= c { up } else { corner } as u8;
                }
            }
            v = v.wrapping_sub(*src.next().unwrap_or(&0));
            out[j] = v;
        }
    }
    for i in (first..data.len().saturating_sub(2)).step_by(3) {
        let green = out[i + 1];
        out[i] = out[i].wrapping_add(green);
        out[i + 2] = out[i + 2].wrapping_add(green);
    }
    out
}

/// Each channel is predicted from its last three differences, with weights that adapt.
fn audio(data: &[u8], channels: usize) -> Vec<u8> {
    let mut out = vec![0u8; data.len()];
    let mut src = data.iter();
    for c in 0..channels {
        let (mut d, mut w, mut error) = ([0i32; 3], [0i32; 3], [0i64; 7]);
        let (mut last_delta, mut last) = (0i32, 0u8);
        for (count, j) in (c..data.len()).step_by(channels).enumerate() {
            let delta = i32::from(*src.next().unwrap_or(&0) as i8);
            d = [last_delta, last_delta - d[0], d[1]];
            let sum = 8 * i32::from(last) + w[0] * d[0] + w[1] * d[1] + w[2] * d[2];
            let v = ((sum >> 3) as u8).wrapping_sub(delta as u8);
            let s = delta * 8;
            for (e, x) in error.iter_mut().zip([s, s - d[0], s + d[0], s - d[1], s + d[1], s - d[2], s + d[2]]) {
                *e += i64::from(x.abs());
            }
            last_delta = i32::from(v.wrapping_sub(last) as i8);
            (last, out[j]) = (v, v);
            if count % 32 == 0 {
                let least = error.iter().min().copied();
                let best = error.iter().position(|e| Some(*e) == least).unwrap_or(0);
                error = [0; 7];
                if best > 0 {
                    let w = &mut w[(best - 1) / 2];
                    if best % 2 == 1 && *w >= -16 {
                        *w -= 1;
                    } else if best % 2 == 0 && *w < 16 {
                        *w += 1;
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The crc32 of what the old Python decoder makes of the same data.
    #[test]
    fn as_the_python_decoder() {
        let mut x = 1u32;
        let data: Vec<u8> = (0..4000u32)
            .map(|i| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345) & 0x7fff_ffff;
                let noise = (x >> 16) as u8;
                [noise, 0xe8, (i * 3) as u8, 0xe9, 0, (x >> 20 & 7) as u8][if i < 3000 { i as usize % 6 } else { 0 }]
            })
            .collect();
        let cases = [
            (0x1d_0e06_077d, [3, 0], 0x38b3_03bf),
            (0xd8_bc85_e701, [2, 0], 0x38ac_c9e6),
            (0x95_1c2c_5dc8, [60, 1], 0x60fa_80e5),
            (0x35_ad57_6887, [0, 0], 0x70f3_9d92),
            (0x39_3cd7_e57e, [0, 0], 0x9940_ab3c),
        ];
        for (kind, args, want) in cases {
            let mut out = data.clone();
            undo3(&Filter { start: 0, length: 4000, kind, args }, &mut out, 70000).unwrap();
            assert_eq!(pparse_digest::crc32(&out), want, "{kind:x}");
        }
        assert!(undo3(&Filter { start: 0, length: 4000, kind: 5, args: [0; 2] }, &mut data.clone(), 0).is_err());
    }
}
