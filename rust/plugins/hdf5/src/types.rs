//! Datatypes, dataspaces, and the values of attributes.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::msg::Span;
use pparse_sdk::pool::{PV, Pool};

use crate::file::*;

const MAX_DEPTH: usize = 16;
/// Longer text, and longer lists, are given as where they are.
const MAX_TEXT: u64 = 1 << 10;
const MAX_LIST: u64 = 64 << 10;

pub enum Type {
    Int { size: u64, signed: bool, big: bool },
    Float { size: u64, big: bool, exponent: u8 },
    /// `pad`: 0 ends at a NUL, 1 is filled with NULs, 2 with spaces.
    Text { size: u64, pad: u8 },
    Opaque { size: u64, tag: Vec<u8> },
    /// Name, offset, type.
    Struct { size: u64, fields: Vec<(Vec<u8>, u64, Type)> },
    Enum { base: Box<Type>, names: Vec<(Vec<u8>, u64)> },
    Array { dims: Vec<u64>, base: Box<Type>, size: u64 },
    VarText { size: u64 },
    VarList { base: Box<Type>, size: u64 },
    Reference { size: u64, region: bool },
    Complex { base: Box<Type>, size: u64 },
    Bits { size: u64 },
    Time { size: u64 },
}

impl Type {
    pub fn parse(c: &mut Cur, depth: usize) -> Res<Type> {
        if depth > MAX_DEPTH {
            return limit("a datatype is nested too deeply");
        }
        let head = c.u(1)?;
        let (class, version) = (head & 15, head >> 4);
        let bits = c.u(3)?;
        let size = c.u(4)?;
        let big = bits & 1 != 0;
        // The names in old versions are filled up to a multiple of 8 bytes.
        let name = |c: &mut Cur| -> Res<Vec<u8>> {
            let from = c.at;
            let n = c.text()?.to_vec();
            if version < 3 {
                let used = (c.at - from) as u64;
                c.take(used.next_multiple_of(8) - used)?;
            }
            Ok(n)
        };
        Ok(match class {
            0 => {
                c.take(4)?;
                Type::Int { size, signed: bits & 8 != 0, big }
            }
            1 => {
                let p = c.take(12)?;
                Type::Float { size, big, exponent: p[5] }
            }
            2 => {
                c.take(2)?;
                Type::Time { size }
            }
            3 => Type::Text { size, pad: (bits & 15) as u8 },
            4 => {
                c.take(4)?;
                Type::Bits { size }
            }
            5 => {
                let tag = c.take(bits & 0xff)?;
                Type::Opaque { size, tag: tag.split(|b| *b == 0).next().unwrap_or(&[]).to_vec() }
            }
            6 => {
                let mut fields = Vec::new();
                for _ in 0..bits & 0xffff {
                    let n = name(c)?;
                    let at = c.u(if version < 3 { 4 } else { bytes_for(size) })?;
                    let mut dims = Vec::new();
                    if version == 1 {
                        let rank = c.u(4)? & 0xff;
                        c.take(8)?;
                        let all = c.take(16)?;
                        dims = all.chunks_exact(4).take(rank as usize).map(uint).collect();
                    }
                    let mut t = Type::parse(c, depth + 1)?;
                    if !dims.is_empty() {
                        let Some(size) = dims.iter().try_fold(t.size(), |n, d| n.checked_mul(*d)) else { return bad("a datatype is too large") };
                        t = Type::Array { dims, base: Box::new(t), size };
                    }
                    if at.checked_add(t.size()).is_none_or(|end| end > size) {
                        return bad("a field reaches past the end of its type");
                    }
                    fields.push((n, at, t));
                }
                Type::Struct { size, fields }
            }
            7 => Type::Reference { size, region: bits & 15 == 1 },
            8 => {
                let base = Type::parse(c, depth + 1)?;
                let names = (0..bits & 0xffff).map(|_| name(c)).collect::<Res<Vec<_>>>()?;
                let big = matches!(base, Type::Int { big: true, .. });
                let names = names.into_iter().map(|n| Ok((n, number(c.take(size)?, big)))).collect::<Res<Vec<_>>>()?;
                Type::Enum { base: Box::new(base), names }
            }
            9 => {
                let base = Type::parse(c, depth + 1)?;
                if bits & 15 == 1 { Type::VarText { size } } else { Type::VarList { base: Box::new(base), size } }
            }
            10 => {
                let rank = c.u(1)?;
                if version < 3 {
                    c.take(3)?;
                }
                let dims = (0..rank).map(|_| c.u(4)).collect::<Res<Vec<_>>>()?;
                if version < 3 {
                    c.take(4 * rank)?;
                }
                Type::Array { dims, base: Box::new(Type::parse(c, depth + 1)?), size }
            }
            11 => Type::Complex { base: Box::new(Type::parse(c, depth + 1)?), size },
            _ => return unsupported("a datatype of an unknown class"),
        })
    }

    pub fn size(&self) -> u64 {
        match self {
            Type::Int { size, .. } | Type::Float { size, .. } | Type::Text { size, .. } | Type::Opaque { size, .. } | Type::Struct { size, .. } => *size,
            Type::Array { size, .. } | Type::VarText { size } | Type::VarList { size, .. } | Type::Reference { size, .. } => *size,
            Type::Complex { size, .. } | Type::Bits { size } | Type::Time { size } => *size,
            Type::Enum { base, .. } => base.size(),
        }
    }

    fn is_bool(names: &[(Vec<u8>, u64)]) -> bool {
        matches!(names, [(f, 0), (t, 1)] if f == b"FALSE" && t == b"TRUE")
    }

    /// The name of the type as the other formats spell it, or the class for what they do not have.
    pub fn name(&self) -> &'static str {
        match self {
            Type::Int { size, signed, .. } => match (size, signed) {
                (1, true) => "I8",
                (2, true) => "I16",
                (4, true) => "I32",
                (8, true) => "I64",
                (1, false) => "U8",
                (2, false) => "U16",
                (4, false) => "U32",
                (8, false) => "U64",
                _ => "INT",
            },
            Type::Float { size, exponent, .. } => match (size, exponent) {
                (8, 11) => "F64",
                (4, 8) => "F32",
                (2, 5) => "F16",
                (2, 8) => "BF16",
                (1, 4) => "F8_E4M3",
                (1, 5) => "F8_E5M2",
                _ => "FLOAT",
            },
            Type::Text { .. } | Type::VarText { .. } => "STRING",
            Type::Enum { names, .. } if Type::is_bool(names) => "BOOL",
            Type::Enum { base, .. } => base.name(),
            Type::Struct { size, fields } => match &fields[..] {
                // What h5py makes of a complex number.
                [(r, 0, re), (i, at, im)] if r == b"r" && i == b"i" && re.name() == im.name() && *at == re.size() && *size == 2 * at => pair(re),
                _ => "STRUCT",
            },
            Type::Complex { base, .. } => pair(base),
            Type::Opaque { .. } => "OPAQUE",
            Type::Array { .. } => "ARRAY",
            Type::VarList { .. } => "LIST",
            Type::Reference { .. } => "REFERENCE",
            Type::Bits { .. } => "BITS",
            Type::Time { .. } => "TIME",
        }
    }

    pub fn is_big(&self) -> bool {
        match self {
            Type::Int { big, .. } | Type::Float { big, .. } => *big,
            Type::Enum { base, .. } | Type::Complex { base, .. } | Type::Array { base, .. } => base.is_big(),
            Type::Struct { fields, .. } => fields.iter().any(|f| f.2.is_big()),
            _ => false,
        }
    }

    /// More about a type whose name does not say it all.
    pub fn details(&self, pool: &mut Pool) -> Option<PV> {
        let full = |t: &Type, pool: &mut Pool| {
            let mut v = vec![("dtype", PV::Str(t.name())), ("itemsize", PV::int(t.size()))];
            v.extend(t.details(pool).map(|d| ("type", d)));
            PV::map(v)
        };
        Some(match self {
            Type::Opaque { tag, .. } if !tag.is_empty() => PV::map(vec![("tag", pool.text(tag))]),
            Type::Struct { fields, .. } if self.name() == "STRUCT" => PV::List(
                fields
                    .iter()
                    .map(|(name, at, t)| {
                        let mut v = vec![("name", pool.text(name)), ("offset", PV::int(*at)), ("dtype", PV::Str(t.name())), ("itemsize", PV::int(t.size()))];
                        v.extend(t.details(pool).map(|d| ("type", d)));
                        PV::map(v)
                    })
                    .collect(),
            ),
            Type::Enum { base, names } if !Type::is_bool(names) => {
                PV::map(vec![("names", PV::Map(names.iter().map(|(n, v)| (pool.text(n), integer(base, *v))).collect()))])
            }
            Type::Array { dims, base, .. } => PV::map(vec![("shape", ints(dims)), ("of", full(base, pool))]),
            Type::VarText { .. } => PV::map(vec![("variable", PV::Bool(true))]),
            Type::VarList { base, .. } => PV::map(vec![("variable", PV::Bool(true)), ("of", full(base, pool))]),
            Type::Reference { region: true, .. } => PV::map(vec![("region", PV::Bool(true))]),
            _ => return None,
        })
    }
}

fn pair(part: &Type) -> &'static str {
    match part.name() {
        "F32" => "C64",
        "F64" => "C128",
        "F16" => "C32",
        _ => "COMPLEX",
    }
}

pub fn ints(v: &[u64]) -> PV {
    PV::List(v.iter().map(|n| PV::int(*n)).collect())
}

/// How many bytes a number up to `n` needs.
pub fn bytes_for(n: u64) -> u64 {
    (64 - n.leading_zeros() as u64).div_ceil(8).max(1)
}

fn number(b: &[u8], big: bool) -> u64 {
    if big { b.iter().rev().take(8).rev().fold(0, |n, b| n << 8 | *b as u64) } else { uint(b) }
}

fn integer(t: &Type, n: u64) -> PV {
    match t {
        Type::Int { size, signed: true, .. } if (1..=8).contains(size) => PV::Int((((n as i64) << (64 - 8 * size)) >> (64 - 8 * size)) as i128),
        _ => PV::int(n),
    }
}

pub struct Space {
    pub dims: Vec<u64>,
    /// What each dimension may grow to: `None` is any size. Empty if they are as large as they get.
    pub most: Vec<Option<u64>>,
    /// There are no elements, not even one.
    pub null: bool,
}

impl Space {
    pub fn parse(f: &File, b: &[u8]) -> Res<Space> {
        let mut c = Cur::new(b);
        let (version, rank, flags) = (c.u(1)?, c.u(1)?, c.u(1)?);
        let kind = match version {
            1 => {
                c.take(5)?;
                1
            }
            2 => c.u(1)?,
            _ => return unsupported("a dataspace of an unknown version"),
        };
        if rank > 32 {
            return bad("a dataspace has more than 32 dimensions");
        }
        let dims = (0..rank).map(|_| f.len(&mut c)).collect::<Res<Vec<_>>>()?;
        let none = u64::MAX >> (64 - 8 * f.sizes.l);
        let most = if flags & 1 != 0 { (0..rank).map(|_| f.len(&mut c).map(|n| Some(n).filter(|n| *n != none))).collect::<Res<Vec<_>>>()? } else { Vec::new() };
        Ok(Space { dims, most, null: kind == 2 })
    }

    pub fn count(&self) -> Res<u64> {
        if self.null {
            return Ok(0);
        }
        match self.dims.iter().try_fold(1u64, |n, d| n.checked_mul(*d)) {
            Some(n) => Ok(n),
            None => bad("a dataspace is too large"),
        }
    }
}

pub struct Attribute {
    pub name: Vec<u8>,
    ty: Type,
    space: Space,
    /// Where its value is, and the value.
    at: u64,
    data: Vec<u8>,
}

impl Attribute {
    /// From the body of its message, which is at a place in the file.
    pub fn parse(f: &File, at: u64, b: &[u8]) -> Res<Attribute> {
        let mut c = Cur::new(b);
        let (version, flags) = (c.u(1)?, c.u(1)?);
        let sizes = [c.u(2)?, c.u(2)?, c.u(2)?];
        match version {
            1 | 2 => {}
            3 => drop(c.take(1)?),
            _ => return unsupported("an attribute of an unknown version"),
        }
        let mut part = |n: u64| -> Res<&[u8]> {
            let b = c.take(n)?;
            // The last one may end with the message.
            if version == 1 {
                c.take((n.next_multiple_of(8) - n).min(c.left() as u64))?;
            }
            Ok(b)
        };
        let [name, ty, space] = [part(sizes[0])?, part(sizes[1])?, part(sizes[2])?];
        let is_shared = |bit| version > 1 && flags & bit != 0;
        let ty = if is_shared(1) { shared(f, 3, ty)?.1 } else { ty.to_vec() };
        let space = if is_shared(2) { shared(f, 1, space)?.1 } else { space.to_vec() };
        let ty = Type::parse(&mut Cur::new(&ty), 0)?;
        let space = Space::parse(f, &space)?;
        let Some(size) = space.count()?.checked_mul(ty.size()) else { return bad("an attribute is too large") };
        let start = c.at as u64;
        let data = c.take(size)?.to_vec();
        Ok(Attribute { name: name.split(|b| *b == 0).next().unwrap_or(&[]).to_vec(), ty, space, at: at + start, data })
    }

    pub fn value(&self, f: &File, pool: &mut Pool, source: u64) -> Res<PV> {
        if self.space.null {
            return Ok(PV::Null);
        }
        let long = |offset, length| PV::Span(Span { source, offset, length });
        let scalar = self.space.dims.is_empty();
        if scalar && matches!(self.ty, Type::Text { .. } | Type::VarText { .. }) {
            let (at, text) = match &self.ty {
                Type::Text { pad, .. } => (self.at, trim(&self.data, *pad)),
                _ => global(f, &self.data)?,
            };
            return Ok(if text.len() as u64 > MAX_TEXT { long(at, text.len() as u64) } else { pool.text(text) });
        }
        if self.data.len() as u64 <= MAX_LIST {
            let size = self.ty.size().max(1) as usize;
            let mut room = MAX_LIST;
            let items = self.data.chunks_exact(size).map(|b| item(f, &self.ty, b, pool, &mut room)).collect::<Res<Option<Vec<_>>>>()?;
            if let Some(mut items) = items {
                for n in self.space.dims.iter().skip(1).rev() {
                    let n = *n as usize;
                    let mut rows = Vec::new();
                    while n > 0 && items.len() >= n {
                        let rest = items.split_off(n);
                        rows.push(PV::List(core::mem::replace(&mut items, rest)));
                    }
                    items = rows;
                }
                return Ok(if scalar { items.pop().unwrap_or(PV::Null) } else { PV::List(items) });
            }
        }
        let mut v = vec![("dtype", PV::Str(self.ty.name())), ("itemsize", PV::int(self.ty.size())), ("shape", ints(&self.space.dims))];
        v.extend(self.ty.details(pool).map(|d| ("type", d)));
        v.push(("data", long(self.at, self.data.len() as u64)));
        Ok(PV::map(v))
    }
}

fn trim(b: &[u8], pad: u8) -> &[u8] {
    if pad == 2 {
        let n = b.iter().rposition(|c| *c != b' ').map_or(0, |i| i + 1);
        return &b[..n];
    }
    // What is filled with NULs could hold one, which nothing writes.
    b.split(|c| *c == 0).next().unwrap_or(&[])
}

/// One element, or `None` for a type that is not shown.
fn item(f: &File, t: &Type, b: &[u8], pool: &mut Pool, room: &mut u64) -> Res<Option<PV>> {
    Ok(Some(match t {
        Type::Int { size, big, .. } if *size <= 8 => integer(t, number(b, *big)),
        Type::Float { big, .. } => match t.name() {
            "F64" => PV::Float64(number(b, *big)),
            "F32" => PV::Float32(number(b, *big) as u32),
            "F16" => PV::Float32(half(number(b, *big) as u32)),
            _ => return Ok(None),
        },
        Type::Text { pad, .. } => pool.text(trim(b, *pad)),
        Type::VarText { .. } => {
            let text = global(f, b)?.1;
            let Some(left) = room.checked_sub(text.len() as u64) else { return Ok(None) };
            *room = left;
            pool.text(text)
        }
        Type::Enum { base, names } => match item(f, base, b, pool, room)? {
            Some(PV::Int(n)) if Type::is_bool(names) && (0..2).contains(&n) => PV::Bool(n == 1),
            v => return Ok(v),
        },
        _ => return Ok(None),
    }))
}

/// The bits of a 16-bit float as a 32-bit one.
fn half(h: u32) -> u32 {
    let (sign, e, m) = ((h & 0x8000) << 16, h >> 10 & 31, h & 0x3ff);
    sign | match (e, m) {
        (0, 0) => 0,
        (0, _) => {
            let shift = m.leading_zeros() - 21;
            (113 - shift) << 23 | (m << shift & 0x3ff) << 13
        }
        (31, _) => 0x7f80_0000 | m << 13,
        _ => (e + 112) << 23 | m << 13,
    }
}

/// The text that an element refers to: its place and bytes in a global heap.
fn global<'r>(f: &File<'r>, b: &[u8]) -> Res<(u64, &'r [u8])> {
    let mut c = Cur::new(b);
    let length = c.u(4)?;
    let to = f.addr(&mut c)?;
    let index = c.u(4)?;
    let Some(to) = to.filter(|_| length > 0 && index > 0) else { return Ok((0, &[])) };
    let l = f.sizes.l;
    let head = f.near(to, 8 + l, 4096)?;
    if !head.starts_with(b"GCOL") {
        return bad("there is no global heap");
    }
    let end = to.saturating_add(uint(&head[8..]));
    let mut at = to + 8 + l;
    while at + 8 + l <= end {
        let h = f.near(at, 8 + l, 64 << 10)?;
        let (number, size) = (uint(&h[..2]), uint(&h[8..]));
        if number == 0 {
            break;
        }
        let from = at + 8 + l;
        if number == index {
            if length > size {
                return bad("a text is longer than its place in the heap");
            }
            return Ok((from, f.get(from, length)?));
        }
        let Some(next) = size.checked_next_multiple_of(8).and_then(|n| from.checked_add(n)) else { break };
        at = next;
    }
    bad("a text is not in its global heap")
}
