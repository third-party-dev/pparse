//! The generic protobuf parser plugin (M5). The schema is the fixed state: a `FileDescriptorSet` that also names
//! the message a file holds (`pparse_protodesc::ROOT_FIELD`), delivered as a byte string by a schema bundle
//! profile (`tools/bundles`). Without fixed state it reads any protobuf by its wire format alone.
//!
//! Tree (the convention of `deref`: `object` holds `member` children, `array` holds items):
//! * The root node has one child, the `object` of the root message.
//! * A message is an `object`; its span is its bytes. It has a `member` for each field in it, in file order, with
//!   the field's name as value. Absent fields are not shown, and no default is filled in.
//! * A single field's member holds an `int`, `bool`, `float`, `string`, `bytes` or `object`. Enums are ints. A field
//!   that is there again is another member (the last one counts). Messages like that are not merged.
//! * A repeated field has one member, where it is first met. It holds an `array` of `string`, `bytes` or `object`
//!   items, or for numbers a `vector`, whose value is the list of them, however they are stored. A vector's span
//!   is the packed data; if that has more than 256 numbers it has no value. A map is an array of
//!   `{key, value}` objects.
//! * Text over 64 KiB has no value, only a span. Bytes over 1 KiB have their span as value.
//! * A field the schema does not have, or whose wire type does not fit it, is a member with the field number as
//!   value. It holds an `int`, `fixed32` or `fixed64`, `bytes`, or an `object` for a group.
//! * Without a schema all fields are like that, and what `bytes` hold is guessed: `string`, `object` or `bytes`.
//! * A message over 4 KiB is a thunk; smaller ones are read with the message around them.
//!
//! A damaged message has the error, keeps what was read, and what follows it goes on. In a cut file everything
//! before the cut is kept.
//!
//! A message can also be in protobuf's text format, which has the same tree: see `text.rs`.
//!
//! ONNX models have a second child under the root: see `onnx.rs`.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod cur;
mod judge;
mod onnx;
mod text;

use alloc::vec;
use alloc::vec::Vec;
use cur::{Cur, Stop, bad, little};
use pparse_protodesc::wire::{self, EGROUP, I32, I64, LEN, SGROUP, VARINT, Varint};
use pparse_protodesc::{Field, Schema, Type};
use pparse_sdk::cbor::Value;
use pparse_sdk::live::*;
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

/// Messages in messages, as many as protobuf's own readers take.
const MAX_DEPTH: u64 = 100;
/// Messages up to this long are read with the one around them.
const INLINE: u64 = 4 << 10;
const KEEP_TEXT: u64 = 64 << 10;
const KEEP_BYTES: u64 = 1 << 10;
/// Packed numbers, which can be read from the file, and numbers stored one by one, which cannot.
const KEEP_PACKED: u64 = 256;
const KEEP_SINGLE: u64 = 1 << 16;
/// Numbers of a field that goes on elsewhere in its message.
const KEEP_MORE: u64 = 4096;

const FIRST_WINDOW: u64 = 4 << 10;
const WINDOW: u64 = 64 << 10;
/// Text at its limit fits, with what is before it.
const MAX_WINDOW: u64 = 128 << 10;
const FIELDS_PER_STEP: u64 = 4096;
const R_BYTES: u64 = 1;
/// The member of a frame that is not in a member: an item of an array without a schema.
const DIRECT: u64 = u64::MAX;

/// What the end of a message is worth.
#[derive(Clone, Copy, PartialEq)]
enum Limit {
    /// It was declared, and is there: what goes past it is damaged.
    Hard,
    /// The end of the file: what goes past it is cut.
    File,
    /// The end of the file, before the declared end.
    Clipped,
}

impl Limit {
    fn code(self) -> u64 {
        self as u64
    }
    fn from_code(n: u64) -> Option<Limit> {
        [Limit::Hard, Limit::File, Limit::Clipped].get(n as usize).copied()
    }
}

/// A repeated field that has been met.
struct Rep {
    number: u32,
    /// The position of its member.
    member: u64,
    /// Items so far.
    count: u64,
    /// The array or vector, in this output.
    node: Option<NodeTarget>,
}

/// Numbers of one repeated field that follow each other, one by one.
struct Run {
    number: u32,
    start: u64,
    end: u64,
    count: u64,
    values: Vec<u64>,
}

/// A message being read.
struct Frame {
    /// Its type, plus one; 0 if it is not known.
    msg: u64,
    start: u64,
    end: u64,
    limit: Limit,
    /// The field number of a group, which ends with a tag.
    group: u32,
    /// Members so far.
    members: u64,
    reps: Vec<Rep>,
    run: Option<Run>,
    /// Where it is under the message around it: the member, and the item of the array there.
    member: u64,
    item: Option<u64>,
    /// The object, in this output.
    node: Option<NodeTarget>,
}

struct Msg {
    pos: u64,
    win: u64,
    /// Messages around this node.
    depth: u64,
    frames: Vec<Frame>,
}

enum St {
    Root,
    Msg(Msg),
    Text(text::Text),
    Onnx(onnx::Walk),
}

fn message_init(msg: u64, limit: Limit, depth: u64) -> PV {
    PV::List(vec![PV::Str("msg"), PV::int(msg), PV::int(limit.code()), PV::int(depth)])
}

fn words(v: &[u64]) -> Vec<u8> {
    v.iter().flat_map(|n| n.to_le_bytes()).collect()
}

fn from_words(b: &[u8]) -> Vec<u64> {
    b.chunks_exact(8).map(little).collect()
}

impl Frame {
    fn new(msg: u64, start: u64, end: u64, limit: Limit) -> Frame {
        Frame { msg, start, end, limit, group: 0, members: 0, reps: Vec::new(), run: None, member: 0, item: None, node: None }
    }

    fn decode(v: &Value) -> Option<Frame> {
        let mut r = StateReader::new(v, "in")?;
        let mut f = Frame::new(r.u64()?, r.u64()?, r.u64()?, Limit::from_code(r.u64()?)?);
        f.group = r.u64()? as u32;
        f.members = r.u64()?;
        f.member = r.u64()?;
        f.item = r.u64()?.checked_sub(1);
        f.reps = from_words(&r.chunks()?).chunks_exact(3).map(|c| Rep { number: c[0] as u32, member: c[1], count: c[2], node: None }).collect();
        let run = from_words(&r.chunks()?);
        if let [number, start, end, count, values @ ..] = &run[..] {
            f.run = Some(Run { number: *number as u32, start: *start, end: *end, count: *count, values: values.to_vec() });
        }
        Some(f)
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        let mut out = vec![PV::Str("in")];
        out.extend([self.msg, self.start, self.end, self.limit.code(), self.group as u64, self.members, self.member, self.item.map_or(0, |i| i + 1)].map(PV::int));
        let reps: Vec<u64> = self.reps.iter().flat_map(|r| [r.number as u64, r.member, r.count]).collect();
        out.push(pool.chunks(&words(&reps)));
        let mut run = Vec::new();
        if let Some(r) = &self.run {
            run.extend([r.number as u64, r.start, r.end, r.count]);
            run.extend(&r.values);
        }
        out.push(pool.chunks(&words(&run)));
        PV::List(out)
    }
}

impl State for St {
    fn decode(v: &Value, span: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::Root);
        }
        if let Some(mut r) = StateReader::new(v, "msg") {
            let frame = Frame::new(r.u64()?, span.offset, span.offset + span.length, Limit::from_code(r.u64()?)?);
            return Some(St::Msg(Msg { pos: span.offset, win: FIRST_WINDOW, depth: r.u64()?, frames: vec![frame] }));
        }
        if let Some(mut r) = StateReader::new(v, "reading") {
            let (pos, win, depth) = (r.u64()?, r.u64()?, r.u64()?);
            let frames: Vec<Frame> = r.list()?.iter().map(Frame::decode).collect::<Option<_>>()?;
            return if frames.is_empty() { None } else { Some(St::Msg(Msg { pos, win, depth, frames })) };
        }
        if let Some(t) = text::Text::decode(v, span) {
            return Some(St::Text(t));
        }
        onnx::Walk::decode(v, span).map(St::Onnx)
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        match self {
            St::Root => PV::Null,
            St::Msg(m) => m.encode(pool),
            St::Text(t) => t.encode(pool),
            St::Onnx(w) => w.encode(pool),
        }
    }
}

/// A number, from its varint or its fixed bytes.
fn number(t: Type, n: u64) -> (&'static str, PV) {
    let zigzag = |n: u64| (n >> 1) as i64 ^ -((n & 1) as i64);
    let int = |n: i64| ("int", PV::Int(n as i128));
    match t {
        Type::Double => ("float", PV::Float64(n)),
        Type::Float => ("float", PV::Float32(n as u32)),
        Type::Bool => ("bool", PV::Bool(n != 0)),
        Type::Int64 | Type::Sfixed64 => int(n as i64),
        Type::Int32 | Type::Enum | Type::Sfixed32 => int(n as i32 as i64),
        Type::Sint32 => int(zigzag(n & 0xffff_ffff)),
        Type::Sint64 => int(zigzag(n)),
        Type::Uint32 => ("int", PV::int(n & 0xffff_ffff)),
        _ => ("int", PV::int(n)),
    }
}

fn size_of(wire: u8) -> Option<u64> {
    match wire {
        I32 => Some(4),
        I64 => Some(8),
        _ => None,
    }
}

/// Reads one number with this wire type.
fn raw(c: &mut Cur, wire: u8) -> Result<u64, Stop> {
    match size_of(wire) {
        Some(n) => c.fixed(n),
        None => c.varint(),
    }
}

fn is_text(b: &[u8], whole: bool) -> bool {
    let text = match core::str::from_utf8(b) {
        Ok(s) => s,
        Err(e) if !whole && e.error_len().is_none() => core::str::from_utf8(&b[..e.valid_up_to()]).unwrap_or(""),
        Err(_) => return false,
    };
    !text.is_empty() && text.chars().all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
}

/// Do fields fit in this, the start of `length` bytes?
fn is_message(b: &[u8], length: u64) -> bool {
    let mut c = Cur { data: b, base: 0, at: 0, end: length };
    let mut fields = 0;
    let mut groups = 0;
    while c.at < length {
        let field = (|| {
            let (_, wire) = c.tag()?;
            match wire {
                VARINT => c.varint().map(|_| ()),
                LEN => c.varint().and_then(|n| c.skip(n)),
                SGROUP => {
                    groups += 1;
                    Ok(())
                }
                EGROUP if groups == 0 => bad(""),
                EGROUP => {
                    groups -= 1;
                    Ok(())
                }
                w => c.skip(size_of(w).unwrap_or(0)),
            }
        })();
        match field {
            Ok(()) => fields += 1,
            Err(Stop::More) => return fields > 0,
            Err(_) => return false,
        }
    }
    fields > 0 && groups == 0
}

/// What the bytes of a field without a schema seem to be. `b` is their start, all of them if they fit a window.
fn guess(b: &[u8], length: u64) -> Type {
    let whole = b.len() as u64 == length;
    let text = is_text(b, whole);
    if text && b[0] >= b' ' {
        Type::String
    } else if is_message(b, length) {
        Type::Message
    } else if text {
        Type::String
    } else {
        Type::Bytes
    }
}

/// What the ops of one step share.
struct Step<'s> {
    schema: &'s Schema,
    source: u64,
}

impl Step<'_> {
    fn span(&self, offset: u64, length: u64) -> Span {
        Span { source: self.source, offset, length }
    }
}

fn add(cx: &mut Cx, parent: NodeTarget, kind: &'static str, span: Option<Span>, value: PV) -> NodeTarget {
    let local = cx.ops.len() as u64;
    cx.ops.push(POp::Add { local, parent, kind, span, value });
    NodeTarget::Local(local)
}

fn at(cx: &mut Cx, parent: NodeTarget, ordinal: u64) -> NodeTarget {
    let local = cx.ops.len() as u64;
    cx.ops.push(POp::At { local, parent, ordinal });
    NodeTarget::Local(local)
}

fn error(cx: &mut Cx, node: NodeTarget, code: ErrorCode, message: &'static str) {
    cx.ops.push(POp::Error { node, code, message });
}

/// Where the next message goes: its parent node, and its place for later outputs.
struct Spot {
    parent: NodeTarget,
    member: u64,
    item: Option<u64>,
}

impl Msg {
    fn encode(&self, pool: &mut Pool) -> PV {
        let frames = self.frames.iter().map(|f| f.encode(pool)).collect();
        PV::List(vec![PV::Str("reading"), PV::int(self.pos), PV::int(self.win), PV::int(self.depth), PV::List(frames)])
    }

    /// The nodes of one output cannot be named in the next.
    fn forget(&mut self) {
        for f in &mut self.frames {
            f.node = None;
            f.reps.iter_mut().for_each(|r| r.node = None);
        }
    }

    /// The object of the message being read.
    fn node(&mut self, cx: &mut Cx) -> NodeTarget {
        let known = self.frames.iter().rposition(|f| f.node.is_some());
        let mut node = known.and_then(|i| self.frames[i].node).unwrap_or(NodeTarget::SelfNode);
        for (i, f) in self.frames.iter_mut().enumerate().skip(known.map_or(0, |i| i + 1)) {
            if i == 0 {
                f.node = Some(node); // the message of the node itself
                continue;
            }
            if let (DIRECT, Some(i)) = (f.member, f.item) {
                node = at(cx, node, i);
                f.node = Some(node);
                continue;
            }
            let member = at(cx, node, f.member);
            node = match f.item {
                Some(i) => {
                    let array = at(cx, member, 0);
                    at(cx, array, i)
                }
                None => at(cx, member, 0),
            };
            f.node = Some(node);
        }
        node
    }

    fn top(&mut self) -> &mut Frame {
        let last = self.frames.len() - 1;
        &mut self.frames[last]
    }

    /// A new member of the message being read, and its position.
    fn member(&mut self, cx: &mut Cx, name: PV) -> (NodeTarget, u64) {
        let node = self.node(cx);
        let f = self.top();
        f.members += 1;
        let ordinal = f.members - 1;
        (add(cx, node, "member", None, name), ordinal)
    }

    /// The array of a repeated field, made when the field is first met, and the position of its next item.
    fn array(&mut self, cx: &mut Cx, number: u32, name: &str) -> Spot {
        let node = self.node(cx);
        let f = self.top();
        if let Some(r) = f.reps.iter_mut().find(|r| r.number == number) {
            let parent = *r.node.get_or_insert_with(|| {
                let member = at(cx, node, r.member);
                at(cx, member, 0)
            });
            r.count += 1;
            return Spot { parent, member: r.member, item: Some(r.count - 1) };
        }
        let name = cx.pool.text(name.as_bytes());
        let (parent, member) = self.member(cx, name);
        let array = add(cx, parent, "array", None, PV::Null);
        self.top().reps.push(Rep { number, member, count: 1, node: Some(array) });
        Spot { parent: array, member, item: Some(0) }
    }

    /// Numbers of a repeated field. `values` is `None` if there are too many to be a value.
    fn numbers(&mut self, cx: &mut Cx, number_: u32, name: &str, t: Type, values: Option<Vec<u64>>, span: Option<Span>) {
        let node = self.node(cx);
        let f = self.top();
        let list = |v: Vec<u64>| v.into_iter().map(|n| number(t, n).1).collect::<Vec<_>>();
        let Some(r) = f.reps.iter_mut().find(|r| r.number == number_) else {
            let count = values.as_ref().map_or(u64::MAX, |v| v.len() as u64);
            let name = cx.pool.text(name.as_bytes());
            let (parent, member) = self.member(cx, name);
            let vector = add(cx, parent, "vector", span, values.map_or(PV::Null, |v| PV::List(list(v))));
            self.top().reps.push(Rep { number: number_, member, count, node: Some(vector) });
            return;
        };
        let vector = *r.node.get_or_insert_with(|| {
            let member = at(cx, node, r.member);
            at(cx, member, 0)
        });
        match values {
            Some(v) if v.is_empty() => {}
            Some(v) if r.count.saturating_add(v.len() as u64) <= KEEP_MORE => {
                for v in list(v) {
                    cx.ops.push(POp::Set { node: vector, path: vec![PV::int(r.count)], value: v });
                    r.count += 1;
                }
            }
            _ => {
                r.count = u64::MAX;
                error(cx, vector, ErrorCode::Limit, "more of the numbers are elsewhere in the message, too many to show");
            }
        }
    }

    /// Report the numbers met one by one.
    fn flush(&mut self, cx: &mut Cx, step: &Step) {
        let f = self.top();
        let Some(run) = f.run.take() else { return };
        let Some(field) = f.msg.checked_sub(1).and_then(|m| step.schema.messages.get(m as usize)).and_then(|m| m.field(run.number)) else { return };
        let all = run.values.len() as u64 == run.count;
        self.numbers(cx, run.number, &field.name, field.kind, all.then_some(run.values), None);
        if !all {
            let node = self.top().reps.iter().find(|r| r.number == run.number).and_then(|r| r.node);
            error(cx, node.unwrap_or(NodeTarget::SelfNode), ErrorCode::Limit, "more than 65536 numbers are stored one by one; they are not shown");
        }
    }

    /// Text, bytes or a message, `length` bytes from the cursor on.
    fn block(&mut self, cx: &mut Cx, step: &Step, c: &mut Cur, spot: Spot, t: Type, msg: u64, length: u64, clipped: bool) -> Result<(), Stop> {
        let (start, span) = (c.at, step.span(c.at, length));
        match t {
            Type::Message => {
                let depth = self.depth + self.frames.len() as u64;
                if depth >= MAX_DEPTH {
                    let node = add(cx, spot.parent, "object", Some(span), PV::Null);
                    error(cx, node, ErrorCode::Limit, "messages are nested more than 100 deep");
                    return c.skip(length);
                }
                let limit = if clipped { Limit::Clipped } else { Limit::Hard };
                if length > INLINE {
                    let local = cx.ops.len() as u64;
                    let init = message_init(msg, limit, depth);
                    cx.ops.push(POp::Thunk { local, parent: spot.parent, parser: "protobuf".into(), fixed: PFixed::Inherit, init, span, required: false, kind: Some("object") });
                    return c.skip(length);
                }
                self.push(cx, spot, Frame::new(msg, start, start + length, limit), span, "object");
            }
            Type::String => {
                let value = if length <= KEEP_TEXT {
                    let b = c.take(length)?;
                    cx.pool.text(b)
                } else {
                    c.skip(length)?;
                    PV::Null
                };
                add(cx, spot.parent, "string", Some(span), value);
            }
            _ => {
                let value = if length <= KEEP_BYTES {
                    let b = c.take(length)?;
                    cx.pool.bytes(b)
                } else {
                    c.skip(length)?;
                    PV::Span(span)
                };
                add(cx, spot.parent, "bytes", Some(span), value);
            }
        }
        Ok(())
    }

    fn push(&mut self, cx: &mut Cx, spot: Spot, mut f: Frame, span: Span, kind: &'static str) {
        let local = cx.ops.len() as u64;
        let node = add(cx, spot.parent, kind, Some(span), PV::Null);
        cx.ops.push(POp::Open { local });
        (f.member, f.item, f.node) = (spot.member, spot.item, Some(node));
        self.frames.push(f);
    }

    /// The message being read has all its fields. Its end is `end`.
    fn pop(&mut self, cx: &mut Cx, step: &Step, end: u64) {
        self.flush(cx, step);
        let node = self.node(cx);
        if let Some(f) = self.frames.pop() {
            cx.ops.push(POp::Close { node, length: end - f.start });
        }
    }

    /// One field, or the end of a message; `Some` ends the step. `self.pos` moves only over what was handled.
    fn field(&mut self, cx: &mut Cx, step: &Step, c: &mut Cur) -> Result<Option<Flow>, Stop> {
        let base = self.frames.len() == 1;
        let f = self.top();
        let (end, limit, group, msg) = (f.end, f.limit, f.group, f.msg);
        if end == self.pos {
            if limit == Limit::Clipped || (group != 0 && limit == Limit::File) {
                return Err(Stop::Cut);
            }
            if group != 0 {
                return bad("a group has no end");
            }
            if base {
                self.flush(cx, step);
                return Ok(Some(Flow::Done(self.pos - self.top().start)));
            }
            self.pop(cx, step, self.pos);
            return Ok(None);
        }
        let start = self.pos;
        let (number_, wire) = c.tag()?;
        if wire == EGROUP {
            if group != number_ {
                return bad("a group ends that did not begin");
            }
            self.pop(cx, step, start);
            self.pos = c.at;
            return Ok(None);
        }
        let msg = msg.checked_sub(1).and_then(|m| step.schema.messages.get(m as usize));
        let field = msg.and_then(|m| m.field(number_)).filter(|f| wire == f.kind.wire() || (wire == LEN && f.repeated && f.kind.packs()));
        if let (Some(fd), true) = (field, wire != LEN && wire != SGROUP) {
            if fd.repeated {
                let v = raw(c, wire)?;
                if self.top().run.as_ref().is_some_and(|r| r.number != number_ || r.end != start) {
                    self.flush(cx, step);
                }
                let run = self.top().run.get_or_insert_with(|| Run { number: number_, start, end: start, count: 0, values: Vec::new() });
                if run.count < KEEP_SINGLE {
                    run.values.push(v);
                }
                run.count += 1;
                run.end = c.at;
                self.pos = c.at;
                return Ok(None);
            }
        }
        // The numbers come before what follows them.
        self.flush(cx, step);
        let name = |cx: &mut Cx| field.map_or(PV::int(number_ as u64), |f| cx.pool.text(f.name.as_bytes()));
        match wire {
            SGROUP => {
                let (msg, spot) = match field {
                    Some(fd) if fd.repeated => (fd.message.map_or(0, |m| m as u64 + 1), self.array(cx, number_, &fd.name)),
                    _ => {
                        let name = name(cx);
                        let (parent, member) = self.member(cx, name);
                        (field.and_then(|f| f.message).map_or(0, |m| m as u64 + 1), Spot { parent, member, item: None })
                    }
                };
                if self.depth + self.frames.len() as u64 >= MAX_DEPTH {
                    return Err(Stop::Fail(ErrorCode::Limit, "groups are nested more than 100 deep"));
                }
                let mut inner = Frame::new(msg, c.at, end, limit);
                inner.group = number_;
                let span = step.span(c.at, end - c.at);
                self.push(cx, spot, inner, span, "object");
            }
            LEN => {
                let declared = c.varint()?;
                let have = c.end - c.at;
                let clipped = declared > have;
                if clipped && (limit == Limit::Hard || !field.is_some_and(|f| f.kind == Type::Message)) {
                    return Err(Stop::Cut);
                }
                let length = declared.min(have);
                if let Some(fd) = field.filter(|f| f.kind.packs()) {
                    let (values, span) = packed(c, fd.kind, length)?;
                    if matches!(values, Some(None)) {
                        let name = name(cx);
                        let (member, _) = self.member(cx, name);
                        error(cx, member, ErrorCode::Malformed, "the packed numbers do not fit their length");
                    } else {
                        self.numbers(cx, number_, &fd.name, fd.kind, values.flatten(), Some(step.span(span, length)));
                    }
                } else {
                    let (mut t, msg) = field.map_or((Type::Bytes, 0), |f| (f.kind, f.message.map_or(0, |m| m as u64 + 1)));
                    if self.top().msg == 0 && length > 0 {
                        // Look at the start of it, as much as a window holds.
                        let look = length.min(KEEP_TEXT);
                        let b = c.clone().take(look)?;
                        t = guess(b, length);
                    }
                    // Nothing may be reported before it is known that the window holds it.
                    let need = match t {
                        Type::String if length <= KEEP_TEXT => length,
                        Type::Bytes if length <= KEEP_BYTES => length,
                        _ => 0,
                    };
                    c.clone().take(need)?;
                    if clipped {
                        self.top().limit = Limit::Clipped;
                    }
                    let spot = match field {
                        Some(fd) if fd.repeated => self.array(cx, number_, &fd.name),
                        _ => {
                            let name = name(cx);
                            let (parent, member) = self.member(cx, name);
                            Spot { parent, member, item: None }
                        }
                    };
                    self.block(cx, step, c, spot, t, msg, length, clipped)?;
                }
            }
            _ => {
                let v = raw(c, wire)?;
                let (kind, value) = match field {
                    Some(fd) => number(fd.kind, v),
                    None => (if wire == VARINT { "int" } else if wire == I32 { "fixed32" } else { "fixed64" }, PV::int(v)),
                };
                let name = name(cx);
                let (member, _) = self.member(cx, name);
                add(cx, member, kind, None, value);
            }
        }
        self.pos = c.at;
        Ok(None)
    }

    /// Why the file or the message ends inside a field, or the field is damaged; `Some` ends the step.
    fn stopped(&mut self, cx: &mut Cx, step: &Step, stop: (ErrorCode, &'static str)) -> Option<Flow> {
        self.flush(cx, step);
        // Go on after the innermost message with a known end.
        let hard = self.frames.iter().rposition(|f| f.limit == Limit::Hard && f.group == 0).filter(|i| *i > 0);
        let Some(at) = hard else { return Some(Flow::Fail(stop.0, stop.1)) };
        while self.frames.len() > at + 1 {
            let end = self.top().end;
            self.pop(cx, step, end);
        }
        let node = self.node(cx);
        error(cx, node, stop.0, stop.1);
        let end = self.top().end;
        self.pop(cx, step, end);
        self.pos = end;
        None
    }

    fn advance(&mut self, cx: &mut Cx, schema: &Schema, input: &Input) -> Flow {
        let step = Step { schema, source: input.span.source };
        self.forget();
        let end = input.span.offset + input.span.length;
        let w = match Window::of(input, self.pos, end) {
            Ok(w) => w,
            Err(()) => return ask(input, self.pos, self.win, end),
        };
        for _ in 0..input.budget.substeps.clamp(1, FIELDS_PER_STEP) {
            let (limit, declared) = (self.top().limit, self.top().end);
            let mut c = Cur { data: w.data, base: w.base, at: self.pos, end: declared.min(w.end).max(self.pos) };
            let stop = match self.field(cx, &step, &mut c) {
                Ok(None) => continue,
                Ok(Some(flow)) => return flow,
                Err(stop) => stop,
            };
            let why = match stop {
                Stop::More => {
                    self.win = next_window(self.win, self.pos, &w);
                    return ask(input, self.pos, self.win, end);
                }
                Stop::Cut if limit == Limit::Hard && declared <= w.end => (ErrorCode::Malformed, "a field goes past the end of its message"),
                Stop::Cut => return self.cut(cx, &step),
                Stop::Fail(code, message) => (code, message),
            };
            if let Some(flow) = self.stopped(cx, &step, why) {
                return flow;
            }
        }
        Flow::Again
    }

    fn cut(&mut self, cx: &mut Cx, step: &Step) -> Flow {
        let run = self.top().run.as_ref().map(|r| r.number);
        self.flush(cx, step);
        if let Some(node) = self.top().reps.iter().find(|r| Some(r.number) == run).and_then(|r| r.node) {
            error(cx, node, ErrorCode::Truncated, "more numbers may follow");
        }
        Flow::Fail(ErrorCode::Truncated, "the file ends inside a message")
    }
}

/// The numbers of a packed field: `Some(None)` if they do not fit, `None` if they are too many to be a value; and
/// where they begin.
type Packed = (Option<Option<Vec<u64>>>, u64);

fn packed(c: &mut Cur, t: Type, length: u64) -> Result<Packed, Stop> {
    let start = c.at;
    let size = size_of(t.wire());
    if size.is_some_and(|s| length % s != 0) {
        c.skip(length)?;
        return Ok((Some(None), start));
    }
    if length > KEEP_PACKED * size.unwrap_or(10) {
        c.skip(length)?;
        return Ok((None, start));
    }
    let b = c.take(length)?;
    if let Some(s) = size {
        return Ok((Some(Some(b.chunks_exact(s as usize).map(little).collect())), start));
    }
    let (mut rest, mut out) = (b, Vec::new());
    while !rest.is_empty() {
        let Varint::Is(n, used) = wire::varint(rest) else { return Ok((Some(None), start)) };
        out.push(n);
        rest = &rest[used..];
    }
    Ok((if out.len() as u64 > KEEP_PACKED { None } else { Some(Some(out)) }, start))
}

/// The window of a step, and where its source ends if that is before the node does.
pub(crate) struct Window<'a> {
    data: &'a [u8],
    base: u64,
    end: u64,
}

impl<'a> Window<'a> {
    /// `Err` if there is none and one is needed.
    pub(crate) fn of(input: &Input<'a>, pos: u64, end: u64) -> Result<Window<'a>, ()> {
        match input.windows.first() {
            Some(w) => {
                let short = (w.data.len() as u64) < w.range.length;
                Ok(Window { data: w.data, base: w.range.offset, end: if short { w.range.offset + w.data.len() as u64 } else { end } })
            }
            None if pos < end => Err(()),
            None => Ok(Window { data: &[], base: pos, end }),
        }
    }
}

/// A field that does not fit needs a larger window; the others are read in larger steps too.
pub(crate) fn grown(win: u64, stuck: bool) -> u64 {
    (win * 2).min(if stuck { MAX_WINDOW } else { WINDOW }).max(win)
}

/// The window after `w`: larger while reading goes on through the bytes, small again after a jump past them (a long
/// field skipped, such as the elements of a tensor), where it is not known that much more will be read.
pub(crate) fn next_window(win: u64, pos: u64, w: &Window) -> u64 {
    if pos > w.base + w.data.len() as u64 {
        return FIRST_WINDOW;
    }
    grown(win, pos == w.base)
}

pub(crate) fn ask(input: &Input, pos: u64, win: u64, end: u64) -> Flow {
    Flow::Wait(vec![PReq::Bytes { id: R_BYTES, ranges: vec![Range { source: input.span.source, offset: pos, length: win.min(end - pos) }] }])
}

#[derive(Default)]
pub struct Protobuf {
    live: Live<St>,
    schema: Schema,
}

fn root(cx: &mut Cx, schema: &Schema, input: &Input) -> Flow {
    let span = input.span;
    if span.length == 0 {
        return Flow::Fail(ErrorCode::Truncated, "the file is empty");
    }
    let init = message_init(schema.root.map_or(0, |r| r as u64 + 1), Limit::File, 0);
    let mut thunk = |init, kind| {
        let local = cx.ops.len() as u64;
        cx.ops.push(POp::Thunk { local, parent: NodeTarget::SelfNode, parser: "protobuf".into(), fixed: PFixed::Inherit, init, span, required: false, kind: Some(kind) });
    };
    thunk(init, "object");
    if is_onnx(schema) {
        thunk(onnx::init(), "array");
    }
    Flow::Done(span.length)
}

/// How deep the probe looks into messages, and after how many bytes of small fields it has seen enough.
const PROBE_DEPTH: usize = 4;
const PROBE_ENOUGH: u64 = 12 << 10;
/// The beginning of a text says whether it is one.
const PROBE_TEXT: usize = 64;

impl Protobuf {
    /// Could these be the first bytes of the field? `None`: no. False: there are fields that the schema does not have.
    fn fits(&self, field: &Field, b: &[u8], depth: usize) -> Option<bool> {
        match (field.kind, field.message) {
            // Another message, read as text, has its tags and lengths among the control characters.
            (Type::String, _) => b.iter().take(PROBE_TEXT).all(|c| *c >= 32 || (9..14).contains(c) || *c == 27).then_some(true),
            (Type::Message, Some(m)) if depth > 0 => {
                let (message, mut known) = (&self.schema.messages[m], true);
                let mut c = Cur { data: b, base: 0, at: 0, end: b.len() as u64 };
                while c.at < c.end {
                    let Ok((number, wire)) = c.tag() else { break };
                    let inner = message.field(number);
                    if matches!(wire, SGROUP | EGROUP) || inner.is_some_and(|f| wire != f.kind.wire() && !(wire == LEN && f.repeated && f.kind.packs())) {
                        return None;
                    }
                    known &= inner.is_some();
                    // The end of the bytes may be only that of the window.
                    let next = match wire {
                        LEN => c.varint(),
                        VARINT => c.varint().map(|_| 0),
                        w => Ok(size_of(w).unwrap_or(0)),
                    };
                    let Ok(n) = next else { break };
                    let rest = c.rest();
                    if let (LEN, Some(f)) = (wire, inner) {
                        known &= self.fits(f, &rest[..rest.len().min(usize::try_from(n).unwrap_or(usize::MAX))], depth - 1)?;
                    }
                    if c.skip(n).is_err() {
                        break;
                    }
                }
                Some(known)
            }
            _ => Some(true),
        }
    }
}

impl Plugin for Protobuf {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "protobuf",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            // A schema bundle profile (onnx, ...) chooses the plugin for a binary message, which has no signature. A text says that it is one.
            identification: Identification {
                extensions: vec![".pbtxt", ".prototxt", ".nntxt", ".textproto"],
                magic: vec![],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                // The weights of an ONNX tensor, in a file beside the model.
                claims: vec![Claim { anchor: "*.onnx", members: vec![("location", "*")], required: vec![], parts: None, tree: None, by_name: false, by_id: None }],
                container: None,
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+protobuf"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Protobuf::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.schema = match value {
            Value::Null => Schema::default(),
            Value::Bytes(b) => Schema::parse(b).ok().filter(|s| s.root.is_some()).ok_or(StepError { code: ErrorCode::Unsupported, message: "the fixed state is not a FileDescriptorSet that names its root message" })?,
            _ => return Err(StepError { code: ErrorCode::Unsupported, message: "the fixed state must be the bytes of a FileDescriptorSet" }),
        };
        Ok(())
    }

    /// Do the fields of the file fit the schema? Reads the start, and a little after each large field.
    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        let span = input.span;
        let end = span.offset + span.length;
        let read = |offset| Probe::Read(vec![(R_BYTES, Range { source: span.source, offset, length: (end - offset).min(4096) })]);
        if span.length == 0 {
            return Probe::Is(false);
        }
        let Some(w) = input.windows.first() else { return read(span.offset) };
        if w.range.offset == span.offset && !is_onnx(&self.schema) && text::is_text(w.data, w.data.len() as u64 == span.length) {
            return Probe::Is(self.schema.root.is_none_or(|r| text::fits(&self.schema, r, w.data)));
        }
        let Some(root) = self.schema.root.map(|r| &self.schema.messages[r]) else { return Probe::Unknown };
        let mut c = Cur { data: w.data, base: w.range.offset, at: w.range.offset, end };
        // A newer version of the format may have fields that the schema does not.
        let mut unknown = false;
        while c.at < end {
            let start = c.at;
            let field = c.tag().and_then(|(number, wire)| {
                let ok = match root.field(number) {
                    Some(f) => wire == f.kind.wire() || (wire == LEN && f.repeated && f.kind.packs()),
                    None => {
                        unknown = true;
                        !matches!(wire, SGROUP | EGROUP)
                    }
                };
                match wire {
                    LEN => {
                        let n = c.varint()?;
                        let b = c.rest();
                        let inside = &b[..b.len().min(usize::try_from(n).unwrap_or(usize::MAX))];
                        c.skip(n)?;
                        match root.field(number).map(|f| self.fits(f, inside, PROBE_DEPTH)) {
                            Some(None) => return Ok(false),
                            Some(Some(known)) => unknown |= !known,
                            None => {}
                        }
                    }
                    VARINT => c.varint().map(|_| ())?,
                    w => c.skip(size_of(w).unwrap_or(0))?,
                }
                Ok(ok)
            });
            match field {
                Ok(true) => {}
                Ok(false) | Err(Stop::Fail(..)) => return Probe::Is(false),
                // So many fields that fit are enough.
                Err(Stop::More) if start > span.offset + PROBE_ENOUGH && !unknown => return Probe::Is(true),
                Err(Stop::More) if start > w.range.offset && !unknown => return read(start),
                // The file may be cut.
                Err(Stop::Cut | Stop::More) => return Probe::Unknown,
            }
        }
        if unknown { Probe::Unknown } else { Probe::Is(true) }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        self.judged(offset, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        let schema = &self.schema;
        self.live.step(input, |cx, st| {
            // The message of a file can be text. (The tensors of ONNX are only looked for in the binary form.)
            if let St::Msg(m) = st {
                let first = m.depth == 0 && m.pos == input.span.offset && m.frames.len() == 1 && m.frames[0].limit == Limit::File && m.frames[0].members == 0;
                if let Some(w) = input.windows.first().filter(|w| first && w.range.offset == m.pos && !is_onnx(schema)) {
                    if text::is_text(w.data, w.data.len() as u64 == input.span.length || (w.data.len() as u64) < w.range.length) {
                        let frame = Frame::new(m.frames[0].msg, m.pos, m.pos + input.span.length, Limit::File);
                        *st = St::Text(text::Text::new(Msg { pos: m.pos, win: m.win, depth: 0, frames: vec![frame] }, w.data));
                    }
                }
            }
            step_of(st, cx, schema, input)
        })
    }
}

fn is_onnx(schema: &Schema) -> bool {
    schema.root.is_some_and(|r| schema.messages[r].name == onnx::MODEL)
}

fn step_of(st: &mut St, cx: &mut Cx, schema: &Schema, input: &Input) -> Flow {
    match st {
            St::Root => root(cx, schema, input),
            St::Msg(m) => m.advance(cx, schema, input),
            St::Text(t) => t.advance(cx, schema, input),
            St::Onnx(w) => w.advance(cx, input),
    }
}

export_plugin!(pparse_plugin_v1_protobuf, Protobuf);
