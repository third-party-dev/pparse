//! Parsers of what divides a disk (spec/disks.md). The parser reads the table as if the disk were in memory ([`File`]) and says what is where ([`Layout`]); this adds the nodes, and asks what is in each
//! part. The first child of the root is the table, and child number N is part N, so that a place in the tree and a path with `id.index=N` lead to the same part.

use alloc::vec;
use alloc::vec::Vec;
use core::marker::PhantomData;
use pparse_cbor::Value;
use pparse_msg::*;

use crate::live::{Cx, Flow, Live, State};
use crate::pool::{POp, PReq, PV, Pool, StateReader};
use crate::reads::{Miss, Reads};
use crate::walk::{File, Stop};

const R_BYTES: u64 = 1;
const R_IDENT: u64 = 1 << 32;
/// Nodes of one step.
const NODES: usize = 32;
/// Where a disk that is a disc as well has its first descriptor, and how that begins. An ISO 9660 image that also starts from a USB stick has partition tables in front, which are the smaller part of what it is: the judges
/// of those tables leave it to the parser of the disc.
pub const DISC: (u64, u64) = (32768, 7);

/// Is it the mark of ISO 9660 or of UDF?
pub fn is_disc(b: &[u8]) -> bool {
    matches!(b, b"\x01CD001\x01" | b"\0BEA01\x01")
}

/// Of one kind of overlap between the parts, only so much is worth being said.
pub const OVERLAPS: &str = "it overlaps another part";

/// What a node says, before there is an output to say it in.
#[derive(Clone, Debug, PartialEq)]
pub enum Say {
    Int(u64),
    Yes,
    Word(&'static str),
    Text(Vec<u8>),
    Words(Vec<&'static str>),
    /// A number that can be negative, such as a time before 1970.
    Num(i128),
    Bytes(Vec<u8>),
    Texts(Vec<Vec<u8>>),
    Ints(Vec<u64>),
    /// Names that come from the disk.
    Map(Vec<(Vec<u8>, Say)>),
}

impl Say {
    pub fn value(&self, pool: &mut Pool) -> PV {
        match self {
            Say::Int(n) => PV::int(*n),
            Say::Yes => PV::Bool(true),
            Say::Word(w) => PV::Str(w),
            Say::Text(t) => pool.text(t),
            Say::Words(w) => PV::List(w.iter().map(|w| PV::Str(w)).collect()),
            Say::Num(n) => PV::Int(*n),
            Say::Bytes(b) => pool.bytes(b),
            Say::Texts(t) => PV::List(t.iter().map(|t| pool.text(t)).collect()),
            Say::Ints(n) => PV::List(n.iter().map(|n| PV::int(*n)).collect()),
            Say::Map(m) => PV::Map(m.iter().map(|(k, v)| (pool.text(k), v.value(pool))).collect()),
        }
    }
}

pub type Fields = Vec<(&'static str, Say)>;

/// A child of the root.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// A part whose bytes are looked at, or an area.
    pub part: bool,
    pub value: Fields,
    /// Offset and length on the disk, which can end before it.
    pub at: Option<(u64, u64)>,
    pub error: Option<(ErrorCode, &'static str)>,
}

impl Item {
    pub fn area(word: &'static str, at: (u64, u64)) -> Item {
        Item { part: false, value: vec![("area", Say::Word(word))], at: Some(at), error: None }
    }
    pub fn part(value: Fields, at: Option<(u64, u64)>) -> Item {
        Item { part: true, value, at, error: None }
    }
    /// A place in the table without a part.
    pub fn unused(index: u64) -> Item {
        Item { part: false, value: vec![("area", Say::Word("unused")), ("index", Say::Int(index))], at: None, error: None }
    }
    /// The first error stays.
    pub fn error(&mut self, code: ErrorCode, message: &'static str) {
        self.error.get_or_insert((code, message));
    }
}

#[derive(Default)]
pub struct Layout {
    pub root: Fields,
    pub items: Vec<Item>,
    /// Errors of the root.
    pub errors: Vec<(ErrorCode, &'static str)>,
}

impl Layout {
    /// Add what nothing is said of as areas `gap`, on a disk of `length` bytes.
    pub fn gaps(&mut self, length: u64) {
        let mut taken: Vec<(u64, u64)> = self.items.iter().filter_map(|i| i.at).collect();
        taken.sort_unstable();
        let mut at = 0;
        for (from, n) in taken.into_iter().chain([(length, 0)]) {
            if from.min(length) > at {
                self.items.push(Item::area("gap", (at, from.min(length) - at)));
            }
            at = at.max(from.saturating_add(n));
        }
    }

    /// Parts that share bytes with one that begins before them get an error. `skip` says which of the items don't count.
    pub fn overlaps(&mut self, skip: impl Fn(&Item) -> bool) {
        let mut order: Vec<(u64, u64, usize)> = self.items.iter().enumerate().filter(|(_, i)| i.part && !skip(i)).filter_map(|(n, i)| i.at.map(|(o, l)| (o, l, n))).collect();
        order.sort_unstable();
        let mut end = 0;
        for (from, n, i) in order {
            if from < end && n > 0 {
                self.items[i].error(ErrorCode::Malformed, OVERLAPS);
            }
            end = end.max(from.saturating_add(n));
        }
    }
}

/// The parser of a table.
pub trait Table {
    /// What is on the disk. It is called again when more was read, so it is only made of the bytes.
    fn read(f: &File) -> Result<Layout, Stop>;
}

struct St<T> {
    reads: Reads,
    /// The children that are there already.
    done: usize,
    layout: Option<Layout>,
    table: PhantomData<T>,
}

impl<T> State for St<T> {
    fn decode(v: &Value, _: Span) -> Option<Self> {
        let (reads, done) = match v {
            Value::Null => (Reads::default(), 0),
            v => {
                let mut r = StateReader::new(v, "disk")?;
                (Reads::read(&mut r)?, r.u64()? as usize)
            }
        };
        Some(St { reads, done, layout: None, table: PhantomData })
    }
    fn encode(&self, pool: &mut Pool) -> PV {
        PV::List(vec![PV::Str("disk"), self.reads.encode(pool), PV::int(self.done as u64)])
    }
}

/// The running nodes of a plugin whose table is `T`.
pub struct Disk<T>(Live<St<T>>);

impl<T> Default for Disk<T> {
    fn default() -> Self {
        Disk(Live::default())
    }
}

fn step<T: Table>(cx: &mut Cx, st: &mut St<T>, input: &Input) -> Flow {
    let span = input.span;
    st.reads.take(input, R_BYTES, span.offset + span.length);
    let f = File::new(&st.reads, span.offset, span.length);
    let end = f.end();
    if st.layout.is_none() {
        st.layout = Some(match T::read(&f) {
            Ok(l) => l,
            Err(Stop::Miss(Miss::Need)) => return st.reads.ask(input, R_BYTES),
            Err(Stop::Miss(Miss::Cut)) => return Flow::Fail(ErrorCode::Truncated, "the disk ends inside its table"),
            Err(Stop::Bad(code, message)) => return Flow::Fail(code, message),
        });
    }
    let Some(l) = &st.layout else { return Flow::Again };
    // Where the bytes of an item are, as far as they are there.
    let place = |i: &Item| i.at.filter(|(o, _)| *o < end).map(|(o, n)| Span { source: span.source, offset: span.offset + o, length: n.min(end - o) });
    let from = st.done.min(l.items.len());
    let some = &l.items[from..l.items.len().min(from + NODES)];
    if input.replies.is_empty() {
        let name = cx.pool.file_name(b"");
        let asks: Vec<PReq> = some
            .iter()
            .enumerate()
            .filter(|(_, i)| i.part)
            .filter_map(|(n, i)| place(i).filter(|s| s.length > 0).map(|s| PReq::Identify { id: R_IDENT + n as u64, name, range: Range { source: s.source, offset: s.offset, length: s.length } }))
            .collect();
        if !asks.is_empty() {
            return Flow::Wait(asks);
        }
    }
    let me = NodeTarget::SelfNode;
    if from == 0 {
        let root = l.root.iter().map(|(k, v)| (*k, v.value(cx.pool))).collect();
        cx.ops.push(POp::Set { node: me, path: Vec::new(), value: PV::map(root) });
        cx.ops.extend(l.errors.iter().map(|(code, message)| POp::Error { node: me, code: *code, message }));
    }
    for (n, i) in some.iter().enumerate() {
        let (local, at) = (cx.ops.len() as u64, place(i));
        let value = PV::map(i.value.iter().map(|(k, v)| (*k, v.value(cx.pool))).collect());
        cx.ops.push(POp::Add { local, parent: me, kind: if i.part { "entry" } else { "area" }, span: at, value });
        let here = NodeTarget::Local(local);
        if let (Some(span), Some((parser, fixed))) = (at, cx.pool.identified(input, R_IDENT + n as u64)) {
            cx.ops.push(POp::Thunk { local: local + 1, parent: here, parser, fixed, init: PV::Null, span, required: false, kind: None });
        }
        let cut = i.part && i.at.is_some_and(|(o, n)| at.map_or(n > 0, |s| s.length < n) && o.saturating_add(n) > end);
        if let Some((code, message)) = i.error.or(cut.then_some((ErrorCode::Truncated, "the disk ends before this part does"))) {
            cx.ops.push(POp::Error { node: here, code, message });
        }
    }
    st.done = from + some.len();
    if st.done < l.items.len() { Flow::Again } else { Flow::Done(end) }
}

impl<T: Table> Disk<T> {
    pub fn step<'a>(&'a mut self, input: &Input) -> Output<'a> {
        self.0.step(input, |cx, st| step(cx, st, input))
    }
}
