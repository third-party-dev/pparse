//! The protobuf wire format, for data that is all in memory.

use crate::Error;

pub const VARINT: u8 = 0;
pub const I64: u8 = 1;
pub const LEN: u8 = 2;
pub const SGROUP: u8 = 3;
pub const EGROUP: u8 = 4;
pub const I32: u8 = 5;

/// The highest field number there is.
pub const MAX_FIELD: u64 = (1 << 29) - 1;

/// A varint at the start of some bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Varint {
    /// Its value and how many bytes it takes.
    Is(u64, usize),
    /// It goes on after these bytes.
    More,
    /// It is longer than 10 bytes.
    Bad,
}

/// Bits past the 64th are dropped, as protobuf's own readers do.
pub fn varint(b: &[u8]) -> Varint {
    let mut n = 0u64;
    for (i, &c) in b.iter().take(10).enumerate() {
        n |= ((c & 0x7f) as u64) << (7 * i);
        if c < 0x80 {
            return Varint::Is(n, i + 1);
        }
    }
    if b.len() < 10 { Varint::More } else { Varint::Bad }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item<'a> {
    Varint(u64),
    I64(u64),
    I32(u32),
    Bytes(&'a [u8]),
}

/// The fields of a message, in order. Groups are an error: descriptors have none.
#[derive(Clone)]
pub struct Fields<'a> {
    data: &'a [u8],
}

impl<'a> Fields<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Fields { data }
    }

    fn varint(&mut self) -> Result<u64, Error> {
        match varint(self.data) {
            Varint::Is(n, used) => {
                self.data = &self.data[used..];
                Ok(n)
            }
            _ => Err(Error::Wire),
        }
    }

    fn take(&mut self, n: u64) -> Result<&'a [u8], Error> {
        let n = usize::try_from(n).map_err(|_| Error::Wire)?;
        let (a, b) = self.data.split_at_checked(n).ok_or(Error::Wire)?;
        self.data = b;
        Ok(a)
    }

    fn read(&mut self) -> Result<(u32, Item<'a>), Error> {
        let tag = self.varint()?;
        let number = tag >> 3;
        if number == 0 || number > MAX_FIELD {
            return Err(Error::Wire);
        }
        let item = match tag as u8 & 7 {
            VARINT => Item::Varint(self.varint()?),
            I64 => Item::I64(u64::from_le_bytes(self.take(8)?.try_into().map_err(|_| Error::Wire)?)),
            I32 => Item::I32(u32::from_le_bytes(self.take(4)?.try_into().map_err(|_| Error::Wire)?)),
            LEN => {
                let n = self.varint()?;
                Item::Bytes(self.take(n)?)
            }
            _ => return Err(Error::Wire),
        };
        Ok((number as u32, item))
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = Result<(u32, Item<'a>), Error>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.data.is_empty() {
            return None;
        }
        let r = self.read();
        if r.is_err() {
            self.data = &[];
        }
        Some(r)
    }
}
