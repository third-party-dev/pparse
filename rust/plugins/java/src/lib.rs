//! The parser for streams of Java's object serialization (version 5). No class is loaded and nothing is run.
//! Format notes: `docs/formats/FORMAT-weka.md`, and the Java Object Serialization Specification.
//!
//! The first child of the root is an `array` `"classes"` with a `class` for each class that the stream describes, in their order: `{name, suid, flags, fields, super, handle}`, where
//! `fields` are `[type, name]` and `super` is the name of the class before it or null. The other children are what was written, one after the other. The tree has the
//! shape that `deref` reads (spec/step-contract.md, "Reading trees"):
//!
//! * an object is an `object` `{class, handle}` with a member for each field, those of its superclasses first. What a class has written by itself (a list its
//!   items, for example) is in a member whose key is `$` and the name of the class: an `array` of what was written, with `bytes` for blocks of data;
//! * an array is an `array` `{class, handle}`. Over 1 KiB, one of numbers is a `packed` leaf `{dtype, count, class, handle}`, whose span is the numbers, big endian. One of bytes is
//!   `bytes`;
//! * the leaves are `null`, `bool`, `int` (also for a `char`), `float`, `string`, `enum` `{class, constant, handle}`, `class_of` `{class, handle}`, `reset`, and `reference` `{handle}` for an object that
//!   was there before. Text that was there before is `string` again.
//!
//! Text and bytes over 1 KiB stay in the file: their value is a span. If something else follows the last value, it is a `trailing`, and the parse fails there.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::State;
use pparse_sdk::msg::*;
use pparse_sdk::nest::*;
use pparse_sdk::pool::*;
use pparse_sdk::walk::*;
use pparse_sdk::{Plugin, Probe, export_plugin};
const MAX_DEPTH: usize = 10_000;
const AHEAD: u64 = 32 << 10;
const MAGIC: [u8; 4] = [0xac, 0xed, 0, 5];
const BASE: u64 = 0x7e_0000;
/// Objects that can be referred to.
const MOST: usize = 4 << 20;
const LONG: u64 = 1 << 20;

const CUSTOM: u8 = 1;
const SERIALIZABLE: u8 = 2;
const EXTERNAL: u8 = 4;
const BLOCKS: u8 = 8;
const ENUM: u8 = 16;

/// What has a handle.
#[derive(Clone, Copy)]
enum Had {
    Text(u64, u64),
    Bytes(u64, u64),
    Class(u64),
    Other,
}

struct Class {
    name: Vec<u8>,
    flags: u8,
    /// Types and names.
    fields: Vec<(u8, Vec<u8>)>,
    /// 1 and the index of its superclass, or 0.
    above: u64,
}

/// What is open.
enum Open {
    /// An object: its classes, the first of them first, which one it is at, and which field; after the fields come the class's own data.
    Object { classes: Vec<u64>, class: u64, field: u64 },
    Items(u64),
    Own,
}

#[derive(Default)]
struct St {
    at: u64,
    nest: Nest,
    open: Vec<Open>,
    had: Vec<Had>,
    classes: Vec<Class>,
    lists: Lists,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St { nest: Nest::after(1), ..St::default() });
        }
        let mut r = StateReader::new(v, "j")?;
        let mut st = St { at: r.u64()?, nest: Nest::read(&mut r)?, lists: Lists::after(1), ..St::default() };
        for _ in 0..r.u64()? {
            st.open.push(match r.u64()? {
                0 => {
                    let (class, field) = (r.u64()?, r.u64()?);
                    let classes = r.list()?.iter().map(|c| if let Value::Int(n) = c { u64::try_from(*n).ok() } else { None }).collect::<Option<_>>()?;
                    Open::Object { classes, class, field }
                }
                1 => Open::Items(r.u64()?),
                _ => Open::Own,
            });
        }
        for _ in 0..r.u64()? {
            let (kind, a, b) = (r.u64()?, r.u64()?, r.u64()?);
            st.had.push(match kind {
                0 => Had::Text(a, b),
                1 => Had::Bytes(a, b),
                2 => Had::Class(a),
                _ => Had::Other,
            });
        }
        for _ in 0..r.u64()? {
            let mut c = Class { name: r.chunks()?, flags: r.u64()? as u8, above: r.u64()?, fields: Vec::new() };
            for _ in 0..r.u64()? {
                c.fields.push((r.u64()? as u8, r.chunks()?));
            }
            st.classes.push(c);
        }
        Some(st)
    }
    fn encode(&self, pool: &mut Pool) -> PV {
        let mut out = vec![PV::Str("j"), PV::int(self.at), self.nest.encode(), PV::int(self.open.len() as u64)];
        for o in &self.open {
            match o {
                Open::Object { classes, class, field } => out.extend([PV::int(0), PV::int(*class), PV::int(*field), PV::List(classes.iter().map(|c| PV::int(*c)).collect())]),
                Open::Items(n) => out.extend([1, *n].map(PV::int)),
                Open::Own => out.push(PV::int(2)),
            }
        }
        out.push(PV::int(self.had.len() as u64));
        for h in &self.had {
            out.extend(match *h {
                Had::Text(a, b) => [0, a, b],
                Had::Bytes(a, b) => [1, a, b],
                Had::Class(a) => [2, a, 0],
                Had::Other => [3, 0, 0],
            }.map(PV::int));
        }
        out.push(PV::int(self.classes.len() as u64));
        for c in &self.classes {
            out.extend([pool.chunks(&c.name), PV::int(c.flags.into()), PV::int(c.above), PV::int(c.fields.len() as u64)]);
            for (kind, name) in &c.fields {
                out.extend([PV::int((*kind).into()), pool.chunks(name)]);
            }
        }
        PV::List(out)
    }
}

/// Reads what comes next, and keeps what it adds until all of it is there.
struct Next<'f, 'r, 's> {
    f: &'f File<'r>,
    st: &'s St,
    at: u64,
    had: Vec<Had>,
    classes: Vec<(Class, u64, u64)>,
}

impl<'f> Next<'f, '_, '_> {
    fn take(&mut self, n: u64) -> Result<&'f [u8], Stop> {
        let b = &self.f.near(self.at, n, AHEAD)?[..n as usize];
        self.at += n;
        Ok(b)
    }
    fn uint(&mut self, n: u64) -> Result<u64, Stop> {
        Ok(self.take(n)?.iter().fold(0, |n, b| n << 8 | u64::from(*b)))
    }
    fn byte(&mut self) -> Result<u8, Stop> {
        Ok(self.take(1)?[0])
    }
    fn utf(&mut self) -> Result<Vec<u8>, Stop> {
        let n = self.uint(2)?;
        Ok(utf8(self.take(n)?))
    }
    fn earlier(&mut self) -> Result<Had, Stop> {
        let Some(i) = self.uint(4)?.checked_sub(BASE) else { return bad("a reference is to nothing that was there before") };
        let i = i as usize;
        match self.st.had.get(i).or_else(|| self.had.get(i.wrapping_sub(self.st.had.len()))) {
            Some(h) => Ok(*h),
            None => bad("a reference is to nothing that was there before"),
        }
    }
    /// The bytes or the text of `n` bytes that come next.
    fn data(&mut self, n: u64) -> Result<(u64, u64), Stop> {
        self.f.has(self.at, n)?;
        let at = self.at;
        self.at += n;
        Ok((at, n))
    }
    /// Text after its token.
    fn text(&mut self, token: u8) -> Result<(u64, u64), Stop> {
        let n = match token {
            0x74 => self.uint(2)?,
            0x7c => self.uint(8)?,
            0x71 => {
                return match self.earlier()? {
                    Had::Text(at, n) => Ok((at, n)),
                    _ => bad("a reference should be to text"),
                };
            }
            _ => return bad("there is no text where one should be"),
        };
        let at = self.data(n)?;
        self.had.push(Had::Text(at.0, at.1));
        Ok(at)
    }
    fn class(&self, i: u64) -> Option<&Class> {
        let i = i as usize;
        self.st.classes.get(i).or_else(|| self.classes.get(i.wrapping_sub(self.st.classes.len())).map(|c| &c.0))
    }
    /// A class and those above it: its index, or `None` for null.
    fn described(&mut self) -> Result<Option<u64>, Stop> {
        let (mut first, mut below) = (None, None::<usize>);
        for _ in 0..1000 {
            let (index, last) = match self.byte()? {
                0x70 => (None, true),
                0x71 => match self.earlier()? {
                    Had::Class(i) => (Some(i), true),
                    _ => return bad("a reference should be to a class"),
                },
                0x72 => {
                    let name = self.utf()?;
                    let (suid, flags, count) = (self.uint(8)?, self.byte()?, self.uint(2)?);
                    if flags > 31 || flags & (EXTERNAL | SERIALIZABLE) == EXTERNAL | SERIALIZABLE || flags & BLOCKS > 0 && flags & EXTERNAL == 0 {
                        return bad("the flags of a class do not go together");
                    }
                    let i = (self.st.classes.len() + self.classes.len()) as u64;
                    let handle = (self.st.had.len() + self.had.len()) as u64;
                    self.had.push(Had::Class(i));
                    let mut fields = Vec::new();
                    for _ in 0..count {
                        let kind = self.byte()?;
                        let name = self.utf()?;
                        match kind {
                            b'L' | b'[' => {
                                let token = self.byte()?;
                                self.text(token)?;
                            }
                            _ if number(kind).is_some() => {}
                            _ => return bad("a field has a type that Java does not have"),
                        }
                        fields.push((kind, name));
                    }
                    if self.byte()? != 0x78 {
                        return unsupported("a class has data of its own beside its description");
                    }
                    self.classes.push((Class { name, flags, fields, above: 0 }, suid, handle));
                    (Some(i), false)
                }
                0x7d => return unsupported("a proxy class"),
                _ => return bad("there is no class where one should be"),
            };
            match below {
                None => first = index,
                Some(b) => {
                    if let Some(c) = self.classes.get_mut(b) {
                        c.0.above = index.map_or(0, |i| i + 1);
                    }
                }
            }
            below = Some(self.classes.len().wrapping_sub(1));
            if last {
                return Ok(first);
            }
        }
        bad("a class has more than 1000 classes above it")
    }
    fn some(&mut self) -> Result<u64, Stop> {
        self.described()?.map_or(bad("an object has no class"), Ok)
    }
}

/// Java's own form of UTF-8 as the common one: zero is two bytes there, and what is above 0xffff is two surrogates of three bytes each. What is not in
/// that form stays as it is.
fn utf8(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    let high = |i: usize| match b.get(i..i + 3) {
        Some([0xed, x @ 0xa0..=0xbf, y]) if y & 0xc0 == 0x80 => Some(u32::from(x & 0x1f) << 6 | u32::from(y & 0x3f)),
        _ => None,
    };
    while i < b.len() {
        if b[i..].starts_with(&[0xc0, 0x80]) {
            out.push(0);
            i += 2;
        } else if let (Some(h @ 0..0x400), Some(l @ 0x400..)) = (high(i), high(i + 3)) {
            let c = char::from_u32(0x10000 + (h << 10) + (l & 0x3ff)).unwrap_or(char::REPLACEMENT_CHARACTER);
            out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
            i += 6;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

fn number(kind: u8) -> Option<Number> {
    Some(match kind {
        b'B' => Number::Int(1),
        b'C' => Number::Uint(2),
        b'D' => Number::Float(8),
        b'F' => Number::Float(4),
        b'I' => Number::Int(4),
        b'J' => Number::Int(8),
        b'S' => Number::Int(2),
        b'Z' => Number::Bool(1),
        _ => return None,
    })
}

/// What a token begins.
enum What<'f> {
    Leaf(&'static str),
    Text((u64, u64), Option<Vec<u8>>),
    Bytes((u64, u64), Option<&'f [u8]>),
    Class(Option<u64>),
    ClassOf(u64),
    Enum(u64, Vec<u8>),
    Object(Vec<u64>, u64),
    Items(u64, u64),
    Packed(Number, u64, (u64, u64), Option<&'f [u8]>),
    Reference(u64),
}

impl St {
    /// What was written next, as a value of the object that is open, under `key` if there is one.
    fn content(&mut self, f: &File, out: &mut Out, key: Option<Vec<u8>>, blocks: bool) -> Result<(), Stop> {
        let mut n = Next { f, st: self, at: self.at, had: Vec::new(), classes: Vec::new() };
        let handle = |n: &Next| (n.st.had.len() + n.had.len()) as u64;
        let short = |(at, len): (u64, u64)| if len > INLINE { Ok(None) } else { f.near(at, len, AHEAD).map(|b| Some(&b[..len as usize])) };
        let token = n.byte()?;
        // The handle of what this is, if it has one.
        let mut own = 0;
        let what = match token {
            0x70 => What::Leaf("null"),
            0x79 if self.open.is_empty() => What::Leaf("reset"),
            0x72 => {
                n.at -= 1;
                What::Class(n.described()?)
            }
            0x74 | 0x7c => {
                let at = n.text(token)?;
                What::Text(at, short(at)?.map(utf8))
            }
            0x77 | 0x7a if blocks => {
                let len = n.uint(if token == 0x77 { 1 } else { 4 })?;
                let at = n.data(len)?;
                What::Bytes(at, short(at)?)
            }
            0x71 => {
                let was = n.earlier()?;
                n.at -= 4;
                let h = n.uint(4)? - BASE;
                match was {
                    Had::Text(at, len) => What::Text((at, len), short((at, len))?.map(utf8)),
                    Had::Bytes(at, len) => What::Bytes((at, len), short((at, len))?),
                    Had::Class(i) => What::Class(Some(i)),
                    Had::Other => What::Reference(h),
                }
            }
            0x76 => {
                let class = n.some()?;
                own = handle(&n);
                n.had.push(Had::Other);
                What::ClassOf(class)
            }
            0x7e => {
                let class = n.some()?;
                own = handle(&n);
                n.had.push(Had::Other);
                if n.class(class).is_none_or(|c| c.flags & ENUM == 0) {
                    return bad("a constant is not of a class of constants");
                }
                let token = n.byte()?;
                let (at, len) = n.text(token)?;
                if len > LONG {
                    return bad("the name of a constant is over 1 MiB");
                }
                What::Enum(class, utf8(&f.near(at, len, AHEAD)?[..len as usize]))
            }
            0x75 => {
                let class = n.some()?;
                own = handle(&n);
                let kind = n.class(class).and_then(|c| c.name.strip_prefix(b"[")).and_then(|k| k.first()).copied().unwrap_or(0);
                let count = n.uint(4)?;
                if count >> 31 > 0 {
                    return bad("the length of an array is negative");
                }
                match number(kind) {
                    Some(t) => {
                        let at = n.data(count * t.width())?;
                        n.had.push(if kind == b'B' { Had::Bytes(at.0, at.1) } else { Had::Other });
                        if kind == b'B' { What::Bytes(at, short(at)?) } else { What::Packed(t, class, at, short(at)?) }
                    }
                    None if matches!(kind, b'L' | b'[') => {
                        n.had.push(Had::Other);
                        What::Items(class, count)
                    }
                    None => return bad("an array is of a class that is not one of arrays"),
                }
            }
            0x73 => {
                let class = n.some()?;
                own = handle(&n);
                n.had.push(Had::Other);
                let (mut classes, mut next) = (vec![class], class);
                // A class that is read by its own code has all of what the object is.
                while let Some(c) = n.class(next).filter(|c| c.flags & EXTERNAL == 0 && c.above > 0) {
                    next = c.above - 1;
                    classes.push(next);
                    if classes.len() > 1000 {
                        return bad("a class has more than 1000 classes above it");
                    }
                }
                classes.reverse();
                for c in &classes {
                    let flags = n.class(*c).map_or(0, |c| c.flags);
                    if flags & EXTERNAL > 0 && flags & BLOCKS == 0 {
                        return unsupported("an object of a class that reads itself, and does not say how long it is");
                    }
                    if flags & (EXTERNAL | SERIALIZABLE) == 0 {
                        return bad("an object is of a class that cannot be written");
                    }
                }
                What::Object(classes, class)
            }
            0x7d => return unsupported("a proxy class"),
            0x7b => return unsupported("an exception that stopped the writer"),
            _ => return bad("a value begins with a byte that Java does not use there"),
        };
        if self.open.len() >= MAX_DEPTH {
            return Err(Stop::Bad(ErrorCode::Limit, "the objects are nested more than 10000 deep"));
        }
        let (at, had, classes) = (n.at, n.had, n.classes);
        if self.had.len() + had.len() > MOST {
            return Err(Stop::Bad(ErrorCode::Limit, "there are more than 4194304 objects"));
        }
        // From here on it is all there.
        let begin = self.at;
        self.at = at;
        self.had.extend(had);
        self.learn(out, classes);
        if let Some(key) = key {
            let key = out.text(&key);
            self.nest.key(out, key);
        }
        let class = |out: &mut Out, i: u64| self.classes.get(i as usize).map_or(PV::Null, |c| out.text(&c.name));
        let nest = &mut self.nest;
        let whole = Some((begin, at - begin));
        let own = ("handle", PV::int(own));
        match what {
            What::Leaf(kind) => {
                nest.leaf(out, kind, whole, PV::Null);
                if kind == "reset" {
                    self.had.clear();
                }
            }
            What::Text(at, text) => _ = nest.data(out, "string", at, text.as_deref()),
            What::Bytes(at, b) => _ = nest.data(out, "bytes", at, b),
            What::Class(i) => {
                let name = i.map_or(PV::Null, |i| class(out, i));
                nest.leaf(out, "description", whole, PV::map(vec![("class", name)]));
            }
            What::ClassOf(i) => {
                let name = class(out, i);
                nest.leaf(out, "class_of", whole, PV::map(vec![("class", name), own]));
            }
            What::Enum(i, constant) => {
                let v = vec![("class", class(out, i)), ("constant", out.text(&constant)), own];
                nest.leaf(out, "enum", whole, PV::map(v));
            }
            What::Reference(h) => _ = nest.leaf(out, "reference", whole, PV::map(vec![("handle", PV::int(h))])),
            What::Packed(t, i, at, data) => {
                let v = vec![("class", class(out, i)), own];
                nest.packed(out, t, true, at, data, v);
            }
            What::Items(i, count) => {
                let v = vec![("class", class(out, i)), own];
                nest.open(out, false, None, PV::map(v));
                self.open.push(Open::Items(count));
            }
            What::Object(classes, i) => {
                let v = vec![("class", class(out, i)), own];
                nest.open(out, true, None, PV::map(v));
                self.open.push(Open::Object { classes, class: 0, field: 0 });
            }
        }
        Ok(())
    }

    fn learn(&mut self, out: &mut Out, classes: Vec<(Class, u64, u64)>) {
        if classes.is_empty() {
            return;
        }
        let list = self.lists.at(out, 0);
        for (c, suid, handle) in &classes {
            let fields = c.fields.iter().map(|(kind, name)| PV::List(vec![out.text(&[*kind]), out.text(name)])).collect();
            let above = c.above.checked_sub(1).map(|a| a as usize);
            let above = above.and_then(|a| self.classes.get(a).or_else(|| classes.get(a.wrapping_sub(self.classes.len())).map(|c| &c.0)));
            let above = above.map_or(PV::Null, |c| out.text(&c.name));
            let value = vec![
                ("name", out.text(&c.name)),
                ("suid", PV::Int((*suid as i64).into())),
                ("flags", PV::int(c.flags.into())),
                ("fields", PV::List(fields)),
                ("super", above),
                ("handle", PV::int(*handle)),
            ];
            out.add(list, "class", None, PV::map(value));
        }
        self.classes.extend(classes.into_iter().map(|c| c.0));
    }
}

impl Walk for St {
    const CUT: &'static str = "the stream ends inside a value";

    fn begin(&mut self) {
        self.nest.begin();
        self.lists.begin();
    }

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        if self.at == 0 {
            if f.get(0, 4)? != MAGIC {
                return bad("the stream does not begin as one of Java, version 5");
            }
            self.lists.add(out, PV::Str("classes"));
            self.at = 4;
            return Ok(false);
        }
        let Some(last) = self.open.last() else {
            if self.at >= f.end() {
                return Ok(true);
            }
            let at = self.at;
            let read = self.content(f, out, None, true);
            // Behind a whole value there is something that is none: the stream ends there, for one who looks for it in other bytes.
            if matches!(read, Err(Stop::Bad(ErrorCode::Malformed, _))) && at > MAGIC.len() as u64 {
                out.add(NodeTarget::SelfNode, "trailing", Some((at, f.end() - at)), PV::Null);
            }
            return read.map(|()| false);
        };
        let depth = self.open.len() - 1;
        match last {
            Open::Items(0) => {
                self.open.pop();
                self.nest.close();
            }
            Open::Items(_) => {
                self.content(f, out, None, false)?;
                if let Some(Open::Items(n)) = self.open.get_mut(depth) {
                    *n -= 1;
                }
            }
            Open::Own => {
                if f.near(self.at, 1, AHEAD)?[0] == 0x78 {
                    self.at += 1;
                    self.open.pop();
                    self.nest.close();
                } else {
                    self.content(f, out, None, true)?;
                }
            }
            Open::Object { classes, class, field } => {
                let (class, field) = (*class, *field);
                let Some(c) = classes.get(class as usize).and_then(|c| self.classes.get(*c as usize)) else {
                    self.open.pop();
                    self.nest.close();
                    return Ok(false);
                };
                let count = if c.flags & EXTERNAL > 0 { 0 } else { c.fields.len() as u64 };
                let mut next = (class, field + 1);
                if field < count {
                    let (kind, name) = &c.fields[field as usize];
                    if let Some(t) = number(*kind) {
                        let b = &f.near(self.at, t.width(), AHEAD)?[..t.width() as usize];
                        let key = out.text(name);
                        self.nest.key(out, key);
                        let (kind, value) = t.read(b, true);
                        self.nest.leaf(out, kind, Some((self.at, t.width())), value);
                        self.at += t.width();
                    } else {
                        let name = name.clone();
                        self.content(f, out, Some(name), false)?;
                    }
                } else if field == count && c.flags & (CUSTOM | EXTERNAL) > 0 {
                    let key = out.text(&[b"$", &c.name[..]].concat());
                    self.nest.key(out, key);
                    self.nest.open(out, false, None, PV::Null);
                    self.open.push(Open::Own);
                } else {
                    next = (class + 1, 0);
                }
                if let Some(Open::Object { class, field, .. }) = self.open.get_mut(depth) {
                    (*class, *field) = next;
                }
            }
        }
        Ok(false)
    }
}

#[derive(Default)]
pub struct Java(Walker<St>);

impl Plugin for Java {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "java",
            version: "0.2.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".ser"],
                magic: vec![(0, &MAGIC)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                // Not registered, but in wide use: in Debian's media-types.
                mime: Some("application/java-serialized-object"),
                judge: Some(pparse_sdk::msg::hunt::Judge::Probe),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+java"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Java::default()
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, 4, |b| Probe::Is(b == MAGIC))
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_java, Java);
