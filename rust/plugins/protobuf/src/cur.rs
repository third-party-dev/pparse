//! Reading protobuf from a window of a file.

use pparse_protodesc::wire::{self, Varint};
use pparse_sdk::msg::ErrorCode;

/// Why a field was not read.
pub enum Stop {
    /// It goes on after the window.
    More,
    /// It goes on after the end of what holds it.
    Cut,
    Fail(ErrorCode, &'static str),
}

pub const fn bad<T>(message: &'static str) -> Result<T, Stop> {
    Err(Stop::Fail(ErrorCode::Malformed, message))
}

/// Reads from the window at `at`, an absolute offset. It can be moved past the window, never past the end.
#[derive(Clone)]
pub struct Cur<'a> {
    pub data: &'a [u8],
    pub base: u64,
    pub at: u64,
    pub end: u64,
}

impl<'a> Cur<'a> {
    /// The rest of the window, up to the end.
    pub fn rest(&self) -> &'a [u8] {
        let from = usize::try_from(self.at.saturating_sub(self.base)).unwrap_or(usize::MAX);
        let b = self.data.get(from..).unwrap_or(&[]);
        &b[..b.len().min(usize::try_from(self.end - self.at).unwrap_or(usize::MAX))]
    }
    pub fn take(&mut self, n: u64) -> Result<&'a [u8], Stop> {
        if n > self.end - self.at {
            return Err(Stop::Cut);
        }
        let b = self.rest().get(..n as usize).ok_or(Stop::More)?;
        self.at += n;
        Ok(b)
    }
    pub fn skip(&mut self, n: u64) -> Result<(), Stop> {
        if n > self.end - self.at {
            return Err(Stop::Cut);
        }
        self.at += n;
        Ok(())
    }
    pub fn varint(&mut self) -> Result<u64, Stop> {
        let b = self.rest();
        match wire::varint(b) {
            Varint::Is(n, used) => {
                self.at += used as u64;
                Ok(n)
            }
            Varint::More if b.len() as u64 == self.end - self.at => Err(Stop::Cut),
            Varint::More => Err(Stop::More),
            Varint::Bad => bad("a varint is longer than 10 bytes"),
        }
    }
    pub fn fixed(&mut self, size: u64) -> Result<u64, Stop> {
        Ok(little(self.take(size)?))
    }
    /// The number and wire type of the next field.
    pub fn tag(&mut self) -> Result<(u32, u8), Stop> {
        let tag = self.varint()?;
        let (number, wire) = (tag >> 3, tag as u8 & 7);
        if number == 0 || number > wire::MAX_FIELD {
            return bad("a field number is 0 or too large");
        }
        if wire > wire::I32 {
            return bad("a field has an unknown wire type");
        }
        Ok((number as u32, wire))
    }
}

pub fn little(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |n, b| n << 8 | *b as u64)
}
