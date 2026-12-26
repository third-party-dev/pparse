use alloc::vec::Vec;

/// A decoded Value. Text and bytes borrow from the input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value<'a> {
    Null,
    Bool(bool),
    /// Any integer representable by CBOR major types 0 and 1.
    Int(i128),
    /// Integer outside the native range: sign and big-endian magnitude.
    /// For negative values the magnitude is `-1 - n`.
    BigInt { negative: bool, magnitude: &'a [u8] },
    /// Raw IEEE 754 bits, width kept. NaN is canonical.
    Float16(u16),
    Float32(u32),
    Float64(u64),
    Text(&'a str),
    /// Non-UTF-8 text: encoding name and raw bytes.
    EncodedText { encoding: &'a str, raw: &'a [u8] },
    Bytes(&'a [u8]),
    Span { source: u64, offset: u64, length: u64 },
    List(Vec<Value<'a>>),
    /// Ordered pairs, duplicates allowed.
    Map(Vec<(Value<'a>, Value<'a>)>),
    NodeRef { id: u64, generation: u64 },
}
