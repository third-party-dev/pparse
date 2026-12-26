//! The parser for MessagePack, and for the arrays that Flax puts into it.
//! Format notes: `docs/formats/FORMAT-msgpack.md` and `FORMAT-flax.md`.
//!
//! The children of the root are the values of the file, one after the other (mostly there is one). They have the shape that `deref`
//! reads (spec/step-contract.md, "Reading trees"):
//!
//! * a map is an `object`, whose `member` nodes have the key as their value and the member's value as their child. A key that is an array,
//!   a map or an ext is not taken apart: the member's value is the span of it;
//! * an array is an `array`;
//! * the leaves are `null`, `bool`, `int`, `float`, `string`, `bytes`, and `ext` `{type}`, whose span is its data. The span of the others is
//!   all of the element. Text and bytes over 1 KiB stay in the file: their value is a span.
//!
//! Flax writes an array as an ext of type 1 (3 for a number of numpy) with the shape, the type and the bytes. If there are any, the
//! last child is an `array` with the value `"tensors"`: a `tensor` for each, `{name, dtype, type, shape}`, whose span is the elements,
//! little endian and in C order. The name is the keys that lead there, with `/` between them. An array over 1 GiB is written in
//! pieces: its `tensor` has `chunks`, their names in order, and there is a `chunk` for each with the same fields as a `tensor`.
//! The elements of the chunks after each other are those of the array.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod wire;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::dtype;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::{Plugin, Probe, export_plugin};
use wire::{Head, Kind, Parsed, head, ndarray};

const WINDOW: u64 = 64 << 10;
/// What is kept before it is read again.
const KEEP: u64 = 1 << 20;
const INLINE: u64 = 1024;
/// The beginning of an ext that says which array it is.
const TRIPLE: u64 = 1024;
const MAX_DEPTH: usize = 1000;
const MAX_NAME: usize = 4096;
const OPS: usize = 4096;
const PROBED: u64 = 4096;
const EXTENSIONS: [&str; 3] = [".msgpack", ".mpack", ".mpk"];
/// How a map or an array that has items begins. It is no signature, but with it the probe is asked about files with any name.
const FIRST: [u8; 34] = {
    let mut out = [0; 34];
    let mut i = 0;
    while i < 15 {
        out[i] = 0x81 + i as u8;
        out[15 + i] = 0x91 + i as u8;
        i += 1;
    }
    (out[30], out[31], out[32], out[33]) = (0xdc, 0xdd, 0xde, 0xdf);
    out
};
const CHUNKED: &[u8] = b"__msgpack_chunked_array__";
const CODES: [(ErrorCode, &str); 4] = [
    (ErrorCode::Truncated, "the data ends inside a value"),
    (ErrorCode::Malformed, "a value begins with a byte that MessagePack does not use"),
    (ErrorCode::Limit, "the values are nested more than 1000 deep"),
    (ErrorCode::Malformed, "there is nothing in it"),
];

const R_BYTES: u64 = 1;

/// An array or map that is not at its end.
#[derive(Clone, Default)]
struct Frame {
    map: bool,
    /// Which child of its parent (a member's only child is 0).
    ordinal: u64,
    /// Items that were added, and that are still to come. A map's member is added with its key.
    next: u64,
    left: u64,
    /// In a map: the key was read, and its value comes next.
    keyed: bool,
    /// How long the name is without what the items add to it.
    name: u64,
    /// It is an array in pieces: 1 and the index of its tensor.
    pieces: u64,
}

struct Tensor {
    name: Vec<u8>,
    dtype: Vec<u8>,
    shape: Vec<u64>,
    offset: u64,
    length: u64,
    /// 0, or for a piece 1 and the index of the whole.
    of: u64,
    whole: bool,
}

#[derive(Default)]
struct St {
    at: u64,
    /// Values in the file so far, and children of the root.
    count: u64,
    frames: Vec<Frame>,
    /// Of the value that comes next: the keys that lead there.
    name: Vec<u8>,
    /// Elements still to pass over in a key, and where it begins.
    skip: u64,
    key_at: u64,
    tensors: Vec<Tensor>,
    /// How it ended: 1, or 2 and the index of an error.
    end: u64,
    sent: u64,
    reads: Reads,
}

impl State for St {
    fn decode(v: &Value, span: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St { at: span.offset, ..St::default() });
        }
        let mut r = StateReader::new(v, "m")?;
        let mut st = St { at: r.u64()?, count: r.u64()?, skip: r.u64()?, key_at: r.u64()?, end: r.u64()?, sent: r.u64()?, name: r.chunks()?, ..St::default() };
        let n = r.u64()?;
        for _ in 0..n {
            let mut x = [0; 7];
            for v in &mut x {
                *v = r.u64()?;
            }
            let [map, ordinal, next, left, keyed, name, pieces] = x;
            st.frames.push(Frame { map: map == 1, ordinal, next, left, keyed: keyed == 1, name, pieces });
        }
        let n = r.u64()?;
        for _ in 0..n {
            let mut t = Tensor { name: r.chunks()?, dtype: r.chunks()?, shape: Vec::new(), offset: r.u64()?, length: r.u64()?, of: r.u64()?, whole: r.u64()? == 1 };
            t.shape = r.list()?.iter().map(|d| if let Value::Int(n) = d { u64::try_from(*n).ok() } else { None }).collect::<Option<_>>()?;
            st.tensors.push(t);
        }
        st.reads = Reads::read(&mut r)?;
        Some(st)
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        let mut out = vec![PV::Str("m")];
        out.extend([self.at, self.count, self.skip, self.key_at, self.end, self.sent].map(PV::int));
        out.push(pool.chunks(&self.name));
        out.push(PV::int(self.frames.len() as u64));
        for f in &self.frames {
            out.extend([f.map.into(), f.ordinal, f.next, f.left, f.keyed.into(), f.name, f.pieces].map(PV::int));
        }
        out.push(PV::int(self.tensors.len() as u64));
        for t in &self.tensors {
            out.extend([pool.chunks(&t.name), pool.chunks(&t.dtype)]);
            out.extend([t.offset, t.length, t.of, t.whole.into()].map(PV::int));
            out.push(shape(&t.shape));
        }
        out.push(self.reads.encode(pool));
        PV::List(out)
    }
}

fn shape(s: &[u64]) -> PV {
    PV::List(s.iter().map(|d| PV::int(*d)).collect())
}

/// Why the walk stops.
enum Stop {
    Need,
    /// An index of [`CODES`].
    Bad(u64),
}

impl From<Miss> for Stop {
    fn from(m: Miss) -> Stop {
        if m == Miss::Need { Stop::Need } else { Stop::Bad(0) }
    }
}

impl St {
    fn head(&self) -> Result<Head, Stop> {
        let mut least = 1;
        loop {
            match head(self.reads.near(self.at, least, WINDOW)?) {
                Parsed::Head(h) => return Ok(h),
                Parsed::Bad => return Err(Stop::Bad(1)),
                // Fewer come back only where the data ends.
                Parsed::More(n) if n > least => least = n,
                Parsed::More(_) => return Err(Stop::Bad(0)),
            }
        }
    }

    /// The node that the next value or member is a child of. `names` has the nodes of the frames in this output.
    fn parent(&self, cx: &mut Cx, names: &mut Vec<(u64, u64)>) -> NodeTarget {
        let mut at = |parent, ordinal| {
            let local = cx.ops.len() as u64;
            cx.ops.push(POp::At { local, parent, ordinal });
            local
        };
        while names.len() < self.frames.len() {
            let i = names.len();
            let parent = i.checked_sub(1).map_or(NodeTarget::SelfNode, |p| NodeTarget::Local(if self.frames[p].map { names[p].1 } else { names[p].0 }));
            let node = at(parent, self.frames[i].ordinal);
            let f = &self.frames[i];
            let member = if f.map && f.keyed { at(NodeTarget::Local(node), f.next - 1) } else { 0 };
            names.push((node, member));
        }
        match (self.frames.last(), names.last()) {
            (Some(f), Some((node, member))) => NodeTarget::Local(if f.map && f.keyed { *member } else { *node }),
            _ => NodeTarget::SelfNode,
        }
    }

    fn put_name(&mut self, key: &[u8]) {
        if self.name.len() + key.len() < MAX_NAME {
            if !self.name.is_empty() {
                self.name.push(b'/');
            }
            self.name.extend_from_slice(key);
        }
    }

    /// The leaf that begins here, or its text for a key: the node's kind, its value, and its span.
    fn leaf(&self, cx: &mut Cx, h: Head, source: u64) -> Result<(&'static str, PV, Span), Stop> {
        let all = Span { source, offset: self.at, length: h.len + h.body };
        let data = Span { source, offset: self.at + h.len, length: h.body };
        let long = h.body > INLINE;
        let bytes = if long || h.body == 0 { &[][..] } else { self.reads.near(data.offset, h.body, WINDOW).map(|b| b.get(..h.body as usize).unwrap_or(&[]))? };
        Ok(match h.kind {
            Kind::Nil => ("null", PV::Null, all),
            Kind::Bool(b) => ("bool", PV::Bool(b), all),
            Kind::Int(n) => ("int", PV::Int(n), all),
            Kind::F32(b) => ("float", PV::Float32(b), all),
            Kind::F64(b) => ("float", PV::Float64(b), all),
            Kind::Str => ("string", if long { PV::Span(data) } else { cx.pool.text(bytes) }, all),
            Kind::Bin => ("bytes", if long { PV::Span(data) } else { cx.pool.bytes(bytes) }, all),
            Kind::Ext(t) => ("ext", PV::map(vec![("type", PV::Int(t.into()))]), data),
            Kind::Array | Kind::Map => ("", PV::Null, all),
        })
    }

    /// One element: a value, a key, or part of a key that is passed over.
    fn element(&mut self, cx: &mut Cx, names: &mut Vec<(u64, u64)>, span: Span) -> Result<(), Stop> {
        let end = span.offset + span.length;
        let h = self.head()?;
        if self.at + h.len + h.body > end {
            return Err(Stop::Bad(0));
        }
        let nested = matches!(h.kind, Kind::Array | Kind::Map);
        let inside = if h.kind == Kind::Map { h.items * 2 } else { h.items };
        let key = self.skip > 0 || self.frames.last().is_some_and(|f| f.map && !f.keyed);
        if key {
            let first = self.skip == 0;
            let odd = nested || matches!(h.kind, Kind::Ext(_));
            if !first || odd {
                if first {
                    (self.skip, self.key_at) = (1, self.at);
                }
                self.skip = (self.skip - 1).saturating_add(inside);
                self.at += h.len + h.body;
                if self.skip > 0 {
                    return Ok(());
                }
            }
            let (value, text, next) = if first && !odd {
                let (_, value, all) = self.leaf(cx, h, span.source)?;
                let text = match h.kind {
                    Kind::Str if h.body <= INLINE => self.reads.get(self.at + h.len, h.body)?.to_vec(),
                    Kind::Int(n) => decimal(n),
                    _ => b"?".to_vec(),
                };
                (value, text, all.offset + all.length)
            } else {
                (PV::Span(Span { source: span.source, offset: self.key_at, length: self.at - self.key_at }), b"?".to_vec(), self.at)
            };
            let parent = self.parent(cx, names);
            let local = cx.ops.len() as u64;
            cx.ops.push(POp::Add { local, parent, kind: "member", span: None, value });
            if let Some(n) = names.last_mut() {
                n.1 = local;
            }
            if text == CHUNKED {
                self.tensors.push(Tensor { name: self.name.clone(), dtype: Vec::new(), shape: Vec::new(), offset: 0, length: 0, of: 0, whole: true });
            }
            let pieces = if text == CHUNKED { self.tensors.len() as u64 } else { 0 };
            self.put_name(&text);
            if let Some(f) = self.frames.last_mut() {
                f.keyed = true;
                f.next += 1;
                f.pieces = f.pieces.max(pieces);
            }
            self.at = next;
            return Ok(());
        }
        let ordinal = match self.frames.last() {
            None => self.count,
            Some(f) if f.map => 0,
            Some(f) => f.next,
        };
        if nested && self.frames.len() >= MAX_DEPTH {
            return Err(Stop::Bad(2));
        }
        let (kind, value, own) = self.leaf(cx, h, span.source)?;
        let array = if matches!(h.kind, Kind::Ext(1 | 3)) { ndarray(self.reads.near(own.offset, h.body.min(TRIPLE), WINDOW)?, h.body) } else { None };
        let parent = self.parent(cx, names);
        let local = cx.ops.len() as u64;
        let before = self.name.len() as u64;
        if self.frames.last().is_some_and(|f| !f.map) {
            self.put_name(&decimal(ordinal.into()));
        }
        if nested {
            cx.ops.push(POp::Add { local, parent, kind: if h.kind == Kind::Map { "object" } else { "array" }, span: None, value: PV::Null });
            names.push((local, 0));
            self.frames.push(Frame { map: h.kind == Kind::Map, ordinal, left: h.items, name: self.name.len() as u64, ..Frame::default() });
            self.at += h.len;
            return Ok(());
        }
        cx.ops.push(POp::Add { local, parent, kind, span: Some(own), value });
        // `shape` and `chunks` of an array in pieces are maps, with the members "0", "1" and so on.
        let of = self.frames.len().checked_sub(2).map_or(0, |i| self.frames[i].pieces);
        if let Some(a) = array {
            let (offset, length) = (own.offset + a.at, a.length);
            self.tensors.push(Tensor { name: self.name.clone(), dtype: a.dtype, shape: a.shape, offset, length, of, whole: false });
        } else if let (Kind::Int(n), Some(t)) = (h.kind, of.checked_sub(1).and_then(|i| self.tensors.get_mut(i as usize))) {
            t.shape.push(u64::try_from(n).unwrap_or(0));
        }
        self.at += h.len + h.body;
        self.name.truncate(before as usize);
        self.finished(names);
        Ok(())
    }

    /// A value is at its end, and perhaps so are those it is in.
    fn finished(&mut self, names: &mut Vec<(u64, u64)>) {
        loop {
            let Some(f) = self.frames.last_mut() else {
                self.count += 1;
                return;
            };
            f.left -= 1;
            f.keyed = false;
            f.next += u64::from(!f.map);
            self.name.truncate(f.name as usize);
            if f.left > 0 {
                return;
            }
            self.frames.pop();
            names.pop();
        }
    }

    fn report(&self, cx: &mut Cx, list: NodeTarget, i: usize, source: u64) {
        let t = &self.tensors[i];
        let pieces: Vec<&Tensor> = if t.whole { self.tensors[i + 1..].iter().take_while(|p| p.of == i as u64 + 1).collect() } else { Vec::new() };
        let of = pieces.first().map_or(&t.dtype, |p| &p.dtype);
        let kind = dtype::named(of);
        let mut v = vec![("name", cx.pool.text(&t.name)), ("dtype", kind.map_or(PV::Null, |k| PV::Str(k.0))), ("type", cx.pool.text(of)), ("shape", shape(&t.shape))];
        let mut length = Some(t.length);
        if t.whole {
            v.push(("chunks", PV::List(pieces.iter().map(|p| cx.pool.text(&p.name)).collect())));
            length = pieces.iter().try_fold(0u64, |n, p| if p.dtype == *of { n.checked_add(p.length) } else { None });
        }
        let span = (!t.whole).then_some(Span { source, offset: t.offset, length: t.length });
        let local = cx.ops.len() as u64;
        cx.ops.push(POp::Add { local, parent: list, kind: if t.of > 0 { "chunk" } else { "tensor" }, span, value: PV::map(v) });
        let want = kind.and_then(|(_, bits)| t.shape.iter().try_fold(bits / 8, |n, d| n.checked_mul(*d)));
        if kind.is_some() && want != length {
            cx.ops.push(POp::Error { node: NodeTarget::Local(local), code: ErrorCode::Malformed, message: "the length of the data does not fit the shape and the type" });
        }
    }

    /// The list of the tensors, once everything was read.
    fn last(&mut self, cx: &mut Cx, span: Span) -> Flow {
        if !self.tensors.is_empty() {
            let local = cx.ops.len() as u64;
            let (list, ordinal) = (NodeTarget::Local(local), self.count + u64::from(!self.frames.is_empty()));
            cx.ops.push(if self.sent == 0 {
                POp::Add { local, parent: NodeTarget::SelfNode, kind: "array", span: None, value: PV::Str("tensors") }
            } else {
                POp::At { local, parent: NodeTarget::SelfNode, ordinal }
            });
            while (self.sent as usize) < self.tensors.len() {
                if cx.ops.len() >= OPS {
                    return Flow::Again;
                }
                self.report(cx, list, self.sent as usize, span.source);
                self.sent += 1;
            }
        }
        match self.end.checked_sub(2) {
            None => Flow::Done(span.length),
            Some(i) => {
                let (code, message) = CODES[(i as usize).min(CODES.len() - 1)];
                Flow::Fail(code, message)
            }
        }
    }

    fn advance(&mut self, cx: &mut Cx, input: &Input) -> Flow {
        let span = input.span;
        let end = span.offset + span.length;
        self.reads.take(input, R_BYTES, end);
        let mut names = Vec::new();
        while self.end == 0 {
            // An array without items ends where it begins.
            while self.frames.last().is_some_and(|f| f.left == 0) {
                self.frames.pop();
                names.pop();
                self.finished(&mut names);
            }
            if cx.ops.len() >= OPS {
                return Flow::Again;
            }
            if self.frames.is_empty() && self.at >= self.reads.end().min(end) {
                self.end = if self.count == 0 { 5 } else { 1 };
                break;
            }
            match self.element(cx, &mut names, span) {
                Ok(()) => {}
                Err(Stop::Need) => {
                    if self.reads.size() > KEEP {
                        self.reads.clear();
                        return Flow::Again;
                    }
                    return self.reads.ask(input, R_BYTES);
                }
                Err(Stop::Bad(code)) => self.end = 2 + code,
            }
        }
        if cx.ops.is_empty() || self.sent > 0 { self.last(cx, span) } else { Flow::Again }
    }
}

fn decimal(n: i128) -> Vec<u8> {
    let mut out = Vec::new();
    let mut left = n.unsigned_abs();
    while left > 0 || out.is_empty() {
        out.push(b'0' + (left % 10) as u8);
        left /= 10;
    }
    if n < 0 {
        out.push(b'-');
    }
    out.reverse();
    out
}

/// Whether the beginning of a file is that of a map or an array: `None` if only its name can tell. `size` is that of the file.
fn walk(b: &[u8], size: u64) -> Option<bool> {
    let (mut at, mut left) = (0u64, 1u64);
    let whole = b.len() as u64 == size;
    while left > 0 {
        let h = match head(b.get(at as usize..).unwrap_or(&[])) {
            Parsed::Head(h) => h,
            Parsed::More(_) => return if whole { Some(false) } else { None },
            Parsed::Bad => return Some(false),
        };
        if at == 0 && (!matches!(h.kind, Kind::Map | Kind::Array) || h.items == 0) {
            return Some(false);
        }
        let from = at + h.len;
        at = from + h.body;
        if at > size {
            return Some(false);
        }
        let body = b.get(from as usize..(at as usize).min(b.len())).unwrap_or(&[]);
        if h.kind == Kind::Str && body.len() as u64 == h.body && core::str::from_utf8(body).is_err() {
            return Some(false);
        }
        // Nothing else has such an ext.
        if h.kind == Kind::Ext(1) && ndarray(body, h.body).is_some_and(|a| dtype::named(&a.dtype).is_some()) {
            return Some(true);
        }
        left = (left - 1).saturating_add(if h.kind == Kind::Map { h.items * 2 } else { h.items });
    }
    Some(at == size)
}

#[derive(Default)]
pub struct Msgpack {
    live: Live<St>,
}

impl Plugin for Msgpack {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "msgpack",
            version: "0.1.0",
            kind: pparse_sdk::msg::Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: EXTENSIONS.to_vec(),
                magic: FIRST.chunks(1).map(|b| (0, b)).collect(),
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: None,
                // IANA has registered it.
                mime: Some("application/vnd.msgpack"),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+msgpack"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Msgpack::default()
    }

    /// There is no magic: the first 4 KiB have to look like it, and be all of the file, or have an array of Flax, or the name says it.
    fn probe(&mut self, name: &str, input: &Input) -> Probe {
        let span = input.span;
        let length = PROBED.min(span.length);
        let Some(w) = input.windows.first() else { return Probe::Read(vec![(1, Range { source: span.source, offset: span.offset, length })]) };
        let named = EXTENSIONS.iter().any(|e| name.len() >= e.len() && name.as_bytes()[name.len() - e.len()..].eq_ignore_ascii_case(e.as_bytes()));
        match walk(w.data, span.length) {
            Some(true) => Probe::Is(true),
            None if named => Probe::Is(true),
            _ if named => Probe::Unknown,
            _ => Probe::Is(false),
        }
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.live.step(input, |cx, st| st.advance(cx, input))
    }
}

export_plugin!(pparse_plugin_v1_msgpack, Msgpack);
