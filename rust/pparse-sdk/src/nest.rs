//! Trees of values that are inside each other, built from the front to the back by a parser that is a [`crate::walk::Walk`]. They have the
//! shape that `deref` reads (spec/step-contract.md, "Reading trees"): an `object` has `member` nodes, each with its value as the only
//! child, and an `array` has its items.

use alloc::vec;
use alloc::vec::Vec;
use pparse_msg::NodeTarget;

use crate::pool::{POp, PV, StateReader};
use crate::walk::Out;

/// Text, bytes and packed numbers up to this length are in the tree; longer ones stay in the file.
pub const INLINE: u64 = 1024;

#[derive(Clone, Copy)]
struct Level {
    object: bool,
    /// Which child of its parent (a member's only child is 0).
    ordinal: u64,
    /// Children so far.
    next: u64,
    /// The last member has no value yet.
    keyed: bool,
}

/// Where the parser is in the tree. The root has the top values as its children.
#[derive(Default)]
pub struct Nest {
    top: u64,
    levels: Vec<Level>,
    /// The nodes of the levels, and of their last members, in this output.
    names: Vec<(NodeTarget, Option<NodeTarget>)>,
}

impl Nest {
    /// For a root that has `top` children already.
    pub fn after(top: u64) -> Nest {
        Nest { top, ..Nest::default() }
    }

    /// For [`crate::walk::Walk::begin`].
    pub fn begin(&mut self) {
        self.names.clear();
    }

    pub fn depth(&self) -> usize {
        self.levels.len()
    }

    /// Values of the root that are at their end.
    pub fn top(&self) -> u64 {
        self.top
    }

    /// What the next value is a child of.
    pub fn parent(&mut self, out: &mut Out) -> NodeTarget {
        let mut at = |parent, ordinal| {
            let local = out.cx.ops.len() as u64;
            out.cx.ops.push(POp::At { local, parent, ordinal });
            NodeTarget::Local(local)
        };
        while let Some(l) = self.levels.get(self.names.len()) {
            let parent = self.names.last().map_or(NodeTarget::SelfNode, |(node, member)| member.unwrap_or(*node));
            let node = at(parent, l.ordinal);
            let member = if l.keyed { Some(at(node, l.next - 1)) } else { None };
            self.names.push((node, member));
        }
        self.names.last().map_or(NodeTarget::SelfNode, |(node, member)| member.unwrap_or(*node))
    }

    /// A member of the object that is open. Its value comes next.
    pub fn key(&mut self, out: &mut Out, key: PV) {
        let parent = self.parent(out);
        let member = out.add(parent, "member", None, key);
        if let (Some(l), Some(n)) = (self.levels.last_mut(), self.names.last_mut()) {
            (l.keyed, n.1) = (true, Some(member));
            l.next += 1;
        }
    }

    pub fn leaf(&mut self, out: &mut Out, kind: &'static str, at: Option<(u64, u64)>, value: PV) -> NodeTarget {
        let parent = self.parent(out);
        let node = out.add(parent, kind, at, value);
        self.passed();
        node
    }

    /// An `object` or an `array`. What comes next is in it, up to [`Nest::close`].
    pub fn open(&mut self, out: &mut Out, object: bool, at: Option<(u64, u64)>, value: PV) -> NodeTarget {
        self.begins(out, if object { "object" } else { "array" }, object, at, value)
    }

    /// A node of another kind that has children, up to [`Nest::close`].
    pub fn enter(&mut self, out: &mut Out, kind: &'static str, at: Option<(u64, u64)>, value: PV) -> NodeTarget {
        self.begins(out, kind, false, at, value)
    }

    fn begins(&mut self, out: &mut Out, kind: &'static str, object: bool, at: Option<(u64, u64)>, value: PV) -> NodeTarget {
        let parent = self.parent(out);
        let node = out.add(parent, kind, at, value);
        let ordinal = self.levels.last().map_or(self.top, |l| if l.object { 0 } else { l.next });
        self.levels.push(Level { object, ordinal, next: 0, keyed: false });
        self.names.push((node, None));
        node
    }

    pub fn close(&mut self) {
        let n = self.levels.len();
        self.levels.pop();
        self.names.truncate(n.saturating_sub(1));
        self.passed();
    }

    fn passed(&mut self) {
        match self.levels.last_mut() {
            Some(l) if l.object => {
                l.keyed = false;
                if let Some(n) = self.names.last_mut() {
                    n.1 = None;
                }
            }
            Some(l) => l.next += 1,
            None => self.top += 1,
        }
    }

    /// Text or bytes, `at` in the file; `data` has them if they are not too long.
    pub fn data(&mut self, out: &mut Out, kind: &'static str, at: (u64, u64), data: Option<&[u8]>) -> NodeTarget {
        let value = match data {
            None => PV::Span(out.place(at.0, at.1)),
            Some(b) if kind == "bytes" => out.cx.pool.bytes(b),
            Some(b) => out.text(b),
        };
        self.leaf(out, kind, Some(at), value)
    }

    /// Numbers that lie side by side: an `array` of them, or a `packed` leaf `{dtype, count}` if there are many. `more` is added to the value.
    pub fn packed(&mut self, out: &mut Out, t: Number, big: bool, at: (u64, u64), data: Option<&[u8]>, more: Vec<(&'static str, PV)>) {
        let Some(data) = data else {
            let mut value = vec![("dtype", PV::Str(t.name())), ("count", PV::int(at.1 / t.width()))];
            value.extend(more);
            self.leaf(out, "packed", Some(at), PV::map(value));
            return;
        };
        self.open(out, false, Some(at), if more.is_empty() { PV::Null } else { PV::map(more) });
        for b in data.chunks_exact(t.width() as usize) {
            let (kind, value) = t.read(b, big);
            self.leaf(out, kind, None, value);
        }
        self.close();
    }

    pub fn encode(&self) -> PV {
        let mut v = vec![PV::Str("nest"), PV::int(self.top)];
        for l in &self.levels {
            v.extend([PV::int(u64::from(l.object) + 2 * u64::from(l.keyed)), PV::int(l.ordinal), PV::int(l.next)]);
        }
        PV::List(v)
    }

    pub fn read(r: &mut StateReader) -> Option<Nest> {
        let v = r.list_value()?;
        let n = r_len(v)?.checked_sub(2)? / 3;
        let mut r = StateReader::new(v, "nest")?;
        let mut out = Nest::after(r.u64()?);
        for _ in 0..n {
            let flags = r.u64()?;
            out.levels.push(Level { object: flags & 1 > 0, keyed: flags & 2 > 0, ordinal: r.u64()?, next: r.u64()? });
        }
        Some(out)
    }
}

fn r_len(v: &pparse_cbor::Value) -> Option<usize> {
    if let pparse_cbor::Value::List(l) = v { Some(l.len()) } else { None }
}

/// A type of numbers that many of these formats have.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Number {
    Int(u64),
    Uint(u64),
    Float(u64),
    Bool(u64),
}

impl Number {
    /// In bytes.
    pub fn width(self) -> u64 {
        let (Number::Int(n) | Number::Uint(n) | Number::Float(n) | Number::Bool(n)) = self;
        n
    }

    pub fn name(self) -> &'static str {
        match self {
            Number::Int(1) => "I8",
            Number::Int(2) => "I16",
            Number::Int(4) => "I32",
            Number::Int(_) => "I64",
            Number::Uint(1) => "U8",
            Number::Uint(2) => "U16",
            Number::Uint(4) => "U32",
            Number::Uint(_) => "U64",
            Number::Float(4) => "F32",
            Number::Float(_) => "F64",
            Number::Bool(1) => "BOOL",
            Number::Bool(2) => "BOOL16",
            Number::Bool(4) => "BOOL32",
            Number::Bool(_) => "BOOL64",
        }
    }

    /// The kind and the value of a leaf. `b` has as many bytes as the type.
    pub fn read(self, b: &[u8], big: bool) -> (&'static str, PV) {
        let add = |n: u64, x: &u8| n << 8 | u64::from(*x);
        let n = if big { b.iter().fold(0, add) } else { b.iter().rev().fold(0, add) };
        match self {
            Number::Int(w) => {
                let free = 64 - 8 * w.clamp(1, 8) as u32;
                ("int", PV::Int((((n << free) as i64) >> free).into()))
            }
            Number::Uint(_) => ("int", PV::int(n)),
            Number::Float(4) => ("float", PV::Float32(n as u32)),
            Number::Float(_) => ("float", PV::Float64(n)),
            Number::Bool(_) => ("bool", PV::Bool(n != 0)),
        }
    }
}
