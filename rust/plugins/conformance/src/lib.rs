//! The conformance parser, Rust SDK version (the Python RPC version is
//! `thirdparty.pparse.examples.conformance`; the two must produce identical Output bytes).
//! See that module's docstring for the record format and what each record kind exercises.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::msg::*;
use pparse_sdk::{Plugin, export_plugin};

const MAGIC: &[u8] = b"LREC";
const NAMES: [&str; 11] = ["text", "crc", "skip", "scan", "value", "derived", "child", "a", "b", "objchild", "answer"];
const KEYS: [&str; 10] = ["k0", "k1", "k2", "k3", "k4", "k5", "k6", "k7", "k8", "k9"];

pub struct Conformance {
    /// Node kind names with the fixed-state prefix applied, in `NAMES` order.
    kinds: Vec<String>,
}

fn text(s: &'static str) -> Value<'static> {
    Value::Text(s)
}

fn int(n: u64) -> Value<'static> {
    Value::Int(n as i128)
}

fn list<'a>(v: Vec<Value<'a>>) -> Value<'a> {
    Value::List(v)
}

/// `["name", n...]` state values.
fn st(name: &'static str, rest: &[u64]) -> Value<'static> {
    let mut v = vec![text(name)];
    v.extend(rest.iter().map(|n| int(*n)));
    list(v)
}

fn await_state(pos: u64, rend: u64, n: u64, c: &'static str) -> Value<'static> {
    list(vec![text("await"), int(pos), int(rend), int(n), text(c)])
}

fn failed<'a>(state: &Value<'a>, code: ErrorCode, message: &'static str) -> Output<'a> {
    Output { live: false, state: state.clone(), ops: vec![], requests: vec![], status: Status::Failed(StepError { code, message }) }
}

fn out<'a>(state: Value<'a>, ops: Vec<Op<'a>>, requests: Vec<Request<'a>>, status: Status<'a>) -> Output<'a> {
    Output { live: false, state, ops, requests, status }
}

fn as_u64(v: &Value) -> u64 {
    match v {
        Value::Int(i) => *i as u64,
        _ => 0,
    }
}

impl Conformance {
    fn set_prefix(&mut self, prefix: &str) {
        self.kinds = NAMES.iter().map(|n| alloc::format!("{prefix}{n}")).collect();
    }

    fn kind(&self, name: &str) -> &str {
        let i = NAMES.iter().position(|n| *n == name).unwrap();
        &self.kinds[i]
    }
}

impl Plugin for Conformance {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "conformance",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".lrec"],
                magic: vec![(0, MAGIC)],
                rank: Rank::Magic,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: None,
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec![],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        let mut c = Conformance { kinds: Vec::new() };
        c.set_prefix("");
        c
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        if let Value::Text(p) = value {
            self.set_prefix(p);
        }
        Ok(())
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        let this: &'a Conformance = self;
        this.run(input)
    }
}

impl Conformance {
    fn run<'a>(&'a self, input: &'a Input<'a>) -> Output<'a> {
        let state = &input.state;
        let span = input.span;
        let (src, end) = (span.source, span.offset + span.length);
        let bytes_req = |off: u64, n: u64| Request::Bytes { id: 1, ranges: vec![Range { source: src, offset: off, length: n }] };
        let wait = |st: Value<'a>, req: Request<'a>| out(st, vec![], vec![req], Status::Wait);
        let again = |st: Value<'a>, ops: Vec<Op<'a>>| out(st, ops, vec![], Status::Again);

        let items = match state {
            Value::Null => {
                if span.length < 4 {
                    return failed(state, ErrorCode::Truncated, "no magic");
                }
                return again(list(vec![text("magic")]), vec![]);
            }
            Value::List(items) => items,
            _ => return failed(state, ErrorCode::Internal, "unknown state"),
        };
        let name = match items.first() {
            Some(Value::Text(n)) => *n,
            _ => return failed(state, ErrorCode::Internal, "unknown state"),
        };
        match name {
            "records" => again(st("head", &[span.offset, 0]), vec![]),
            "magic" => {
                if input.windows.is_empty() {
                    return wait(state.clone(), bytes_req(span.offset, 4));
                }
                if input.windows.first().map(|w| w.data) != Some(MAGIC) {
                    return failed(state, ErrorCode::Malformed, "bad magic");
                }
                again(st("head", &[span.offset + 4, 0]), vec![])
            }
            "head" => {
                let (pos, n) = (as_u64(&items[1]), as_u64(&items[2]));
                if pos >= end {
                    return out(state.clone(), vec![], vec![], Status::Done(pos - span.offset));
                }
                if end - pos < 2 {
                    return failed(state, ErrorCode::Truncated, "record header");
                }
                again(st("rec", &[pos, n]), vec![])
            }
            "rec" => {
                let (pos, n) = (as_u64(&items[1]), as_u64(&items[2]));
                if input.windows.is_empty() {
                    return wait(state.clone(), bytes_req(pos, 2));
                }
                let Some(w) = input.windows.first().filter(|w| w.data.len() == 2) else {
                    return failed(state, ErrorCode::Internal, "missing header window");
                };
                let (ln, k) = (w.data[0] as u64, w.data[1]);
                if ln == 0 {
                    return failed(state, ErrorCode::Malformed, "empty record");
                }
                let rend = pos + 1 + ln;
                if rend > end {
                    return failed(state, ErrorCode::Truncated, "record exceeds node");
                }
                let body = Span { source: src, offset: pos + 2, length: ln - 1 };
                let nxt = st("head", &[rend, n + 1]);
                let local = 4 * n;
                let self_ = NodeTarget::SelfNode;
                match k {
                    // A wait never changes the state: move to the state that asks, then ask.
                    b'T' => again(st("body", &[pos, rend, n]), vec![]),
                    b'D' => again(await_state(pos, rend, n, "D"), vec![]),
                    b'S' => again(await_state(pos, rend, n, "S"), vec![]),
                    b'F' => again(await_state(pos, rend, n, "F"), vec![]),
                    b'V' => again(await_state(pos, rend, n, "V"), vec![]),
                    b'X' => again(await_state(pos, rend, n, "X"), vec![]),
                    b'C' => again(await_state(pos, rend, n, "C"), vec![]),
                    b'J' => again(await_state(pos, rend, n, "J"), vec![]),
                    b'Q' => again(await_state(pos, rend, n, "Q"), vec![]),
                    b'M' => again(
                        nxt,
                        vec![
                            Op::Add { local, parent: self_, kind: "member", span: None, value: text(KEYS[(n % 10) as usize]) },
                            Op::Add { local: local + 1, parent: NodeTarget::Local(local), kind: self.kind("text"), span: None, value: int(n) },
                        ],
                    ),
                    b'P' => again(
                        nxt,
                        vec![Op::Thunk {
                            local,
                            parent: self_,
                            parser: "conformance",
                            fixed: FixedSource::Value(int(body.length)),
                            init_state: list(vec![text("records")]),
                            span: body,
                            required: false,
                            kind: None,
                        }],
                    ),
                    b'O' => again(
                        nxt,
                        vec![
                            Op::Add { local, parent: self_, kind: self.kind("a"), span: None, value: int(n) },
                            Op::Add { local: local + 1, parent: self_, kind: self.kind("b"), span: None, value: int(n) },
                            Op::Overlay {
                                kind: OverlayKind::Supersedes,
                                target: NodeTarget::Local(local),
                                by: NodeTarget::Local(local + 1),
                                detail: Value::Null,
                            },
                        ],
                    ),
                    b'U' => again(nxt, vec![Op::Set { node: self_, path: vec![text("count")], value: int(n) }]),
                    b'E' => again(
                        nxt,
                        vec![Op::Error { node: self_, error: StepError { code: ErrorCode::Malformed, message: "record E" } }],
                    ),
                    _ => again(
                        nxt,
                        vec![Op::Error {
                            node: self_,
                            error: StepError { code: ErrorCode::Unsupported, message: "unknown record kind" },
                        }],
                    ),
                }
            }
            "body" => {
                let (pos, rend, n) = (as_u64(&items[1]), as_u64(&items[2]), as_u64(&items[3]));
                let body = Span { source: src, offset: pos + 2, length: rend - pos - 2 };
                let Some(w) = input.windows.first() else {
                    return wait(state.clone(), bytes_req(body.offset, body.length));
                };
                let op = Op::Add {
                    local: 4 * n,
                    parent: NodeTarget::SelfNode,
                    kind: self.kind("text"),
                    span: Some(body),
                    value: Value::Bytes(w.data),
                };
                again(st("head", &[rend, n + 1]), vec![op])
            }
            "await" => {
                let (pos, rend, n) = (as_u64(&items[1]), as_u64(&items[2]), as_u64(&items[3]));
                let c = match &items[4] {
                    Value::Text(c) => *c,
                    _ => return failed(state, ErrorCode::Internal, "unknown state"),
                };
                let nxt = st("head", &[rend, n + 1]);
                let body = Span { source: src, offset: pos + 2, length: rend - pos - 2 };
                let body_range = Range { source: src, offset: body.offset, length: body.length };
                let Some(reply) = input.replies.first() else {
                    let req = match c {
                        "D" => Request::Digest { id: 1, algorithm: Algorithm::Crc32, range: body_range },
                        "S" => Request::Skip { id: 1, range: Range { source: src, offset: rend, length: 4 } },
                        "F" => Request::Scan { id: 1, pattern: b"\x00", range: body_range },
                        "V" => Request::NodeValue { id: 1, node: input.node },
                        "X" => Request::Derive { id: 1, codec: "slice", params: int(body.length), inputs: vec![body] },
                        "C" => Request::Child {
                            id: 1,
                            parser: "conformance",
                            fixed: FixedSource::Inherit,
                            init_state: list(vec![text("records")]),
                            span: body,
                            required: true,
                            want_value: true,
                            kind: None,
                        },
                        "J" => Request::Child {
                            id: 1,
                            parser: "conformance",
                            fixed: FixedSource::Inherit,
                            init_state: list(vec![text("records")]),
                            span: body,
                            required: true,
                            want_value: true,
                            kind: Some("object"),
                        },
                        "Q" => Request::Deref {
                            id: 1,
                            node: input.node,
                            path: vec![PathStep::Key(KEYS[(body.length % 10) as usize])],
                            op: DerefOp::Value,
                            load: false,
                        },
                        _ => return failed(state, ErrorCode::Internal, "unknown state"),
                    };
                    return wait(state.clone(), req);
                };
                if let ReplyResult::Error(e) = &reply.result {
                    return again(nxt, vec![Op::Error { node: NodeTarget::SelfNode, error: e.clone() }]);
                }
                let (name, span, value) = match (c, &reply.result) {
                    ("D", ReplyResult::Digest(d)) => ("crc", Some(body), Value::Bytes(d)),
                    ("S", ReplyResult::Skipped(a)) => ("skip", None, int(*a)),
                    ("F", ReplyResult::Scan(o)) => ("scan", Some(body), o.map_or(Value::Null, int)),
                    ("V", ReplyResult::Value(v)) => ("value", None, v.clone()),
                    ("X", ReplyResult::Source(s)) => ("derived", Some(body), int(*s)),
                    ("Q", ReplyResult::Deref(d)) => {
                        let v = match d {
                            DerefResult::Item(DerefItem::Scalar(v)) => v.clone(),
                            DerefResult::Item(DerefItem::Object { len, complete, value, .. }) => {
                                list(vec![text("object"), int(*len), Value::Bool(*complete), value.clone()])
                            }
                            DerefResult::Item(DerefItem::Array { len, complete, value, .. }) => {
                                list(vec![text("array"), int(*len), Value::Bool(*complete), value.clone()])
                            }
                            DerefResult::Item(DerefItem::Unloaded { .. }) => text("unloaded"),
                            _ => text("missing"),
                        };
                        ("answer", None, v)
                    }
                    ("J", ReplyResult::Child { node, value, .. }) => (
                        "objchild",
                        Some(body),
                        list(vec![Value::NodeRef { id: node.id, generation: node.generation }, value.clone().unwrap_or(Value::Null)]),
                    ),
                    ("C", ReplyResult::Child { node, value, .. }) => (
                        "child",
                        Some(body),
                        list(vec![Value::NodeRef { id: node.id, generation: node.generation }, value.clone().unwrap_or(Value::Null)]),
                    ),
                    _ => return failed(state, ErrorCode::Internal, "unexpected reply"),
                };
                let add = Op::Add { local: 4 * n, parent: NodeTarget::SelfNode, kind: self.kind(name), span, value };
                again(nxt, vec![add])
            }
            _ => failed(state, ErrorCode::Internal, "unknown state"),
        }
    }
}

export_plugin!(pparse_plugin_v1_conformance, Conformance);
