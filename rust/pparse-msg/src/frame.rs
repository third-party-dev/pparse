//! Where a format ends, and what can be tested without a parser: the recipe of a row of a catalog (spec/hunting.md, "Frames").

use crate::codec::*;
use crate::{Error, Result};
use alloc::boxed::Box;
use alloc::vec::Vec;
use pparse_cbor::{Decoder, Limits};

/// How deep nums can be in one another.
const DEPTH: usize = 6;

names!(Kind, KINDS, [Crc32 = "crc32", Crc32c = "crc32c", Adler32 = "adler32"]);
names!(Form, FORMS, [U8 = "u8", U16le = "u16le", U16be = "u16be", U32le = "u32le", U32be = "u32be", U64le = "u64le", U64be = "u64be"]);
names!(Which, WHICH, [First = "first", Last = "last"]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Shl,
    Align,
}

/// A number in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub at: u64,
    pub form: Form,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Num {
    Is(u64),
    Field(Place),
    Two(Op, Box<Num>, Box<Num>),
    /// The third if the first is the second.
    Swap(Box<Num>, u64, u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Length {
    At(Place),
    /// The place of a count of bytes, and of the first of them: all together.
    Bytes(u64, u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunks {
    pub at: u64,
    pub add: u64,
    pub align: u64,
    pub length: Length,
    /// A length of this value is at the place instead.
    pub long: Option<(u64, Place)>,
    /// From where in a chunk, and what the sum at its end looks like.
    pub sum: Option<(Kind, u64, Form)>,
    pub last: Option<(u64, Vec<u8>)>,
    pub only: Option<(u64, Vec<Vec<u8>>)>,
    pub mark: Option<Vec<u8>>,
    pub count: Option<Num>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub at: Num,
    pub count: Num,
    pub each: u64,
    pub offset: Place,
    pub length: Place,
    pub align: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Size {
    Number(Num),
    Chunks(Chunks),
    Table(Table),
    /// So many bytes behind the first or last of these.
    Mark(Vec<u8>, u64, Which),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sum {
    pub kind: Kind,
    pub from: Num,
    pub length: Num,
    pub at: Place,
    pub zero: Option<(u64, u64)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub size: Size,
    pub sums: Vec<Sum>,
}

impl Frame {
    /// A frame alone. The files have it in a row.
    pub fn decode(buf: &[u8]) -> Result<Self> {
        let mut d = Decoder::new(buf, Limits::DEFAULT)?;
        let f = dec_frame(&mut d)?;
        d.finish()?;
        Ok(f)
    }
}

impl Form {
    pub fn width(self) -> u64 {
        match self {
            Form::U8 => 1,
            Form::U16le | Form::U16be => 2,
            Form::U32le | Form::U32be => 4,
            Form::U64le | Form::U64be => 8,
        }
    }

    /// The number that so many bytes are.
    pub fn value(self, b: &[u8]) -> u64 {
        let up = |n: u64, b: &u8| n << 8 | u64::from(*b);
        if matches!(self, Form::U16be | Form::U32be | Form::U64be) { b.iter().fold(0, up) } else { b.iter().rev().fold(0, up) }
    }
}

fn bytes(d: &mut Decoder, least: usize, most: usize) -> Result<Vec<u8>> {
    let b = d.bytes()?;
    if (least..=most).contains(&b.len()) { Ok(b.to_vec()) } else { Err(Error::Value) }
}

fn place(d: &mut Decoder) -> Result<Place> {
    Ok(Place { at: u64_(d)?, form: Form::read(d)? })
}

fn placed(d: &mut Decoder) -> Result<Place> {
    arr(d, 2)?;
    place(d)
}

fn num(d: &mut Decoder, depth: usize) -> Result<Num> {
    if d.peek().is_some_and(|b| b >> 5 == 0) {
        return Ok(Num::Is(u64_(d)?));
    }
    if depth > DEPTH {
        return Err(Error::Value);
    }
    let (name, n) = variant(d)?;
    let op = match name {
        "field" => {
            want(2, n)?;
            return Ok(Num::Field(place(d)?));
        }
        "swap" => {
            want(3, n)?;
            return Ok(Num::Swap(Box::new(num(d, depth + 1)?), u64_(d)?, u64_(d)?));
        }
        "add" => Op::Add,
        "sub" => Op::Sub,
        "mul" => Op::Mul,
        "shl" => Op::Shl,
        "align" => Op::Align,
        _ => return Err(Error::Variant),
    };
    want(2, n)?;
    Ok(Num::Two(op, Box::new(num(d, depth + 1)?), Box::new(num(d, depth + 1)?)))
}

fn chunks(d: &mut Decoder) -> Result<Chunks> {
    let mut k = Keys::open(d, 4, 10)?;
    k.need(d, "at")?;
    let at = u64_(d)?;
    k.need(d, "add")?;
    let add = u64_(d)?;
    let mut sum = None;
    if k.has(d, "sum")? {
        arr(d, 3)?;
        sum = Some((Kind::read(d)?, u64_(d)?, Form::read(d)?));
    }
    let mut last = None;
    if k.has(d, "last")? {
        arr(d, 2)?;
        last = Some((u64_(d)?, bytes(d, 1, 8)?));
    }
    let mut long = None;
    if k.has(d, "long")? {
        arr(d, 3)?;
        long = Some((u64_(d)?, place(d)?));
    }
    let mark = if k.has(d, "mark")? { Some(bytes(d, 2, 16)?) } else { None };
    let mut only = None;
    if k.has(d, "only")? {
        arr(d, 2)?;
        only = Some((u64_(d)?, list1(d, |d| bytes(d, 1, 8))?));
    }
    k.need(d, "align")?;
    let align = within(d, 1, u64::MAX)?;
    let count = if k.has(d, "count")? { Some(num(d, 1)?) } else { None };
    k.need(d, "length")?;
    let length = match d.array_len()? {
        2 => Length::At(place(d)?),
        3 if d.text()? == "bytes" => Length::Bytes(u64_(d)?, u64_(d)?),
        _ => return Err(Error::Type),
    };
    k.end()?;
    let good = only.as_ref().is_none_or(|o: &(u64, Vec<_>)| o.1.len() <= 32) && (mark.is_none() || last.is_some()) && (count.is_none() || last.is_none());
    if good { Ok(Chunks { at, add, align, length, long, sum, last, only, mark, count }) } else { Err(Error::Value) }
}

fn table(d: &mut Decoder) -> Result<Table> {
    map(d, 6)?;
    key(d, "at")?;
    let at = num(d, 1)?;
    key(d, "each")?;
    let each = within(d, 1, u64::MAX)?;
    key(d, "align")?;
    let align = within(d, 1, u64::MAX)?;
    key(d, "count")?;
    let count = num(d, 1)?;
    key(d, "length")?;
    let length = placed(d)?;
    key(d, "offset")?;
    Ok(Table { at, count, each, offset: placed(d)?, length, align })
}

fn sum(d: &mut Decoder) -> Result<Sum> {
    let mut k = Keys::open(d, 4, 5)?;
    k.need(d, "at")?;
    let at = placed(d)?;
    k.need(d, "from")?;
    let from = num(d, 1)?;
    k.need(d, "kind")?;
    let kind = Kind::read(d)?;
    let mut zero = None;
    if k.has(d, "zero")? {
        arr(d, 2)?;
        zero = Some((u64_(d)?, u64_(d)?));
    }
    k.need(d, "length")?;
    let length = num(d, 1)?;
    k.end()?;
    Ok(Sum { kind, from, length, at, zero })
}

pub(crate) fn dec_frame(d: &mut Decoder) -> Result<Frame> {
    let mut k = Keys::open(d, 1, 2)?;
    k.need(d, "size")?;
    let (name, n) = variant(d)?;
    want(if name == "mark" { 3 } else { 1 }, n)?;
    let size = match name {
        "number" => Size::Number(num(d, 1)?),
        "chunks" => Size::Chunks(chunks(d)?),
        "table" => Size::Table(table(d)?),
        "mark" => Size::Mark(bytes(d, 2, 16)?, u64_(d)?, Which::read(d)?),
        _ => return Err(Error::Variant),
    };
    let sums = if k.has(d, "sums")? { list1(d, sum)? } else { Vec::new() };
    k.end()?;
    if sums.len() <= 8 { Ok(Frame { size, sums }) } else { Err(Error::Value) }
}
