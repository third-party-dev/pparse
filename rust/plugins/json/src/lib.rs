//! The json parser plugin (M3 stage 1).
//!
//! Tree shape, which `deref` reads (spec/step-contract.md, "Reading trees"):
//!
//! * `object`: a node of kind `"object"` whose children are `"member"` nodes in document order.
//! * `member`: a node whose value is the key (text, `EncodedText` for invalid UTF-8, or a span of the
//!   raw content for a key over 64 KiB) and whose single child is the member's value.
//! * `array`: a node of kind `"array"` whose children are the items.
//! * scalars are nodes of kind `null`, `bool`, `int`, `float` or `string` with the token's span; the
//!   value is the decoded value (`float` holds the bits of the nearest f64, the span has the text).
//! * a repeated key keeps both members; the later one supersedes the earlier with an overlay.
//!
//! Other parsers never link this code: they request a `json` child over a span (with `kind` `object`
//! or `array`) and read the tree with `deref`. A step handles at most `budget.substeps` tokens.
//!
//! One run parses a whole document, nested containers included: the containers it is inside are a
//! stack in the plugin's live state, and each window adds the nodes of its tokens. What was parsed is
//! only in the host's store. The plugin keeps the stack, a partial token, and for each container still
//! open the keys it has seen (as hashes), which it needs to find repeated keys.
//!
//! Init state (what the requester or `thunk` op gives): `null` for a whole document (the node's
//! value is the document's scalar, or its single child is the top-level container), or
//! `["init", mode, shallow]` with mode `"object"`, `"array"` or `"doc"`. With `shallow`, containers
//! inside the first one are not parsed but left as unloaded `thunk` nodes (the plugin lexes through
//! each container once to find its end, and again when the thunk loads).
//!
//! A format that is written in JSON is a profile of a schema bundle, in a file of the format `value`: `{"keys": [[key, ...], ...]}`. A
//! document is in the format if its beginning is an object and has every key of one of the lists: the text of the key, before a quote.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod lexer;
mod pool;
mod state;

use alloc::vec;
use alloc::string::String;
use alloc::vec::Vec;
use lexer::{ErrKind, Lexed, Lexer, Num, Tok, Token, check_number, number_value};
use pool::{POp, PStatus, PV, Plan, Pool};
use pparse_sdk::cbor::Value;
use pparse_sdk::msg::*;
use pparse_sdk::reads::hole;
use pparse_sdk::{Plugin, Probe, Sessions, export_plugin, from_fixed};
use state::{Frame, Key, MemberAt, Phase, Part, Seen, St};

/// Windows start small (a short document or a thunk usually fits) and double up to `WINDOW`.
const WINDOW: u64 = 1 << 16;
const FIRST_WINDOW: u64 = 256;
const BYTES_ID: u64 = 1;
/// How much of a source the probe reads.
const PROBE_WINDOW: u64 = 4096;
/// Containers inside containers. Each level costs plugin memory, and a reader of the tree has to
/// follow them.
const MAX_DEPTH: usize = 10_000;

/// Is every one of the keys there, with a quote where it ends?
fn has(b: &[u8], keys: &[String]) -> bool {
    keys.iter().all(|k| b.windows(k.len() + 1).any(|w| w[k.len()] == b'"' && w.starts_with(k.as_bytes())))
}

/// `{"keys": [[key, ...], ...]}`
fn keys(v: &Value) -> Option<Vec<Vec<String>>> {
    let Value::Map(m) = v else { return None };
    let [(Value::Text("keys"), Value::List(lists))] = m.as_slice() else { return None };
    let text = |k: &Value| if let Value::Text(t) = k { Some(String::from(*t)) } else { None };
    let list = |l: &Value| if let Value::List(a) = l { a.iter().map(text).collect::<Option<Vec<_>>>().filter(|a| !a.is_empty()) } else { None };
    lists.iter().map(list).collect::<Option<Vec<_>>>().filter(|l| !l.is_empty())
}

#[derive(Default)]
pub struct Json {
    /// For a format that is written in JSON: its beginning has all the keys of one of these lists.
    keys: Option<Vec<Vec<String>>>,
    pool: Pool,
    sessions: Sessions<St>,
}

/// Two independent 64-bit hashes of a key (FNV-1a with different offsets and primes). They stand for
/// the key, so the state stays small (a collision needs both to match).
fn hash_key(key: &[u8]) -> (u64, u64) {
    let (mut a, mut b) = (0xcbf29ce484222325u64, 0x9e3779b97f4a7c15u64);
    for &c in key {
        a = (a ^ c as u64).wrapping_mul(0x100000001b3);
        b = (b ^ c as u64).wrapping_mul(0xff51afd7ed558ccd).rotate_left(29);
    }
    (a, b ^ key.len() as u64)
}

/// What a token did to the step.
enum Flow {
    /// Keep going in this step (if the budget allows).
    Next,
    Done(u64),
    Fail(ErrorCode, &'static str),
}

fn bad(msg: &'static str) -> Flow {
    Flow::Fail(ErrorCode::Malformed, msg)
}

fn is_scalar(k: Tok) -> bool {
    matches!(k, Tok::True | Tok::False | Tok::Null | Tok::Num { .. } | Tok::Str { .. })
}

/// One step: the output being planned.
struct Cx<'p> {
    pool: &'p mut Pool,
    ops: Vec<POp>,
    locals: u64,
    span: Span,
}

impl Cx<'_> {
    fn local(&mut self) -> u64 {
        self.locals += 1;
        self.locals - 1
    }

    fn end(&self) -> u64 {
        self.span.offset + self.span.length
    }

    fn range(&self, start: u64, end: u64) -> Span {
        Span { source: self.span.source, offset: start, length: end - start }
    }

    fn add(&mut self, parent: NodeTarget, kind: &'static str, span: Span, value: PV) -> u64 {
        let local = self.local();
        self.ops.push(POp::Add { local, parent, kind, span: Some(span), value });
        local
    }

    fn at(&mut self, parent: NodeTarget, ordinal: u64) -> u64 {
        let local = self.local();
        self.ops.push(POp::At { local, parent, ordinal });
        local
    }

    /// The scalar of a token as (kind, value); the lexer buffer holds its text.
    fn scalar(&mut self, lex: &mut Lexer, t: Token) -> (&'static str, PV) {
        match t.kind {
            Tok::True => ("bool", PV::Bool(true)),
            Tok::False => ("bool", PV::Bool(false)),
            Tok::Null => ("null", PV::Null),
            Tok::Num { float } => {
                let text = lex.take_buf();
                debug_assert!(check_number(&text).is_some());
                match number_value(&text, float) {
                    Num::Int(i) => ("int", PV::Int(i)),
                    Num::Big { negative, magnitude } => ("int", PV::Big { negative, magnitude: self.pool.add(magnitude) }),
                    Num::F64(bits) => ("float", PV::F64(bits)),
                }
            }
            Tok::Str { overflow: false } => ("string", PV::TextOrRaw(self.pool.add(lex.take_buf()))),
            Tok::Str { overflow: true } => ("string", PV::Span(self.range(t.start + 1, t.end - 1))),
            _ => unreachable!("not a scalar"),
        }
    }
}

impl St {
    /// The container of a frame as the target of an op. One from an earlier step is named with `at`
    /// ops, from the innermost container this step has already named.
    fn target(&mut self, cx: &mut Cx, frame: usize) -> NodeTarget {
        let step = self.step;
        let mut first = frame;
        while !self.frames[first].own && self.frames[first].named != step {
            if first == 0 {
                break;
            }
            first -= 1;
        }
        let mut target = NodeTarget::SelfNode;
        for f in &mut self.frames[first..=frame] {
            if f.own {
                target = NodeTarget::SelfNode;
                continue;
            }
            if f.named != step {
                let mut ordinal = f.ordinal;
                if f.member.is_some() {
                    f.member_local = cx.at(target, ordinal);
                    target = NodeTarget::Local(f.member_local);
                    ordinal = 0;
                }
                f.local = cx.at(target, ordinal);
                f.named = step;
            }
            target = NodeTarget::Local(f.local);
        }
        target
    }

    /// Add the pending key as a member of the innermost object; its local and place.
    fn add_member(&mut self, cx: &mut Cx, key: Key, end: u64) -> (u64, u64) {
        let top = self.frames.len() - 1;
        let object = self.target(cx, top);
        let f = &mut self.frames[top];
        let ordinal = f.next;
        f.next += 1;
        let span = cx.range(key.start, end);
        let value = match key.text {
            Some(text) => PV::TextOrRaw(cx.pool.add(text)),
            None => PV::Span(cx.range(key.start + 1, key.end - 1)),
        };
        (cx.add(object, "member", span, value), ordinal)
    }

    /// A member of the innermost object has its value: it supersedes an earlier one with its key.
    fn member_done(&mut self, cx: &mut Cx, hash: Option<(u64, u64)>, ordinal: u64, local: u64) {
        let Some(hash) = hash else { return };
        let top = self.frames.len() - 1;
        let new = Seen { ordinal, step: self.step, local };
        let Some(old) = self.frames[top].keys.insert(hash, new) else { return };
        let target = if old.step == self.step {
            old.local
        } else {
            let object = self.target(cx, top);
            cx.at(object, old.ordinal)
        };
        cx.ops.push(POp::Overlay { target: NodeTarget::Local(target), by: NodeTarget::Local(local) });
    }

    /// A scalar inside a container.
    fn scalar(&mut self, cx: &mut Cx, t: Token) {
        let (kind, value) = cx.scalar(&mut self.lex, t);
        let span = cx.range(t.start, t.end);
        match self.key.take() {
            Some(key) => {
                let hash = key.hash;
                let (member, ordinal) = self.add_member(cx, key, t.end);
                cx.add(NodeTarget::Local(member), kind, span, value);
                self.member_done(cx, hash, ordinal, member);
            }
            None => {
                let top = self.frames.len() - 1;
                let array = self.target(cx, top);
                self.frames[top].next += 1;
                cx.add(array, kind, span, value);
            }
        }
        self.phase = Phase::After;
    }

    /// A bracket opens a container inside this node.
    fn open(&mut self, cx: &mut Cx, t: Token) -> Flow {
        let object = t.kind == Tok::LBrace;
        if self.shallow && !self.frames.is_empty() {
            self.phase = Phase::Skip;
            self.skip_from = t.start;
            self.skip_object = object;
            self.skip_depth = 1;
            return Flow::Next;
        }
        if self.frames.len() >= MAX_DEPTH {
            return Flow::Fail(ErrorCode::Limit, "containers nested too deeply");
        }
        let mut frame = Frame::new(object, t.start);
        frame.named = self.step;
        frame.made = self.step;
        let kind = if object { "object" } else { "array" };
        let end = cx.end();
        let mut parent = NodeTarget::SelfNode;
        if let Some(key) = self.key.take() {
            let (start, hash) = (key.start, key.hash);
            let (member, ordinal) = self.add_member(cx, key, end);
            frame.ordinal = ordinal;
            frame.member = Some(MemberAt { start, hash });
            frame.member_local = member;
            parent = NodeTarget::Local(member);
        } else if let Some(top) = self.frames.len().checked_sub(1) {
            parent = self.target(cx, top);
            frame.ordinal = self.frames[top].next;
            self.frames[top].next += 1;
        }
        frame.op = cx.ops.len();
        let span = cx.range(t.start, end);
        frame.local = cx.add(parent, kind, span, PV::Null);
        self.frames.push(frame);
        self.phase = Phase::First;
        Flow::Next
    }

    /// A bracket closes the innermost container.
    fn close(&mut self, cx: &mut Cx, end: u64) -> Flow {
        let top = self.frames.len() - 1;
        if self.frames[top].own {
            return Flow::Done(end - cx.span.offset);
        }
        // Naming it now also names its member, which the key table of the parent wants.
        self.target(cx, top);
        let Some(f) = self.frames.pop() else { return Flow::Next };
        if f.made == self.step {
            // Added in this output: its `add` can say where it ends.
            for (op, start) in [(f.op, f.start)].into_iter().chain(f.member.map(|m| (f.op - 1, m.start))) {
                if let POp::Add { span: Some(s), .. } = &mut cx.ops[op] {
                    s.length = end - start;
                }
            }
        } else {
            cx.ops.push(POp::Close { node: NodeTarget::Local(f.local), length: end - f.start });
            if let Some(m) = f.member {
                cx.ops.push(POp::Close { node: NodeTarget::Local(f.member_local), length: end - m.start });
            }
        }
        if let Some(m) = f.member {
            self.member_done(cx, m.hash, f.ordinal, f.member_local);
        }
        self.value_ended(end);
        Flow::Next
    }

    fn value_ended(&mut self, end: u64) {
        if self.frames.is_empty() {
            self.phase = Phase::Tail;
            self.value_end = end;
        } else {
            self.phase = Phase::After;
        }
    }

    /// Shallow mode: a token of a container that is not parsed.
    fn skip(&mut self, cx: &mut Cx, t: Token) {
        match t.kind {
            Tok::LBrace | Tok::LBracket => self.skip_depth += 1,
            Tok::RBrace | Tok::RBracket => self.skip_depth -= 1,
            _ => {}
        }
        if self.skip_depth > 0 {
            return;
        }
        // It ended: leave it as an unloaded node.
        let member = self.key.take().map(|key| {
            let hash = key.hash;
            let (local, ordinal) = self.add_member(cx, key, t.end);
            (hash, ordinal, local)
        });
        let parent = match member {
            Some((_, _, local)) => NodeTarget::Local(local),
            None => {
                let top = self.frames.len() - 1;
                self.frames[top].next += 1;
                self.target(cx, top)
            }
        };
        let kind = if self.skip_object { "object" } else { "array" };
        let init_state = PV::List(vec![PV::Str("init"), PV::Str(kind), PV::Bool(true)]);
        let span = cx.range(self.skip_from, t.end);
        let local = cx.local();
        cx.ops.push(POp::Thunk { local, parent, init_state, span, kind });
        if let Some((hash, ordinal, local)) = member {
            self.member_done(cx, hash, ordinal, local);
        }
        self.phase = Phase::After;
    }

    fn token(&mut self, cx: &mut Cx, t: Token) -> Flow {
        let object = self.frames.last().is_some_and(|f| f.object);
        match (self.phase, t.kind) {
            (Phase::Skip, _) => {
                self.skip(cx, t);
                Flow::Next
            }
            (Phase::Start, k) => match (self.role, k) {
                (Part::Doc, Tok::LBrace | Tok::LBracket) => self.open(cx, t),
                (Part::Doc, k) if is_scalar(k) => {
                    let (_, value) = cx.scalar(&mut self.lex, t);
                    cx.ops.push(POp::Set { path: Vec::new(), value });
                    self.value_ended(t.end);
                    Flow::Next
                }
                (Part::Doc, _) => bad("expected a JSON value"),
                (Part::Object, Tok::LBrace) | (Part::Array, Tok::LBracket) => {
                    self.frames.push(Frame { own: true, ..Frame::new(self.role == Part::Object, t.start) });
                    self.phase = Phase::First;
                    Flow::Next
                }
                (Part::Object, _) => bad("expected '{'"),
                (Part::Array, _) => bad("expected '['"),
            },
            (Phase::Tail, _) => {
                cx.ops.push(POp::Error { code: ErrorCode::Malformed, message: "data after the JSON value" });
                Flow::Done(self.value_end - cx.span.offset)
            }
            (Phase::First | Phase::After, Tok::RBrace) if object => self.close(cx, t.end),
            (Phase::First | Phase::After, Tok::RBracket) if !object => self.close(cx, t.end),
            (Phase::After, Tok::Comma) => {
                self.phase = Phase::Next;
                Flow::Next
            }
            (Phase::After, _) => bad(if object { "expected ',' or '}'" } else { "expected ',' or ']'" }),
            (Phase::First | Phase::Next, Tok::Str { overflow }) if object => {
                // A key over 64 KiB is never compared: it keeps its own member.
                let text = (!overflow).then(|| self.lex.take_buf());
                let hash = text.as_deref().map(hash_key);
                self.key = Some(Key { start: t.start, end: t.end, text, hash });
                self.phase = Phase::Colon;
                Flow::Next
            }
            (Phase::First | Phase::Next, _) if object => bad("expected an object key"),
            (Phase::Colon, Tok::Colon) => {
                self.phase = Phase::Value;
                Flow::Next
            }
            (Phase::Colon, _) => bad("expected ':'"),
            (_, Tok::LBrace | Tok::LBracket) => self.open(cx, t),
            (_, k) if is_scalar(k) => {
                self.scalar(cx, t);
                Flow::Next
            }
            (Phase::Value, _) => bad("expected a member value"),
            _ => bad("expected an array item"),
        }
    }

    /// Read the window of this step, then ask for the next one.
    fn run(&mut self, cx: &mut Cx, input: &Input) -> (PStatus, Option<(u64, Range)>) {
        let fail = |code, message| (PStatus::Failed(code, message), None);
        let end = cx.end();
        if input.replies.iter().any(|r| matches!(r.result, ReplyResult::Error(_))) {
            return fail(ErrorCode::Truncated, "the source ends inside the node");
        }
        let mut tokens = input.budget.substeps.max(1);
        if let Some(w) = input.windows.iter().find(|w| w.request == BYTES_ID && w.range.offset == self.lex.pos) {
            let at_end = w.range.offset + w.range.length >= end && w.data.len() as u64 == w.range.length;
            let mut data = w.data;
            loop {
                // Containers this step has open cost ops too: to name them, and to open or close them.
                let ops = cx.ops.len() + 4 * self.frames.len() + 8;
                if tokens == 0 || (ops as u64 > input.budget.ops && !cx.ops.is_empty()) {
                    return (PStatus::Again, None);
                }
                // A number or literal that runs to the end of a container's node is not finished: the
                // node is cut inside a container and the token may continue (prefix stability). Only a
                // document that is a bare scalar can end on one.
                let (n, lexed) = self.lex.feed(data, at_end && self.role == Part::Doc && self.frames.is_empty());
                data = &data[n..];
                match lexed {
                    Lexed::Token(t) => {
                        tokens -= 1;
                        match self.token(cx, t) {
                            Flow::Next => {}
                            Flow::Done(n) => return (PStatus::Done(n), None),
                            Flow::Fail(code, message) => return fail(code, message),
                        }
                    }
                    Lexed::More => break,
                    Lexed::Error(..) if self.phase == Phase::Tail => {
                        cx.ops.push(POp::Error { code: ErrorCode::Malformed, message: "data after the JSON value" });
                        return (PStatus::Done(self.value_end - cx.span.offset), None);
                    }
                    Lexed::Error(ErrKind::Malformed, m) => return fail(ErrorCode::Malformed, m),
                    Lexed::Error(ErrKind::Limit, m) => return fail(ErrorCode::Limit, m),
                }
            }
            if hole(input, w) {
                return fail(ErrorCode::Truncated, "bytes inside a value are not there");
            }
            self.window = (self.window * 2).min(WINDOW);
        }
        // The window is used up. At the end of the node there is nothing more to read.
        let pos = self.lex.pos;
        if pos >= end {
            if self.phase == Phase::Tail {
                return (PStatus::Done(cx.span.length), None);
            }
            return fail(ErrorCode::Truncated, "the node ends inside a value");
        }
        // Only ask for what the source has, so a growing source delivers what exists and the rest
        // waits; past the known end the request waits for more.
        let mut length = self.window.min(end - pos);
        let known = input.ends.iter().find(|e| e.source == cx.span.source).and_then(|e| match e.end {
            EndState::Final(n) | EndState::Pending(n) => Some(n),
            EndState::Unknown => None,
        });
        if let Some(n) = known {
            length = if n > pos { length.min(n - pos) } else { 1 };
        }
        (PStatus::Wait, Some((BYTES_ID, Range { source: cx.span.source, offset: pos, length })))
    }

    /// Say which nodes added in this output get more children (or, when the node fails, never got
    /// them all).
    fn open_ops(&mut self, cx: &mut Cx, failed: bool) {
        let step = self.step;
        for f in self.frames.iter().filter(|f| !f.own && f.made == step) {
            if f.member.is_some() {
                cx.ops.push(POp::Open { local: f.member_local });
            }
            cx.ops.push(POp::Open { local: f.local });
        }
        if let Some(key) = self.key.take_if(|_| failed) {
            // A key whose value is not there is still a key.
            let end = cx.end();
            let (local, _) = self.add_member(cx, key, end);
            cx.ops.push(POp::Open { local });
        }
    }
}

impl Plugin for Json {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "json",
            version: "0.3.1",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".json"],
                magic: vec![(0, b"{"), (0, b"[")],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: None,
                // IANA has registered it.
                mime: Some("application/json"),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+json"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Json::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.keys = match value {
            Value::Null => None,
            _ => Some(from_fixed(value, |v| keys(v)).ok_or(StepError { code: ErrorCode::Unsupported, message: "the fixed state is a map with lists of keys" })?),
        };
        Ok(())
    }

    /// Does the beginning parse?
    fn probe(&mut self, name: &str, input: &Input) -> Probe {
        self.pool.clear();
        let span = input.span;
        if span.length == 0 {
            return Probe::Unknown;
        }
        if input.windows.is_empty() {
            return Probe::Read(vec![(BYTES_ID, Range { source: span.source, offset: span.offset, length: PROBE_WINDOW.min(span.length) })]);
        }
        if let Some(keys) = &self.keys {
            let b = input.windows[0].data;
            let object = b.iter().find(|c| !matches!(c, b' ' | b'\t' | b'\r' | b'\n')) == Some(&b'{');
            return Probe::Is(object && keys.iter().any(|k| has(b, k)));
        }
        let Some(mut st) = St::decode(&Value::Null, span) else { return Probe::Unknown };
        let mut cx = Cx { pool: &mut self.pool, ops: Vec::new(), locals: 0, span };
        let (status, _) = st.run(&mut cx, input);
        let named = name.len() >= 5 && name.as_bytes()[name.len() - 5..].eq_ignore_ascii_case(b".json");
        match status {
            // A value with something after it, such as one JSON document per line.
            PStatus::Done(_) if cx.ops.iter().any(|op| matches!(op, POp::Error { .. })) => Probe::Unknown,
            PStatus::Failed(ErrorCode::Malformed, _) if !named => Probe::Is(false),
            PStatus::Failed(..) => Probe::Unknown,
            _ => Probe::Is(true),
        }
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.pool.clear();
        let st = if input.live { self.sessions.take(input) } else { St::decode(&input.state, input.span) };
        let Some(mut st) = st else {
            return Output {
                live: false,
                state: Value::Null,
                ops: vec![],
                requests: vec![],
                status: Status::Failed(StepError { code: ErrorCode::Internal, message: "unknown state" }),
            };
        };
        let plan = if input.save {
            Plan { state: Some(st.encode(&mut self.pool)), ops: vec![], request: None, status: PStatus::Again }
        } else {
            st.step += 1;
            let mut cx = Cx { pool: &mut self.pool, ops: Vec::new(), locals: 0, span: input.span };
            let (status, request) = st.run(&mut cx, input);
            st.open_ops(&mut cx, matches!(status, PStatus::Failed(..)));
            let ops = cx.ops;
            let ends = matches!(status, PStatus::Done(_) | PStatus::Failed(..));
            if !ends {
                self.sessions.put(input, st);
            }
            Plan { state: ends.then_some(PV::Null), ops, request, status }
        };
        let this: &'a Json = self;
        plan.build(&this.pool)
    }
}

export_plugin!(pparse_plugin_v1_json, Json);
