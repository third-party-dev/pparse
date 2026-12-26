//! The parser for UBJSON (Draft 12).
//! Format notes: `docs/formats/FORMAT-ubjson.md`.
//!
//! The children of the root are the values of the file, one after the other (mostly there is one). The tree has the shape that `deref` reads
//! (spec/step-contract.md, "Reading trees"), with the leaves `null`, `bool`, `int`, `float`, `string`, and `number` for one of high precision, whose value is its
//! text. Text over 1 KiB stays in the file: its value is a span. The span of a leaf is its data.
//!
//! An array of numbers that lie side by side is an `array` too; over 1 KiB it is a `packed` leaf `{dtype, count}`, whose span is the numbers, big endian. One of a
//! type that takes no bytes is a `repeat` leaf `{type, count}`.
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
const MAX_DEPTH: usize = 1000;
const HEAD: u64 = 4096;
const FIRST: [u8; 2] = *b"[{";
/// No file is this long.
const HUGE: u64 = 1 << 62;
/// As the number of items: there is an end marker.
const OPEN: u64 = u64::MAX;
const EXT: [&str; 2] = [".ubj", ".ubjson"];

struct Items {
    object: bool,
    /// The marker of every item, or 0.
    kind: u8,
    left: u64,
}

#[derive(Default)]
struct St {
    at: u64,
    nest: Nest,
    items: Vec<Items>,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "u")?;
        let mut st = St { at: r.u64()?, nest: Nest::read(&mut r)?, items: Vec::new() };
        for _ in 0..r.u64()? {
            st.items.push(Items { object: r.u64()? == 1, kind: r.u64()? as u8, left: r.u64()? });
        }
        Some(st)
    }
    fn encode(&self, _: &mut Pool) -> PV {
        let mut out = vec![PV::Str("u"), PV::int(self.at), self.nest.encode(), PV::int(self.items.len() as u64)];
        for i in &self.items {
            out.extend([i.object.into(), i.kind.into(), i.left].map(PV::int));
        }
        PV::List(out)
    }
}

/// The type of the numbers with this marker.
fn number(marker: u8) -> Option<Number> {
    Some(match marker {
        b'i' => Number::Int(1),
        b'U' => Number::Uint(1),
        b'I' => Number::Int(2),
        b'l' => Number::Int(4),
        b'L' => Number::Int(8),
        b'd' => Number::Float(4),
        b'D' => Number::Float(8),
        _ => return None,
    })
}

/// What the bytes of a value come from: the file, or the beginning of it that a probe has.
trait Bytes {
    fn some(&self, at: u64, n: u64) -> Result<&[u8], Stop>;
}

impl Bytes for File<'_> {
    fn some(&self, at: u64, n: u64) -> Result<&[u8], Stop> {
        Ok(&self.near(at, n, HEAD)?[..n as usize])
    }
}

/// The bytes that a probe has, and how long the file is.
struct Head<'b>(&'b [u8], u64);

impl Bytes for Head<'_> {
    fn some(&self, at: u64, n: u64) -> Result<&[u8], Stop> {
        let end = at.saturating_add(n);
        let miss = if end > self.1 { pparse_sdk::reads::Miss::Cut } else { pparse_sdk::reads::Miss::Need };
        self.0.get(at as usize..end as usize).ok_or(Stop::Miss(miss))
    }
}

/// A length or a count, and where it ends.
fn integer(f: &impl Bytes, at: u64) -> Result<(u64, u64), Stop> {
    let marker = f.some(at, 1)?[0];
    let Some(t @ (Number::Int(w) | Number::Uint(w))) = number(marker) else { return bad("a length is not a number") };
    match t.read(f.some(at + 1, w)?, true).1 {
        PV::Int(n) if n >= 0 && n <= HUGE.into() => Ok((n as u64, at + 1 + w)),
        _ => bad("a length is negative or too large"),
    }
}

/// What a value is, after its marker.
enum Form {
    /// The marker says it all, or these bytes do.
    Plain(u64),
    /// Text, or a number of high precision: where, and how long.
    Text(u64, u64),
    Packed(u8, u64, u64),
    Repeat(u8, u64),
    /// Its items begin here.
    Open(Items),
}

/// The value with this marker, and where it ends; an array or an object: where its items begin.
fn form(f: &impl Bytes, marker: u8, at: u64) -> Result<(Form, u64), Stop> {
    match marker {
        b'Z' | b'N' | b'T' | b'F' => return Ok((Form::Plain(0), at)),
        b'C' => return Ok((Form::Plain(1), at + 1)),
        b'S' | b'H' => {
            let (n, from) = integer(f, at)?;
            return Ok((Form::Text(from, n), from + n));
        }
        b'[' | b'{' => {}
        _ => {
            let Some(t) = number(marker) else { return bad("a value begins with a marker that UBJSON does not have") };
            return Ok((Form::Plain(t.width()), at + t.width()));
        }
    }
    let (mut at, mut kind, mut left) = (at, 0, OPEN);
    let mut head = f.some(at, 1)?[0];
    if head == b'$' {
        kind = f.some(at + 1, 1)?[0];
        if !b"ZNTFCSH[{".contains(&kind) && number(kind).is_none() {
            return bad("the items of an array have a type that UBJSON does not have");
        }
        at += 2;
        head = f.some(at, 1)?[0];
        if head != b'#' {
            return bad("an array with a type has no count");
        }
    }
    if head == b'#' {
        (left, at) = integer(f, at + 1)?;
    }
    if marker == b'[' {
        if let Some(w) = if kind == b'C' { Some(1) } else { number(kind).map(Number::width) } {
            let Some(n) = left.checked_mul(w).filter(|n| *n <= HUGE) else { return bad("an array is too long") };
            return Ok((Form::Packed(kind, at, n), at + n));
        }
        if b"ZNTF".contains(&kind) {
            return Ok((Form::Repeat(kind, left), at));
        }
    }
    Ok((Form::Open(Items { object: marker == b'{', kind, left }), at))
}

/// Is there a key next? What is before the value: where the key is, the marker of the value, and where the value begins.
type Before = (Option<(u64, u64)>, u8, u64);

fn before(f: &impl Bytes, items: Option<&Items>, at: u64) -> Result<Before, Stop> {
    let (mut at, mut key) = (at, None);
    if items.is_some_and(|i| i.object) {
        let (n, from) = integer(f, at)?;
        key = Some((from, n));
        at = from + n;
    }
    if let Some(i) = items.filter(|i| i.kind != 0) {
        return Ok((key, i.kind, at));
    }
    for _ in 0..HEAD {
        let marker = f.some(at, 1)?[0];
        at += 1;
        if marker != b'N' {
            return Ok((key, marker, at));
        }
    }
    bad("there is nothing but padding between a key and its value")
}

impl St {
    fn value(&mut self, f: &File, out: &mut Out) -> Result<(), Stop> {
        let (key, marker, at) = before(f, self.items.last(), self.at)?;
        let (form, end) = form(f, marker, at)?;
        let key = match key {
            Some((_, n)) if n > 1 << 20 => return bad("a key is over 1 MiB"),
            Some((at, n)) => Some(f.some(at, n)?),
            None => None,
        };
        let short = |at: u64, n: u64| if n > INLINE { f.has(at, n).map(|_| None).map_err(Stop::from) } else { f.some(at, n).map(Some) };
        // All that is read before the tree changes.
        let data = match form {
            Form::Plain(n) => Some(f.some(at, n)?),
            Form::Text(at, n) | Form::Packed(_, at, n) => short(at, n)?,
            _ => None,
        };
        if marker == b'C' && data.is_some_and(|d| d[0] > 127) {
            return bad("a character is not ASCII");
        }
        if matches!(form, Form::Open(_)) && self.items.len() >= MAX_DEPTH {
            return Err(Stop::Bad(ErrorCode::Limit, "the values are nested more than 1000 deep"));
        }
        let n = &mut self.nest;
        if let Some(key) = key {
            let key = out.text(key);
            n.key(out, key);
        }
        match form {
            Form::Plain(w) => {
                let b = data.unwrap_or(&[]);
                let (kind, value) = match marker {
                    b'T' | b'F' => ("bool", PV::Bool(marker == b'T')),
                    b'C' => ("string", out.text(b)),
                    _ => number(marker).map_or(("null", PV::Null), |t| t.read(b, true)),
                };
                n.leaf(out, kind, Some((at, w)), value);
            }
            Form::Text(at, length) => _ = n.data(out, if marker == b'S' { "string" } else { "number" }, (at, length), data),
            Form::Packed(b'C', at, length) => _ = n.data(out, "string", (at, length), data),
            Form::Packed(kind, at, length) => {
                if let Some(t) = number(kind) {
                    n.packed(out, t, true, (at, length), data, Vec::new());
                }
            }
            Form::Repeat(kind, count) => {
                let kind = if kind == b'T' { PV::Bool(true) } else if kind == b'F' { PV::Bool(false) } else { PV::Null };
                n.leaf(out, "repeat", None, PV::map(vec![("item", kind), ("count", PV::int(count))]));
            }
            _ => {}
        }
        if let Some(i) = self.items.last_mut().filter(|i| i.left != OPEN) {
            i.left -= 1;
        }
        if let Form::Open(i) = form {
            self.nest.open(out, i.object, None, PV::Null);
            self.items.push(i);
        }
        self.at = end;
        Ok(())
    }
}

/// What comes next in an array or object: `None` for an item, else whether it is the end or only padding, and how many bytes that takes.
fn between(f: &impl Bytes, i: &Items, at: u64) -> Result<Option<(bool, u64)>, Stop> {
    if i.left == 0 {
        return Ok(Some((true, 0)));
    }
    if i.kind != 0 {
        return Ok(None);
    }
    let c = f.some(at, 1)?[0];
    Ok(if c == b'N' {
        Some((false, 1))
    } else if i.left == OPEN && c == if i.object { b'}' } else { b']' } {
        Some((true, 1))
    } else {
        None
    })
}

impl Walk for St {
    const CUT: &'static str = "the data ends inside a value";

    fn begin(&mut self) {
        self.nest.begin();
    }

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        let Some(i) = self.items.last() else {
            if self.at >= f.end() && self.nest.top() > 0 {
                return Ok(true);
            }
            if f.some(self.at, 1)? == b"N" {
                self.at += 1;
            } else {
                self.value(f, out)?;
            }
            return Ok(false);
        };
        match between(f, i, self.at)? {
            Some((end, n)) => {
                self.at += n;
                if end {
                    self.items.pop();
                    self.nest.close();
                }
            }
            None => self.value(f, out)?,
        }
        Ok(false)
    }
}

/// Whether one array or object is the whole file: `Need` if the beginning of the file does not say.
fn walk(f: &Head) -> Result<bool, Stop> {
    // Only brackets: that is JSON too.
    if f.0.iter().all(|c| b"[]{}".contains(c)) || !FIRST.contains(f.some(0, 1)?.first().unwrap_or(&0)) {
        return Ok(false);
    }
    let (mut at, mut items) = (0, Vec::<Items>::new());
    loop {
        if let Some((end, n)) = items.last().map_or(Ok(None), |i| between(f, i, at))? {
            at += n;
            if end {
                items.pop();
            }
        } else {
            let (key, marker, from) = before(f, items.last(), at)?;
            if let Some((at, n)) = key {
                if core::str::from_utf8(f.some(at, n)?).is_err() {
                    return Ok(false);
                }
            }
            let (what, end) = form(f, marker, from)?;
            if let Some(i) = items.last_mut().filter(|i| i.left != OPEN) {
                i.left -= 1;
            }
            if let Form::Open(i) = what {
                items.push(i);
            }
            at = end;
            if at > f.1 {
                return Ok(false);
            }
        }
        if items.is_empty() {
            return Ok(at == f.1);
        }
    }
}

fn look(b: &[u8], size: u64, name: &str) -> Probe {
    let named = EXT.iter().any(|e| name.len() >= e.len() && name.as_bytes()[name.len() - e.len()..].eq_ignore_ascii_case(e.as_bytes()));
    match walk(&Head(b, size)) {
        Ok(true) => Probe::Is(true),
        Err(Stop::Miss(pparse_sdk::reads::Miss::Need)) if named => Probe::Is(true),
        _ if named => Probe::Unknown,
        _ => Probe::Is(false),
    }
}

#[derive(Default)]
pub struct Ubjson(Walker<St>);

impl Plugin for Ubjson {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "ubjson",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".ubj", ".ubjson"],
                magic: FIRST.chunks(1).map(|b| (0, b)).collect(),
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+ubjson"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Ubjson::default()
    }

    fn probe(&mut self, name: &str, input: &Input) -> Probe {
        probe_head(input, HEAD, |b| look(b, input.span.length, name))
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_ubjson, Ubjson);
