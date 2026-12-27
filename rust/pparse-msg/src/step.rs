//! Input, Output, requests, replies, operations (cddl/step.cddl).

use crate::codec::*;
use crate::hunt::*;
use crate::{Error, Result};
use alloc::vec::Vec;
use pparse_cbor::{Decoder, Limits, Value};

const ERROR_CODES: [&str; 6] = ["unsupported", "malformed", "truncated", "limit", "scope", "internal"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    Unsupported,
    Malformed,
    Truncated,
    Limit,
    Scope,
    Internal,
}

impl ErrorCode {
    pub fn name(self) -> &'static str {
        ERROR_CODES[self as usize]
    }
    pub fn from_name(s: &str) -> Option<Self> {
        ERROR_CODES.iter().position(|n| *n == s).map(Self::from_index)
    }
    fn from_index(i: usize) -> Self {
        [Self::Unsupported, Self::Malformed, Self::Truncated, Self::Limit, Self::Scope, Self::Internal][i]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepError<'a> {
    pub code: ErrorCode,
    pub message: &'a str,
}

fn dec_error<'a>(d: &mut Decoder<'a>) -> Result<StepError<'a>> {
    arr(d, 2)?;
    Ok(StepError { code: ErrorCode::from_index(choice(d, &ERROR_CODES)?), message: d.text()? })
}

fn enc_error(out: &mut Vec<u8>, e: &StepError) {
    w_arr(out, 2);
    w_text(out, e.code.name());
    w_text(out, e.message);
}

// ---------- Input ----------

#[derive(Clone, Debug, PartialEq)]
pub enum Fixed<'a> {
    Full { digest: &'a [u8], value: Value<'a> },
    Digest(&'a [u8]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndState {
    Unknown,
    Pending(u64),
    Final(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceEnd {
    pub source: u64,
    pub end: EndState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub substeps: u64,
    pub ops: u64,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window<'a> {
    pub request: u64,
    pub range: Range,
    pub data: &'a [u8],
}

#[derive(Clone, Debug, PartialEq)]
pub enum ReplyResult<'a> {
    /// `value` is null unless the request asked for it; `consumed` is the length the child's done reported.
    Child { node: NodeRef, value: Option<Value<'a>>, consumed: u64 },
    Value(Value<'a>),
    Source(u64),
    /// A derived source decoded to its end: output length, the input bytes the codec used (`None` if
    /// it did not finish), and the error that stopped it (`None` for a clean end).
    Derived { length: u64, consumed: Option<u64>, error: Option<StepError<'a>> },
    Skipped(u64),
    Scan(Option<u64>),
    Digest(&'a [u8]),
    Deref(DerefResult<'a>),
    /// Tags that were found, and where to go on (spec/hunting.md).
    Sweep { hits: Vec<SweepHit<'a>>, next: Option<u64> },
    Judge(Vec<Verdict<'a>>),
    /// `left`: items that are behind a limit of the hunt.
    Contents { items: Vec<ContentItem<'a>>, next: Option<u64>, left: u64 },
    /// 1,024 bytes for each block: how often each byte value is in it, as u32 little-endian.
    Stats { counts: &'a [u8], next: Option<u64> },
    Error(StepError<'a>),
}

/// One step of a deref path: an object key, an array index or the parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathStep<'a> {
    Key(&'a str),
    Index(u64),
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DerefOp {
    Value,
    /// As `Value`, of what was parsed from the node: a leaf such as an archive's entry leads there.
    Content,
    Len,
    Keys { from: u64, count: u64 },
    Values { from: u64, count: u64 },
}

/// What a path reaches, for `value` and for each item of a list.
#[derive(Clone, Debug, PartialEq)]
pub enum DerefItem<'a> {
    Scalar(Value<'a>),
    /// `value` is the container node's own value: what its parser says about it, usually null.
    Array { len: u64, node: NodeRef, complete: bool, value: Value<'a> },
    Object { len: u64, node: NodeRef, complete: bool, value: Value<'a> },
    Unloaded { node: NodeRef, kind: &'a str },
}

#[derive(Clone, Debug, PartialEq)]
pub enum DerefResult<'a> {
    Item(DerefItem<'a>),
    Len { len: u64, complete: bool },
    List(Vec<DerefItem<'a>>),
    Missing,
}

impl<'a> DerefResult<'a> {
    pub fn decode(buf: &'a [u8], limits: &Limits) -> Result<Self> {
        let mut d = Decoder::new(buf, *limits)?;
        let v = dec_deref_result(&mut d)?;
        d.finish()?;
        Ok(v)
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        enc_deref_result(out, self)
    }

    /// Every node reference the result holds, including those inside scalar leaves.
    pub fn refs(&self, out: &mut Vec<NodeRef>) {
        fn in_value(v: &Value, out: &mut Vec<NodeRef>) {
            match v {
                Value::NodeRef { id, generation } => out.push(NodeRef { id: *id, generation: *generation }),
                Value::List(items) => items.iter().for_each(|i| in_value(i, out)),
                Value::Map(pairs) => pairs.iter().for_each(|(k, x)| {
                    in_value(k, out);
                    in_value(x, out);
                }),
                _ => {}
            }
        }
        let item = |i: &DerefItem, out: &mut Vec<NodeRef>| match i {
            DerefItem::Scalar(v) => in_value(v, out),
            DerefItem::Array { node, value, .. } | DerefItem::Object { node, value, .. } => {
                out.push(*node);
                in_value(value, out);
            }
            DerefItem::Unloaded { node, .. } => out.push(*node),
        };
        match self {
            DerefResult::Item(i) => item(i, out),
            DerefResult::List(items) => items.iter().for_each(|i| item(i, out)),
            _ => {}
        }
    }
}

fn dec_deref_item<'a>(d: &mut Decoder<'a>) -> Result<DerefItem<'a>> {
    let (name, n) = variant(d)?;
    match name {
        "scalar" => {
            want(1, n)?;
            Ok(DerefItem::Scalar(value(d)?))
        }
        "array" | "object" => {
            want(4, n)?;
            let (len, node, complete, value) = (u64_(d)?, noderef(d)?, bool_(d)?, value(d)?);
            Ok(if name == "array" {
                DerefItem::Array { len, node, complete, value }
            } else {
                DerefItem::Object { len, node, complete, value }
            })
        }
        "unloaded" => {
            want(2, n)?;
            Ok(DerefItem::Unloaded { node: noderef(d)?, kind: d.text()? })
        }
        _ => Err(Error::Variant),
    }
}

fn enc_deref_item(out: &mut Vec<u8>, i: &DerefItem) {
    match i {
        DerefItem::Scalar(v) => {
            w_variant(out, "scalar", 1);
            w_value(out, v);
        }
        DerefItem::Array { len, node, complete, value } | DerefItem::Object { len, node, complete, value } => {
            w_variant(out, if matches!(i, DerefItem::Array { .. }) { "array" } else { "object" }, 4);
            w_u64(out, *len);
            w_noderef(out, node);
            w_bool(out, *complete);
            w_value(out, value);
        }
        DerefItem::Unloaded { node, kind } => {
            w_variant(out, "unloaded", 2);
            w_noderef(out, node);
            w_text(out, kind);
        }
    }
}

fn dec_deref_result<'a>(d: &mut Decoder<'a>) -> Result<DerefResult<'a>> {
    let (name, n) = variant(d)?;
    match name {
        "len" => {
            want(2, n)?;
            Ok(DerefResult::Len { len: u64_(d)?, complete: bool_(d)? })
        }
        "list" => {
            want(1, n)?;
            Ok(DerefResult::List(list(d, dec_deref_item)?))
        }
        "missing" => want(0, n).map(|_| DerefResult::Missing),
        _ => {
            // An item: re-dispatch by name. The variant head is already consumed, so decode here.
            match name {
                "scalar" => {
                    want(1, n)?;
                    Ok(DerefResult::Item(DerefItem::Scalar(value(d)?)))
                }
                "array" | "object" => {
                    want(4, n)?;
                    let (len, node, complete, value) = (u64_(d)?, noderef(d)?, bool_(d)?, value(d)?);
                    Ok(DerefResult::Item(if name == "array" {
                        DerefItem::Array { len, node, complete, value }
                    } else {
                        DerefItem::Object { len, node, complete, value }
                    }))
                }
                "unloaded" => {
                    want(2, n)?;
                    Ok(DerefResult::Item(DerefItem::Unloaded { node: noderef(d)?, kind: d.text()? }))
                }
                _ => Err(Error::Variant),
            }
        }
    }
}

fn enc_deref_result(out: &mut Vec<u8>, r: &DerefResult) {
    match r {
        DerefResult::Item(i) => enc_deref_item(out, i),
        DerefResult::Len { len, complete } => {
            w_variant(out, "len", 2);
            w_u64(out, *len);
            w_bool(out, *complete);
        }
        DerefResult::List(items) => {
            w_variant(out, "list", 1);
            w_list(out, items, enc_deref_item);
        }
        DerefResult::Missing => w_variant(out, "missing", 0),
    }
}

fn dec_path_step<'a>(d: &mut Decoder<'a>) -> Result<PathStep<'a>> {
    match d.peek().map(|b| b >> 5) {
        Some(3) => Ok(PathStep::Key(d.text()?)),
        Some(0) => Ok(PathStep::Index(u64_(d)?)),
        _ if null(d)? => Ok(PathStep::Up),
        _ => Err(Error::Type),
    }
}

fn dec_deref_op(d: &mut Decoder) -> Result<DerefOp> {
    if d.peek().map(|b| b >> 5) == Some(3) {
        return match d.text()? {
            "value" => Ok(DerefOp::Value),
            "content" => Ok(DerefOp::Content),
            "len" => Ok(DerefOp::Len),
            _ => Err(Error::Variant),
        };
    }
    let (name, n) = variant(d)?;
    want(2, n)?;
    let (from, count) = (u64_(d)?, u64_(d)?);
    match name {
        "keys" => Ok(DerefOp::Keys { from, count }),
        "values" => Ok(DerefOp::Values { from, count }),
        _ => Err(Error::Variant),
    }
}

fn enc_deref_op(out: &mut Vec<u8>, op: &DerefOp) {
    match op {
        DerefOp::Value => w_text(out, "value"),
        DerefOp::Content => w_text(out, "content"),
        DerefOp::Len => w_text(out, "len"),
        DerefOp::Keys { from, count } | DerefOp::Values { from, count } => {
            w_variant(out, if matches!(op, DerefOp::Keys { .. }) { "keys" } else { "values" }, 2);
            w_u64(out, *from);
            w_u64(out, *count);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reply<'a> {
    pub id: u64,
    pub result: ReplyResult<'a>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Input<'a> {
    pub node: NodeRef,
    pub span: Span,
    pub fixed: Fixed<'a>,
    /// The state the host holds for the node; null when `live`.
    pub state: Value<'a>,
    /// The context holds the node's state from its last step.
    pub live: bool,
    /// Return the live state in `state` and do nothing else: the node is being parked.
    pub save: bool,
    pub windows: Vec<Window<'a>>,
    pub replies: Vec<Reply<'a>>,
    pub ends: Vec<SourceEnd>,
    pub budget: Budget,
    /// The inputs of a codec after the first, which is `span`. Not written if there are none.
    pub inputs: Vec<Span>,
}

impl<'a> Input<'a> {
    pub fn decode(buf: &'a [u8], limits: &Limits) -> Result<Self> {
        Self::read::<true>(buf, limits)
    }

    /// For a plugin that does not hunt: the replies of a hunt are errors. Not reading them makes a WASM plugin 3.5 KB smaller.
    pub fn decode_plain(buf: &'a [u8], limits: &Limits) -> Result<Self> {
        Self::read::<false>(buf, limits)
    }

    fn read<const HUNT: bool>(buf: &'a [u8], limits: &Limits) -> Result<Self> {
        let d = &mut Decoder::new(buf, *limits)?;
        let h = d.head()?;
        if h.major != 5 {
            return Err(Error::Type);
        }
        if !matches!(h.arg, 10 | 11) {
            return Err(Error::Field);
        }
        // Canonical key order: ends, live, node, save, span, fixed, state, budget, inputs, replies, windows.
        key(d, "ends")?;
        let ends = list1(d, dec_end)?;
        key(d, "live")?;
        let live = bool_(d)?;
        key(d, "node")?;
        let node = noderef(d)?;
        key(d, "save")?;
        let save = bool_(d)?;
        key(d, "span")?;
        let span_ = span(d)?;
        key(d, "fixed")?;
        let fixed = dec_fixed(d)?;
        key(d, "state")?;
        let state = value(d)?;
        key(d, "budget")?;
        arr(d, 3)?;
        let budget = Budget { substeps: u64_(d)?, ops: u64_(d)?, bytes: u64_(d)? };
        let mut inputs = Vec::new();
        if h.arg == 11 {
            key(d, "inputs")?;
            inputs = list1(d, span)?;
        }
        key(d, "replies")?;
        let replies = list(d, dec_reply::<HUNT>)?;
        key(d, "windows")?;
        let windows = list(d, dec_window)?;
        d.finish()?;
        Ok(Input { node, span: span_, fixed, state, live, save, windows, replies, ends, budget, inputs })
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        w_map(out, 10 + usize::from(!self.inputs.is_empty()));
        w_key(out, "ends");
        w_list(out, &self.ends, enc_end);
        w_key(out, "live");
        w_bool(out, self.live);
        w_key(out, "node");
        w_noderef(out, &self.node);
        w_key(out, "save");
        w_bool(out, self.save);
        w_key(out, "span");
        w_span(out, &self.span);
        w_key(out, "fixed");
        match &self.fixed {
            Fixed::Full { digest, value } => {
                w_variant(out, "full", 2);
                w_bytes(out, digest);
                w_value(out, value);
            }
            Fixed::Digest(dg) => {
                w_variant(out, "digest", 1);
                w_bytes(out, dg);
            }
        }
        w_key(out, "state");
        w_value(out, &self.state);
        w_key(out, "budget");
        w_arr(out, 3);
        w_u64(out, self.budget.substeps);
        w_u64(out, self.budget.ops);
        w_u64(out, self.budget.bytes);
        if !self.inputs.is_empty() {
            w_key(out, "inputs");
            w_list(out, &self.inputs, w_span);
        }
        w_key(out, "replies");
        w_list(out, &self.replies, enc_reply);
        w_key(out, "windows");
        w_list(out, &self.windows, |o, w| {
            w_arr(o, 3);
            w_u64(o, w.request);
            w_extent(o, &w.range);
            w_bytes(o, w.data);
        });
    }
}

fn dec_end(d: &mut Decoder) -> Result<SourceEnd> {
    arr(d, 2)?;
    let source = u64_(d)?;
    let (name, n) = variant(d)?;
    let end = match name {
        "unknown" => {
            want(0, n)?;
            EndState::Unknown
        }
        "pending" => {
            want(1, n)?;
            EndState::Pending(u64_(d)?)
        }
        "final" => {
            want(1, n)?;
            EndState::Final(u64_(d)?)
        }
        _ => return Err(Error::Variant),
    };
    Ok(SourceEnd { source, end })
}

fn enc_end(out: &mut Vec<u8>, e: &SourceEnd) {
    w_arr(out, 2);
    w_u64(out, e.source);
    match e.end {
        EndState::Unknown => w_variant(out, "unknown", 0),
        EndState::Pending(n) => {
            w_variant(out, "pending", 1);
            w_u64(out, n);
        }
        EndState::Final(n) => {
            w_variant(out, "final", 1);
            w_u64(out, n);
        }
    }
}

fn dec_fixed<'a>(d: &mut Decoder<'a>) -> Result<Fixed<'a>> {
    let (name, n) = variant(d)?;
    match name {
        "full" => {
            want(2, n)?;
            Ok(Fixed::Full { digest: digest(d)?, value: value(d)? })
        }
        "digest" => {
            want(1, n)?;
            Ok(Fixed::Digest(digest(d)?))
        }
        _ => Err(Error::Variant),
    }
}

fn dec_window<'a>(d: &mut Decoder<'a>) -> Result<Window<'a>> {
    arr(d, 3)?;
    Ok(Window { request: u64_(d)?, range: extent(d)?, data: d.bytes()? })
}

fn dec_reply<'a, const HUNT: bool>(d: &mut Decoder<'a>) -> Result<Reply<'a>> {
    arr(d, 2)?;
    let id = u64_(d)?;
    let (name, n) = variant(d)?;
    let result = match name {
        "child" => {
            want(3, n)?;
            let node = noderef(d)?;
            let value = if null(d)? { None } else { Some(value(d)?) };
            ReplyResult::Child { node, value, consumed: u64_(d)? }
        }
        "value" => {
            want(1, n)?;
            ReplyResult::Value(value(d)?)
        }
        "source" => {
            want(1, n)?;
            ReplyResult::Source(u64_(d)?)
        }
        "derived" => {
            want(3, n)?;
            let length = u64_(d)?;
            let consumed = if null(d)? { None } else { Some(u64_(d)?) };
            let error = if null(d)? { None } else { Some(dec_error(d)?) };
            ReplyResult::Derived { length, consumed, error }
        }
        "skipped" => {
            want(1, n)?;
            ReplyResult::Skipped(u64_(d)?)
        }
        "scan" => {
            want(1, n)?;
            ReplyResult::Scan(if null(d)? { None } else { Some(u64_(d)?) })
        }
        "digest" => {
            want(1, n)?;
            ReplyResult::Digest(d.bytes()?)
        }
        "sweep" if HUNT => {
            want(2, n)?;
            ReplyResult::Sweep { hits: list(d, dec_hit)?, next: next(d)? }
        }
        "contents" if HUNT => {
            want(3, n)?;
            ReplyResult::Contents { items: list(d, dec_item)?, next: next(d)?, left: u64_(d)? }
        }
        "judge" if HUNT => {
            want(1, n)?;
            ReplyResult::Judge(list1(d, dec_verdict)?)
        }
        "stats" if HUNT => {
            want(2, n)?;
            let counts = d.bytes()?;
            if counts.len() % 1024 != 0 {
                return Err(Error::Value);
            }
            ReplyResult::Stats { counts, next: next(d)? }
        }
        "deref" => {
            want(1, n)?;
            ReplyResult::Deref(dec_deref_result(d)?)
        }
        "error" => {
            want(1, n)?;
            ReplyResult::Error(dec_error(d)?)
        }
        _ => return Err(Error::Variant),
    };
    Ok(Reply { id, result })
}

fn enc_reply(out: &mut Vec<u8>, r: &Reply) {
    w_arr(out, 2);
    w_u64(out, r.id);
    match &r.result {
        ReplyResult::Child { node, value, consumed } => {
            w_variant(out, "child", 3);
            w_noderef(out, node);
            w_opt(out, value, w_value);
            w_u64(out, *consumed);
        }
        ReplyResult::Deref(r) => {
            w_variant(out, "deref", 1);
            enc_deref_result(out, r);
        }
        ReplyResult::Value(v) => {
            w_variant(out, "value", 1);
            w_value(out, v);
        }
        ReplyResult::Source(s) => {
            w_variant(out, "source", 1);
            w_u64(out, *s);
        }
        ReplyResult::Derived { length, consumed, error } => {
            w_variant(out, "derived", 3);
            w_u64(out, *length);
            w_opt(out, consumed, |o, n| w_u64(o, *n));
            w_opt(out, error, enc_error);
        }
        ReplyResult::Skipped(n) => {
            w_variant(out, "skipped", 1);
            w_u64(out, *n);
        }
        ReplyResult::Scan(o) => {
            w_variant(out, "scan", 1);
            w_opt(out, o, |o, n| w_u64(o, *n));
        }
        ReplyResult::Digest(b) => {
            w_variant(out, "digest", 1);
            w_bytes(out, b);
        }
        ReplyResult::Sweep { hits, next } => {
            w_variant(out, "sweep", 2);
            w_list(out, hits, enc_hit);
            w_opt(out, next, |o, n| w_u64(o, *n));
        }
        ReplyResult::Contents { items, next, left } => {
            w_variant(out, "contents", 3);
            w_list(out, items, enc_item);
            w_opt(out, next, |o, n| w_u64(o, *n));
            w_u64(out, *left);
        }
        ReplyResult::Judge(verdicts) => {
            w_variant(out, "judge", 1);
            w_list(out, verdicts, enc_verdict);
        }
        ReplyResult::Stats { counts, next } => {
            w_variant(out, "stats", 2);
            w_bytes(out, counts);
            w_opt(out, next, |o, n| w_u64(o, *n));
        }
        ReplyResult::Error(e) => {
            w_variant(out, "error", 1);
            enc_error(out, e);
        }
    }
}

// ---------- Output ----------

#[derive(Clone, Debug, PartialEq)]
pub enum Status<'a> {
    Again,
    Wait,
    Done(u64),
    Failed(StepError<'a>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum FixedSource<'a> {
    Inherit,
    Empty,
    Value(Value<'a>),
    Span(Span),
    Node(NodeRef),
    /// The fixed state of a profile of the child's parser, by name (an `identify` reply gives it).
    Profile(&'a str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Crc32,
    Crc32c,
    Sha256,
}

const ALGORITHMS: [&str; 3] = ["crc32", "crc32c", "sha256"];

#[derive(Clone, Debug, PartialEq)]
pub enum Request<'a> {
    Bytes { id: u64, ranges: Vec<Range> },
    Child {
        id: u64,
        parser: &'a str,
        fixed: FixedSource<'a>,
        init_state: Value<'a>,
        span: Span,
        required: bool,
        want_value: bool,
        /// The child's node kind before its first step; `None` gives "node".
        kind: Option<&'a str>,
    },
    Derive { id: u64, codec: &'a str, params: Value<'a>, inputs: Vec<Span> },
    /// Decode a derived source to its end if needed and report how it ended.
    Derived { id: u64, source: u64 },
    /// The reference of the asking node's own child with this ordinal (0, 1, 2 ... in creation order).
    ChildAt { id: u64, ordinal: u64 },
    NodeValue { id: u64, node: NodeRef },
    Skip { id: u64, range: Range },
    Scan { id: u64, pattern: &'a [u8], range: Range },
    Digest { id: u64, algorithm: Algorithm, range: Range },
    Deref { id: u64, node: NodeRef, path: Vec<PathStep<'a>>, op: DerefOp, load: bool },
    /// What a range is, by the rules the host identifies a file with; `name` is its file name or path.
    Identify { id: u64, name: &'a str, range: Range },
    /// Where tags are in a range; `tags` are pairs of an entry and a tag, or `None` for all. Only in a hunt (spec/hunting.md).
    Sweep { id: u64, range: Range, tags: Option<Vec<(&'a str, &'a str)>>, align: u64, max: u64 },
    /// What the plugins say about hits, in the space `range`.
    Judge { id: u64, range: Range, hits: Vec<JudgeHit<'a>> },
    /// How often each byte value is in each block of a range.
    Stats { id: u64, range: Range, block: u64 },
    /// What the container that a node is holds: at most `max` items, from the one with the number `after`.
    Contents { id: u64, node: NodeRef, after: u64, max: u64 },
}

impl<'a> Reply<'a> {
    pub fn decode(buf: &'a [u8], limits: &Limits) -> Result<Self> {
        let mut d = Decoder::new(buf, *limits)?;
        let v = dec_reply::<true>(&mut d)?;
        d.finish()?;
        Ok(v)
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        enc_reply(out, self)
    }
}

impl<'a> Request<'a> {
    /// A request as the store keeps it.
    pub fn decode(buf: &'a [u8], limits: &Limits) -> Result<Self> {
        let mut d = Decoder::new(buf, *limits)?;
        let v = dec_request(&mut d)?;
        d.finish()?;
        Ok(v)
    }
}

impl Request<'_> {
    /// Append the canonical encoding of the request (an array, as the store keeps requests).
    pub fn encode(&self, out: &mut Vec<u8>) {
        enc_request(out, self)
    }

    /// The request id every variant carries.
    pub fn id(&self) -> u64 {
        match self {
            Request::Bytes { id, .. }
            | Request::Child { id, .. }
            | Request::Derive { id, .. }
            | Request::Derived { id, .. }
            | Request::ChildAt { id, .. }
            | Request::NodeValue { id, .. }
            | Request::Skip { id, .. }
            | Request::Scan { id, .. }
            | Request::Digest { id, .. }
            | Request::Deref { id, .. }
            | Request::Identify { id, .. }
            | Request::Sweep { id, .. }
            | Request::Judge { id, .. }
            | Request::Stats { id, .. }
            | Request::Contents { id, .. } => *id,
        }
    }
}

/// `["self"]`, `["local", n]` or a node reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeTarget {
    Node(NodeRef),
    SelfNode,
    Local(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayKind {
    Supersedes,
    Masks,
    Patches,
}

const OVERLAY_KINDS: [&str; 3] = ["supersedes", "masks", "patches"];

#[derive(Clone, Debug, PartialEq)]
pub enum Op<'a> {
    Add { local: u64, parent: NodeTarget, kind: &'a str, span: Option<Span>, value: Value<'a> },
    Set { node: NodeTarget, path: Vec<Value<'a>>, value: Value<'a> },
    Thunk {
        local: u64,
        parent: NodeTarget,
        parser: &'a str,
        fixed: FixedSource<'a>,
        init_state: Value<'a>,
        span: Span,
        required: bool,
        kind: Option<&'a str>,
    },
    /// `target` is a node reference or a local; never `SelfNode`.
    Overlay { kind: OverlayKind, target: NodeTarget, by: NodeTarget, detail: Value<'a> },
    Error { node: NodeTarget, error: StepError<'a> },
    /// Name the child of `parent` with this ordinal as `local` for the rest of this output.
    At { local: u64, parent: NodeTarget, ordinal: u64 },
    /// The node `local`, added earlier in this output, gets children from later steps too.
    Open { local: u64 },
    /// An open node is finished; `length` is the final length of its span.
    Close { node: NodeTarget, length: u64 },
    /// Codec only: append `data` to the derived source; `checkpoint` is `(input offset, state)`, the
    /// decoder state valid at the end of this data, resumable from that absolute input offset.
    Emit { data: &'a [u8], checkpoint: Option<(u64, Value<'a>)> },
    /// Codec only: `length` bytes of output could not be produced (not zero bytes).
    Hole { length: u64, error: StepError<'a> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Output<'a> {
    /// The context keeps the node's state in memory; `state` is null.
    pub live: bool,
    pub state: Value<'a>,
    pub ops: Vec<Op<'a>>,
    pub requests: Vec<Request<'a>>,
    pub status: Status<'a>,
}

impl<'a> Output<'a> {
    pub fn decode(buf: &'a [u8], limits: &Limits) -> Result<Self> {
        let mut d = Decoder::new(buf, *limits)?;
        let v = Self::read(&mut d)?;
        d.finish()?;
        Ok(v)
    }

    pub fn read(d: &mut Decoder<'a>) -> Result<Self> {
        map(d, 5)?;
        // Canonical order: ops, live, state, status, requests.
        key(d, "ops")?;
        let ops = list(d, dec_op)?;
        key(d, "live")?;
        let live = bool_(d)?;
        key(d, "state")?;
        let state = value(d)?;
        key(d, "status")?;
        let status = dec_status(d)?;
        key(d, "requests")?;
        let requests = list(d, dec_request)?;
        Ok(Output { live, state, ops, requests, status })
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        w_map(out, 5);
        w_key(out, "ops");
        w_list(out, &self.ops, enc_op);
        w_key(out, "live");
        w_bool(out, self.live);
        w_key(out, "state");
        w_value(out, &self.state);
        w_key(out, "status");
        match &self.status {
            Status::Again => w_variant(out, "again", 0),
            Status::Wait => w_variant(out, "wait", 0),
            Status::Done(n) => {
                w_variant(out, "done", 1);
                w_u64(out, *n);
            }
            Status::Failed(e) => {
                w_variant(out, "failed", 1);
                enc_error(out, e);
            }
        }
        w_key(out, "requests");
        w_list(out, &self.requests, enc_request);
    }
}

fn dec_status<'a>(d: &mut Decoder<'a>) -> Result<Status<'a>> {
    let (name, n) = variant(d)?;
    match name {
        "again" => want(0, n).map(|_| Status::Again),
        "wait" => want(0, n).map(|_| Status::Wait),
        "done" => {
            want(1, n)?;
            Ok(Status::Done(u64_(d)?))
        }
        "failed" => {
            want(1, n)?;
            Ok(Status::Failed(dec_error(d)?))
        }
        _ => Err(Error::Variant),
    }
}

fn dec_fixed_source<'a>(d: &mut Decoder<'a>) -> Result<FixedSource<'a>> {
    let (name, n) = variant(d)?;
    match name {
        "inherit" => want(0, n).map(|_| FixedSource::Inherit),
        "empty" => want(0, n).map(|_| FixedSource::Empty),
        "value" => {
            want(1, n)?;
            Ok(FixedSource::Value(value(d)?))
        }
        "span" => {
            want(1, n)?;
            Ok(FixedSource::Span(span(d)?))
        }
        "node" => {
            want(1, n)?;
            Ok(FixedSource::Node(noderef(d)?))
        }
        "profile" => {
            want(1, n)?;
            Ok(FixedSource::Profile(d.text()?))
        }
        _ => Err(Error::Variant),
    }
}

fn enc_fixed_source(out: &mut Vec<u8>, f: &FixedSource) {
    match f {
        FixedSource::Inherit => w_variant(out, "inherit", 0),
        FixedSource::Empty => w_variant(out, "empty", 0),
        FixedSource::Value(v) => {
            w_variant(out, "value", 1);
            w_value(out, v);
        }
        FixedSource::Span(s) => {
            w_variant(out, "span", 1);
            w_span(out, s);
        }
        FixedSource::Node(r) => {
            w_variant(out, "node", 1);
            w_noderef(out, r);
        }
        FixedSource::Profile(name) => {
            w_variant(out, "profile", 1);
            w_text(out, name);
        }
    }
}

fn dec_request<'a>(d: &mut Decoder<'a>) -> Result<Request<'a>> {
    let (name, n) = variant(d)?;
    match name {
        "bytes" => {
            want(2, n)?;
            Ok(Request::Bytes { id: u64_(d)?, ranges: list1(d, extent)? })
        }
        "child" => {
            want(8, n)?;
            Ok(Request::Child {
                id: u64_(d)?,
                parser: d.text()?,
                fixed: dec_fixed_source(d)?,
                init_state: value(d)?,
                span: span(d)?,
                required: bool_(d)?,
                want_value: bool_(d)?,
                kind: if null(d)? { None } else { Some(d.text()?) },
            })
        }
        "derive" => {
            want(4, n)?;
            Ok(Request::Derive { id: u64_(d)?, codec: d.text()?, params: value(d)?, inputs: list1(d, span)? })
        }
        "derived" => {
            want(2, n)?;
            Ok(Request::Derived { id: u64_(d)?, source: u64_(d)? })
        }
        "child_at" => {
            want(2, n)?;
            Ok(Request::ChildAt { id: u64_(d)?, ordinal: u64_(d)? })
        }
        "node_value" => {
            want(2, n)?;
            Ok(Request::NodeValue { id: u64_(d)?, node: noderef(d)? })
        }
        "skip" => {
            want(2, n)?;
            Ok(Request::Skip { id: u64_(d)?, range: extent(d)? })
        }
        "scan" => {
            want(3, n)?;
            Ok(Request::Scan { id: u64_(d)?, pattern: d.bytes()?, range: extent(d)? })
        }
        "digest" => {
            want(3, n)?;
            let id = u64_(d)?;
            let algorithm = match choice(d, &ALGORITHMS)? {
                0 => Algorithm::Crc32,
                1 => Algorithm::Crc32c,
                _ => Algorithm::Sha256,
            };
            Ok(Request::Digest { id, algorithm, range: extent(d)? })
        }
        "deref" => {
            want(5, n)?;
            Ok(Request::Deref {
                id: u64_(d)?,
                node: noderef(d)?,
                path: list(d, dec_path_step)?,
                op: dec_deref_op(d)?,
                load: bool_(d)?,
            })
        }
        "identify" => {
            want(3, n)?;
            Ok(Request::Identify { id: u64_(d)?, name: d.text()?, range: extent(d)? })
        }
        "sweep" => {
            want(5, n)?;
            Ok(Request::Sweep { id: u64_(d)?, range: extent(d)?, tags: dec_names(d)?, align: within(d, 1, u64::MAX)?, max: within(d, 1, MAX_HITS)? })
        }
        "judge" => {
            want(3, n)?;
            Ok(Request::Judge { id: u64_(d)?, range: extent(d)?, hits: dec_judged(d)? })
        }
        "stats" => {
            want(3, n)?;
            Ok(Request::Stats { id: u64_(d)?, range: extent(d)?, block: within(d, 256, 1 << 24)? })
        }
        "contents" => {
            want(4, n)?;
            Ok(Request::Contents { id: u64_(d)?, node: noderef(d)?, after: u64_(d)?, max: within(d, 1, MAX_CONTENTS)? })
        }
        _ => Err(Error::Variant),
    }
}

fn enc_request(out: &mut Vec<u8>, r: &Request) {
    match r {
        Request::Bytes { id, ranges } => {
            w_variant(out, "bytes", 2);
            w_u64(out, *id);
            w_list(out, ranges, w_extent);
        }
        Request::Child { id, parser, fixed, init_state, span, required, want_value, kind } => {
            w_variant(out, "child", 8);
            w_u64(out, *id);
            w_text(out, parser);
            enc_fixed_source(out, fixed);
            w_value(out, init_state);
            w_span(out, span);
            w_bool(out, *required);
            w_bool(out, *want_value);
            w_opt(out, kind, |o, k| w_text(o, k));
        }
        Request::Deref { id, node, path, op, load } => {
            w_variant(out, "deref", 5);
            w_u64(out, *id);
            w_noderef(out, node);
            w_list(out, path, |o, s| match s {
                PathStep::Key(k) => w_text(o, k),
                PathStep::Index(i) => w_u64(o, *i),
                PathStep::Up => w_null(o),
            });
            enc_deref_op(out, op);
            w_bool(out, *load);
        }
        Request::Derive { id, codec, params, inputs } => {
            w_variant(out, "derive", 4);
            w_u64(out, *id);
            w_text(out, codec);
            w_value(out, params);
            w_list(out, inputs, w_span);
        }
        Request::Derived { id, source } => {
            w_variant(out, "derived", 2);
            w_u64(out, *id);
            w_u64(out, *source);
        }
        Request::ChildAt { id, ordinal } => {
            w_variant(out, "child_at", 2);
            w_u64(out, *id);
            w_u64(out, *ordinal);
        }
        Request::NodeValue { id, node } => {
            w_variant(out, "node_value", 2);
            w_u64(out, *id);
            w_noderef(out, node);
        }
        Request::Skip { id, range } => {
            w_variant(out, "skip", 2);
            w_u64(out, *id);
            w_extent(out, range);
        }
        Request::Scan { id, pattern, range } => {
            w_variant(out, "scan", 3);
            w_u64(out, *id);
            w_bytes(out, pattern);
            w_extent(out, range);
        }
        Request::Identify { id, name, range } => {
            w_variant(out, "identify", 3);
            w_u64(out, *id);
            w_text(out, name);
            w_extent(out, range);
        }
        Request::Sweep { id, range, tags, align, max } => {
            w_variant(out, "sweep", 5);
            w_u64(out, *id);
            w_extent(out, range);
            w_opt(out, tags, |o, t| {
                w_list(o, t, |o, (entry, tag)| {
                    w_arr(o, 2);
                    w_text(o, entry);
                    w_text(o, tag);
                })
            });
            w_u64(out, *align);
            w_u64(out, *max);
        }
        Request::Contents { id, node, after, max } => {
            w_variant(out, "contents", 4);
            w_u64(out, *id);
            w_noderef(out, node);
            w_u64(out, *after);
            w_u64(out, *max);
        }
        Request::Judge { id, range, hits } => {
            w_variant(out, "judge", 3);
            w_u64(out, *id);
            w_extent(out, range);
            w_list(out, hits, enc_judged);
        }
        Request::Stats { id, range, block } => {
            w_variant(out, "stats", 3);
            w_u64(out, *id);
            w_extent(out, range);
            w_u64(out, *block);
        }
        Request::Digest { id, algorithm, range } => {
            w_variant(out, "digest", 3);
            w_u64(out, *id);
            w_text(out, ALGORITHMS[*algorithm as usize]);
            w_extent(out, range);
        }
    }
}

fn dec_target(d: &mut Decoder) -> Result<NodeTarget> {
    // A node reference is tagged; the other forms are arrays.
    if d.peek().is_some_and(|b| b >> 5 == 6) {
        return Ok(NodeTarget::Node(noderef(d)?));
    }
    let (name, n) = variant(d)?;
    match name {
        "self" => want(0, n).map(|_| NodeTarget::SelfNode),
        "local" => {
            want(1, n)?;
            Ok(NodeTarget::Local(u64_(d)?))
        }
        _ => Err(Error::Variant),
    }
}

fn enc_target(out: &mut Vec<u8>, t: &NodeTarget) {
    match t {
        NodeTarget::Node(r) => w_noderef(out, r),
        NodeTarget::SelfNode => w_variant(out, "self", 0),
        NodeTarget::Local(n) => {
            w_variant(out, "local", 1);
            w_u64(out, *n);
        }
    }
}

fn dec_op<'a>(d: &mut Decoder<'a>) -> Result<Op<'a>> {
    let (name, n) = variant(d)?;
    match name {
        "add" => {
            want(5, n)?;
            Ok(Op::Add {
                local: u64_(d)?,
                parent: dec_target(d)?,
                kind: d.text()?,
                span: if null(d)? { None } else { Some(span(d)?) },
                value: value(d)?,
            })
        }
        "set" => {
            want(3, n)?;
            Ok(Op::Set { node: dec_target(d)?, path: list(d, value)?, value: value(d)? })
        }
        "thunk" => {
            want(8, n)?;
            Ok(Op::Thunk {
                local: u64_(d)?,
                parent: dec_target(d)?,
                parser: d.text()?,
                fixed: dec_fixed_source(d)?,
                init_state: value(d)?,
                span: span(d)?,
                required: bool_(d)?,
                kind: if null(d)? { None } else { Some(d.text()?) },
            })
        }
        "overlay" => {
            want(4, n)?;
            let kind = match choice(d, &OVERLAY_KINDS)? {
                0 => OverlayKind::Supersedes,
                1 => OverlayKind::Masks,
                _ => OverlayKind::Patches,
            };
            let target = dec_target(d)?;
            if target == NodeTarget::SelfNode {
                return Err(Error::Value);
            }
            Ok(Op::Overlay { kind, target, by: dec_target(d)?, detail: value(d)? })
        }
        "error" => {
            want(2, n)?;
            Ok(Op::Error { node: dec_target(d)?, error: dec_error(d)? })
        }
        "at" => {
            want(3, n)?;
            Ok(Op::At { local: u64_(d)?, parent: dec_target(d)?, ordinal: u64_(d)? })
        }
        "open" => {
            want(1, n)?;
            Ok(Op::Open { local: u64_(d)? })
        }
        "close" => {
            want(2, n)?;
            Ok(Op::Close { node: dec_target(d)?, length: u64_(d)? })
        }
        "emit" => {
            want(2, n)?;
            let data = d.bytes()?;
            let checkpoint = if null(d)? {
                None
            } else {
                arr(d, 2)?;
                Some((u64_(d)?, value(d)?))
            };
            Ok(Op::Emit { data, checkpoint })
        }
        "hole" => {
            want(2, n)?;
            Ok(Op::Hole { length: u64_(d)?, error: dec_error(d)? })
        }
        _ => Err(Error::Variant),
    }
}

fn enc_op(out: &mut Vec<u8>, op: &Op) {
    match op {
        Op::Add { local, parent, kind, span, value } => {
            w_variant(out, "add", 5);
            w_u64(out, *local);
            enc_target(out, parent);
            w_text(out, kind);
            w_opt(out, span, w_span);
            w_value(out, value);
        }
        Op::Set { node, path, value } => {
            w_variant(out, "set", 3);
            enc_target(out, node);
            w_list(out, path, w_value);
            w_value(out, value);
        }
        Op::Thunk { local, parent, parser, fixed, init_state, span, required, kind } => {
            w_variant(out, "thunk", 8);
            w_u64(out, *local);
            enc_target(out, parent);
            w_text(out, parser);
            enc_fixed_source(out, fixed);
            w_value(out, init_state);
            w_span(out, span);
            w_bool(out, *required);
            w_opt(out, kind, |o, k| w_text(o, k));
        }
        Op::Overlay { kind, target, by, detail } => {
            w_variant(out, "overlay", 4);
            w_text(out, OVERLAY_KINDS[*kind as usize]);
            enc_target(out, target);
            enc_target(out, by);
            w_value(out, detail);
        }
        Op::Error { node, error } => {
            w_variant(out, "error", 2);
            enc_target(out, node);
            enc_error(out, error);
        }
        Op::At { local, parent, ordinal } => {
            w_variant(out, "at", 3);
            w_u64(out, *local);
            enc_target(out, parent);
            w_u64(out, *ordinal);
        }
        Op::Open { local } => {
            w_variant(out, "open", 1);
            w_u64(out, *local);
        }
        Op::Close { node, length } => {
            w_variant(out, "close", 2);
            enc_target(out, node);
            w_u64(out, *length);
        }
        Op::Emit { data, checkpoint } => {
            w_variant(out, "emit", 2);
            w_bytes(out, data);
            w_opt(out, checkpoint, |o, (off, st)| {
                w_arr(o, 2);
                w_u64(o, *off);
                w_value(o, st);
            });
        }
        Op::Hole { length, error } => {
            w_variant(out, "hole", 2);
            w_u64(out, *length);
            enc_error(out, error);
        }
    }
}
