//! Table-driven reflected CRC-32 variants.

const fn make_table(poly: u32) -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { (c >> 1) ^ poly } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static IEEE: [u32; 256] = make_table(0xEDB8_8320);
static CASTAGNOLI: [u32; 256] = make_table(0x82F6_3B78);

fn feed(table: &[u32; 256], state: u32, data: &[u8]) -> u32 {
    let mut c = state;
    for &b in data {
        c = table[((c ^ b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    c
}

macro_rules! crc_type {
    ($name:ident, $table:ident, $oneshot:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Clone, Copy, Debug)]
        pub struct $name {
            state: u32,
        }

        impl $name {
            pub const fn new() -> Self {
                Self { state: 0xFFFF_FFFF }
            }

            /// Resume from a previously finalized checksum value.
            pub const fn from_value(value: u32) -> Self {
                Self { state: !value }
            }

            pub fn update(&mut self, data: &[u8]) {
                self.state = feed(&$table, self.state, data);
            }

            /// The checksum of everything fed so far; the hasher stays usable.
            pub const fn value(&self) -> u32 {
                !self.state
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        /// One-shot checksum of `data`.
        pub fn $oneshot(data: &[u8]) -> u32 {
            let mut h = $name::new();
            h.update(data);
            h.value()
        }
    };
}

crc_type!(Crc32, IEEE, crc32, "CRC-32/IEEE (zlib, zip, gzip).");
crc_type!(Crc32c, CASTAGNOLI, crc32c, "CRC-32C (Castagnoli).");

const fn make_table64() -> [u64; 256] {
    let mut t = [0u64; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u64;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xC96C_5795_D787_0F42 } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static XZ: [u64; 256] = make_table64();

/// CRC-64 (ECMA-182, as xz has it) of more data, given that of what came before it: 0 at the beginning.
pub fn crc64(before: u64, data: &[u8]) -> u64 {
    !data.iter().fold(!before, |c, b| XZ[(c as u8 ^ b) as usize] ^ c >> 8)
}

#[cfg(test)]
#[test]
fn crc64_check_value() {
    assert_eq!(crc64(0, b"123456789"), 0x995D_C9BB_DF19_39FA);
    assert_eq!(crc64(crc64(0, b"1234"), b"56789"), 0x995D_C9BB_DF19_39FA);
}
