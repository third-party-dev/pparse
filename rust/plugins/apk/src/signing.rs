//! The APK Signing Block, which is between the last entry and the directory, where no reader of ZIP looks: pairs of a number and a value, among them the
//! signatures of versions 2, 3 and 3.1. All numbers are little endian, and nearly everything has its length in front.

use alloc::vec::Vec;

pub const MAGIC: &[u8] = b"APK Sig Block 42";
/// The size of the block once more, and the magic.
pub const FOOTER: u64 = 24;

/// What the pairs are called. Those that sign have to be read by `signers`.
pub fn known(id: u64) -> Option<(&'static str, bool)> {
    Some(match id {
        0x7109871a => ("v2", true),
        0xf05368c0 => ("v3", true),
        0x1b93ad61 => ("v3.1", true),
        0x42726577 => ("padding", false),
        0x2b09189e => ("source-stamp-v1", false),
        0x6dff800d => ("source-stamp", false),
        0x504b4453 => ("dependencies", false),
        0x2146444e => ("play", false),
        0x71777777 => ("walle-channel", false),
        _ => return None,
    })
}

pub fn algorithm(id: u64) -> &'static str {
    match id {
        0x0101 => "RSA-PSS-SHA256",
        0x0102 => "RSA-PSS-SHA512",
        0x0103 => "RSA-PKCS1-SHA256",
        0x0104 => "RSA-PKCS1-SHA512",
        0x0201 => "ECDSA-SHA256",
        0x0202 => "ECDSA-SHA512",
        0x0301 => "DSA-SHA256",
        0x0421 => "VERITY-RSA-PKCS1-SHA256",
        0x0423 => "VERITY-ECDSA-SHA256",
        0x0425 => "VERITY-DSA-SHA256",
        _ => "other",
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Signer<'a> {
    /// (place in the value, certificate)
    pub certificates: Vec<(u64, &'a [u8])>,
    pub algorithms: Vec<u64>,
    /// The versions of Android that it is for.
    pub sdk: Option<(u64, u64)>,
}

struct Cursor<'a> {
    whole: &'a [u8],
    at: usize,
    to: usize,
}

impl<'a> Cursor<'a> {
    fn number(&mut self) -> Option<u64> {
        let b = self.whole.get(self.at..self.at + 4).filter(|_| self.at + 4 <= self.to)?;
        self.at += 4;
        Some(u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])))
    }

    /// A part with its length in front.
    fn part(&mut self) -> Option<Cursor<'a>> {
        let n = self.number()? as usize;
        let to = self.at.checked_add(n).filter(|to| *to <= self.to)?;
        let part = Cursor { whole: self.whole, at: self.at, to };
        self.at = to;
        Some(part)
    }

    fn more(&self) -> bool {
        self.at < self.to
    }
}

/// The signers of a value of version 2, or of 3 and 3.1; `None` if a length isn't right.
pub fn signers(value: &[u8], third: bool) -> Option<Vec<Signer<'_>>> {
    let mut all = Cursor { whole: value, at: 0, to: value.len() }.part()?;
    let mut out = Vec::new();
    while all.more() {
        let mut s = all.part()?;
        let mut signer = Signer::default();
        let mut data = s.part()?;
        data.part()?; // digests
        let mut certificates = data.part()?;
        while certificates.more() {
            let c = certificates.part()?;
            signer.certificates.push((c.at as u64, &value[c.at..c.to]));
        }
        if third {
            signer.sdk = Some((s.number()?, s.number()?));
        }
        let mut signatures = s.part()?;
        while signatures.more() {
            signer.algorithms.push(signatures.part()?.number()?);
        }
        out.push(signer);
    }
    Some(out)
}
