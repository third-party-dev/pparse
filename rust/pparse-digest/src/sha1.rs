//! SHA-1 (FIPS 180-4), only for UUIDv5, which is defined with it (RFC 9562 section 5.5). Not for security.

/// One-shot SHA-1 of the concatenation of `parts`.
pub fn sha1(parts: &[&[u8]]) -> [u8; 20] {
    let mut h = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let (mut block, mut at, mut total) = ([0u8; 64], 0, 0u64);
    for b in parts.iter().flat_map(|p| p.iter()) {
        block[at] = *b;
        at += 1;
        total += 8;
        if at == 64 {
            compress(&mut h, &block);
            at = 0;
        }
    }
    block[at] = 0x80;
    block[at + 1..].fill(0);
    if at >= 56 {
        compress(&mut h, &block);
        block = [0; 64];
    }
    block[56..].copy_from_slice(&total.to_be_bytes());
    compress(&mut h, &block);
    let mut out = [0; 20];
    for (to, w) in out.chunks_exact_mut(4).zip(h) {
        to.copy_from_slice(&w.to_be_bytes());
    }
    out
}

fn compress(h: &mut [u32; 5], block: &[u8; 64]) {
    let mut w = [0u32; 80];
    for (w, b) in w.iter_mut().zip(block.chunks_exact(4)) {
        *w = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    }
    for i in 16..80 {
        w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
    }
    let [mut a, mut b, mut c, mut d, mut e] = *h;
    for (i, w) in w.iter().enumerate() {
        let (f, k) = match i / 20 {
            0 => ((b & c) | (!b & d), 0x5a827999),
            1 => (b ^ c ^ d, 0x6ed9eba1),
            2 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
            _ => (b ^ c ^ d, 0xca62c1d6u32),
        };
        let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*w);
        (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
    }
    for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
        *x = x.wrapping_add(y);
    }
}
