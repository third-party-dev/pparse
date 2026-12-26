//! The filters of HDF5 that pack numbers: n-bit (5), scale and offset (6), and szip (4), which is the Rice coding of CCSDS 121.0 as libaec
//! writes it. Each undoes what HDF5 1.10 does (`H5Znbit.c`, `H5Zscaleoffset.c`, `H5Zszip.c` with libaec's `sz_compat.c` and `decode.c`); the
//! parameters are those HDF5 keeps with the filter. A chunk that is damaged gives an error: every read is checked, and every loop is bounded by
//! the size of what comes out.

use alloc::vec;
use alloc::vec::Vec;

use crate::file::*;

/// Bits taken one after another, from the high bit of each byte down.
struct Bits<'a> {
    b: &'a [u8],
    /// The byte, and how many of its bits are left.
    at: usize,
    left: u32,
}

impl Bits<'_> {
    fn new(b: &[u8]) -> Bits<'_> {
        Bits { b, at: 0, left: 8 }
    }
    fn byte(&self) -> Res<u32> {
        match self.b.get(self.at) {
            Some(x) => Ok(u32::from(*x)),
            None => bad("a chunk ends before the numbers that are packed in it"),
        }
    }
    fn next(&mut self) {
        self.at += 1;
        self.left = 8;
    }
    /// `n` bits, at most 32.
    fn take(&mut self, mut n: u32) -> Res<u64> {
        let mut v = 0u64;
        while n > 0 {
            let x = self.byte()?;
            let k = n.min(self.left);
            v = v << k | u64::from(x >> (self.left - k) & ((1u32 << k) - 1));
            self.left -= k;
            n -= k;
            if self.left == 0 {
                self.next();
            }
        }
        Ok(v)
    }
    /// The number of zeros before a one.
    fn zeros(&mut self, most: u64) -> Res<u64> {
        let mut n = 0;
        while self.take(1)? == 0 {
            n += 1;
            if n > most {
                return bad("a chunk has a run of zeros that is too long");
            }
        }
        Ok(n)
    }
}

fn mask(n: u32) -> u32 {
    if n >= 32 { u32::MAX } else { (1u32 << n) - 1 }
}

// ---- n-bit ----

const NBIT_ATOMIC: u64 = 1;
const NBIT_ARRAY: u64 = 2;
const NBIT_COMPOUND: u64 = 3;
const NBIT_NOOPTYPE: u64 = 4;
const DEPTH: u32 = 16;

struct Atomic {
    size: usize,
    big: bool,
    precision: usize,
    offset: usize,
}

/// One byte of an element: `k` among `begin..=end` (or `end..=begin`).
fn nbit_byte(out: &mut [u8], at: usize, k: usize, begin: usize, end: usize, r: &mut Bits, p: &Atomic) -> Res<()> {
    let bits = p.size * 8;
    let (mut len, offset) = if begin != end {
        if k == begin {
            (8 - (bits - p.precision - p.offset) % 8, 0)
        } else if k == end {
            let len = 8 - p.offset % 8;
            (len, 8 - len)
        } else {
            (8, 0)
        }
    } else {
        (p.precision, p.offset % 8)
    };
    let (len32, off32) = (len as u32, offset as u32);
    let val = r.byte()?;
    let slot = out.get_mut(at + k).ok_or(()).or_else(|_| bad("n-bit parameters that do not fit the elements"))?;
    if r.left > len32 {
        *slot = (((val >> (r.left - len32)) & mask(len32)) << off32) as u8;
        r.left -= len32;
    } else {
        *slot = (((val & mask(r.left)) << (len32 - r.left)) << off32) as u8;
        len -= r.left as usize;
        r.next();
        if len == 0 {
            return Ok(());
        }
        let val = r.byte()?;
        let len32 = len as u32;
        *slot |= (((val >> (r.left - len32)) & mask(len32)) << off32) as u8;
        r.left -= len32;
    }
    Ok(())
}

fn nbit_atomic(out: &mut [u8], at: usize, r: &mut Bits, p: &Atomic) -> Res<()> {
    let bits = p.size * 8;
    if p.precision == 0 || p.precision + p.offset > bits {
        return bad("n-bit parameters that do not fit the elements");
    }
    if p.big {
        let begin = (bits - p.precision - p.offset) / 8;
        let end = if p.offset % 8 != 0 { (bits - p.offset) / 8 } else { (bits - p.offset) / 8 - 1 };
        for k in begin..=end {
            nbit_byte(out, at, k, begin, end, r, p)?;
        }
    } else {
        let top = p.precision + p.offset;
        let begin = if top % 8 != 0 { top / 8 } else { top / 8 - 1 };
        let end = p.offset / 8;
        for k in (end..=begin).rev() {
            nbit_byte(out, at, k, begin, end, r, p)?;
        }
    }
    Ok(())
}

fn nbit_noop(out: &mut [u8], at: usize, r: &mut Bits, size: usize) -> Res<()> {
    for i in 0..size {
        let v = r.take(8)? as u8;
        *out.get_mut(at + i).ok_or(()).or_else(|_| bad("n-bit parameters that do not fit the elements"))? = v;
    }
    Ok(())
}

struct Params<'a> {
    v: &'a [u64],
    i: usize,
}

impl Params<'_> {
    fn next(&mut self) -> Res<u64> {
        let v = self.v.get(self.i).copied();
        self.i += 1;
        v.map_or(bad("the n-bit filter has too few parameters"), Ok)
    }
    fn atomic(&mut self) -> Res<Atomic> {
        let (size, order, precision, offset) = (self.next()?, self.next()?, self.next()?, self.next()?);
        if size == 0 || size > 64 || order > 1 {
            return bad("n-bit parameters that do not fit the elements");
        }
        Ok(Atomic { size: size as usize, big: order == 1, precision: precision as usize, offset: offset as usize })
    }
}

fn nbit_array(out: &mut [u8], at: usize, r: &mut Bits, p: &mut Params, depth: u32) -> Res<()> {
    if depth > DEPTH {
        return bad("the n-bit filter has types nested too deeply");
    }
    let total = p.next()? as usize;
    match p.next()? {
        NBIT_ATOMIC => {
            let a = p.atomic()?;
            for i in 0..total / a.size {
                nbit_atomic(out, at + i * a.size, r, &a)?;
            }
        }
        NBIT_ARRAY | NBIT_COMPOUND => {
            p.i -= 1;
            let class = p.next()?;
            let base = p.v.get(p.i).copied().unwrap_or(0) as usize;
            if base == 0 {
                return bad("n-bit parameters that do not fit the elements");
            }
            let start = p.i;
            for i in 0..total / base {
                p.i = start;
                if class == NBIT_ARRAY { nbit_array(out, at + i * base, r, p, depth + 1)? } else { nbit_compound(out, at + i * base, r, p, depth + 1)? }
            }
        }
        NBIT_NOOPTYPE => {
            p.next()?;
            nbit_noop(out, at, r, total)?;
        }
        _ => return bad("the n-bit filter has a type of an unknown class"),
    }
    Ok(())
}

fn nbit_compound(out: &mut [u8], at: usize, r: &mut Bits, p: &mut Params, depth: u32) -> Res<()> {
    if depth > DEPTH {
        return bad("the n-bit filter has types nested too deeply");
    }
    let _size = p.next()?;
    let members = p.next()?;
    for _ in 0..members {
        let place = at + p.next()? as usize;
        match p.next()? {
            NBIT_ATOMIC => {
                let a = p.atomic()?;
                nbit_atomic(out, place, r, &a)?;
            }
            NBIT_ARRAY => nbit_array(out, place, r, p, depth + 1)?,
            NBIT_COMPOUND => nbit_compound(out, place, r, p, depth + 1)?,
            NBIT_NOOPTYPE => {
                let size = p.next()? as usize;
                nbit_noop(out, place, r, size)?;
            }
            _ => return bad("the n-bit filter has a type of an unknown class"),
        }
    }
    Ok(())
}

/// The n-bit filter: `[count, as is, elements, class, size, ...]`.
pub fn nbit(b: &[u8], v: &[u64], size: u64) -> Res<Vec<u8>> {
    if v.get(1).copied().unwrap_or(0) != 0 {
        return Ok(b.to_vec());
    }
    let (Some(&count), Some(&class), Some(&width)) = (v.get(2), v.get(3), v.get(4)) else { return bad("the n-bit filter has too few parameters") };
    if width == 0 || count.checked_mul(width) != Some(size) {
        return bad("the n-bit filter does not have the size of a chunk");
    }
    let mut out = vec![0u8; size as usize];
    let mut r = Bits::new(b);
    let width = width as usize;
    match class {
        NBIT_ATOMIC => {
            let a = Params { v, i: 4 }.atomic()?;
            for i in 0..count as usize {
                nbit_atomic(&mut out, i * width, &mut r, &a)?;
            }
        }
        NBIT_ARRAY | NBIT_COMPOUND => {
            for i in 0..count as usize {
                let mut p = Params { v, i: 4 };
                if class == NBIT_ARRAY { nbit_array(&mut out, i * width, &mut r, &mut p, 0)? } else { nbit_compound(&mut out, i * width, &mut r, &mut p, 0)? }
            }
        }
        // A type that is not packed is kept as it is.
        NBIT_NOOPTYPE => {
            for i in 0..count as usize {
                nbit_noop(&mut out, i * width, &mut r, width)?;
            }
        }
        _ => return bad("the n-bit filter has a type of an unknown class"),
    }
    Ok(out)
}

// ---- scale and offset ----

/// `[scale type, scale factor, elements, class (0 integer, 1 float), size, signed, order (1 big), fill defined, fill...]`.
pub fn scaleoffset(b: &[u8], v: &[u64], size: u64) -> Res<Vec<u8>> {
    if v.len() < 8 {
        return bad("the scale and offset filter has too few parameters");
    }
    let (kind, factor, count, class, width, big, filled) = (v[0], v[1] as u32 as i32, v[2], v[3], v[4], v[6] == 1, v[7] == 1);
    if !matches!(width, 1 | 2 | 4 | 8) || count.checked_mul(width) != Some(size) || class > 1 {
        return bad("the scale and offset filter does not have the size of a chunk");
    }
    if class == 1 && (kind != 0 || !matches!(width, 4 | 8)) {
        return unsupported("the chunks are scaled in a way that is not supported");
    }
    if b.len() < 21 {
        return bad("a chunk ends before the numbers that are packed in it");
    }
    let minbits = u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let n = usize::from(b[4]).min(8);
    let minval = b[5..5 + n].iter().rev().fold(0u64, |a, x| a << 8 | u64::from(*x));
    let (count, width) = (count as usize, width as usize);
    let bits = 8 * width as u64;
    if minbits > bits {
        return bad("the scale and offset filter does not have the size of a chunk");
    }
    let body = &b[21..];
    let order = |mut out: Vec<u8>| {
        if big {
            out.chunks_exact_mut(width).for_each(|e| e.reverse());
        }
        out
    };
    if minbits == bits {
        return match body.get(..size as usize) {
            Some(raw) => Ok(order(raw.to_vec())),
            None => bad("a chunk ends before the numbers that are packed in it"),
        };
    }
    // The numbers as they are packed, little-endian.
    let mut packed = vec![0u8; size as usize];
    if minbits > 0 {
        let a = Atomic { size: width, big: false, precision: minbits as usize, offset: 0 };
        let mut r = Bits::new(body);
        for i in 0..count {
            nbit_atomic(&mut packed, i * width, &mut r, &a)?;
        }
    }
    let fill: Vec<u8> = (0..width).map(|j| (v.get(8 + j / 4).copied().unwrap_or(0) >> (8 * (j % 4))) as u8).collect();
    let word = |e: &[u8]| e.iter().rev().fold(0u64, |a, x| a << 8 | u64::from(*x));
    let all = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
    let top = (1u64 << minbits) - 1;
    let mut out = Vec::with_capacity(size as usize);
    for e in packed.chunks_exact(width) {
        let n = word(e);
        if class == 0 {
            if filled && minbits > 0 && n == top {
                out.extend_from_slice(&fill);
            } else {
                out.extend_from_slice(&(n.wrapping_add(minval) & all).to_le_bytes()[..width]);
            }
        } else if width == 4 {
            let min = f32::from_bits(minval as u32);
            if filled && n as u32 as i32 == top as u32 as i32 {
                out.extend_from_slice(&fill);
            } else {
                let x = (n as u32 as i32) as f32 / ten_f32(factor) + min;
                out.extend_from_slice(&x.to_le_bytes());
            }
        } else {
            let min = f64::from_bits(minval);
            if filled && n as i64 == top as i64 {
                out.extend_from_slice(&fill);
            } else {
                let x = (n as i64) as f64 / ten_f64(factor) + min;
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
    }
    Ok(order(out))
}

/// 10 to the power `d`, as `powf` gives it for the small powers that are used.
fn ten_f32(d: i32) -> f32 {
    let p = (0..d.unsigned_abs().min(64)).fold(1f32, |p, _| p * 10.0);
    if d < 0 { 1.0 / p } else { p }
}

fn ten_f64(d: i32) -> f64 {
    let p = (0..d.unsigned_abs().min(400)).fold(1f64, |p, _| p * 10.0);
    if d < 0 { 1.0 / p } else { p }
}

// ---- szip ----

const SZ_MSB: u64 = 16;
const SZ_NN: u64 = 32;
const ROS: u64 = 5;

/// The second extension: for each number m, the sum of the pair and the first m with that sum.
fn second(m: u64) -> Option<(u64, u64)> {
    let mut k = 0;
    for i in 0..13 {
        if m < k + i + 1 {
            return Some((i, k));
        }
        k += i + 1;
    }
    None
}

/// Decodes `total` samples of `bps` bits, each block of `block` samples and `rsi` blocks to a reference.
fn aec(b: &[u8], bps: u32, block: u64, rsi: u64, pp: bool, total: u64) -> Res<Vec<u64>> {
    let id_len = if bps > 16 { 5 } else if bps > 8 { 4 } else { 3 };
    let uncompressed = (1u64 << id_len) - 1;
    let xmax = if bps == 64 { u64::MAX } else { (1u64 << bps) - 1 };
    let mut r = Bits::new(b);
    let mut out: Vec<u64> = Vec::with_capacity(total as usize);
    let most = 8 * b.len() as u64;
    let take = |r: &mut Bits, n: u32| -> Res<u64> { if n > 32 { Ok(r.take(n - 32)? << 32 | r.take(32)?) } else { r.take(n) } };
    while (out.len() as u64) < total {
        // One reference sample interval.
        let mut buf: Vec<u64> = Vec::new();
        let size = rsi * block;
        while (buf.len() as u64) < size && ((out.len() + buf.len()) as u64) < total {
            let start = buf.len() as u64;
            let refer = pp && start == 0;
            let id = r.take(id_len)?;
            if id == 0 {
                let second_ext = r.take(1)? == 1;
                if refer {
                    buf.push(take(&mut r, bps)?);
                }
                if second_ext {
                    let mut i = u64::from(refer);
                    while i < block {
                        let m = r.zeros(most)?;
                        let Some((sum, first)) = second(m) else { return bad("a chunk has szip data that is not right") };
                        let d1 = m - first;
                        if i & 1 == 0 {
                            buf.push(sum - d1);
                            i += 1;
                        }
                        buf.push(d1);
                        i += 1;
                    }
                } else {
                    let mut zero = r.zeros(most)? + 1;
                    if zero == ROS {
                        let used = start / block;
                        zero = (rsi - used).min(64 - used % 64);
                    } else if zero > ROS {
                        zero -= 1;
                    }
                    let n = (zero * block).saturating_sub(u64::from(refer));
                    if buf.len() as u64 + n > size {
                        return bad("a chunk has szip data that is not right");
                    }
                    buf.resize(buf.len() + n as usize, 0);
                }
            } else if id == uncompressed {
                for _ in 0..block {
                    buf.push(take(&mut r, bps)?);
                }
            } else {
                let k = (id - 1) as u32;
                if refer {
                    buf.push(take(&mut r, bps)?);
                }
                let n = (block - u64::from(refer)) as usize;
                let at = buf.len();
                for _ in 0..n {
                    let z = r.zeros(most)?;
                    buf.push(z.checked_shl(k).unwrap_or(0));
                }
                if k > 0 {
                    for x in &mut buf[at..at + n] {
                        *x += take(&mut r, k)?;
                    }
                }
            }
        }
        // Undo the prediction: each sample was the difference to the one before, folded to be positive.
        if pp && !buf.is_empty() {
            let mut data = buf[0];
            for x in buf.iter_mut().skip(1) {
                let d = *x;
                let half = (d >> 1) + (d & 1);
                let low = data <= xmax - data;
                let room = if low { data } else { xmax - data };
                if half <= room {
                    data = if d & 1 == 0 { data.wrapping_add(d >> 1) } else { data.wrapping_sub((d >> 1) + 1) };
                } else {
                    data = if low { d } else { xmax - d };
                }
                *x = data & xmax;
            }
        }
        out.extend(buf.into_iter().map(|x| x & xmax));
    }
    out.truncate(total as usize);
    Ok(out)
}

/// The szip filter: `[options, pixels per block, bits per pixel, pixels per scanline]`; the chunk begins with its size, 4 bytes.
pub fn szip(b: &[u8], v: &[u64], size: u64) -> Res<Vec<u8>> {
    let (Some(&options), Some(&ppb), Some(&bpp), Some(&ppsl)) = (v.first(), v.get(1), v.get(2), v.get(3)) else { return bad("the szip filter has too few parameters") };
    if b.len() < 4 || u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])) != size {
        return bad("a chunk does not have the size it should");
    }
    if !(1..=64).contains(&bpp) || !matches!(ppb, 2..=32) || ppb % 2 != 0 || ppsl == 0 || ppsl > 1 << 20 {
        return bad("the szip filter has parameters that are not right");
    }
    let body = &b[4..];
    let (msb, pp) = (options & SZ_MSB != 0, options & SZ_NN != 0);
    let rsi = ppsl.div_ceil(ppb);
    // Each byte of a wide element is a sample, all the first bytes before all the second ones (libaec 1.1, with or without prediction).
    let planes = bpp == 32 || bpp == 64;
    let bps = if planes { 8 } else { bpp };
    if bps > 32 {
        return unsupported("the chunks are compressed in a way that is not supported");
    }
    let width = if bps > 16 { 4 } else if bps > 8 { 2 } else { 1 };
    if size % width != 0 {
        return bad("a chunk does not have the size it should");
    }
    let pixels = size / width;
    let pad = ppsl % ppb != 0;
    let lines = pixels.div_ceil(ppsl);
    let total = if pad { rsi * ppb * lines } else { pixels };
    if total > 4 * pixels + 64 * ppb {
        return bad("the szip filter has parameters that are not right");
    }
    let samples = aec(body, bps as u32, ppb, rsi, pp, total)?;
    let mut out = Vec::with_capacity(size as usize);
    let put = |out: &mut Vec<u8>, x: u64| {
        let bytes = x.to_le_bytes();
        if msb {
            out.extend(bytes[..width as usize].iter().rev());
        } else {
            out.extend_from_slice(&bytes[..width as usize]);
        }
    };
    if pad {
        let line = (rsi * ppb) as usize;
        for (i, row) in samples.chunks(line).enumerate() {
            let keep = (pixels - i as u64 * ppsl).min(ppsl) as usize;
            row[..keep].iter().for_each(|x| put(&mut out, *x));
        }
    } else {
        samples.iter().for_each(|x| put(&mut out, *x));
    }
    if out.len() as u64 != size {
        return bad("a chunk does not have the size it should");
    }
    if planes {
        let wide = (bpp / 8) as usize;
        let n = size as usize / wide;
        let mut whole = vec![0u8; size as usize];
        for (k, plane) in out.chunks(n).enumerate().take(wide) {
            for (i, x) in plane.iter().enumerate() {
                whole[i * wide + k] = *x;
            }
        }
        return Ok(whole);
    }
    Ok(out)
}

