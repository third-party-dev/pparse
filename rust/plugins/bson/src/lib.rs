//! The parser for BSON 1.1.
//! Format notes: `docs/formats/FORMAT-bson.md`.
//!
//! The children of the root are the documents of the file, one after the other. The tree has the shape that `deref` reads (spec/step-contract.md,
//! "Reading trees"): a document is an `object`, an array an `array`, and the leaves are `null`, `bool`, `int`, `float`, `string` and `bytes`.
//! The other types of BSON are leaves with their name: `objectid` and `decimal128` (bytes), `datetime` and `timestamp` (a number), `regex`
//! (pattern and options), `dbpointer` (namespace and id), `javascript` and `symbol` (text), `undefined`, `minkey` and `maxkey` (null), and
//! `binary` `{subtype}` for binary data that has a subtype. Code with its scope is an `object` with the value `"code_w_s"` and the members `code` and
//! `scope`. Text and bytes over 1 KiB stay in the file: their value is a span. The span of a leaf is its data.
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
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::*;
use pparse_sdk::{Plugin, Probe, export_plugin};

const MAX_DEPTH: usize = 1000;
const HEAD: u64 = 4096;
/// What can be read of a key or a pattern.
const LONG: u64 = 1 << 20;
const EXT: &[u8] = b".bson";
/// The types of the first element, or the end of an empty document. It is no signature, but with it the probe is asked about files with any name.
const FIRST: [u8; 22] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 0x7f, 0xff];

/// A document that is open.
struct Doc {
    /// Where its last byte is.
    last: u64,
    /// 0 for a document, 1 for an array, 2 for code with a scope.
    form: u64,
    /// Items of an array, and whether a key was not the number of its item.
    items: u64,
    odd: bool,
}

#[derive(Default)]
struct St {
    at: u64,
    nest: Nest,
    docs: Vec<Doc>,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "b")?;
        let mut st = St { at: r.u64()?, nest: Nest::read(&mut r)?, docs: Vec::new() };
        for _ in 0..r.u64()? {
            st.docs.push(Doc { last: r.u64()?, form: r.u64()?, items: r.u64()?, odd: r.u64()? == 1 });
        }
        Some(st)
    }
    fn encode(&self, _: &mut Pool) -> PV {
        let mut out = vec![PV::Str("b"), PV::int(self.at), self.nest.encode(), PV::int(self.docs.len() as u64)];
        for d in &self.docs {
            out.extend([d.last, d.form, d.items, d.odd.into()].map(PV::int));
        }
        PV::List(out)
    }
}

/// An element: its type, its key, and where the value is.
struct Element {
    kind: u8,
    key: (u64, u64),
    at: u64,
    length: u64,
}

fn size(f: &File, at: u64, last: u64) -> Result<u64, Stop> {
    if at + 4 > last {
        return bad("a length is after the end of its document");
    }
    u64::try_from(f.i32(at)?).or_else(|_| bad("a length is negative"))
}

fn text(f: &File, at: u64, last: u64) -> Result<u64, Stop> {
    let n = size(f, at, last)?;
    if n == 0 || at + 4 + n > last {
        return bad("a text is longer than its document");
    }
    if f.get(at + 3 + n, 1)? != [0] {
        return bad("a text does not end with a zero");
    }
    Ok(4 + n)
}

fn zero(f: &File, at: u64, last: u64) -> Result<u64, Stop> {
    let most = last.saturating_sub(at).min(LONG);
    match f.until(at, 0, most)? {
        Some(b) if at + (b.len() as u64) < last => Ok(b.len() as u64),
        None if at + most > f.end() => Err(Miss::Cut.into()),
        _ => bad("a key does not end, or is over 1 MiB"),
    }
}

/// A document of `n` bytes at `at` that ends before `last`.
fn document(f: &File, at: u64, last: u64) -> Result<u64, Stop> {
    let n = size(f, at, last)?;
    if n < 5 || at + n > last { bad("the length of a document is wrong") } else { Ok(n) }
}

/// The element at `at` in a document whose last byte is at `last`.
fn element(f: &File, at: u64, last: u64) -> Result<Element, Stop> {
    let kind = f.near(at, 1, HEAD)?[0];
    let key = (at + 1, zero(f, at + 1, last)?);
    let at = key.0 + key.1 + 1;
    let length = match kind {
        0x06 | 0x0a | 0x7f | 0xff => 0,
        0x01 | 0x09 | 0x11 | 0x12 => 8,
        0x07 => 12,
        0x08 => 1,
        0x10 => 4,
        0x13 => 16,
        0x02 | 0x0d | 0x0e => text(f, at, last)?,
        0x03 | 0x04 => document(f, at, last)?,
        0x05 => 5 + size(f, at, last)?,
        0x0b => {
            let n = zero(f, at, last)? + 1;
            n + zero(f, at + n, last)? + 1
        }
        0x0c => text(f, at, last)? + 12,
        0x0f => {
            let n = size(f, at, last)?;
            if n < 14 {
                return bad("the length of code with a scope is wrong");
            }
            n
        }
        _ => return bad("an element has a type that BSON does not have"),
    };
    if at + length > last {
        return bad("a value is longer than its document");
    }
    Ok(Element { kind, key, at, length })
}

impl St {
    fn value(&mut self, f: &File, out: &mut Out, e: Element) -> Result<(), Stop> {
        let all = (e.at, e.length);
        // Text and bytes: where, and what if it is short.
        let read = |at: u64, n: u64| -> Result<((u64, u64), Option<&[u8]>), Miss> {
            f.has(at, n)?;
            Ok(((at, n), if n > INLINE { None } else { Some(f.near(at, n, HEAD)?) }))
        };
        if !matches!(e.kind, 3 | 4 | 0x0f) {
            f.has(e.at, e.length)?;
        }
        let key = f.get(e.key.0, e.key.1)?;
        let inner = match e.kind {
            3 | 4 => Some((e.at, e.length, u64::from(e.kind == 4))),
            0x0f => {
                let end = e.at + e.length;
                let code = text(f, e.at + 4, end)?;
                if document(f, e.at + 4 + code, end)? != e.length - 4 - code {
                    return bad("the lengths of code and its scope disagree");
                }
                Some((e.at + 4 + code, e.length - 4 - code, 0))
            }
            _ => None,
        };
        if inner.is_some() && self.docs.len() >= MAX_DEPTH {
            return Err(Stop::Bad(ErrorCode::Limit, "the documents are nested more than 1000 deep"));
        }
        // All that is read before the tree changes.
        let short = match e.kind {
            0x02 | 0x0d | 0x0e => Some(read(e.at + 4, e.length - 5)?),
            0x05 => Some(read(e.at + 5, e.length - 5)?),
            0x0f => Some(read(e.at + 8, e.length - inner.map_or(0, |i| i.1) - 9)?),
            _ => None,
        };
        let head = if short.is_none() && inner.is_none() { f.get(e.at, e.length)? } else { &[] };
        let subtype = if e.kind == 5 { f.get(e.at + 4, 1)?[0] } else { 0 };
        if e.kind == 8 && head[0] > 1 {
            return bad("a truth value is neither 0 nor 1");
        }
        let mut odd = false;
        if let Some(d) = self.docs.last_mut() {
            if d.form == 1 {
                odd = !d.odd && key != digits(d.items);
                d.odd |= odd;
                d.items += 1;
            } else {
                let key = out.text(key);
                self.nest.key(out, key);
            }
        }
        if odd {
            let array = self.nest.parent(out);
            out.error(array, ErrorCode::Malformed, "the keys of an array are not the numbers of its items");
        }
        let n = &mut self.nest;
        let int = |b: &[u8]| Number::Int(b.len() as u64).read(b, false).1;
        match (e.kind, short) {
            (0x02, Some((at, b))) => _ = n.data(out, "string", at, b),
            (0x0d, Some((at, b))) => _ = n.data(out, "javascript", at, b),
            (0x0e, Some((at, b))) => _ = n.data(out, "symbol", at, b),
            (0x05, Some((at, b))) if subtype == 0 => _ = n.data(out, "bytes", at, b),
            (0x05, Some((at, _))) => _ = n.leaf(out, "binary", Some(at), PV::map(vec![("subtype", PV::int(subtype.into()))])),
            (0x0f, Some((at, b))) => {
                n.open(out, true, None, PV::Str("code_w_s"));
                n.key(out, PV::Str("code"));
                n.data(out, "string", at, b);
                n.key(out, PV::Str("scope"));
                self.docs.push(Doc { last: e.at + e.length, form: 2, items: 0, odd: false });
            }
            (0x01, _) => _ = n.leaf(out, "float", Some(all), Number::Float(8).read(head, false).1),
            (0x06, _) => _ = n.leaf(out, "undefined", Some(all), PV::Null),
            (0x08, _) => _ = n.leaf(out, "bool", Some(all), PV::Bool(head[0] == 1)),
            (0x09, _) => _ = n.leaf(out, "datetime", Some(all), int(head)),
            (0x0a, _) => _ = n.leaf(out, "null", Some(all), PV::Null),
            (0x10 | 0x12, _) => _ = n.leaf(out, "int", Some(all), int(head)),
            (0x11, _) => _ = n.leaf(out, "timestamp", Some(all), Number::Uint(8).read(head, false).1),
            (0x7f, _) => _ = n.leaf(out, "maxkey", Some(all), PV::Null),
            (0xff, _) => _ = n.leaf(out, "minkey", Some(all), PV::Null),
            (0x0b, _) => {
                let parts: Vec<PV> = head.split(|b| *b == 0).take(2).map(|p| out.text(p)).collect();
                n.leaf(out, "regex", Some(all), PV::List(parts));
            }
            (0x0c, _) => {
                let (name, id) = head.split_at(head.len() - 12);
                let v = vec![out.text(&name[4..name.len() - 1]), out.cx.pool.bytes(id)];
                n.leaf(out, "dbpointer", Some(all), PV::List(v));
            }
            (0x07 | 0x13, _) => {
                let v = out.cx.pool.bytes(head);
                n.leaf(out, if e.kind == 7 { "objectid" } else { "decimal128" }, Some(all), v);
            }
            _ => {}
        }
        self.at = e.at + e.length;
        if let Some((at, length, form)) = inner {
            self.start(out, at, length, form);
        }
        Ok(())
    }

    fn start(&mut self, out: &mut Out, at: u64, length: u64, form: u64) {
        self.nest.open(out, form == 0, None, PV::Null);
        self.docs.push(Doc { last: at + length - 1, form, items: 0, odd: false });
        self.at = at + 4;
    }
}

impl Walk for St {
    const CUT: &'static str = "the data ends inside a document";

    fn begin(&mut self) {
        self.nest.begin();
    }

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        let Some(d) = self.docs.last() else {
            if self.at >= f.end() && self.nest.top() > 0 {
                return Ok(true);
            }
            let n = f.i32(self.at)?;
            if n < 5 {
                return bad("the length of a document is wrong");
            }
            self.start(out, self.at, n as u64, 0);
            return Ok(false);
        };
        let (last, form) = (d.last, d.form);
        if form == 2 {
            self.docs.pop();
            self.nest.close();
            return Ok(false);
        }
        if self.at >= last || f.near(self.at, 1, HEAD)? == [0] {
            if self.at != last || f.get(last, 1)? != [0] {
                return bad("a document does not end where its length says");
            }
            self.at += 1;
            self.docs.pop();
            self.nest.close();
            return Ok(false);
        }
        let e = element(f, self.at, last)?;
        self.value(f, out, e)?;
        Ok(false)
    }
}

/// Whether the beginning of a file is that of a document as long as the file, or not longer if it is `named` so.
fn walk(b: &[u8], size: u64, named: bool) -> Probe {
    let no = if named { Probe::Unknown } else { Probe::Is(false) };
    let Some(n) = b.get(..4).and_then(|h| h.try_into().ok()).map(i32::from_le_bytes) else { return no };
    if n < 5 || n as u64 > size || (n as u64) < size && !named {
        return no;
    }
    let (last, mut at) = (n as u64 - 1, 4);
    let whole = b.len() as u64 == size;
    while at < last {
        match glance(b, at, last) {
            Some(Some(next)) => at = next,
            Some(None) => return no,
            None => return if whole { no } else { Probe::Is(true) },
        }
    }
    if at == last && b.get(at as usize).is_none_or(|c| *c == 0) { Probe::Is(true) } else { no }
}

/// Where the element at `at` ends: the inner `None` if it is wrong, the outer one if it is not all there.
fn glance(b: &[u8], at: u64, last: u64) -> Option<Option<u64>> {
    let kind = *b.get(at as usize)?;
    let rest = &b[at as usize + 1..];
    let key = rest.iter().position(|c| *c == 0)? as u64;
    if core::str::from_utf8(&rest[..key as usize]).is_err() {
        return Some(None);
    }
    let v = at + key + 2;
    let number = |at: u64| Some(u64::from(u32::from_le_bytes(b.get(at as usize..at as usize + 4)?.try_into().ok()?)));
    let n = match kind {
        0x06 | 0x0a | 0x7f | 0xff => 0,
        0x01 | 0x09 | 0x11 | 0x12 => 8,
        0x07 => 12,
        0x08 => 1,
        0x10 => 4,
        0x13 => 16,
        0x02 | 0x0d | 0x0e => 4 + number(v)?,
        0x03 | 0x04 | 0x0f => number(v)?,
        0x05 => 5 + number(v)?,
        0x0c => 16 + number(v)?,
        0x0b => {
            let rest = b.get(v as usize..)?;
            let first = rest.iter().position(|c| *c == 0)? + 1;
            (first + rest[first..].iter().position(|c| *c == 0)? + 1) as u64
        }
        _ => return Some(None),
    };
    Some(if v + n <= last { Some(v + n) } else { None })
}

#[derive(Default)]
pub struct Bson(Walker<St>);

impl Plugin for Bson {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "bson",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".bson"],
                magic: FIRST.chunks(1).map(|b| (4, b)).collect(),
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+bson"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Bson::default()
    }

    fn probe(&mut self, name: &str, input: &Input) -> Probe {
        probe_head(input, HEAD, |b| walk(b, input.span.length, name.len() >= 5 && name.as_bytes()[name.len() - 5..].eq_ignore_ascii_case(EXT)))
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_bson, Bson);
