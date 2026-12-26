//! UUIDs (RFC 9562): the two versions that identities use, and their text form.

use crate::sha1::sha1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Uuid(pub [u8; 16]);

impl Uuid {
    /// Version 5: made from a namespace and a name; the same two always give the same UUID.
    pub fn v5(namespace: Uuid, name: &[u8]) -> Uuid {
        let h = sha1(&[&namespace.0, name]);
        let mut b = [0; 16];
        b.copy_from_slice(&h[..16]);
        Self::stamped(b, 5)
    }

    /// Version 4 from 16 random bytes, which the caller brings.
    pub fn v4(random: [u8; 16]) -> Uuid {
        Self::stamped(random, 4)
    }

    fn stamped(mut b: [u8; 16], version: u8) -> Uuid {
        b[6] = b[6] & 0x0f | version << 4;
        b[8] = b[8] & 0x3f | 0x80;
        Uuid(b)
    }

    /// Read the usual form, 8-4-4-4-12 hex digits.
    pub fn parse(s: &str) -> Option<Uuid> {
        let s = s.as_bytes();
        if s.len() != 36 {
            return None;
        }
        let (mut b, mut n) = ([0u8; 16], 0);
        for (i, c) in s.iter().enumerate() {
            if matches!(i, 8 | 13 | 18 | 23) {
                if *c != b'-' {
                    return None;
                }
                continue;
            }
            let d = (*c as char).to_digit(16)? as u8;
            b[n / 2] = b[n / 2] << 4 | d;
            n += 1;
        }
        Some(Uuid(b))
    }
}

impl core::fmt::Display for Uuid {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for (i, b) in self.0.iter().enumerate() {
            if matches!(i, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}
