//! Planned output: a step output borrows its bytes and text from the plugin, so the plugin first
//! plans owned data (payloads live in a [`Pool`]) and then builds the `Output<'a>` from a pool that is
//! no longer mutated.

use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::msg::{
    ErrorCode, FixedSource, NodeTarget, Op, Output, OverlayKind, Range, Request, Span, Status, StepError,
};

/// Owned payloads of one step.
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
}

/// A value whose bytes live in the pool.
#[derive(Clone, Debug, PartialEq)]
pub enum PV {
    Null,
    Bool(bool),
    Int(i128),
    Big { negative: bool, magnitude: P },
    F64(u64),
    /// Text if the bytes are UTF-8, else `EncodedText`.
    TextOrRaw(P),
    Bytes(P),
    Span(Span),
    List(Vec<PV>),
    Str(&'static str),
}

impl PV {
    pub fn build<'a>(&self, pool: &'a Pool) -> Value<'a> {
        match self {
            PV::Null => Value::Null,
            PV::Bool(b) => Value::Bool(*b),
            PV::Int(n) => Value::Int(*n),
            PV::Big { negative, magnitude } => Value::BigInt { negative: *negative, magnitude: pool.get(*magnitude) },
            PV::F64(b) => Value::Float64(*b),
            PV::TextOrRaw(p) => match core::str::from_utf8(pool.get(*p)) {
                Ok(s) => Value::Text(s),
                Err(_) => Value::EncodedText { encoding: "utf-8", raw: pool.get(*p) },
            },
            PV::Bytes(p) => Value::Bytes(pool.get(*p)),
            PV::Span(s) => Value::Span { source: s.source, offset: s.offset, length: s.length },
            PV::List(v) => Value::List(v.iter().map(|x| x.build(pool)).collect()),
            PV::Str(s) => Value::Text(s),
        }
    }
}

pub enum POp {
    Add { local: u64, parent: NodeTarget, kind: &'static str, span: Option<Span>, value: PV },
    Set { path: Vec<PV>, value: PV },
    Thunk { local: u64, parent: NodeTarget, init_state: PV, span: Span, kind: &'static str },
    Overlay { target: NodeTarget, by: NodeTarget },
    At { local: u64, parent: NodeTarget, ordinal: u64 },
    Open { local: u64 },
    Close { node: NodeTarget, length: u64 },
    Error { code: ErrorCode, message: &'static str },
}

#[derive(Clone, Copy)]
pub enum PStatus {
    Again,
    Wait,
    Done(u64),
    Failed(ErrorCode, &'static str),
}

pub struct Plan {
    /// The state to give the host, or `None` when the plugin keeps it.
    pub state: Option<PV>,
    pub ops: Vec<POp>,
    /// The bytes to ask for next.
    pub request: Option<(u64, Range)>,
    pub status: PStatus,
}

impl Plan {
    pub fn build<'a>(&self, pool: &'a Pool) -> Output<'a> {
        let ops = self
            .ops
            .iter()
            .map(|op| match op {
                POp::Add { local, parent, kind, span, value } => {
                    Op::Add { local: *local, parent: *parent, kind, span: *span, value: value.build(pool) }
                }
                POp::Set { path, value } => {
                    Op::Set { node: NodeTarget::SelfNode, path: path.iter().map(|p| p.build(pool)).collect(), value: value.build(pool) }
                }
                POp::Thunk { local, parent, init_state, span, kind } => Op::Thunk {
                    local: *local,
                    parent: *parent,
                    parser: "json",
                    fixed: FixedSource::Inherit,
                    init_state: init_state.build(pool),
                    span: *span,
                    required: false,
                    kind: Some(kind),
                },
                POp::Overlay { target, by } => {
                    Op::Overlay { kind: OverlayKind::Supersedes, target: *target, by: *by, detail: Value::Null }
                }
                POp::At { local, parent, ordinal } => Op::At { local: *local, parent: *parent, ordinal: *ordinal },
                POp::Open { local } => Op::Open { local: *local },
                POp::Close { node, length } => Op::Close { node: *node, length: *length },
                POp::Error { code, message } => Op::Error { node: NodeTarget::SelfNode, error: StepError { code: *code, message } },
            })
            .collect();
        let requests = self.request.iter().map(|(id, range)| Request::Bytes { id: *id, ranges: alloc::vec![*range] }).collect();
        let status = match self.status {
            PStatus::Again => Status::Again,
            PStatus::Wait => Status::Wait,
            PStatus::Done(n) => Status::Done(n),
            PStatus::Failed(code, message) => Status::Failed(StepError { code, message }),
        };
        Output {
            live: self.state.is_none(),
            state: self.state.as_ref().map_or(Value::Null, |s| s.build(pool)),
            ops,
            requests,
            status,
        }
    }
}
