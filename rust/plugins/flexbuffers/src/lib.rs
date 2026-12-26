//! The parser for FlexBuffers, the encoding without a schema of the FlatBuffers project.
//! Format notes: `docs/formats/FORMAT-flexbuffers.md`.
//!
//! The root is `{root_width, root_type}`, and its child is the value that the end of the data leads to. The tree has the shape that `deref` reads
//! (spec/step-contract.md, "Reading trees"): a map is an `object`, vectors are an `array`, and the leaves are `null`, `bool`, `int`, `float`, `string` (also for keys) and
//! `bytes`. Text and bytes over 1 KiB stay in the file: their value is a span; and a vector of numbers over 1 KiB is a `packed` leaf `{dtype, count}`, whose span is the
//! numbers, little endian. What several places share is under each of them, so there is a limit on the size of the tree. Where an offset leads to nothing is a leaf
//! `invalid` `{type, width}` with an error.
//!
//! Nothing at the beginning says that data are FlexBuffers: a path or a parent has to.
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
const MOST: u64 = 1 << 20;

const KEY: u8 = 4;
const STRING: u8 = 5;
const MAP: u8 = 9;
const VECTOR: u8 = 10;
const BLOB: u8 = 25;

#[derive(Clone, Copy)]
struct Items {
    /// Where the items are, how wide each is, and how many.
    at: u64,
    width: u64,
    count: u64,
    /// The next one, and where they end if a map has fewer keys.
    next: u64,
    used: u64,
    /// The items are keys, and have no types.
    keys: bool,
    /// Of a map: where its keys are, and how wide they are.
    names: Option<(u64, u64)>,
}

#[derive(Default)]
struct St {
    begun: bool,
    /// How much of the limit is used up.
    spent: u64,
    nest: Nest,
    items: Vec<Items>,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "f")?;
        let mut st = St { begun: r.u64()? == 1, spent: r.u64()?, nest: Nest::read(&mut r)?, items: Vec::new() };
        for _ in 0..r.u64()? {
            let mut x = [0; 8];
            for v in &mut x {
                *v = r.u64()?;
            }
            let [at, width, count, next, used, keys, names, wide] = x;
            st.items.push(Items { at, width, count, next, used, keys: keys == 1, names: (wide > 0).then_some((names, wide)) });
        }
        Some(st)
    }
    fn encode(&self, _: &mut Pool) -> PV {
        let mut out = vec![PV::Str("f"), PV::int(self.begun.into()), PV::int(self.spent), self.nest.encode(), PV::int(self.items.len() as u64)];
        for i in &self.items {
            let (names, wide) = i.names.unwrap_or((0, 0));
            out.extend([i.at, i.width, i.count, i.next, i.used, i.keys.into(), names, wide].map(PV::int));
        }
        PV::List(out)
    }
}

fn get<'f>(f: &'f File, at: u64, n: u64) -> Result<&'f [u8], Stop> {
    Ok(f.around(at, n)?)
}

fn uint(f: &File, at: u64, n: u64) -> Result<u64, Stop> {
    Ok(f.number(at, n, false)?)
}

/// Where an offset leads: below the vector it is in, so that nothing is inside itself. `before` bytes belong to the target.
fn target(slot: u64, offset: u64, below: u64, before: u64) -> Result<u64, Stop> {
    match slot.checked_sub(offset) {
        Some(t) if t < below && t >= before => Ok(t),
        _ => bad("an offset leads to nothing"),
    }
}

fn after(f: &File, at: u64, n: u64) -> Result<(), Stop> {
    if at.checked_add(n).is_some_and(|e| e <= f.end()) { Ok(()) } else { bad("a value goes past the end of the data") }
}

fn name<'f>(f: &'f File, at: u64) -> Result<&'f [u8], Stop> {
    f.string(at, f.end())?.map_or(bad("a key does not end, or is over 64 KiB"), Ok)
}

/// The numbers in a vector of this type, and how many if the type says so.
fn numbers(kind: u8, width: u64) -> Option<(Number, Option<u64>)> {
    let (t, count) = match kind {
        11..=13 => (kind - 10, None),
        16..=24 => ((kind - 16) % 3 + 1, Some(u64::from((kind - 16) / 3 + 2))),
        36 => (26, None),
        _ => return None,
    };
    Some((single(t, width)?, count))
}

fn single(kind: u8, width: u64) -> Option<Number> {
    Some(match kind {
        1 => Number::Int(width),
        2 => Number::Uint(width),
        3 if width >= 4 => Number::Float(width),
        26 => Number::Bool(width),
        _ => return None,
    })
}

/// What a slot leads to.
enum Found<'f> {
    Leaf(&'static str, u64, u64, &'f [u8], Option<Number>),
    /// Text or bytes: where, how long, and what if it is short.
    Data(&'static str, u64, u64, Option<&'f [u8]>),
    Packed(Number, u64, u64, Option<&'f [u8]>),
    Open(Items),
}

fn find<'f>(f: &'f File, at: u64, slot: &'f [u8], packed: u8, below: u64) -> Result<Found<'f>, Stop> {
    let (kind, width) = (packed >> 2, 1u64 << (packed & 3));
    let n = slot.len() as u64;
    if kind == 0 {
        return Ok(Found::Leaf("null", at, n, slot, None));
    }
    const FLOAT: &str = "a float has fewer than 4 bytes";
    if matches!(kind, 1..=3 | 26) {
        return match single(kind, n) {
            Some(t) => Ok(Found::Leaf("", at, n, slot, Some(t))),
            None => bad(FLOAT),
        };
    }
    let offset = slot.iter().rev().fold(0, |n, b| n << 8 | u64::from(*b));
    let short = |at: u64, n: u64| if n > INLINE { Ok(None) } else { get(f, at, n).map(Some) };
    match kind {
        KEY => {
            let t = target(at, offset, below, 0)?;
            let b = name(f, t)?;
            Ok(Found::Data("string", t, b.len() as u64, if b.len() as u64 > INLINE { None } else { Some(b) }))
        }
        6..=8 => {
            let t = target(at, offset, below, 0)?;
            let Some(of) = single(kind - 5, width) else { return bad(FLOAT) };
            after(f, t, width)?;
            Ok(Found::Leaf("", t, width, get(f, t, width)?, Some(of)))
        }
        STRING | BLOB => {
            let t = target(at, offset, below, width)?;
            let n = uint(f, t - width, width)?;
            after(f, t, n.saturating_add(u64::from(kind == STRING)))?;
            Ok(Found::Data(if kind == STRING { "string" } else { "bytes" }, t, n, short(t, n)?))
        }
        MAP | VECTOR | 14 | 15 => {
            let prefix = if kind == MAP { 3 * width } else { width };
            let t = target(at, offset, below, prefix)?;
            let count = uint(f, t - width, width)?;
            let keys = matches!(kind, 14 | 15);
            after(f, t, count.saturating_mul(width).saturating_add(if keys { 0 } else { count }))?;
            let (mut names, mut used) = (None, count);
            if kind == MAP {
                let wide = uint(f, t - 2 * width, width)?;
                if ![1, 2, 4, 8].contains(&wide) {
                    return bad("the keys of a map are not 1, 2, 4 or 8 bytes wide");
                }
                let from = target(t - prefix, uint(f, t - prefix, width)?, t, wide)?;
                let n = uint(f, from - wide, wide)?;
                after(f, from, n.saturating_mul(wide))?;
                (names, used) = (Some((from, wide)), count.min(n));
            }
            Ok(Found::Open(Items { at: t, width, count, next: 0, used, keys, names }))
        }
        _ => {
            let Some((of, count)) = numbers(kind, width) else { return bad(if matches!(kind, 13 | 18 | 21 | 24) { FLOAT } else { "a value has a type that FlexBuffers does not have" }) };
            let t = target(at, offset, below, if count.is_none() { width } else { 0 })?;
            let count = match count {
                Some(n) => n,
                None => uint(f, t - width, width)?,
            };
            let n = count.saturating_mul(width);
            after(f, t, n)?;
            Ok(Found::Packed(of, t, n, short(t, n)?))
        }
    }
}

impl St {
    /// The value of a slot, with its key before it.
    fn value(&mut self, f: &File, out: &mut Out, at: u64, n: u64, packed: u8, below: u64, key: Option<Result<&[u8], &'static str>>) -> Result<(), Stop> {
        let slot = get(f, at, n)?;
        let found = match find(f, at, slot, packed, below) {
            Err(Stop::Bad(_, why)) => Err(why),
            Err(miss) => return Err(miss),
            Ok(v) => Ok(v),
        };
        if matches!(found, Ok(Found::Open(_))) && self.items.len() >= MAX_DEPTH {
            return Err(Stop::Bad(ErrorCode::Limit, "the values are nested more than 1000 deep"));
        }
        let size = match &found {
            Ok(Found::Data(_, _, n, Some(_))) => n / 16,
            Ok(Found::Packed(_, _, n, Some(_))) => *n,
            _ => 0,
        };
        self.spent += 1 + size + key.map_or(0, |k| k.map_or(0, |k| k.len() as u64 / 16));
        if self.spent > MOST.min(64 * f.end()) {
            return Err(Stop::Bad(ErrorCode::Limit, "so much of the data is shared that the tree would be too large"));
        }
        let nest = &mut self.nest;
        if let Some(key) = key {
            let text = key.map_or(PV::Null, |k| out.text(k));
            nest.key(out, text);
            if let Err(why) = key {
                let member = nest.parent(out);
                out.error(member, ErrorCode::Malformed, why);
            }
        }
        match found {
            Err(why) => {
                let node = nest.leaf(out, "invalid", Some((at, n)), PV::map(vec![("type", PV::int((packed >> 2).into())), ("width", PV::int(1 << (packed & 3)))]));
                out.error(node, ErrorCode::Malformed, why);
            }
            Ok(Found::Leaf(kind, at, n, b, of)) => {
                let (kind, value) = of.map_or((kind, PV::Null), |t| t.read(b, false));
                nest.leaf(out, kind, Some((at, n)), value);
            }
            Ok(Found::Data(kind, at, n, b)) => _ = nest.data(out, kind, (at, n), b),
            Ok(Found::Packed(t, at, n, b)) => nest.packed(out, t, false, (at, n), b, Vec::new()),
            Ok(Found::Open(i)) => {
                nest.open(out, i.names.is_some(), Some((i.at, i.count * i.width + if i.keys { 0 } else { i.count })), PV::Null);
                self.items.push(i);
            }
        }
        Ok(())
    }
}

impl Walk for St {
    const CUT: &'static str = "the data ends before its root";

    fn begin(&mut self) {
        self.nest.begin();
    }

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        let size = f.end();
        if !self.begun {
            f.has(0, 3)?;
            let tail = get(f, size - 2, 2)?;
            let (packed, width) = (tail[0], u64::from(tail[1]));
            if ![1, 2, 4, 8].contains(&width) || width + 2 > size {
                return bad("the data does not end with the root of FlexBuffers");
            }
            let at = size - 2 - width;
            get(f, at, width)?;
            self.value(f, out, at, width, packed, at + 1, None)?;
            out.root(PV::map(vec![("root_width", PV::int(width)), ("root_type", PV::int(packed.into()))]));
            self.begun = true;
            return Ok(false);
        }
        let Some(i) = self.items.last().copied() else { return Ok(true) };
        if i.next >= i.used {
            self.items.pop();
            self.nest.close();
            return Ok(false);
        }
        let packed = if i.keys { KEY << 2 } else { get(f, i.at + i.count * i.width + i.next, 1)?[0] };
        let key = match i.names {
            None => None,
            Some((from, wide)) => {
                let slot = from + i.next * wide;
                let read = uint(f, slot, wide).and_then(|n| target(slot, n, from, 0)).and_then(|t| name(f, t));
                match read {
                    Ok(k) => Some(Ok(k)),
                    Err(Stop::Bad(_, why)) => Some(Err(why)),
                    Err(miss) => return Err(miss),
                }
            }
        };
        let depth = self.items.len() - 1;
        self.value(f, out, i.at + i.next * i.width, i.width, packed, i.at, key)?;
        self.items[depth].next += 1;
        Ok(false)
    }
}

#[derive(Default)]
pub struct Flexbuffers(Walker<St>);

impl Plugin for Flexbuffers {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "flexbuffers",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![],
                magic: vec![],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+flexbuffers"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Flexbuffers::default()
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, 1, |_| Probe::Unknown)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_flexbuffers, Flexbuffers);
