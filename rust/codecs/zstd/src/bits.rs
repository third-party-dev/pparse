//! Bits in the two orders zstd has them.

/// Reads backwards from the end of a stream, whose last byte has a 1 above its bits. Bits before the beginning are 0, and
/// [`Back::pos`] is then below 0.
pub struct Back<'a> {
    data: &'a [u8],
    /// How many bits are left.
    pub pos: isize,
}

impl<'a> Back<'a> {
    pub fn new(data: &'a [u8]) -> Option<Self> {
        let last = *data.last().filter(|b| **b != 0)?;
        Some(Back { data, pos: data.len() as isize * 8 - last.leading_zeros() as isize - 1 })
    }

    /// 57 bits or more, from a bit on; `at` is not below 0.
    #[inline]
    fn load(&self, at: usize) -> u64 {
        let i = at >> 3;
        let word = match self.data.get(i..i + 8) {
            Some(b) => u64::from_le_bytes(b.try_into().unwrap_or([0; 8])),
            None => self.data.get(i..).unwrap_or(&[]).iter().rev().fold(0, |v, b| v << 8 | u64::from(*b)),
        };
        word >> (at & 7)
    }

    /// The next `n` bits, at most 56, the first one highest.
    #[inline]
    pub fn peek(&self, n: u32) -> u64 {
        let mask = (1u64 << n) - 1;
        let at = self.pos - n as isize;
        if at >= 0 {
            self.load(at as usize) & mask
        } else if self.pos > 0 {
            (self.load(0) & ((1 << self.pos) - 1)) << -at
        } else {
            0
        }
    }

    #[inline]
    pub fn read(&mut self, n: u32) -> u64 {
        let v = self.peek(n);
        self.pos -= n as isize;
        v
    }
}

/// Reads forwards, the first bit lowest.
pub struct Front<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl Front<'_> {
    pub fn read(&mut self, n: u32) -> Option<u32> {
        let mut v = 0;
        for i in 0..n {
            let b = self.data.get(self.pos >> 3)?;
            v |= u32::from(b >> (self.pos & 7) & 1) << i;
            self.pos += 1;
        }
        Some(v)
    }
}
