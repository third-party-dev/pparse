//! Sending the object as a tree of nodes, some per step.
//!
//! The walk is a stack of frames, one per node that can still get children. An item that is reachable in
//! several ways is sent once for each, so the number of nodes is limited.

use crate::state::{It, St};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::live::Cx;
use pparse_sdk::msg::{ErrorCode, NodeTarget, Span};
use pparse_sdk::pool::*;

const MAX_DEPTH: usize = 1000;
/// Keys that are not text: how deep and long a tuple is written out.
const KEY_DEPTH: usize = 4;
const KEY_ITEMS: usize = 64;

#[derive(Clone, Copy, PartialEq)]
pub enum At {
    /// The node that holds the object as a child.
    Base,
    Item(u32),
    /// A pair of a dict.
    Member(u32, u32),
}

pub struct Frame {
    pub at: At,
    /// Which child of the frame before it this node is.
    pub ordinal: u64,
    /// The next child to add.
    pub next: u64,
}

pub struct Emit {
    pub nodes: u64,
    pub frames: Vec<Frame>,
}

impl It {
    /// Child `i` of a container.
    fn child(&self, i: usize) -> Option<u32> {
        match self {
            It::List(c, _) | It::Tuple(c, _) | It::Set(c, _) | It::Frozen(c, _) => c.get(i).copied(),
            It::Call(a, b) | It::Build(a, b) | It::Items(a, b) => [*a, *b].get(i).copied(),
            It::NewObj(a, b, k) => [*a, *b, *k].get(i).copied().filter(|x| i < 2 || *x != 0),
            It::Persid(a) => (i == 0).then_some(*a),
            _ => None,
        }
    }

    /// Kept children, children in all, and what the container is (`None` for a list and a dict, which the
    /// node kinds say).
    fn container(&self) -> Option<(u64, u64, Option<&'static str>)> {
        let of = |c: usize, t: u64, name| Some((c as u64, t, name));
        match self {
            It::List(c, t) => of(c.len(), *t, None),
            It::Tuple(c, t) => of(c.len(), *t, Some("tuple")),
            It::Set(c, t) => of(c.len(), *t, Some("set")),
            It::Frozen(c, t) => of(c.len(), *t, Some("frozenset")),
            It::Dict(c, t) => of(c.len(), *t, None),
            It::Call(..) => of(2, 2, Some("call")),
            It::NewObj(_, _, k) => of(2 + (*k != 0) as usize, 2 + (*k != 0) as u64, Some("newobj")),
            It::Build(..) => of(2, 2, Some("build")),
            It::Items(..) => of(2, 2, Some("items")),
            It::Persid(_) => of(1, 1, Some("persid")),
            _ => None,
        }
    }
}

/// The value of a container node: null, its type, or `{type, elided}` when children are missing.
fn about(kind: Option<&'static str>, elided: u64) -> PV {
    let kind = kind.map_or(PV::Null, PV::Str);
    if elided == 0 { kind } else { PV::map(vec![("type", kind), ("elided", PV::int(elided))]) }
}

/// The value of an item that is not a container, its node kind and its span.
fn leaf(pool: &mut Pool, it: &It, source: u64) -> (&'static str, PV, Option<Span>) {
    let plain = |k, v| (k, v, None);
    let place = |b: &[u8], offset: u64| (offset != 0).then_some(Span { source, offset, length: b.len() as u64 });
    match it {
        It::None => plain("none", PV::Null),
        It::Bool(b) => plain("bool", PV::Bool(*b)),
        It::Int(n) => plain("int", PV::Int(*n)),
        It::Big(b) => plain("int", PV::map(vec![("little_endian_twos_complement", pool.bytes(b))])),
        It::Float(b) => plain("float", PV::Float64(*b)),
        It::Str(b, at) => ("string", pool.text(b), place(b, *at)),
        It::Bytes(b, at) => ("bytes", pool.bytes(b), place(b, *at)),
        It::ByteArray(b, at) => ("bytearray", pool.bytes(b), place(b, *at)),
        It::Long(k, length, offset) => {
            let kind = ["string", "bytes", "int"][(*k).min(2) as usize];
            if *offset == 0 {
                return plain(kind, PV::map(vec![("len", PV::int(*length))]));
            }
            let span = Span { source, offset: *offset, length: *length };
            (kind, PV::Span(span), Some(span))
        }
        It::Global(m, n) => plain("global", PV::map(vec![("module", pool.text(m)), ("name", pool.text(n))])),
        It::Ext(c) => plain("ext", PV::int(*c)),
        It::Mark => plain("mark", PV::Null),
        It::Elided(c) => plain("elided", PV::map(vec![("count", PV::int(*c))])),
        _ => plain("elided", PV::map(vec![("count", PV::int(1))])),
    }
}

/// A dict key as the value of its member: a scalar as itself, a tuple as a list, anything else by type and by which of the
/// dict's keys it is (`at`), so that two objects are not one key.
fn key(pool: &mut Pool, st: &St, item: u32, at: usize, source: u64, depth: usize) -> PV {
    let it = &st.items[item as usize];
    match it {
        It::Tuple(c, t) if depth < KEY_DEPTH && *t as usize <= KEY_ITEMS && c.len() as u64 == *t => {
            PV::List(c.iter().map(|x| key(pool, st, *x, at, source, depth + 1)).collect())
        }
        _ => match it.container() {
            Some((.., kind)) => PV::map(vec![("type", PV::Str(kind.unwrap_or("list"))), ("key", PV::int(at as u64))]),
            None => leaf(pool, it, source).1,
        },
    }
}

/// Adds nodes until the output has `max` ops or everything is sent (true). `base` is the node that
/// gets the object as a child.
pub fn send(cx: &mut Cx, st: &mut St, source: u64, max: usize) -> bool {
    let Some(mut emit) = st.emit.take() else { return true };
    // The names in this output of the nodes of the frames (the base frame's is made below).
    let mut names: Vec<NodeTarget> = Vec::new();
    let max = max.max(cx.ops.len() + emit.frames.len() + 16);
    while let Some(f) = emit.frames.last_mut() {
        if cx.ops.len() >= max {
            st.emit = Some(emit);
            return false;
        }
        let i = f.next as usize;
        let (kept, total, kind) = match f.at {
            At::Base | At::Member(..) => (1, 1, None),
            At::Item(x) => st.items[x as usize].container().unwrap_or((0, 0, None)),
        };
        let more = f.next < kept;
        let full = more && emit.nodes >= st.limits.max_nodes && matches!(f.at, At::Item(_));
        if !more || full {
            let (next, last) = (f.next, emit.frames.len() - 1);
            if full {
                // This also stops the containers around it.
                emit.nodes = u64::MAX;
                let node = name(cx, &emit.frames, &mut names, st, last);
                cx.ops.push(POp::Set { node, path: vec![], value: about(kind, total - next) });
            }
            emit.frames.pop();
            names.truncate(last);
            continue;
        }
        f.next += 1;
        let at = f.at;
        let ordinal = f.next - 1;
        let last = emit.frames.len() - 1;
        let parent = name(cx, &emit.frames, &mut names, st, last);
        emit.nodes = emit.nodes.saturating_add(1);
        let local = cx.ops.len() as u64;
        let item = match at {
            At::Base => st.emit_top(),
            At::Member(d, p) => match &st.items[d as usize] {
                It::Dict(c, _) => c[p as usize].1,
                _ => 0,
            },
            At::Item(x) => match &st.items[x as usize] {
                It::Dict(c, _) => {
                    let value = key(cx.pool, st, c[i].0, i, source, 0);
                    cx.ops.push(POp::Add { local, parent, kind: "member", span: None, value });
                    emit.frames.push(Frame { at: At::Member(x, i as u32), ordinal, next: 0 });
                    names.push(NodeTarget::Local(local));
                    continue;
                }
                it => it.child(i).unwrap_or(0),
            },
        };
        let it = &st.items[item as usize];
        // An object can contain itself.
        let within = emit.frames.len() >= MAX_DEPTH || emit.frames.iter().any(|f| f.at == At::Item(item));
        match it.container().filter(|_| !within) {
            Some((kept, total, kind)) => {
                let node = if matches!(it, It::Dict(..)) { "object" } else { "array" };
                cx.ops.push(POp::Add { local, parent, kind: node, span: None, value: about(kind, total - kept) });
                emit.frames.push(Frame { at: At::Item(item), ordinal, next: 0 });
                names.push(NodeTarget::Local(local));
            }
            None => {
                let (kind, value, span) = leaf(cx.pool, it, source);
                cx.ops.push(POp::Add { local, parent, kind, span, value });
            }
        }
    }
    if emit.nodes == u64::MAX {
        cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Limit, message: "the object has more nodes than are shown" });
    }
    true
}

/// The node of frame `i` in this output.
fn name(cx: &mut Cx, frames: &[Frame], names: &mut Vec<NodeTarget>, st: &St, i: usize) -> NodeTarget {
    while names.len() <= i {
        let f = &frames[names.len()];
        let target = match names.last() {
            None if !st.limits.ops => NodeTarget::SelfNode,
            parent => {
                let local = cx.ops.len() as u64;
                cx.ops.push(POp::At { local, parent: parent.copied().unwrap_or(NodeTarget::SelfNode), ordinal: f.ordinal });
                NodeTarget::Local(local)
            }
        };
        names.push(target);
    }
    names[i]
}
