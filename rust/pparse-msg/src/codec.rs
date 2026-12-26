//! Shared strict-message helpers over `pparse_cbor::Decoder` and the writers.

use crate::{Error, Result};
use alloc::vec::Vec;
use pparse_cbor::{Decoder, Value, encode_value, write_bytes, write_head, write_text};

/// An enum whose values are text.
macro_rules! names {
    ($name:ident, $table:ident, [$($v:ident = $s:literal),+]) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($v),+ }
        const $table: &[&str] = &[$($s),+];
        impl $name {
            pub fn name(self) -> &'static str { $table[self as usize] }
            pub(crate) fn read(d: &mut Decoder) -> Result<Self> {
                Ok([$(Self::$v),+][choice(d, $table)?])
            }
        }
    };
}
pub(crate) use names;

/// A span or an untagged source range: `[source, offset, length]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Extent {
    pub source: u64,
    pub offset: u64,
    pub length: u64,
}
pub type Span = Extent;
pub type Range = Extent;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct NodeRef {
    pub id: u64,
    pub generation: u64,
}

pub(crate) fn tag(d: &mut Decoder, want: u64) -> Result<()> {
    let h = d.head()?;
    if h.major == 6 && h.arg == want { Ok(()) } else { Err(Error::Type) }
}

/// Array head of exactly `n` items.
pub(crate) fn arr(d: &mut Decoder, n: usize) -> Result<()> {
    if d.array_len()? == n { Ok(()) } else { Err(Error::Type) }
}

/// A list of items.
pub(crate) fn list<'a, T>(
    d: &mut Decoder<'a>,
    mut f: impl FnMut(&mut Decoder<'a>) -> Result<T>,
) -> Result<Vec<T>> {
    let n = d.array_len()?;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        v.push(f(d)?);
    }
    Ok(v)
}

/// A non-empty list (`[+ x]`).
pub(crate) fn list1<'a, T>(
    d: &mut Decoder<'a>,
    f: impl FnMut(&mut Decoder<'a>) -> Result<T>,
) -> Result<Vec<T>> {
    let v = list(d, f)?;
    if v.is_empty() { Err(Error::Value) } else { Ok(v) }
}

/// `["name", ...]`: returns the name and the number of items after it.
pub(crate) fn variant<'a>(d: &mut Decoder<'a>) -> Result<(&'a str, usize)> {
    let n = d.array_len()?;
    if n == 0 {
        return Err(Error::Type);
    }
    Ok((d.text()?, n - 1))
}

pub(crate) fn want(n: usize, have: usize) -> Result<()> {
    if n == have { Ok(()) } else { Err(Error::Type) }
}

/// Map head with exactly `n` members.
pub(crate) fn map(d: &mut Decoder, n: usize) -> Result<()> {
    let h = d.head()?;
    if h.major != 5 {
        return Err(Error::Type);
    }
    if h.arg == n as u64 { Ok(()) } else { Err(Error::Field) }
}

/// The next member key must be `name`. Fields are fixed, so canonical order is
/// the order the caller asks in; anything else is missing, unknown or misordered.
pub(crate) fn key(d: &mut Decoder, name: &str) -> Result<()> {
    if d.text().map_err(|_| Error::Field)? == name { Ok(()) } else { Err(Error::Field) }
}

/// A map whose members can be left out: ask for the keys in canonical order.
pub(crate) struct Keys<'a> {
    left: u64,
    next: Option<&'a str>,
}

impl<'a> Keys<'a> {
    /// A map with at least `least` and at most `most` members.
    pub(crate) fn open(d: &mut Decoder, least: u64, most: u64) -> Result<Self> {
        let h = d.head()?;
        if h.major != 5 {
            return Err(Error::Type);
        }
        if (least..=most).contains(&h.arg) { Ok(Keys { left: h.arg, next: None }) } else { Err(Error::Field) }
    }

    /// If `name` is the next key; then its value comes next.
    pub(crate) fn has(&mut self, d: &mut Decoder<'a>, name: &str) -> Result<bool> {
        if self.next.is_none() && self.left > 0 {
            self.left -= 1;
            self.next = Some(d.text().map_err(|_| Error::Field)?);
        }
        let here = self.next == Some(name);
        if here {
            self.next = None;
        }
        Ok(here)
    }

    pub(crate) fn need(&mut self, d: &mut Decoder<'a>, name: &str) -> Result<()> {
        if self.has(d, name)? { Ok(()) } else { Err(Error::Field) }
    }

    pub(crate) fn end(self) -> Result<()> {
        if self.left == 0 && self.next.is_none() { Ok(()) } else { Err(Error::Field) }
    }
}

/// A number from `low` to `high`.
pub(crate) fn within(d: &mut Decoder, low: u64, high: u64) -> Result<u64> {
    let n = u64_(d)?;
    if (low..=high).contains(&n) { Ok(n) } else { Err(Error::Value) }
}

pub(crate) fn u64_(d: &mut Decoder) -> Result<u64> {
    Ok(d.uint()?)
}

pub(crate) fn bool_(d: &mut Decoder) -> Result<bool> {
    let h = d.head()?;
    match (h.major, h.info) {
        (7, 20) => Ok(false),
        (7, 21) => Ok(true),
        _ => Err(Error::Type),
    }
}

/// True (consuming it) if the next item is null.
pub(crate) fn null(d: &mut Decoder) -> Result<bool> {
    if d.peek() == Some(0xf6) {
        d.head()?;
        Ok(true)
    } else {
        Ok(false)
    }
}

pub(crate) fn value<'a>(d: &mut Decoder<'a>) -> Result<Value<'a>> {
    Ok(d.value()?)
}

pub(crate) fn extent(d: &mut Decoder) -> Result<Extent> {
    arr(d, 3)?;
    Ok(Extent { source: u64_(d)?, offset: u64_(d)?, length: u64_(d)? })
}

pub(crate) fn span(d: &mut Decoder) -> Result<Span> {
    tag(d, 40002)?;
    extent(d)
}

pub(crate) fn noderef(d: &mut Decoder) -> Result<NodeRef> {
    tag(d, 40004)?;
    arr(d, 2)?;
    Ok(NodeRef { id: u64_(d)?, generation: u64_(d)? })
}

pub(crate) fn digest<'a>(d: &mut Decoder<'a>) -> Result<&'a [u8]> {
    let b = d.bytes()?;
    if b.len() == 32 { Ok(b) } else { Err(Error::Value) }
}

/// A text item that must be one of `names`; returns its index.
pub(crate) fn choice(d: &mut Decoder, names: &[&str]) -> Result<usize> {
    let t = d.text()?;
    names.iter().position(|n| *n == t).ok_or(Error::Variant)
}

// ----- writers -----

pub(crate) fn w_arr(out: &mut Vec<u8>, n: usize) {
    write_head(out, 4, n as u64);
}

pub(crate) fn w_map(out: &mut Vec<u8>, n: usize) {
    write_head(out, 5, n as u64);
}

pub(crate) fn w_key(out: &mut Vec<u8>, k: &str) {
    write_text(out, k);
}

pub(crate) fn w_u64(out: &mut Vec<u8>, n: u64) {
    write_head(out, 0, n);
}

pub(crate) fn w_i64(out: &mut Vec<u8>, n: i64) {
    if n < 0 { write_head(out, 1, !(n as u64)) } else { write_head(out, 0, n as u64) }
}

pub(crate) fn w_bool(out: &mut Vec<u8>, b: bool) {
    out.push(0xf4 | b as u8);
}

pub(crate) fn w_null(out: &mut Vec<u8>) {
    out.push(0xf6);
}

pub(crate) fn w_value(out: &mut Vec<u8>, v: &Value) {
    encode_value(out, v);
}

pub(crate) fn w_text(out: &mut Vec<u8>, s: &str) {
    write_text(out, s);
}

pub(crate) fn w_bytes(out: &mut Vec<u8>, b: &[u8]) {
    write_bytes(out, b);
}

/// `["name", <n more items>]` head.
pub(crate) fn w_variant(out: &mut Vec<u8>, name: &str, more: usize) {
    w_arr(out, more + 1);
    w_text(out, name);
}

pub(crate) fn w_extent(out: &mut Vec<u8>, e: &Extent) {
    w_arr(out, 3);
    w_u64(out, e.source);
    w_u64(out, e.offset);
    w_u64(out, e.length);
}

pub(crate) fn w_span(out: &mut Vec<u8>, s: &Span) {
    write_head(out, 6, 40002);
    w_extent(out, s);
}

pub(crate) fn w_noderef(out: &mut Vec<u8>, r: &NodeRef) {
    write_head(out, 6, 40004);
    w_arr(out, 2);
    w_u64(out, r.id);
    w_u64(out, r.generation);
}

pub(crate) fn w_opt<T>(out: &mut Vec<u8>, v: &Option<T>, f: impl FnOnce(&mut Vec<u8>, &T)) {
    match v {
        Some(x) => f(out, x),
        None => w_null(out),
    }
}

pub(crate) fn w_list<T>(out: &mut Vec<u8>, v: &[T], mut f: impl FnMut(&mut Vec<u8>, &T)) {
    w_arr(out, v.len());
    for x in v {
        f(out, x);
    }
}
