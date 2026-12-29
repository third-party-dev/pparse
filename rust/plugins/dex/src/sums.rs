//! The two sums of the header, over what comes in pieces.

pub const SEED: [u32; 5] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];

pub fn adler(sum: u32, data: &[u8]) -> u32 {
    let (mut a, mut b) = (sum & 0xffff, sum >> 16);
    // As many as fit into 32 bits before the rest of the division has to be taken.
    for part in data.chunks(5552) {
        for x in part {
            a += u32::from(*x);
            b += a;
        }
        (a, b) = (a % 65521, b % 65521);
    }
    b << 16 | a
}

fn block(h: &mut [u32; 5], data: &[u8]) {
    let mut w = [0u32; 80];
    for (w, c) in w.iter_mut().zip(data.chunks_exact(4)) {
        *w = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
    }
    for i in 16..80 {
        w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
    }
    let [mut a, mut b, mut c, mut d, mut e] = *h;
    for (i, w) in w.iter().enumerate() {
        let (f, k) = match i / 20 {
            0 => (b & c | !b & d, 0x5a82_7999),
            1 => (b ^ c ^ d, 0x6ed9_eba1),
            2 => (b & c | b & d | c & d, 0x8f1b_bcdc),
            _ => (b ^ c ^ d, 0xca62_c1d6u32),
        };
        let next = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*w);
        (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
    }
    for (h, x) in h.iter_mut().zip([a, b, c, d, e]) {
        *h = h.wrapping_add(x);
    }
}

/// SHA-1 of more bytes. `last`: how many there were in all, if these are the last; all pieces before are a multiple of 64 long.
pub fn sha1(h: &mut [u32; 5], data: &[u8], last: Option<u64>) {
    let mut parts = data.chunks_exact(64);
    parts.by_ref().for_each(|c| block(h, c));
    if let Some(all) = last {
        let rest = parts.remainder();
        let mut end = [0u8; 128];
        end[..rest.len()].copy_from_slice(rest);
        end[rest.len()] = 0x80;
        let n = if rest.len() < 56 { 64 } else { 128 };
        end[n - 8..n].copy_from_slice(&(all * 8).to_be_bytes());
        end[..n].chunks_exact(64).for_each(|c| block(h, c));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known() {
        assert_eq!(adler(1, b"Wikipedia"), 0x11e6_0398);
        for (data, first) in [(&b""[..], 0xda39_a3ee), (b"abc", 0xa999_3e36), (&[b'a'; 119][..], 0xee97_1065), (&[b'a'; 64][..], 0x0098_ba82)] {
            let mut h = SEED;
            sha1(&mut h, data, Some(data.len() as u64));
            assert_eq!(h[0], first, "{}", data.len());
        }
    }
}
