//! The tensors of an ONNX model, by name. Beside the tree of its messages the root of a model has an `array` with the
//! value `"tensors"`, loaded on demand: a `tensor` node for each initializer of the main graph, in file order.
//!
//! * Its value is `{name, dtype, onnx_type, shape, nbytes, stored}`. `stored` is the field with the elements: `raw_data`,
//!   one like `float_data`, or `external_data`. An `error` is there if the entry is wrong in itself.
//! * Its span is the elements, if they are together in the file in their own layout: `raw_data`, and packed
//!   `float_data` and `double_data`. Elements stored as varints are only in the tree of messages.
//! * Elements in another file have `location`, `offset` and, if the model says so, `length`. The manifest claims `location`,
//!   so `pparse get --bytes` reads them there (spec/unipath.md).
//! * A sparse initializer is two tensors: its `values`, under its name, and its `indices`, under the name followed by
//!   `.indices`. Both have the shape of the whole as `dense_shape`.
//!
//! Initializers of subgraphs, and constants that are attributes of a node, are only in the tree of messages.
//! Format notes: `legacy/pparse/docs/formats/FORMAT-onnx.md`.

use alloc::vec;
use alloc::vec::Vec;
use pparse_protodesc::wire::{I32, I64, LEN, VARINT, Varint, varint};
use pparse_sdk::cbor::Value;
use pparse_sdk::dtype;
use pparse_sdk::live::{Cx, Flow};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;

use crate::cur::{Cur, Stop, bad};
use crate::{FIELDS_PER_STEP, FIRST_WINDOW, Window, ask, next_window};

pub const MODEL: &str = ".onnx.ModelProto";

const MODEL_: u64 = 0;
const GRAPH: u64 = 1;
const SPARSE: u64 = 2;
const TENSOR: u64 = 3;

const MAX_NAME: u64 = 64 << 10;
const MAX_DIMS: usize = 256;

#[derive(Default)]
struct Tensor {
    name: Vec<u8>,
    dims: Vec<u64>,
    id: u64,
    /// The field with the elements, 0 for none; where they are.
    field: u64,
    offset: u64,
    length: u64,
    /// The elements are in more than one piece.
    pieces: u64,
    external: bool,
    location: Option<Vec<u8>>,
    at: Vec<u8>,
    size: Option<Vec<u8>>,
    damaged: bool,
}

pub struct Walk {
    pos: u64,
    win: u64,
    started: bool,
    /// What is around the next field: (kind, end).
    stack: Vec<(u64, u64)>,
    /// The tensor being read; before it the values of the same sparse tensor.
    tensors: Vec<Tensor>,
    dense: Vec<u64>,
}

pub fn init() -> PV {
    PV::List(vec![PV::Str("tensors")])
}

fn words(v: impl IntoIterator<Item = u64>) -> Vec<u8> {
    v.into_iter().flat_map(u64::to_le_bytes).collect()
}

fn decimal(b: &[u8]) -> Option<u64> {
    if b.is_empty() || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    core::str::from_utf8(b).ok()?.parse().ok()
}

impl Walk {
    pub fn decode(v: &Value, span: Span) -> Option<Walk> {
        let new = Walk { pos: span.offset, win: FIRST_WINDOW, started: false, stack: vec![(MODEL_, span.offset + span.length)], tensors: Vec::new(), dense: Vec::new() };
        if StateReader::new(v, "tensors").is_some() {
            return Some(new);
        }
        let mut r = StateReader::new(v, "onnx")?;
        let mut w = Walk { pos: r.u64()?, win: r.u64()?, started: r.u64()? != 0, stack: Vec::new(), ..new };
        w.stack = crate::from_words(r.bytes()?).chunks_exact(2).map(|c| (c[0], c[1])).collect();
        w.dense = crate::from_words(r.bytes()?);
        for t in r.list()? {
            let mut r = StateReader::new(t, "t")?;
            let mut t = Tensor { id: r.u64()?, field: r.u64()?, offset: r.u64()?, length: r.u64()?, pieces: r.u64()?, ..Tensor::default() };
            let flags = r.u64()?;
            (t.external, t.damaged) = (flags & 1 != 0, flags & 2 != 0);
            (t.name, t.dims) = (r.bytes()?.to_vec(), crate::from_words(r.bytes()?));
            let (location, at, size) = (r.bytes()?, r.bytes()?, r.bytes()?);
            t.location = (flags & 4 != 0).then(|| location.to_vec());
            t.at = at.to_vec();
            t.size = (flags & 8 != 0).then(|| size.to_vec());
            w.tensors.push(t);
        }
        if w.stack.is_empty() { None } else { Some(w) }
    }

    pub fn encode(&self, pool: &mut Pool) -> PV {
        let tensors = self.tensors.iter().map(|t| {
            let flags = t.external as u64 | (t.damaged as u64) << 1 | (t.location.is_some() as u64) << 2 | (t.size.is_some() as u64) << 3;
            let mut out = vec![PV::Str("t")];
            out.extend([t.id, t.field, t.offset, t.length, t.pieces, flags].map(PV::int));
            out.push(pool.bytes(&t.name));
            out.push(pool.bytes(&words(t.dims.iter().copied())));
            out.push(pool.bytes(t.location.as_deref().unwrap_or(&[])));
            out.push(pool.bytes(&t.at));
            out.push(pool.bytes(t.size.as_deref().unwrap_or(&[])));
            PV::List(out)
        });
        let tensors = PV::List(tensors.collect());
        let stack = pool.bytes(&words(self.stack.iter().flat_map(|(k, e)| [*k, *e])));
        let dense = pool.bytes(&words(self.dense.iter().copied()));
        PV::List(vec![PV::Str("onnx"), PV::int(self.pos), PV::int(self.win), PV::int(self.started as u64), stack, dense, tensors])
    }

    fn end(&self) -> (u64, u64) {
        self.stack.last().copied().unwrap_or((MODEL_, self.pos))
    }

    /// One field, or the end of a message; `Some` ends the step.
    fn field(&mut self, cx: &mut Cx, input: &Input, c: &mut Cur) -> Result<Option<Flow>, Stop> {
        let (kind, end) = self.end();
        if self.pos == end {
            self.stack.pop();
            match kind {
                MODEL_ => return Ok(Some(Flow::Done(end - input.span.offset))),
                TENSOR if self.end().0 == GRAPH => self.report(cx, input),
                SPARSE => {
                    if let [values, indices] = &mut self.tensors[..] {
                        indices.name = [&values.name[..], b".indices"].concat();
                    }
                    self.report(cx, input);
                }
                _ => {}
            }
            return Ok(None);
        }
        let (number, wire) = c.tag()?;
        let inner = match (kind, number) {
            (MODEL_, 7) => Some(GRAPH),
            (GRAPH, 5) | (SPARSE, 1 | 2) => Some(TENSOR),
            (GRAPH, 15) => Some(SPARSE),
            _ => None,
        };
        if let (Some(inner), LEN) = (inner, wire) {
            let n = c.varint()?;
            let start = c.at;
            c.skip(n)?;
            if inner == TENSOR {
                self.tensors.push(Tensor::default());
            }
            self.stack.push((inner, start + n));
            self.pos = start;
            return Ok(None);
        }
        match (kind, number, wire) {
            (TENSOR, _, _) => self.tensor(c, number, wire)?,
            (SPARSE, 3, VARINT | LEN) => dims(c, wire, &mut self.dense)?,
            _ => skip(c, wire)?,
        }
        self.pos = c.at;
        Ok(None)
    }

    fn tensor(&mut self, c: &mut Cur, number: u32, wire: u8) -> Result<(), Stop> {
        let Some(t) = self.tensors.last_mut() else { return skip(c, wire) };
        match (number, wire) {
            (1, VARINT | LEN) => dims(c, wire, &mut t.dims)?,
            (2, VARINT) => t.id = c.varint()?,
            (8, LEN) => t.name = short(c)?.to_vec(),
            (14, VARINT) => t.external = c.varint()? == 1,
            (13, LEN) => {
                let entry = short(c)?;
                let mut e = Cur { data: entry, base: 0, at: 0, end: entry.len() as u64 };
                let (mut key, mut value) = (&[][..], &[][..]);
                while e.at < e.end {
                    match e.tag()? {
                        (1, LEN) => key = short(&mut e)?,
                        (2, LEN) => value = short(&mut e)?,
                        (_, wire) => skip(&mut e, wire)?,
                    }
                }
                match key {
                    b"location" => t.location = Some(value.to_vec()),
                    b"offset" => t.at = value.to_vec(),
                    b"length" => t.size = Some(value.to_vec()),
                    _ => {}
                }
            }
            (4 | 5 | 6 | 7 | 9 | 10 | 11, _) => {
                let n = if wire == LEN { c.varint()? } else { 0 };
                let start = c.at;
                if wire == LEN { c.skip(n)? } else { skip(c, wire)? }
                (t.field, t.offset, t.length, t.pieces) = (number as u64, start, c.at - start, t.pieces + 1);
            }
            _ => skip(c, wire)?,
        }
        Ok(())
    }

    fn report(&mut self, cx: &mut Cx, input: &Input) {
        let dense = core::mem::take(&mut self.dense);
        for t in core::mem::take(&mut self.tensors) {
            t.report(cx, input.span.source, (self.end().0 == GRAPH && !dense.is_empty()).then_some(&dense));
        }
    }

    pub fn advance(&mut self, cx: &mut Cx, input: &Input) -> Flow {
        if !self.started {
            cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: Vec::new(), value: PV::Str("tensors") });
            self.started = true;
        }
        let end = input.span.offset + input.span.length;
        let Ok(w) = Window::of(input, self.pos, end) else { return ask(input, self.pos, self.win, end) };
        for _ in 0..input.budget.substeps.clamp(1, FIELDS_PER_STEP) {
            let (kind, declared) = self.end();
            let mut c = Cur { data: w.data, base: w.base, at: self.pos, end: declared.min(w.end).max(self.pos) };
            let (code, message) = match self.field(cx, input, &mut c) {
                Ok(None) => continue,
                Ok(Some(flow)) => return flow,
                Err(Stop::More) => {
                    self.win = next_window(self.win, self.pos, &w);
                    return ask(input, self.pos, self.win, end);
                }
                Err(Stop::Cut) if kind == MODEL_ || declared > w.end => (ErrorCode::Truncated, "the file ends inside a message"),
                Err(Stop::Cut) => (ErrorCode::Malformed, "a field goes past the end of its message"),
                Err(Stop::Fail(code, message)) => (code, message),
            };
            // A damaged tensor does not keep the others from being found.
            let (TENSOR, true) = (kind, code != ErrorCode::Truncated) else { return Flow::Fail(code, message) };
            if let Some(t) = self.tensors.last_mut() {
                t.damaged = true;
            }
            self.pos = declared;
        }
        Flow::Again
    }
}

/// Bytes that are kept.
fn short<'a>(c: &mut Cur<'a>) -> Result<&'a [u8], Stop> {
    let n = c.varint()?;
    if n > MAX_NAME {
        return Err(Stop::Fail(ErrorCode::Limit, "a name is longer than 64 KiB"));
    }
    c.take(n)
}

fn skip(c: &mut Cur, wire: u8) -> Result<(), Stop> {
    match wire {
        VARINT => c.varint().map(|_| ()),
        I64 => c.skip(8),
        I32 => c.skip(4),
        LEN => c.varint().and_then(|n| c.skip(n)),
        _ => bad("an ONNX message has a group"),
    }
}

/// A shape, whose numbers may be packed.
fn dims(c: &mut Cur, wire: u8, out: &mut Vec<u64>) -> Result<(), Stop> {
    let mut add = |n| {
        if out.len() == MAX_DIMS {
            return Err(Stop::Fail(ErrorCode::Limit, "a tensor has more than 256 dimensions"));
        }
        out.push(n);
        Ok(())
    };
    if wire == VARINT {
        return add(c.varint()?);
    }
    let mut b = short(c)?;
    while !b.is_empty() {
        let Varint::Is(n, used) = varint(b) else { return bad("a shape does not fit its length") };
        add(n)?;
        b = &b[used..];
    }
    Ok(())
}

impl Tensor {
    fn report(self, cx: &mut Cx, source: u64, dense: Option<&Vec<u64>>) {
        let ty = dtype::onnx(self.id);
        let mut error = self.damaged.then_some("the tensor is damaged");
        // Dimensions are signed.
        let shape = |d: &[u64]| PV::List(d.iter().map(|n| PV::Int(*n as i64 as i128)).collect());
        let mut nbytes = None;
        match ty {
            None => error = error.or(Some("the size of this type is not known")),
            Some((_, 0)) => {}
            Some(_) if self.dims.iter().any(|d| *d > i64::MAX as u64) => error = error.or(Some("a dimension is negative")),
            Some((_, bits)) => {
                let n = if self.dims.contains(&0) { Some(0) } else { self.dims.iter().try_fold(1u64, |n, d| n.checked_mul(*d)) };
                nbytes = n.and_then(|n| n.checked_mul(bits)).map(|n| n.div_ceil(8));
                if nbytes.is_none() {
                    error = error.or(Some("the tensor is too large"));
                }
            }
        }
        let external = self.external || (self.field == 0 && self.location.is_some());
        let stored = match self.field {
            _ if external => "external_data",
            4 => "float_data",
            5 => "int32_data",
            6 => "string_data",
            7 => "int64_data",
            9 => "raw_data",
            10 => "double_data",
            11 => "uint64_data",
            _ => "",
        };
        // Is what the field holds the same as the bytes of the elements?
        let plain = match self.field {
            _ if external => false,
            9 => true,
            4 => matches!(self.id, 1 | 14),
            10 => matches!(self.id, 11 | 15),
            _ => false,
        };
        let mut span = (plain && self.pieces == 1).then_some(Span { source, offset: self.offset, length: self.length });
        let mut v = vec![("name", cx.pool.text(&self.name))];
        if let Some((name, _)) = ty {
            v.push(("dtype", PV::Str(name)));
        }
        v.push(("onnx_type", PV::int(self.id)));
        v.push(("shape", shape(&self.dims)));
        v.push(("nbytes", nbytes.map_or(PV::Null, PV::int)));
        v.push(("stored", if stored.is_empty() { PV::Null } else { PV::Str(stored) }));
        if let Some(d) = dense {
            v.push(("dense_shape", shape(d)));
        }
        if external {
            let offset = if self.at.is_empty() { Some(0) } else { decimal(&self.at) };
            let length = self.size.as_deref().map(decimal);
            match (&self.location, offset, length) {
                (Some(l), Some(offset), None | Some(Some(_))) if !l.is_empty() => {
                    v.push(("location", cx.pool.text(l)));
                    v.push(("offset", PV::int(offset)));
                    if let Some(Some(n)) = length {
                        v.push(("length", PV::int(n)));
                        if nbytes.is_some_and(|b| b != n) {
                            error = error.or(Some("the external data does not have the size of the tensor"));
                        }
                    }
                }
                _ => error = error.or(Some("the reference to external data is not complete")),
            }
        } else if self.field == 0 && nbytes != Some(0) {
            error = error.or(Some("the tensor has no elements"));
        } else if span.is_some_and(|s| nbytes.is_some_and(|n| n != s.length)) {
            error = error.or(Some("the elements do not have the size of the tensor"));
        }
        if self.damaged {
            span = None;
        }
        if let Some(e) = error {
            v.push(("error", PV::Str(e)));
        }
        let local = cx.ops.len() as u64;
        cx.ops.push(POp::Add { local, parent: NodeTarget::SelfNode, kind: "tensor", span, value: PV::map(v) });
    }
}
