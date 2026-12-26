//! XXH32 and XXH64 with a seed of 0, as LZ4 and zstd use them.

const P32: [u32; 5] = [0x9E37_79B1, 0x85EB_CA77, 0xC2B2_AE3D, 0x27D4_EB2F, 0x1656_67B1];
const P64: [u64; 5] = [0x9E37_79B1_85EB_CA87, 0xC2B2_AE3D_27D4_EB4F, 0x1656_67B1_9E37_79F9, 0x85EB_CA77_C2B2_AE63, 0x27D4_EB2F_1656_67C5];

/// Bytes that do not fill a block of `N` yet, and how many there were in all.
#[derive(Clone, Copy, Debug)]
struct Held<const N: usize> {
    bytes: [u8; N],
    total: u64,
}

impl<const N: usize> Held<N> {
    fn blocks(&mut self, mut data: &[u8], mut f: impl FnMut(&[u8; N])) {
        let at = (self.total % N as u64) as usize;
        self.total += data.len() as u64;
        if at > 0 {
            let n = data.len().min(N - at);
            self.bytes[at..at + n].copy_from_slice(&data[..n]);
            data = &data[n..];
            if at + n < N {
                return;
            }
            f(&self.bytes);
        }
        let (blocks, rest) = data.as_chunks::<N>();
        blocks.iter().for_each(f);
        self.bytes[..rest.len()].copy_from_slice(rest);
    }

    fn rest(&self) -> &[u8] {
        &self.bytes[..(self.total % N as u64) as usize]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Xxh32 {
    lanes: [u32; 4],
    held: Held<16>,
}

impl Default for Xxh32 {
    fn default() -> Self {
        Xxh32 { lanes: [P32[0].wrapping_add(P32[1]), P32[1], 0, P32[0].wrapping_neg()], held: Held { bytes: [0; 16], total: 0 } }
    }
}

impl Xxh32 {
    pub fn update(&mut self, data: &[u8]) {
        let lanes = &mut self.lanes;
        self.held.blocks(data, |b| {
            for (l, v) in lanes.iter_mut().zip(b.as_chunks::<4>().0) {
                *l = l.wrapping_add(u32::from_le_bytes(*v).wrapping_mul(P32[1])).rotate_left(13).wrapping_mul(P32[0]);
            }
        });
    }

    pub fn finish(&self) -> u32 {
        let mut h = if self.held.total < 16 { P32[4] } else { self.lanes.iter().zip([1, 7, 12, 18]).fold(0u32, |h, (l, r)| h.wrapping_add(l.rotate_left(r))) };
        h = h.wrapping_add(self.held.total as u32);
        let (words, rest) = self.held.rest().as_chunks::<4>();
        for w in words {
            h = h.wrapping_add(u32::from_le_bytes(*w).wrapping_mul(P32[2])).rotate_left(17).wrapping_mul(P32[3]);
        }
        for b in rest {
            h = h.wrapping_add(u32::from(*b).wrapping_mul(P32[4])).rotate_left(11).wrapping_mul(P32[0]);
        }
        h = (h ^ h >> 15).wrapping_mul(P32[1]);
        h = (h ^ h >> 13).wrapping_mul(P32[2]);
        h ^ h >> 16
    }

    /// The state, to go on with it later.
    pub fn save(&self) -> [u8; 40] {
        let mut out = [0; 40];
        for (o, l) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.lanes) {
            *o = l.to_le_bytes();
        }
        out[16..32].copy_from_slice(&self.held.bytes);
        out[32..].copy_from_slice(&self.held.total.to_le_bytes());
        out
    }

    pub fn load(b: &[u8; 40]) -> Self {
        let mut s = Xxh32::default();
        for (l, o) in s.lanes.iter_mut().zip(b.as_chunks::<4>().0) {
            *l = u32::from_le_bytes(*o);
        }
        s.held.bytes.copy_from_slice(&b[16..32]);
        s.held.total = u64::from_le_bytes(b.as_chunks::<8>().0[4]);
        s
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Xxh64 {
    lanes: [u64; 4],
    held: Held<32>,
}

impl Default for Xxh64 {
    fn default() -> Self {
        Xxh64 { lanes: [P64[0].wrapping_add(P64[1]), P64[1], 0, P64[0].wrapping_neg()], held: Held { bytes: [0; 32], total: 0 } }
    }
}

fn round64(lane: u64, v: u64) -> u64 {
    lane.wrapping_add(v.wrapping_mul(P64[1])).rotate_left(31).wrapping_mul(P64[0])
}

impl Xxh64 {
    pub fn update(&mut self, data: &[u8]) {
        let lanes = &mut self.lanes;
        self.held.blocks(data, |b| {
            for (l, v) in lanes.iter_mut().zip(b.as_chunks::<8>().0) {
                *l = round64(*l, u64::from_le_bytes(*v));
            }
        });
    }

    pub fn finish(&self) -> u64 {
        let mut h = if self.held.total < 32 {
            P64[4]
        } else {
            let h = self.lanes.iter().zip([1, 7, 12, 18]).fold(0u64, |h, (l, r)| h.wrapping_add(l.rotate_left(r)));
            self.lanes.iter().fold(h, |h, l| (h ^ round64(0, *l)).wrapping_mul(P64[0]).wrapping_add(P64[3]))
        };
        h = h.wrapping_add(self.held.total);
        let (words, rest) = self.held.rest().as_chunks::<8>();
        for w in words {
            h = (h ^ round64(0, u64::from_le_bytes(*w))).rotate_left(27).wrapping_mul(P64[0]).wrapping_add(P64[3]);
        }
        let (half, rest) = rest.as_chunks::<4>();
        for w in half {
            h = (h ^ u64::from(u32::from_le_bytes(*w)).wrapping_mul(P64[0])).rotate_left(23).wrapping_mul(P64[1]).wrapping_add(P64[2]);
        }
        for b in rest {
            h = (h ^ u64::from(*b).wrapping_mul(P64[4])).rotate_left(11).wrapping_mul(P64[0]);
        }
        h = (h ^ h >> 33).wrapping_mul(P64[1]);
        h = (h ^ h >> 29).wrapping_mul(P64[2]);
        h ^ h >> 32
    }

    /// The state, to go on with it later.
    pub fn save(&self) -> [u8; 72] {
        let mut out = [0; 72];
        for (o, l) in out.as_chunks_mut::<8>().0.iter_mut().zip(self.lanes) {
            *o = l.to_le_bytes();
        }
        out[32..64].copy_from_slice(&self.held.bytes);
        out[64..].copy_from_slice(&self.held.total.to_le_bytes());
        out
    }

    pub fn load(b: &[u8; 72]) -> Self {
        let mut s = Xxh64::default();
        for (l, o) in s.lanes.iter_mut().zip(b.as_chunks::<8>().0) {
            *l = u64::from_le_bytes(*o);
        }
        s.held.bytes.copy_from_slice(&b[32..64]);
        s.held.total = u64::from_le_bytes(b.as_chunks::<8>().0[8]);
        s
    }
}

pub fn xxh32(data: &[u8]) -> u32 {
    let mut h = Xxh32::default();
    h.update(data);
    h.finish()
}

pub fn xxh64(data: &[u8]) -> u64 {
    let mut h = Xxh64::default();
    h.update(data);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        assert_eq!((xxh32(b""), xxh32(b"abc"), xxh32(b"Nobody inspects the spammish repetition")), (0x02CC_5D05, 0x32D1_53FF, 0xE229_3B2F));
        assert_eq!((xxh64(b""), xxh64(b"abc"), xxh64(b"Nobody inspects the spammish repetition")), (0xEF46_DB37_51D8_E999, 0x44BC_2CF5_AD77_0999, 0xFBCE_A83C_8A37_8BF1));
    }

    #[test]
    fn in_pieces_and_saved() {
        let data: [u8; 200] = core::array::from_fn(|i| (i * 7) as u8);
        for step in 1..70 {
            let (mut a, mut b) = (Xxh32::default(), Xxh64::default());
            for piece in data.chunks(step) {
                a.update(piece);
                b.update(piece);
                (a, b) = (Xxh32::load(&a.save()), Xxh64::load(&b.save()));
            }
            assert_eq!((a.finish(), b.finish()), (xxh32(&data), xxh64(&data)));
        }
    }
}
