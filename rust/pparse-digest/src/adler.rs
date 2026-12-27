/// Adler-32 (zlib, DEX).
#[derive(Clone, Copy, Debug)]
pub struct Adler32 {
    a: u32,
    b: u32,
}

impl Adler32 {
    pub const fn new() -> Self {
        Self { a: 1, b: 0 }
    }

    pub fn update(&mut self, data: &[u8]) {
        // So many bytes cannot make `b` too large for 32 bits.
        for part in data.chunks(5552) {
            for x in part {
                self.a += u32::from(*x);
                self.b += self.a;
            }
            self.a %= 65_521;
            self.b %= 65_521;
        }
    }

    pub const fn value(&self) -> u32 {
        self.b << 16 | self.a
    }
}

impl Default for Adler32 {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[test]
fn check_values() {
    let sum = |data: &[u8]| {
        let mut a = Adler32::new();
        a.update(data);
        a.value()
    };
    assert_eq!((sum(b""), sum(b"123456789"), sum(&[0xff; 100_000])), (1, 0x091E_01DE, 0x149A_302C));
}
