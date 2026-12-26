use crate::{Error, Value};
use alloc::vec::Vec;

/// Host-configured decode limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub depth: usize,
    pub items: usize,
    pub string_bytes: usize,
    pub total_bytes: usize,
}

impl Limits {
    pub const DEFAULT: Limits = Limits {
        depth: 64,
        items: 1_048_576,
        string_bytes: 16_777_216,
        total_bytes: 67_108_864,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// One item head: major type and its (minimal) argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub major: u8,
    pub arg: u64,
    /// For major 7: the additional information (20..=22 simple, 25..=27 float).
    pub info: u8,
}

const TAG_BIGPOS: u64 = 2;
const TAG_BIGNEG: u64 = 3;
const TAG_TEXT: u64 = 40001;
const TAG_SPAN: u64 = 40002;
const TAG_MAP: u64 = 40003;
const TAG_NODEREF: u64 = 40004;

/// Decode exactly one Value spanning all of `input`.
pub fn decode_value<'a>(input: &'a [u8], limits: &Limits) -> Result<Value<'a>, Error> {
    let mut d = Decoder::new(input, *limits)?;
    let v = d.value()?;
    d.finish()?;
    Ok(v)
}

/// Low-level strict reader. Message layers use the primitives; Values use `value`.
pub struct Decoder<'a> {
    buf: &'a [u8],
    pos: usize,
    limits: Limits,
    items: usize,
}

impl<'a> Decoder<'a> {
    pub fn new(buf: &'a [u8], limits: Limits) -> Result<Self, Error> {
        if buf.len() > limits.total_bytes {
            return Err(Error::TotalLimit);
        }
        Ok(Self { buf, pos: 0, limits, items: 0 })
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    /// The next byte without consuming it.
    pub fn peek(&self) -> Option<u8> {
        self.buf.get(self.pos).copied()
    }

    pub fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Error unless all input was consumed.
    pub fn finish(&self) -> Result<(), Error> {
        if self.pos == self.buf.len() { Ok(()) } else { Err(Error::TrailingBytes) }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if n > self.remaining() {
            return Err(Error::Truncated);
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn be(&mut self, n: usize) -> Result<u64, Error> {
        Ok(self.take(n)?.iter().fold(0u64, |a, &b| (a << 8) | b as u64))
    }

    /// Read one item head, counting the item against the item limit.
    pub fn head(&mut self) -> Result<Head, Error> {
        self.items += 1;
        if self.items > self.limits.items {
            return Err(Error::ItemLimit);
        }
        let b = self.take(1)?[0];
        let (major, info) = (b >> 5, b & 31);
        let arg = match info {
            0..=23 => info as u64,
            24 => {
                let v = self.be(1)?;
                if v < 24 && major != 7 {
                    return Err(Error::NonMinimal);
                }
                v
            }
            25 => {
                let v = self.be(2)?;
                if v <= 0xff && major != 7 {
                    return Err(Error::NonMinimal);
                }
                v
            }
            26 => {
                let v = self.be(4)?;
                if v <= 0xffff && major != 7 {
                    return Err(Error::NonMinimal);
                }
                v
            }
            27 => {
                let v = self.be(8)?;
                if v <= 0xffff_ffff && major != 7 {
                    return Err(Error::NonMinimal);
                }
                v
            }
            28..=30 => return Err(Error::Reserved),
            _ => return Err(Error::Indefinite),
        };
        Ok(Head { major, arg, info })
    }

    fn string(&mut self, len: u64) -> Result<&'a [u8], Error> {
        if len > self.limits.string_bytes as u64 {
            return Err(Error::StringLimit);
        }
        if len > self.remaining() as u64 {
            return Err(Error::Truncated);
        }
        self.take(len as usize)
    }

    /// Byte-string payload after a major-2 head.
    pub fn bytes_body(&mut self, h: Head) -> Result<&'a [u8], Error> {
        self.string(h.arg)
    }

    /// UTF-8 text payload after a major-3 head.
    pub fn text_body(&mut self, h: Head) -> Result<&'a str, Error> {
        core::str::from_utf8(self.string(h.arg)?).map_err(|_| Error::InvalidUtf8)
    }

    /// Read an unsigned integer item.
    pub fn uint(&mut self) -> Result<u64, Error> {
        let h = self.head()?;
        if h.major == 0 { Ok(h.arg) } else { Err(Error::BadContent) }
    }

    /// Read a definite array head, checking the count against the remaining input.
    pub fn array_len(&mut self) -> Result<usize, Error> {
        let h = self.head()?;
        if h.major != 4 {
            return Err(Error::BadContent);
        }
        self.check_count(h.arg)
    }

    pub fn check_count(&self, n: u64) -> Result<usize, Error> {
        // Every item takes at least one byte.
        if n > self.remaining() as u64 {
            return Err(Error::Truncated);
        }
        Ok(n as usize)
    }

    /// Read a text item.
    pub fn text(&mut self) -> Result<&'a str, Error> {
        let h = self.head()?;
        if h.major != 3 {
            return Err(Error::BadContent);
        }
        self.text_body(h)
    }

    /// Read a byte-string item.
    pub fn bytes(&mut self) -> Result<&'a [u8], Error> {
        let h = self.head()?;
        if h.major != 2 {
            return Err(Error::BadContent);
        }
        self.bytes_body(h)
    }

    /// Read one Value; the outermost item has depth 1.
    pub fn value(&mut self) -> Result<Value<'a>, Error> {
        self.value_at(1)
    }

    fn value_at(&mut self, depth: usize) -> Result<Value<'a>, Error> {
        if depth > self.limits.depth {
            return Err(Error::DepthLimit);
        }
        let h = self.head()?;
        match h.major {
            0 => Ok(Value::Int(h.arg as i128)),
            1 => Ok(Value::Int(-1 - h.arg as i128)),
            2 => Ok(Value::Bytes(self.bytes_body(h)?)),
            3 => Ok(Value::Text(self.text_body(h)?)),
            4 => {
                let n = self.check_count(h.arg)?;
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(self.value_at(depth + 1)?);
                }
                Ok(Value::List(v))
            }
            5 => Err(Error::NativeMap),
            6 => self.tagged(h.arg, depth),
            _ => self.simple_or_float(h),
        }
    }

    fn simple_or_float(&mut self, h: Head) -> Result<Value<'a>, Error> {
        match h.info {
            20 => Ok(Value::Bool(false)),
            21 => Ok(Value::Bool(true)),
            22 => Ok(Value::Null),
            25 => {
                let b = h.arg as u16;
                if b & 0x7c00 == 0x7c00 && b & 0x03ff != 0 && b != 0x7e00 {
                    return Err(Error::NonCanonicalNan);
                }
                Ok(Value::Float16(b))
            }
            26 => {
                let b = h.arg as u32;
                if b & 0x7f80_0000 == 0x7f80_0000 && b & 0x007f_ffff != 0 && b != 0x7fc0_0000 {
                    return Err(Error::NonCanonicalNan);
                }
                Ok(Value::Float32(b))
            }
            27 => {
                let b = h.arg;
                if b & 0x7ff0_0000_0000_0000 == 0x7ff0_0000_0000_0000
                    && b & 0x000f_ffff_ffff_ffff != 0
                    && b != 0x7ff8_0000_0000_0000
                {
                    return Err(Error::NonCanonicalNan);
                }
                Ok(Value::Float64(b))
            }
            _ => Err(Error::UnsupportedSimple),
        }
    }

    fn tagged(&mut self, tag: u64, depth: usize) -> Result<Value<'a>, Error> {
        if !matches!(tag, TAG_BIGPOS | TAG_BIGNEG | TAG_TEXT | TAG_SPAN | TAG_MAP | TAG_NODEREF) {
            return Err(Error::UnknownTag);
        }
        // The tag's content is one level deeper.
        if depth + 1 > self.limits.depth {
            return Err(Error::DepthLimit);
        }
        match tag {
            TAG_BIGPOS | TAG_BIGNEG => {
                let mag = self.bytes()?;
                if mag.first() == Some(&0) {
                    return Err(Error::NonCanonicalBigint);
                }
                // Magnitudes of up to 8 bytes fit CBOR major type 0 or 1.
                if mag.len() <= 8 {
                    return Err(Error::NonCanonicalBigint);
                }
                Ok(Value::BigInt { negative: tag == TAG_BIGNEG, magnitude: mag })
            }
            TAG_TEXT => {
                self.fixed_array(2, depth + 1)?;
                let encoding = self.text_at(depth + 2)?;
                let raw = self.bytes_at(depth + 2)?;
                Ok(Value::EncodedText { encoding, raw })
            }
            TAG_SPAN => {
                self.fixed_array(3, depth + 1)?;
                let (a, b, c) = (self.uint_at(depth + 2)?, self.uint_at(depth + 2)?, self.uint_at(depth + 2)?);
                Ok(Value::Span { source: a, offset: b, length: c })
            }
            TAG_NODEREF => {
                self.fixed_array(2, depth + 1)?;
                let (a, b) = (self.uint_at(depth + 2)?, self.uint_at(depth + 2)?);
                Ok(Value::NodeRef { id: a, generation: b })
            }
            _ => {
                let n = self.array_at(depth + 1)?;
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    self.fixed_array(2, depth + 2)?;
                    let k = self.value_at(depth + 3)?;
                    let x = self.value_at(depth + 3)?;
                    v.push((k, x));
                }
                Ok(Value::Map(v))
            }
        }
    }

    fn array_at(&mut self, depth: usize) -> Result<usize, Error> {
        if depth > self.limits.depth {
            return Err(Error::DepthLimit);
        }
        self.array_len()
    }

    fn fixed_array(&mut self, n: usize, depth: usize) -> Result<(), Error> {
        if self.array_at(depth)? == n { Ok(()) } else { Err(Error::BadContent) }
    }

    fn leaf_depth(&self, depth: usize) -> Result<(), Error> {
        if depth > self.limits.depth { Err(Error::DepthLimit) } else { Ok(()) }
    }

    fn uint_at(&mut self, depth: usize) -> Result<u64, Error> {
        self.leaf_depth(depth)?;
        self.uint()
    }

    fn text_at(&mut self, depth: usize) -> Result<&'a str, Error> {
        self.leaf_depth(depth)?;
        self.text()
    }

    fn bytes_at(&mut self, depth: usize) -> Result<&'a [u8], Error> {
        self.leaf_depth(depth)?;
        self.bytes()
    }
}
