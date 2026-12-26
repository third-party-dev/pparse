//! What the plugin keeps between steps, and its form as a Value for when the host saves it.

use crate::FIRST_WINDOW;
use crate::lexer::{Lexer, Mode};
use crate::pool::{PV, Pool};
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::msg::Span;

/// What the node itself is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Doc = 0,
    Object = 1,
    Array = 2,
}

/// What the next token has to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// The node's own value or bracket.
    Start = 0,
    /// The first member or item, or the closing bracket.
    First = 1,
    /// A comma or the closing bracket.
    After = 2,
    /// A member or item.
    Next = 3,
    Colon = 4,
    /// A member's value.
    Value = 5,
    /// Nothing: the document's value has ended.
    Tail = 6,
    /// Anything: lexing through a container that is not parsed.
    Skip = 7,
}

/// A key whose value has not begun.
pub struct Key {
    pub start: u64,
    pub end: u64,
    /// `None` for a key too long to keep.
    pub text: Option<Vec<u8>>,
    pub hash: Option<(u64, u64)>,
}

/// The latest member with a key.
#[derive(Clone, Copy)]
pub struct Seen {
    pub ordinal: u64,
    /// The step that added it, and its local there.
    pub step: u64,
    pub local: u64,
}

/// The member a container is the value of.
#[derive(Clone, Copy)]
pub struct MemberAt {
    pub start: u64,
    pub hash: Option<(u64, u64)>,
}

/// A container the parser is inside of.
pub struct Frame {
    pub object: bool,
    /// The container is the node being parsed.
    pub own: bool,
    pub start: u64,
    /// Ordinal in the parent container: of the member, if there is one, else of the container.
    pub ordinal: u64,
    pub member: Option<MemberAt>,
    /// Ordinal of the next child.
    pub next: u64,
    pub keys: BTreeMap<(u64, u64), Seen>,
    /// The step the locals below are for.
    pub named: u64,
    pub local: u64,
    pub member_local: u64,
    /// The step that added the container, and the place of its `add` op there (the member's is the
    /// one before).
    pub made: u64,
    pub op: usize,
}

impl Frame {
    pub fn new(object: bool, start: u64) -> Frame {
        Frame {
            object,
            own: false,
            start,
            ordinal: 0,
            member: None,
            next: 0,
            keys: BTreeMap::new(),
            named: 0,
            local: 0,
            member_local: 0,
            made: 0,
            op: 0,
        }
    }
}

pub struct St {
    pub role: Part,
    pub shallow: bool,
    pub phase: Phase,
    pub lex: Lexer,
    pub key: Option<Key>,
    /// Outermost first.
    pub frames: Vec<Frame>,
    /// Where the document's value ended.
    pub value_end: u64,
    pub skip_from: u64,
    pub skip_depth: u64,
    pub skip_object: bool,
    /// The size of the next window request.
    pub window: u64,
    /// Steps since the state was made or decoded, from 1; tells the locals of one step from those of
    /// another.
    pub step: u64,
}

/// Keys per byte string of a saved key table (a byte string may be 16 MiB).
const KEYS_PER_CHUNK: usize = 1 << 19;
const KEY_BYTES: usize = 24;

fn n(x: u64) -> PV {
    PV::Int(x as i128)
}

fn hash_pv(h: Option<(u64, u64)>) -> PV {
    h.map_or(PV::Null, |(a, b)| PV::List(vec![n(a), n(b)]))
}

/// Reads the items of a list in order.
struct Items<'a, 'b>(core::slice::Iter<'b, Value<'a>>);

impl<'a, 'b> Items<'a, 'b> {
    fn of(v: &'b Value<'a>) -> Option<Self> {
        if let Value::List(l) = v { Some(Items(l.iter())) } else { None }
    }
    fn int(&mut self) -> Option<u64> {
        match self.0.next()? {
            Value::Int(i) => u64::try_from(*i).ok(),
            _ => None,
        }
    }
    fn flag(&mut self) -> Option<bool> {
        if let Value::Bool(b) = self.0.next()? { Some(*b) } else { None }
    }
    /// The next item, `None` inside if it is null.
    fn optional(&mut self) -> Option<Option<&'b Value<'a>>> {
        let v = self.0.next()?;
        Some((*v != Value::Null).then_some(v))
    }
    fn hash(&mut self) -> Option<Option<(u64, u64)>> {
        let Some(v) = self.optional()? else { return Some(None) };
        let mut i = Items::of(v)?;
        Some(Some((i.int()?, i.int()?)))
    }
}

fn bytes<'a>(v: &Value<'a>) -> Option<&'a [u8]> {
    if let Value::Bytes(b) = v { Some(b) } else { None }
}

impl St {
    pub fn new(role: Part, shallow: bool, pos: u64) -> St {
        St {
            role,
            shallow,
            phase: Phase::Start,
            lex: Lexer::new(pos),
            key: None,
            frames: Vec::new(),
            value_end: 0,
            skip_from: 0,
            skip_depth: 0,
            skip_object: false,
            window: FIRST_WINDOW,
            step: 0,
        }
    }

    /// The first step's state (the init state) or a state this plugin saved.
    pub fn decode(v: &Value, span: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::new(Part::Doc, false, span.offset));
        }
        let Value::List(items) = v else { return None };
        match items.as_slice() {
            [Value::Text("init"), Value::Text(mode), Value::Bool(shallow)] => {
                let role = match *mode {
                    "doc" => Part::Doc,
                    "object" => Part::Object,
                    "array" => Part::Array,
                    _ => return None,
                };
                Some(St::new(role, *shallow, span.offset))
            }
            [Value::Text("s"), rest @ ..] => St::restore(Items(rest.iter())),
            _ => None,
        }
    }

    fn restore(mut i: Items) -> Option<St> {
        let role = match i.int()? {
            0 => Part::Doc,
            1 => Part::Object,
            2 => Part::Array,
            _ => return None,
        };
        let shallow = i.flag()?;
        let phase = match i.int()? {
            0 => Phase::Start,
            1 => Phase::First,
            2 => Phase::After,
            3 => Phase::Next,
            4 => Phase::Colon,
            5 => Phase::Value,
            6 => Phase::Tail,
            7 => Phase::Skip,
            _ => return None,
        };
        let mut st = St::new(role, shallow, 0);
        st.phase = phase;
        st.lex.pos = i.int()?;
        st.lex.mode = Mode::from_u64(i.int()?)?;
        st.lex.tok_start = i.int()?;
        st.lex.esc = i.int()? as u8;
        st.lex.hex = i.int()? as u32;
        st.lex.hi = i.int()? as u32;
        st.lex.overflow = i.flag()?;
        st.lex.float = i.flag()?;
        st.lex.buf = bytes(i.0.next()?)?.to_vec();
        st.value_end = i.int()?;
        st.skip_from = i.int()?;
        st.skip_depth = i.int()?;
        st.skip_object = i.flag()?;
        st.window = i.int()?;
        if let Some(v) = i.optional()? {
            let mut k = Items::of(v)?;
            st.key = Some(Key {
                start: k.int()?,
                end: k.int()?,
                text: match k.optional()? {
                    Some(t) => Some(bytes(t)?.to_vec()),
                    None => None,
                },
                hash: k.hash()?,
            });
        }
        for v in Items::of(i.0.next()?)?.0 {
            let mut f = Items::of(v)?;
            let mut frame = Frame::new(f.flag()?, 0);
            frame.own = f.flag()?;
            frame.start = f.int()?;
            frame.ordinal = f.int()?;
            frame.next = f.int()?;
            if let Some(m) = f.optional()? {
                let mut m = Items::of(m)?;
                frame.member = Some(MemberAt { start: m.int()?, hash: m.hash()? });
            }
            for chunk in f.0 {
                for c in bytes(chunk)?.chunks_exact(KEY_BYTES) {
                    let w = |i: usize| c[i..i + 8].iter().rev().fold(0u64, |v, b| v << 8 | *b as u64);
                    frame.keys.insert((w(0), w(8)), Seen { ordinal: w(16), step: 0, local: 0 });
                }
            }
            st.frames.push(frame);
        }
        // Tokens inside a container need one.
        let inside = !matches!(phase, Phase::Start | Phase::Tail);
        (inside != st.frames.is_empty()).then_some(st)
    }

    pub fn encode(&self, pool: &mut Pool) -> PV {
        let lex = &self.lex;
        let buf = PV::Bytes(pool.add_slice(&lex.buf));
        let key = self.key.as_ref().map_or(PV::Null, |k| {
            let text = k.text.as_ref().map_or(PV::Null, |t| PV::Bytes(pool.add_slice(t)));
            PV::List(vec![n(k.start), n(k.end), text, hash_pv(k.hash)])
        });
        let mut frames = Vec::with_capacity(self.frames.len());
        for f in &self.frames {
            let member = f.member.map_or(PV::Null, |m| PV::List(vec![n(m.start), hash_pv(m.hash)]));
            let mut frame = vec![PV::Bool(f.object), PV::Bool(f.own), n(f.start), n(f.ordinal), n(f.next), member];
            let mut keys = f.keys.iter();
            for _ in 0..f.keys.len().div_ceil(KEYS_PER_CHUNK) {
                let mut chunk = Vec::new();
                for ((a, b), seen) in keys.by_ref().take(KEYS_PER_CHUNK) {
                    for w in [*a, *b, seen.ordinal] {
                        chunk.extend_from_slice(&w.to_le_bytes());
                    }
                }
                frame.push(PV::Bytes(pool.add(chunk)));
            }
            frames.push(PV::List(frame));
        }
        PV::List(vec![
            PV::Str("s"),
            n(self.role as u64),
            PV::Bool(self.shallow),
            n(self.phase as u64),
            n(lex.pos),
            n(lex.mode as u64),
            n(lex.tok_start),
            n(lex.esc as u64),
            n(lex.hex as u64),
            n(lex.hi as u64),
            PV::Bool(lex.overflow),
            PV::Bool(lex.float),
            buf,
            n(self.value_end),
            n(self.skip_from),
            n(self.skip_depth),
            PV::Bool(self.skip_object),
            n(self.window),
            key,
            PV::List(frames),
        ])
    }
}
