//! Planned output. A step's `Output<'a>` borrows its bytes and text from the plugin, so a plugin first
//! plans owned data (payloads live in a [`Pool`]) and then builds the `Output` from a pool that is no
//! longer changed. Used by the container and format plugins of M3 stage 2 onward.

use alloc::vec::Vec;
use pparse_cbor::{Limits, Value, decode_value};
use pparse_msg::{Input, ReplyResult,
    Algorithm, DerefOp, ErrorCode, FixedSource, NodeRef, NodeTarget, Op, Output, OverlayKind, PathStep, Range, Request, Span, Status, StepError,
};

#[derive(Default)]
pub struct Pool {
    items: Vec<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct P(usize);

impl Pool {
    pub fn clear(&mut self) {
        self.items.clear();
    }
    pub fn add(&mut self, bytes: Vec<u8>) -> P {
        self.items.push(bytes);
        P(self.items.len() - 1)
    }
    pub fn add_slice(&mut self, bytes: &[u8]) -> P {
        self.add(bytes.to_vec())
    }
    pub fn get(&self, p: P) -> &[u8] {
        &self.items[p.0]
    }
    /// A value of the bytes: text when they are UTF-8, else `EncodedText`.
    pub fn text(&mut self, bytes: &[u8]) -> PV {
        PV::TextOrRaw(self.add_slice(bytes))
    }
    pub fn bytes(&mut self, bytes: &[u8]) -> PV {
        PV::Bytes(self.add_slice(bytes))
    }
    /// A name for [`PReq::Identify`]; bytes that are not UTF-8 are replaced.
    pub fn file_name(&mut self, bytes: &[u8]) -> P {
        self.add_slice(alloc::string::String::from_utf8_lossy(bytes).as_bytes())
    }
    /// The parser and fixed state the reply to an [`PReq::Identify`] names, to open the range with.
    /// `None` if nothing matches, or if several do and the choice is the user's.
    pub fn identified(&mut self, input: &Input, id: u64) -> Option<(PName, PFixed)> {
        let r = input.replies.iter().find(|r| r.id == id)?;
        let ReplyResult::Value(Value::List(found)) = &r.result else { return None };
        let [Value::List(one)] = found.as_slice() else { return None };
        let [Value::Text(parser), profile] = one.as_slice() else { return None };
        let fixed = match profile {
            Value::Text(p) => PFixed::Profile(self.add_slice(p.as_bytes())),
            _ => PFixed::Empty,
        };
        Some((PName::Pool(self.add_slice(parser.as_bytes())), fixed))
    }
    /// Bytes that may be longer than one byte string of a message can be ([`StateReader::chunks`]).
    pub fn chunks(&mut self, bytes: &[u8]) -> PV {
        PV::List(bytes.chunks(8 << 20).map(|c| self.bytes(c)).collect())
    }
}

/// A value whose bytes live in the pool.
#[derive(Clone, Debug, PartialEq)]
pub enum PV {
    Null,
    Bool(bool),
    Int(i128),
    /// Raw IEEE 754 bits of a 32 or 64 bit float (NaN is made canonical).
    Float32(u32),
    Float64(u64),
    /// Text if the bytes are UTF-8, else `EncodedText`.
    TextOrRaw(P),
    Bytes(P),
    List(Vec<PV>),
    Map(Vec<(PV, PV)>),
    Str(&'static str),
    Span(Span),
    Node(NodeRef),
    /// A value given to the plugin, kept encoded.
    Encoded(P),
}

impl PV {
    pub fn int(n: u64) -> PV {
        PV::Int(n as i128)
    }
    pub fn map(pairs: Vec<(&'static str, PV)>) -> PV {
        PV::Map(pairs.into_iter().map(|(k, v)| (PV::Str(k), v)).collect())
    }
    pub fn build<'a>(&self, pool: &'a Pool) -> Value<'a> {
        match self {
            PV::Null => Value::Null,
            PV::Bool(b) => Value::Bool(*b),
            PV::Int(n) => Value::Int(*n),
            PV::Float32(b) => Value::Float32(if f32::from_bits(*b).is_nan() { 0x7fc0_0000 } else { *b }),
            PV::Float64(b) => Value::Float64(if f64::from_bits(*b).is_nan() { 0x7ff8_0000_0000_0000 } else { *b }),
            PV::TextOrRaw(p) => match core::str::from_utf8(pool.get(*p)) {
                Ok(s) => Value::Text(s),
                Err(_) => Value::EncodedText { encoding: "utf-8", raw: pool.get(*p) },
            },
            PV::Bytes(p) => Value::Bytes(pool.get(*p)),
            PV::List(v) => Value::List(v.iter().map(|x| x.build(pool)).collect()),
            PV::Map(v) => Value::Map(v.iter().map(|(k, x)| (k.build(pool), x.build(pool))).collect()),
            PV::Str(s) => Value::Text(s),
            PV::Span(s) => Value::Span { source: s.source, offset: s.offset, length: s.length },
            PV::Node(r) => Value::NodeRef { id: r.id, generation: r.generation },
            PV::Encoded(p) => decode_value(pool.get(*p), &Limits::DEFAULT).unwrap_or(Value::Null),
        }
    }
}

/// The name of a parser: the plugin's own text, or bytes in the pool (from its fixed state).
#[derive(Clone, Copy)]
pub enum PName {
    Str(&'static str),
    Pool(P),
}

impl From<&'static str> for PName {
    fn from(s: &'static str) -> PName {
        PName::Str(s)
    }
}

/// Where fixed state comes from, with owned payloads.
pub enum PFixed {
    Inherit,
    Empty,
    Value(PV),
    Span(Span),
    Node(NodeRef),
    /// A profile of the parser, by name.
    Profile(P),
}

pub enum POp {
    Add { local: u64, parent: NodeTarget, kind: &'static str, span: Option<Span>, value: PV },
    Set { node: NodeTarget, path: Vec<PV>, value: PV },
    /// Name an existing child in this output (it was added by an earlier step).
    At { local: u64, parent: NodeTarget, ordinal: u64 },
    /// A node added in this output with a span gets more children in later steps.
    Open { local: u64 },
    /// An open node has all its children; its final length.
    Close { node: NodeTarget, length: u64 },
    Thunk { local: u64, parent: NodeTarget, parser: PName, fixed: PFixed, init: PV, span: Span, required: bool, kind: Option<&'static str> },
    Overlay { kind: OverlayKind, target: NodeTarget, by: NodeTarget, detail: PV },
    Error { node: NodeTarget, code: ErrorCode, message: &'static str },
    /// An error whose message is UTF-8 in the pool ([`Pool::file_name`]).
    Said { node: NodeTarget, code: ErrorCode, message: P },
    /// Of a codec: the next bytes, with where in the input decoding can go on after them and the state for that.
    Emit { data: P, checkpoint: Option<(u64, PV)> },
}

pub enum PStep {
    Key(P),
    Index(u64),
    Up,
}

pub enum PReq {
    Bytes { id: u64, ranges: Vec<Range> },
    Child { id: u64, parser: &'static str, fixed: PFixed, init: PV, span: Span, required: bool, want_value: bool, kind: Option<&'static str> },
    Derive { id: u64, codec: &'static str, params: PV, inputs: Vec<Span> },
    Derived { id: u64, source: u64 },
    ChildAt { id: u64, ordinal: u64 },
    Skip { id: u64, range: Range },
    Scan { id: u64, pattern: P, range: Range },
    Digest { id: u64, algorithm: Algorithm, range: Range },
    Deref { id: u64, node: NodeRef, path: Vec<PStep>, op: DerefOp, load: bool },
    /// `name` is UTF-8 ([`Pool::file_name`]).
    Identify { id: u64, name: P, range: Range },
}

#[derive(Clone, Copy)]
pub enum PStatus {
    Again,
    Wait,
    Done(u64),
    Failed(ErrorCode, &'static str),
}

pub struct Plan {
    /// `None`: the plugin keeps the state itself (a live output).
    pub state: Option<PV>,
    pub ops: Vec<POp>,
    pub requests: Vec<PReq>,
    pub status: PStatus,
}

fn fixed<'a>(f: &PFixed, pool: &'a Pool) -> FixedSource<'a> {
    match f {
        PFixed::Inherit => FixedSource::Inherit,
        PFixed::Empty => FixedSource::Empty,
        PFixed::Value(v) => FixedSource::Value(v.build(pool)),
        PFixed::Span(s) => FixedSource::Span(*s),
        PFixed::Node(r) => FixedSource::Node(*r),
        PFixed::Profile(p) => FixedSource::Profile(core::str::from_utf8(pool.get(*p)).unwrap_or("")),
    }
}

impl Plan {
    pub fn build<'a>(&self, pool: &'a Pool) -> Output<'a> {
        let ops = self
            .ops
            .iter()
            .map(|op| match op {
                POp::Add { local, parent, kind, span, value } => Op::Add { local: *local, parent: *parent, kind, span: *span, value: value.build(pool) },
                POp::Set { node, path, value } => Op::Set { node: *node, path: path.iter().map(|p| p.build(pool)).collect(), value: value.build(pool) },
                POp::At { local, parent, ordinal } => Op::At { local: *local, parent: *parent, ordinal: *ordinal },
                POp::Open { local } => Op::Open { local: *local },
                POp::Close { node, length } => Op::Close { node: *node, length: *length },
                POp::Thunk { local, parent, parser, fixed: f, init, span, required, kind } => Op::Thunk {
                    local: *local,
                    parent: *parent,
                    parser: match parser {
                        PName::Str(s) => s,
                        PName::Pool(p) => core::str::from_utf8(pool.get(*p)).unwrap_or(""),
                    },
                    fixed: fixed(f, pool),
                    init_state: init.build(pool),
                    span: *span,
                    required: *required,
                    kind: *kind,
                },
                POp::Overlay { kind, target, by, detail } => Op::Overlay { kind: *kind, target: *target, by: *by, detail: detail.build(pool) },
                POp::Emit { data, checkpoint } => Op::Emit { data: pool.get(*data), checkpoint: checkpoint.as_ref().map(|(at, state)| (*at, state.build(pool))) },
                POp::Said { node, code, message } => Op::Error { node: *node, error: StepError { code: *code, message: core::str::from_utf8(pool.get(*message)).unwrap_or("") } },
                POp::Error { node, code, message } => Op::Error { node: *node, error: StepError { code: *code, message } },
            })
            .collect();
        let requests = self
            .requests
            .iter()
            .map(|r| match r {
                PReq::Bytes { id, ranges } => Request::Bytes { id: *id, ranges: ranges.clone() },
                PReq::Child { id, parser, fixed: f, init, span, required, want_value, kind } => Request::Child {
                    id: *id,
                    parser,
                    fixed: fixed(f, pool),
                    init_state: init.build(pool),
                    span: *span,
                    required: *required,
                    want_value: *want_value,
                    kind: *kind,
                },
                PReq::Derive { id, codec, params, inputs } => Request::Derive { id: *id, codec, params: params.build(pool), inputs: inputs.clone() },
                PReq::Derived { id, source } => Request::Derived { id: *id, source: *source },
                PReq::ChildAt { id, ordinal } => Request::ChildAt { id: *id, ordinal: *ordinal },
                PReq::Identify { id, name, range } => Request::Identify { id: *id, name: core::str::from_utf8(pool.get(*name)).unwrap_or(""), range: *range },
                PReq::Skip { id, range } => Request::Skip { id: *id, range: *range },
                PReq::Scan { id, pattern, range } => Request::Scan { id: *id, pattern: pool.get(*pattern), range: *range },
                PReq::Digest { id, algorithm, range } => Request::Digest { id: *id, algorithm: *algorithm, range: *range },
                PReq::Deref { id, node, path, op, load } => Request::Deref {
                    id: *id,
                    node: *node,
                    path: path
                        .iter()
                        .map(|s| match s {
                            PStep::Key(p) => PathStep::Key(core::str::from_utf8(pool.get(*p)).unwrap_or("")),
                            PStep::Index(i) => PathStep::Index(*i),
                            PStep::Up => PathStep::Up,
                        })
                        .collect(),
                    op: *op,
                    load: *load,
                },
            })
            .collect();
        let status = match self.status {
            PStatus::Again => Status::Again,
            PStatus::Wait => Status::Wait,
            PStatus::Done(n) => Status::Done(n),
            PStatus::Failed(code, message) => Status::Failed(StepError { code, message }),
        };
        Output { live: self.state.is_none(), state: self.state.as_ref().map_or(Value::Null, |s| s.build(pool)), ops, requests, status }
    }
}

/// Reads a state list written as `PV::List`: integers and byte strings in order.
pub struct StateReader<'a, 'b> {
    items: &'b [Value<'a>],
    at: usize,
}

impl<'a, 'b> StateReader<'a, 'b> {
    /// `None` unless the value is a list headed by the text `tag`.
    pub fn new(v: &'b Value<'a>, tag: &str) -> Option<Self> {
        let Value::List(items) = v else { return None };
        if items.first()? != &Value::Text(tag) {
            return None;
        }
        Some(StateReader { items, at: 1 })
    }
    fn next(&mut self) -> Option<&'b Value<'a>> {
        let v = self.items.get(self.at)?;
        self.at += 1;
        Some(v)
    }
    pub fn u64(&mut self) -> Option<u64> {
        match self.next()? {
            Value::Int(i) if *i >= 0 && *i <= u64::MAX as i128 => Some(*i as u64),
            _ => None,
        }
    }
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        match self.next()? {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }
    /// What [`Pool::chunks`] wrote.
    pub fn chunks(&mut self) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        for c in self.list()? {
            let Value::Bytes(b) = c else { return None };
            out.extend_from_slice(b);
        }
        Some(out)
    }
    /// The next item as a value (to be decoded by the caller).
    pub fn list_value(&mut self) -> Option<&'b Value<'a>> {
        self.next()
    }
    pub fn list(&mut self) -> Option<&'b [Value<'a>]> {
        match self.next()? {
            Value::List(l) => Some(l),
            _ => None,
        }
    }
}
