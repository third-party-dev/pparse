//! The encoding: what the first bytes of an element say about it.

use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Nil,
    Bool(bool),
    Int(i128),
    F32(u32),
    F64(u64),
    Str,
    Bin,
    Ext(i8),
    Array,
    Map,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    pub kind: Kind,
    /// Bytes before the text, the data or the first item.
    pub len: u64,
    /// Bytes of the text or the data.
    pub body: u64,
    /// Items, or pairs of a map.
    pub items: u64,
}

pub enum Parsed {
    Head(Head),
    /// There have to be so many bytes.
    More(u64),
    Bad,
}

pub fn head(b: &[u8]) -> Parsed {
    let Some(&c) = b.first() else { return Parsed::More(1) };
    let plain = |kind| Parsed::Head(Head { kind, len: 1, body: 0, items: 0 });
    // The numbers after the first byte: how many bytes they take.
    let width = match c {
        0xc4 | 0xc7 | 0xcc | 0xd0 | 0xd9 => 1,
        0xc5 | 0xc8 | 0xcd | 0xd1 | 0xda | 0xdc | 0xde => 2,
        0xc6 | 0xc9 | 0xca | 0xce | 0xd2 | 0xdb | 0xdd | 0xdf => 4,
        0xcb | 0xcf | 0xd3 => 8,
        _ => 0,
    };
    let ext = matches!(c, 0xc7..=0xc9 | 0xd4..=0xd8);
    let len = 1 + width + usize::from(ext);
    if b.len() < len {
        return Parsed::More(len as u64);
    }
    let n = b[1..=width].iter().fold(0u64, |n, x| n << 8 | u64::from(*x));
    let with = |kind, body, items| Parsed::Head(Head { kind, len: len as u64, body, items });
    match c {
        0..=0x7f => plain(Kind::Int(c.into())),
        0x80..=0x8f => with(Kind::Map, 0, u64::from(c & 15)),
        0x90..=0x9f => with(Kind::Array, 0, u64::from(c & 15)),
        0xa0..=0xbf => with(Kind::Str, u64::from(c & 31), 0),
        0xc0 => plain(Kind::Nil),
        0xc1 => Parsed::Bad,
        0xc2 | 0xc3 => plain(Kind::Bool(c == 0xc3)),
        0xc4..=0xc6 => with(Kind::Bin, n, 0),
        0xc7..=0xc9 => with(Kind::Ext(b[len - 1] as i8), n, 0),
        0xca => with(Kind::F32(n as u32), 0, 0),
        0xcb => with(Kind::F64(n), 0, 0),
        0xcc..=0xcf => with(Kind::Int(n.into()), 0, 0),
        0xd0 => with(Kind::Int((n as i8).into()), 0, 0),
        0xd1 => with(Kind::Int((n as i16).into()), 0, 0),
        0xd2 => with(Kind::Int((n as i32).into()), 0, 0),
        0xd3 => with(Kind::Int((n as i64).into()), 0, 0),
        0xd4..=0xd8 => with(Kind::Ext(b[1] as i8), 1 << (c - 0xd4), 0),
        0xd9..=0xdb => with(Kind::Str, n, 0),
        0xdc | 0xdd => with(Kind::Array, 0, n),
        0xde | 0xdf => with(Kind::Map, 0, n),
        0xe0.. => plain(Kind::Int((c as i8).into())),
    }
}

/// An array as Flax writes it in an ext of type 1 (or 3, for a number of numpy): `[shape, dtype, bytes]`.
pub struct Ndarray {
    pub shape: Vec<u64>,
    pub dtype: Vec<u8>,
    /// Where the bytes begin in the ext's data, and how many there are.
    pub at: u64,
    pub length: u64,
}

/// `body` is the beginning of the data of an ext that has `length` bytes.
pub fn ndarray(body: &[u8], length: u64) -> Option<Ndarray> {
    let mut at = 0;
    let mut next = || {
        let Parsed::Head(h) = head(body.get(at..)?) else { return None };
        at += h.len as usize;
        let from = at;
        if h.kind == Kind::Str || (h.kind == Kind::Bin && h.body < 64) {
            at += h.body as usize;
        }
        Some((h, from))
    };
    let list = |h: Head| (h.kind == Kind::Array).then_some(h.items);
    if list(next()?.0)? != 3 {
        return None;
    }
    let rank = list(next()?.0).filter(|n| *n <= 64)?;
    let shape = (0..rank).map(|_| if let Kind::Int(n) = next()?.0.kind { u64::try_from(n).ok() } else { None }).collect::<Option<Vec<u64>>>()?;
    let (name, from) = next()?;
    if !matches!(name.kind, Kind::Str | Kind::Bin) || name.body > 63 {
        return None;
    }
    let dtype = body.get(from..from + name.body as usize)?.to_vec();
    let (data, at) = next()?;
    let whole = (data.kind == Kind::Bin || data.kind == Kind::Str) && at as u64 + data.body == length;
    whole.then_some(Ndarray { shape, dtype, at: at as u64, length: data.body })
}
