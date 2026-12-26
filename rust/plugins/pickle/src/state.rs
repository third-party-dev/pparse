//! What the symbolic machine keeps between steps, and its form as a Value for when the host saves it.

use crate::tree::{At, Emit, Frame};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::State;
use pparse_sdk::msg::Span;
use pparse_sdk::pool::*;

#[derive(Clone, Debug, PartialEq)]
pub enum It {
    /// What was dropped to stay bounded (`count` items).
    Elided(u64),
    Mark,
    None,
    Bool(bool),
    Int(i128),
    /// A long integer past 128 bits: little-endian two's complement bytes.
    Big(Vec<u8>),
    Float(u64),
    /// Text and bytes, and their offset in the source (0: the file has them in an escaped form).
    Str(Vec<u8>, u64),
    Bytes(Vec<u8>, u64),
    ByteArray(Vec<u8>, u64),
    /// A longer payload, left in the file: kind (0 text, 1 bytes, 2 integer), length, and offset in the
    /// source (0: the file has it in an escaped form).
    Long(u8, u64, u64),
    /// Containers: what is kept, and how many items there were.
    List(Vec<u32>, u64),
    Tuple(Vec<u32>, u64),
    Set(Vec<u32>, u64),
    Frozen(Vec<u32>, u64),
    Dict(Vec<(u32, u32)>, u64),
    Global(Vec<u8>, Vec<u8>),
    Call(u32, u32),
    /// Class, arguments, keyword arguments (0: none).
    NewObj(u32, u32, u32),
    Build(u32, u32),
    /// An object, and a dict or list of what was put in it.
    Items(u32, u32),
    Persid(u32),
    Ext(u64),
}

/// Items every machine has, at fixed places, so the commonest values cost no memory: a dropped item
/// (0), the mark, None, the booleans and the integers 0 to 255.
pub const ELIDED: u32 = 0;
pub const MARK: u32 = 1;
const NONE: u32 = 2;
const FALSE: u32 = 3;
const TRUE: u32 = 4;
const INTS: u32 = 5;
pub const FIXED: usize = INTS as usize + 256;

/// The limits, from the fixed state (not part of the message state).
#[derive(Clone, Copy)]
pub struct Limits {
    pub max_items: usize,
    pub max_children: usize,
    pub max_nodes: u64,
    /// Add an `op` child per opcode.
    pub ops: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_items: 1 << 20, max_children: 1 << 20, max_nodes: 1 << 21, ops: true }
    }
}

pub struct St {
    pub limits: Limits,
    pub pos: u64,
    pub win: u64,
    pub ops: u64,
    pub proto: u64,
    pub items: Vec<It>,
    pub stack: Vec<u32>,
    pub memo: Vec<u32>,
    /// The bytes of an array come next, not an opcode.
    pub inline: bool,
    /// Collecting did not make room: do not try again for every item.
    full: bool,
    /// After STOP: the tree being sent.
    pub emit: Option<Emit>,
    /// The machines of the pickles around this one: joblib writes an array of objects as a pickle of its own, read
    /// with a stack and memo of its own; its object goes into the array of the pickle around it at its STOP.
    pub outer: Vec<Outer>,
}

pub struct Outer {
    pub stack: Vec<u32>,
    pub memo: Vec<u32>,
    pub proto: u64,
    /// Where the pickle inside begins.
    pub start: u64,
}

/// An opcode makes at most so many items.
const OP_ITEMS: usize = 4;

fn fixed_items() -> Vec<It> {
    let mut v = vec![It::Elided(1), It::Mark, It::None, It::Bool(false), It::Bool(true)];
    v.extend((0..256).map(It::Int));
    v
}

impl St {
    pub fn new(start: u64, win: u64) -> St {
        St { limits: Limits::default(), pos: start, win, ops: 0, proto: 0, items: fixed_items(), stack: Vec::new(), memo: Vec::new(), inline: false, full: false, emit: None, outer: Vec::new() }
    }

    pub fn alloc(&mut self, it: It) -> u32 {
        match it {
            It::Mark => return MARK,
            It::None => return NONE,
            It::Bool(b) => return if b { TRUE } else { FALSE },
            It::Int(n @ 0..=255) => return INTS + n as u32,
            _ => {}
        }
        if self.items.len() >= self.limits.max_items + FIXED {
            return ELIDED;
        }
        self.items.push(it);
        (self.items.len() - 1) as u32
    }

    /// Makes room for the items of the next opcode. This gives items other numbers, so it is only for between two opcodes.
    pub fn make_room(&mut self) {
        let max = self.limits.max_items + FIXED;
        if self.items.len() + OP_ITEMS > max && !self.full {
            self.collect();
            self.full = self.items.len() > max / 8 * 7;
        }
    }

    /// Drops the items nothing reaches from the stack or the memo.
    fn collect(&mut self) {
        let mut live = vec![false; self.items.len()];
        live[..FIXED].fill(true);
        let outer = self.outer.iter().flat_map(|o| o.stack.iter().chain(o.memo.iter()));
        let mut work: Vec<u32> = self.stack.iter().chain(self.memo.iter()).chain(outer).copied().collect();
        while let Some(i) = work.pop() {
            if core::mem::replace(&mut live[i as usize], true) {
                continue;
            }
            self.items[i as usize].refs(|x| work.push(*x));
        }
        let mut map = vec![0u32; self.items.len()];
        let mut n = 0;
        for (i, l) in live.iter().enumerate() {
            if *l {
                map[i] = n;
                n += 1;
            }
        }
        let mut at = 0;
        self.items.retain(|_| {
            at += 1;
            live[at - 1]
        });
        for it in &mut self.items {
            it.refs(|x| *x = map[*x as usize]);
        }
        for x in self.stack.iter_mut().chain(self.memo.iter_mut()) {
            *x = map[*x as usize];
        }
        for o in &mut self.outer {
            for x in o.stack.iter_mut().chain(o.memo.iter_mut()) {
                *x = map[*x as usize];
            }
        }
    }

    /// The object the stream built.
    pub fn emit_top(&self) -> u32 {
        self.stack.last().copied().unwrap_or(ELIDED)
    }

    pub fn memo_set(&mut self, n: usize, item: u32) {
        if n >= self.limits.max_items {
            return;
        }
        if self.memo.len() <= n {
            self.memo.resize(n + 1, ELIDED);
        }
        self.memo[n] = item;
    }
}

impl It {
    /// Every item this one refers to.
    fn refs(&mut self, mut f: impl FnMut(&mut u32)) {
        match self {
            It::List(c, _) | It::Tuple(c, _) | It::Set(c, _) | It::Frozen(c, _) => c.iter_mut().for_each(f),
            It::Dict(c, _) => c.iter_mut().for_each(|(a, b)| {
                f(a);
                f(b);
            }),
            It::Call(a, b) | It::Build(a, b) | It::Items(a, b) => {
                f(a);
                f(b);
            }
            It::NewObj(a, b, c) => {
                f(a);
                f(b);
                f(c);
            }
            It::Persid(a) => f(a),
            _ => {}
        }
    }
}

// The saved form is one string of bytes: a Value per item would pass the item limit of a message.

fn put(out: &mut Vec<u8>, mut n: u128) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    put(out, b.len() as u128);
    out.extend_from_slice(b);
}

struct Rd<'a>(&'a [u8]);

impl<'a> Rd<'a> {
    fn n(&mut self) -> Option<u128> {
        let mut n = 0u128;
        let mut shift = 0;
        loop {
            let (b, rest) = self.0.split_first()?;
            self.0 = rest;
            n |= ((b & 0x7f) as u128).checked_shl(shift)?;
            if b & 0x80 == 0 {
                return Some(n);
            }
            shift += 7;
        }
    }
    fn u(&mut self) -> Option<u32> {
        self.n()?.try_into().ok()
    }
    fn l(&mut self) -> Option<u64> {
        self.n()?.try_into().ok()
    }
    fn bytes(&mut self) -> Option<Vec<u8>> {
        let n = self.l()? as usize;
        let (a, b) = (self.0.get(..n)?, self.0.get(n..)?);
        self.0 = b;
        Some(a.to_vec())
    }
    fn many<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.l()?;
        (0..n).map(|_| f(self)).collect()
    }
}

fn put_item(out: &mut Vec<u8>, it: &It) {
    let mut seq = |tag: u8, c: &[u32], total: u64| {
        out.push(tag);
        put(out, c.len() as u128);
        c.iter().for_each(|x| put(out, *x as u128));
        put(out, total as u128);
    };
    match it {
        It::List(c, t) => return seq(11, c, *t),
        It::Tuple(c, t) => return seq(12, c, *t),
        It::Set(c, t) => return seq(13, c, *t),
        It::Frozen(c, t) => return seq(14, c, *t),
        It::Call(a, b) => return seq(17, &[*a, *b], 0),
        It::NewObj(a, b, c) => return seq(18, &[*a, *b, *c], 0),
        It::Build(a, b) => return seq(19, &[*a, *b], 0),
        It::Persid(a) => return seq(20, &[*a], 0),
        It::Items(a, b) => return seq(22, &[*a, *b], 0),
        _ => {}
    }
    let mut num = |tag: u8, n: u128| {
        out.push(tag);
        put(out, n);
    };
    match it {
        It::Elided(c) => num(0, *c as u128),
        It::Mark => num(1, 0),
        It::None => num(2, 0),
        It::Bool(b) => num(3, *b as u128),
        It::Int(i) => num(4, ((i << 1) ^ (i >> 127)) as u128),
        It::Float(b) => num(6, *b as u128),
        It::Ext(c) => num(21, *c as u128),
        It::Big(b) => {
            out.push(5);
            put_bytes(out, b);
        }
        It::Str(b, at) | It::Bytes(b, at) | It::ByteArray(b, at) => {
            out.push(match it {
                It::Str(..) => 7,
                It::Bytes(..) => 8,
                _ => 9,
            });
            put_bytes(out, b);
            put(out, *at as u128);
        }
        It::Long(k, l, o) => {
            num(10, *k as u128);
            put(out, *l as u128);
            put(out, *o as u128);
        }
        It::Dict(c, t) => {
            num(15, c.len() as u128);
            for (a, b) in c {
                put(out, *a as u128);
                put(out, *b as u128);
            }
            put(out, *t as u128);
        }
        It::Global(m, n) => {
            out.push(16);
            put_bytes(out, m);
            put_bytes(out, n);
        }
        _ => {}
    }
}

fn get_item(r: &mut Rd) -> Option<It> {
    let tag = r.u()?;
    Some(match tag {
        0 => It::Elided(r.l()?),
        1 => r.n().map(|_| It::Mark)?,
        2 => r.n().map(|_| It::None)?,
        3 => It::Bool(r.n()? != 0),
        4 => {
            let z = r.n()?;
            It::Int((z >> 1) as i128 ^ -((z & 1) as i128))
        }
        5 => It::Big(r.bytes()?),
        6 => It::Float(r.l()?),
        7 => It::Str(r.bytes()?, r.l()?),
        8 => It::Bytes(r.bytes()?, r.l()?),
        9 => It::ByteArray(r.bytes()?, r.l()?),
        10 => It::Long(r.u()? as u8, r.l()?, r.l()?),
        15 => It::Dict(r.many(|r| Some((r.u()?, r.u()?)))?, r.l()?),
        16 => It::Global(r.bytes()?, r.bytes()?),
        21 => It::Ext(r.l()?),
        11..=20 | 22 => {
            let c = r.many(Rd::u)?;
            let t = r.l()?;
            match (tag, c.as_slice()) {
                (11, _) => It::List(c, t),
                (12, _) => It::Tuple(c, t),
                (13, _) => It::Set(c, t),
                (14, _) => It::Frozen(c, t),
                (17, [a, b]) => It::Call(*a, *b),
                (18, [a, b, k]) => It::NewObj(*a, *b, *k),
                (19, [a, b]) => It::Build(*a, *b),
                (20, [a]) => It::Persid(*a),
                (22, [a, b]) => It::Items(*a, *b),
                _ => return None,
            }
        }
        _ => return None,
    })
}

impl State for St {
    fn encode(&self, pool: &mut Pool) -> PV {
        let mut out = Vec::new();
        for n in [self.pos, self.win, self.ops, self.proto, self.full as u64 | (self.inline as u64) << 1, (self.items.len() - FIXED) as u64] {
            put(&mut out, n as u128);
        }
        self.items[FIXED..].iter().for_each(|it| put_item(&mut out, it));
        for l in [&self.stack, &self.memo] {
            put(&mut out, l.len() as u128);
            l.iter().for_each(|x| put(&mut out, *x as u128));
        }
        put(&mut out, self.outer.len() as u128);
        for o in &self.outer {
            for l in [&o.stack, &o.memo] {
                put(&mut out, l.len() as u128);
                l.iter().for_each(|x| put(&mut out, *x as u128));
            }
            put(&mut out, o.proto as u128);
            put(&mut out, o.start as u128);
        }
        if let Some(e) = &self.emit {
            put(&mut out, 1);
            put(&mut out, e.nodes as u128);
            put(&mut out, e.frames.len() as u128);
            for f in &e.frames {
                let (kind, a, b) = match f.at {
                    At::Base => (0, 0, 0),
                    At::Item(i) => (1, i, 0),
                    At::Member(i, p) => (2, i, p),
                };
                for n in [kind, a as u64, b as u64, f.ordinal, f.next] {
                    put(&mut out, n as u128);
                }
            }
        } else {
            put(&mut out, 0);
        }
        PV::List(vec![PV::Str("p"), pool.chunks(&out)])
    }

    fn decode(v: &Value, span: Span) -> Option<St> {
        let mut st = St::new(span.offset, crate::WINDOW);
        if *v == Value::Null {
            return Some(st);
        }
        let bytes = StateReader::new(v, "p")?.chunks()?;
        let r = &mut Rd(&bytes);
        st.pos = r.l()?;
        st.win = r.l()?;
        st.ops = r.l()?;
        st.proto = r.l()?;
        let flags = r.n()?;
        (st.full, st.inline) = (flags & 1 != 0, flags & 2 != 0);
        for _ in 0..r.l()? {
            st.items.push(get_item(r)?);
        }
        st.stack = r.many(Rd::u)?;
        st.memo = r.many(Rd::u)?;
        st.outer = r.many(|r| Some(Outer { stack: r.many(Rd::u)?, memo: r.many(Rd::u)?, proto: r.l()?, start: r.l()? }))?;
        if r.n()? != 0 {
            let nodes = r.l()?;
            let frames = r.many(|r| {
                let (kind, a, b) = (r.u()?, r.u()?, r.u()?);
                let at = match kind {
                    0 => At::Base,
                    1 => At::Item(a),
                    _ => At::Member(a, b),
                };
                Some(Frame { at, ordinal: r.l()?, next: r.l()? })
            })?;
            st.emit = Some(Emit { nodes, frames });
        }
        Some(st)
    }
}
