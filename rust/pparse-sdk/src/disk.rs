//! Parsers of what divides a disk (spec/disks.md). The parser reads the table as if the disk were in memory ([`File`]) and says what is where ([`Layout`]); this adds the nodes, and asks what is in each
//! part. The first child of the root is the table, and child number N is part N, so that a place in the tree and a path with `id.index=N` lead to the same part.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::marker::PhantomData;
use pparse_cbor::Value;
use pparse_msg::*;

use crate::context::Mapping;
use crate::live::{Cx, Flow, Live, State};
use crate::pool::{POp, PReq, PV, Pool, StateReader};
use crate::reads::{Miss, Reads};
use crate::walk::{File, Stop, bad};

const R_BYTES: u64 = 1;
const R_IDENT: u64 = 1 << 32;
const R_DERIVE: u64 = 2 << 32;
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
    No,
    Word(&'static str),
    Text(Vec<u8>),
    Words(Vec<&'static str>),
    /// A number that can be negative, such as a time before 1970.
    Num(i128),
    Bytes(Vec<u8>),
    Texts(Vec<Vec<u8>>),
    Ints(Vec<u64>),
    All(Vec<Say>),
    /// Names that come from the disk.
    Map(Vec<(Vec<u8>, Say)>),
}

impl Say {
    pub fn value(&self, pool: &mut Pool) -> PV {
        match self {
            Say::Int(n) => PV::int(*n),
            Say::Yes => PV::Bool(true),
            Say::No => PV::Bool(false),
            Say::Word(w) => PV::Str(w),
            Say::Text(t) => pool.text(t),
            Say::Words(w) => PV::List(w.iter().map(|w| PV::Str(w)).collect()),
            Say::Num(n) => PV::Int(*n),
            Say::Bytes(b) => pool.bytes(b),
            Say::Texts(t) => PV::List(t.iter().map(|t| pool.text(t)).collect()),
            Say::Ints(n) => PV::List(n.iter().map(|n| PV::int(*n)).collect()),
            Say::All(l) => PV::List(l.iter().map(|v| v.value(pool)).collect()),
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
    /// Its bytes are those of such a disk, below a node of the kind `data`.
    pub made: Option<Made>,
    /// It has no entry: it is what the root stands for.
    pub bare: bool,
    pub error: Option<(ErrorCode, &'static str)>,
    /// More errors, whose text is made of what was read.
    pub said: Vec<(ErrorCode, String)>,
}

impl Item {
    pub fn area(word: &'static str, at: (u64, u64)) -> Item {
        Item { part: false, value: vec![("area", Say::Word(word))], at: Some(at), made: None, bare: false, error: None, said: Vec::new() }
    }
    pub fn part(value: Fields, at: Option<(u64, u64)>) -> Item {
        Item { part: true, value, at, made: None, bare: false, error: None, said: Vec::new() }
    }
    pub fn made(value: Fields, made: Made) -> Item {
        Item { made: Some(made), ..Item::part(value, None) }
    }
    /// The bytes of the root: those of the disk that an image is made for, which is an entry as well.
    pub fn whole(made: Made) -> Item {
        Item { part: false, bare: true, ..Item::made(Vec::new(), made) }
    }
    /// A place in the table without a part.
    pub fn unused(index: u64) -> Item {
        Item { part: false, value: vec![("area", Say::Word("unused")), ("index", Say::Int(index))], at: None, made: None, bare: false, error: None, said: Vec::new() }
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
    /// More of them, whose text is made of what was read.
    pub said: Vec<(ErrorCode, String)>,
    /// Where it ends, if that is known and the file can go on with something else.
    pub end: Option<u64>,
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

/// A disk that is nowhere in one piece: the plugin says where its bytes are when somebody reads them ([`Table::map`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub length: u64,
    /// What its source is called in a path.
    pub name: &'static str,
    /// What [`Table::map`] has to know: numbers, lists of numbers and texts.
    pub params: Fields,
}

/// The params of a made disk, as its plugin gets them back.
#[derive(Default)]
struct Params {
    ints: Vec<(String, Vec<u64>)>,
    texts: Vec<(String, String)>,
}

impl Params {
    fn new(v: &Value) -> Params {
        let int = |v: &Value| if let Value::Int(n) = v { u64::try_from(*n).ok() } else { None };
        let mut out = Params::default();
        let Value::Map(m) = v else { return out };
        for (k, v) in m {
            let Value::Text(k) = k else { continue };
            match v {
                Value::Text(t) => out.texts.push(((*k).into(), (*t).into())),
                Value::List(l) => out.ints.push(((*k).into(), l.iter().filter_map(int).collect())),
                v => out.ints.push(((*k).into(), int(v).into_iter().collect())),
            }
        }
        out
    }
}

/// What is asked about a [`Made`] disk: where are the bytes from `offset` on, of which `length` are wanted?
pub struct Ask<'a> {
    pub offset: u64,
    pub length: u64,
    params: &'a Params,
}

impl Ask<'_> {
    pub fn ints(&self, key: &str) -> &[u64] {
        self.params.ints.iter().find(|(k, _)| k == key).map_or(&[], |(_, v)| v)
    }
    pub fn int(&self, key: &str) -> u64 {
        self.ints(key).first().copied().unwrap_or(0)
    }
    pub fn text(&self, key: &str) -> &str {
        self.params.texts.iter().find(|(k, _)| k == key).map_or("", |(_, v)| v)
    }
    /// The length of the disk.
    pub fn size(&self) -> u64 {
        self.int("map")
    }
}

/// Some bytes of a disk, and where they are.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub length: u64,
    pub from: Src,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Src {
    /// The number of a file, 0 for the image itself, and the offset in it.
    File(usize, u64),
    Zeros,
    /// The byte `ff`: what a flash chip has where nothing was written.
    Ones,
    /// What a codec with this `format` makes of a range of a file, without the first `skip` bytes.
    Packed { codec: &'static str, format: Option<&'static str>, file: usize, offset: u64, length: u64, skip: u64 },
    /// The same with all params of the codec.
    Coded { codec: &'static str, params: Value<'static>, file: usize, offset: u64, length: u64, skip: u64 },
    Missing(ErrorCode, String),
}

/// Add a place, as one with the last if it goes on there.
pub fn add_place(to: &mut Vec<Place>, p: Place) {
    if p.length == 0 {
        return;
    }
    if let Some(last) = to.last_mut() {
        let joins = match (&last.from, &p.from) {
            (Src::File(a, x), Src::File(b, y)) => a == b && x + last.length == *y,
            (Src::Zeros, Src::Zeros) | (Src::Ones, Src::Ones) => true,
            (Src::Missing(a, x), Src::Missing(b, y)) => a == b && x == y,
            _ => false,
        };
        if joins {
            last.length += p.length;
            return;
        }
    }
    to.push(p);
}

/// The parser of a table, or of an image.
pub trait Table {
    /// The id of the plugin, if it makes disks.
    const ID: &'static str = "";
    /// What is on the disk. It is called again when more was read, so it is only made of the bytes.
    fn read(_: &File) -> Result<Layout, Stop> {
        bad("nothing reads this")
    }
    /// Marks that can be anywhere on the disk. They are looked for first, and [`Table::read_found`] is called in place of [`Table::read`].
    const FIND: &'static [&'static [u8]] = &[];
    /// `found`: which mark, and where, in the order of the places for each mark.
    fn read_found(f: &File, _found: &[(usize, u64)]) -> Result<Layout, Stop> {
        Self::read(f)
    }
    /// The same with the volumes that the user gave beside it: they come behind the first one.
    fn read_all(files: &[File]) -> Result<Layout, Stop> {
        Self::read(&files[0])
    }
    /// It has a long list all over the file, so it is read by [`Table::walk`], and what was read is let go now and then.
    const WALKS: bool = false;
    /// The same as [`Table::read_all`], but it goes on where it was: `kept` has a list for each file, in which it writes down what it knows before it asks for more.
    fn walk(files: &[File], _kept: &mut [Vec<u64>]) -> Result<Layout, Stop> {
        Self::read_all(files)
    }
    /// Where the bytes of a [`Made`] disk are, from the offset on. More than what was asked for is welcome. All that it reads is read again when more is missing, at most 1 MiB in all.
    fn map(_: &Ask, _: &[File]) -> Result<Vec<Place>, Stop> {
        bad("nothing is mapped")
    }
}

const STAGES: u64 = 3;
/// Bytes of a file that a walk keeps.
const KEEP: u64 = 4 << 20;
const R_SCAN: u64 = 3 << 32;
/// As often one mark is looked for.
const FOUND: usize = 64;

struct St<T> {
    /// Of the disk itself, and of the volumes beside it.
    reads: Vec<Reads>,
    /// The children that are there already.
    done: usize,
    /// What was asked for last: nothing, the sources of made disks, or what is in them.
    stage: u64,
    /// The sources of the children that come next, 0 for those that need none.
    sources: Vec<u64>,
    layout: Option<Layout>,
    /// Of [`Table::FIND`]: which marks were found where, and from where on each is looked for next, or `u64::MAX`.
    found: Vec<(usize, u64)>,
    next: Vec<u64>,
    /// Of [`Table::walk`].
    kept: Vec<Vec<u64>>,
    table: PhantomData<T>,
}

impl<T> State for St<T> {
    fn decode(v: &Value, _: Span) -> Option<Self> {
        let mut st = St { reads: Vec::new(), done: 0, stage: 0, sources: Vec::new(), layout: None, found: Vec::new(), next: Vec::new(), kept: Vec::new(), table: PhantomData };
        if *v != Value::Null {
            let mut r = StateReader::new(v, "disk")?;
            (st.done, st.stage) = (r.u64()? as usize, r.u64().filter(|s| *s < STAGES)?);
            let (sources, files) = (r.u64()?, r.u64()?);
            if sources > NODES as u64 || files > VOLUMES as u64 {
                return None;
            }
            st.sources = (0..sources).map(|_| r.u64()).collect::<Option<_>>()?;
            let (next, found) = (r.u64()?, r.u64()?);
            if next > 8 || found > 8 * FOUND as u64 {
                return None;
            }
            st.next = (0..next).map(|_| r.u64()).collect::<Option<_>>()?;
            st.found = (0..found).map(|_| Some((r.u64()? as usize, r.u64()?))).collect::<Option<_>>()?;
            st.reads = (0..files).map(|_| Reads::read(&mut r)).collect::<Option<_>>()?;
            let Value::List(kept) = r.list_value()? else { return None };
            let numbers = |v: &Value| if let Value::List(l) = v { l.iter().map(|v| if let Value::Int(n) = v { u64::try_from(*n).ok() } else { None }).collect() } else { None };
            st.kept = kept.iter().map(numbers).collect::<Option<_>>()?;
        }
        Some(st)
    }
    fn encode(&self, pool: &mut Pool) -> PV {
        let mut out = vec![PV::Str("disk"), PV::int(self.done as u64), PV::int(self.stage), PV::int(self.sources.len() as u64), PV::int(self.reads.len() as u64)];
        out.extend(self.sources.iter().map(|s| PV::int(*s)));
        out.extend([PV::int(self.next.len() as u64), PV::int(self.found.len() as u64)]);
        out.extend(self.next.iter().map(|n| PV::int(*n)));
        out.extend(self.found.iter().flat_map(|(i, at)| [PV::int(*i as u64), PV::int(*at)]));
        out.extend(self.reads.iter().map(|r| r.encode(pool)));
        out.push(PV::List(self.kept.iter().map(|k| PV::List(k.iter().map(|n| PV::int(*n)).collect())).collect()));
        PV::List(out)
    }
}

/// The running nodes of a plugin whose table is `T`.
pub struct Disk<T> {
    live: Live<St<T>>,
    /// What the user gave beside the disk.
    volumes: Vec<Span>,
    params: Params,
    places: Vec<Place>,
}

impl<T> Default for Disk<T> {
    fn default() -> Self {
        Disk { live: Live::default(), volumes: Vec::new(), params: Params::default(), places: Vec::new() }
    }
}

/// The name under which the user gives volumes, and how many are taken.
pub const GIVEN: &str = "volumes";
const VOLUMES: usize = 256;

fn step<T: Table>(cx: &mut Cx, st: &mut St<T>, volumes: &[Span], input: &Input) -> Flow {
    let span = input.span;
    let spans: Vec<Span> = [span].iter().chain(volumes).copied().collect();
    st.reads.resize_with(spans.len(), Reads::default);
    if T::WALKS {
        st.kept.resize_with(spans.len(), Vec::new);
        st.reads.iter_mut().filter(|r| r.size() > KEEP).for_each(Reads::clear);
    }
    if !T::FIND.is_empty() && st.layout.is_none() {
        st.next.resize(T::FIND.len(), 0);
        for r in &input.replies {
            let Some(i) = r.id.checked_sub(R_SCAN).map(|i| i as usize).filter(|i| *i < st.next.len()) else { continue };
            st.next[i] = u64::MAX;
            if let ReplyResult::Scan(Some(at)) = &r.result
                && let Some(at) = at.checked_sub(span.offset)
            {
                st.found.push((i, at));
                if st.found.iter().filter(|f| f.0 == i).count() < FOUND {
                    st.next[i] = at + 1;
                }
            }
        }
        let asks: Vec<PReq> = (T::FIND.iter().zip(&st.next).zip(0..))
            .filter(|((_, n), _)| **n < span.length)
            .map(|((mark, n), i)| PReq::Scan { id: R_SCAN + i, pattern: cx.pool.add(mark.to_vec()), range: Range { source: span.source, offset: span.offset + n, length: span.length - n } })
            .collect();
        if !asks.is_empty() {
            return Flow::Wait(asks);
        }
    }
    for (i, (r, s)) in st.reads.iter_mut().zip(&spans).enumerate() {
        r.take_from(input, R_BYTES + i as u64, s.offset + s.length, s.source);
    }
    let files: Vec<File> = st.reads.iter().zip(&spans).map(|(r, s)| File::new(r, s.offset, s.length)).collect();
    let end = files[0].end();
    if st.layout.is_none() {
        let read = if T::WALKS { T::walk(&files, &mut st.kept) } else if T::FIND.is_empty() { T::read_all(&files) } else { T::read_found(&files[0], &st.found) };
        st.layout = Some(match read {
            Ok(l) => l,
            Err(Stop::Miss(Miss::Need)) => {
                let waits = st.reads.iter().zip(&spans).enumerate().filter(|(_, (r, _))| r.waits());
                return Flow::Wait(waits.map(|(i, (r, s))| r.request_from(input, R_BYTES + i as u64, s.source)).collect());
            }
            Err(Stop::Miss(Miss::Cut)) => return Flow::Fail(ErrorCode::Truncated, "the disk ends inside its table"),
            Err(Stop::Bad(code, message)) => return Flow::Fail(code, message),
        });
    }
    let Some(l) = &st.layout else { return Flow::Again };
    let from = st.done.min(l.items.len());
    let some = &l.items[from..l.items.len().min(from + NODES)];
    if st.stage == 0 {
        st.stage = 1;
        st.sources = vec![0; some.len()];
        // A part that is the whole disk would be parsed as the same disk, without an end.
        let asks: Vec<PReq> = some
            .iter()
            .zip(0..)
            .filter_map(|(i, n)| i.made.as_ref().map(|m| (m, n)))
            .map(|(m, n)| {
                let mut params = vec![("map", PV::int(m.length)), ("name", PV::Str(m.name))];
                params.extend(m.params.iter().map(|(k, v)| (*k, v.value(cx.pool))));
                PReq::Derive { id: R_DERIVE + n, codec: T::ID, params: PV::map(params), inputs: spans.clone() }
            })
            .collect();
        if !asks.is_empty() {
            return Flow::Wait(asks);
        }
    }
    let mut lost = false;
    if st.stage == 1 {
        for r in &input.replies {
            if let (Some(to), ReplyResult::Source(s)) = (r.id.checked_sub(R_DERIVE).and_then(|n| st.sources.get_mut(n as usize)), &r.result) {
                *to = *s;
            }
        }
    }
    // Where the bytes of an item are, as far as they are there.
    let place = |n: usize, i: &Item| match (&i.made, st.sources.get(n)) {
        (Some(m), Some(s)) => (*s > 0).then_some(Span { source: *s, offset: 0, length: m.length }),
        (Some(_), None) => None,
        _ => i.at.filter(|(o, _)| *o < end).map(|(o, n)| Span { source: span.source, offset: span.offset + o, length: n.min(end - o) }),
    };
    if st.stage == 1 {
        st.stage = 2;
        let name = cx.pool.file_name(b"");
        let asks: Vec<PReq> = some
            .iter()
            .enumerate()
            .filter(|(_, i)| i.part)
            .filter_map(|(n, i)| place(n, i).filter(|s| s.length > 0 && *s != span).map(|s| PReq::Identify { id: R_IDENT + n as u64, name, range: Range { source: s.source, offset: s.offset, length: s.length } }))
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
        for (code, message) in &l.said {
            let message = cx.pool.file_name(message.as_bytes());
            cx.ops.push(POp::Said { node: me, code: *code, message });
        }
    }
    for (n, i) in some.iter().enumerate() {
        let at = place(n, i);
        let mut here = me;
        if !i.bare {
            let local = cx.ops.len() as u64;
            let value = PV::map(i.value.iter().map(|(k, v)| (*k, v.value(cx.pool))).collect());
            cx.ops.push(POp::Add { local, parent: me, kind: if i.part { "entry" } else { "area" }, span: at.filter(|_| i.made.is_none()), value });
            here = NodeTarget::Local(local);
        }
        let holder = here;
        if i.made.is_some() {
            lost |= at.is_none();
            let local = cx.ops.len() as u64;
            cx.ops.push(POp::Add { local, parent: holder, kind: "data", span: at, value: PV::Null });
            here = NodeTarget::Local(local);
        }
        if let (Some(span), Some((parser, fixed))) = (at, cx.pool.identified(input, R_IDENT + n as u64)) {
            let local = cx.ops.len() as u64;
            cx.ops.push(POp::Thunk { local, parent: here, parser, fixed, init: PV::Null, span, required: false, kind: None });
        }
        let cut = i.part && i.at.is_some_and(|(o, n)| at.map_or(n > 0, |s| s.length < n) && o.saturating_add(n) > end);
        if let Some((code, message)) = i.error.or(cut.then_some((ErrorCode::Truncated, "the disk ends before this part does"))) {
            cx.ops.push(POp::Error { node: if i.bare { here } else { holder }, code, message });
        }
        for (code, message) in &i.said {
            let message = cx.pool.file_name(message.as_bytes());
            cx.ops.push(POp::Said { node: holder, code: *code, message });
        }
    }
    if lost {
        cx.ops.push(POp::Error { node: me, code: ErrorCode::Limit, message: "the pieces of the disk are not put together" });
    }
    st.done = from + some.len();
    st.stage = 0;
    if st.done < l.items.len() { Flow::Again } else { Flow::Done(l.end.unwrap_or(end).min(end)) }
}

impl<T: Table> Disk<T> {
    /// The fixed state: the volumes that the user gave, or the params of a made disk.
    pub fn fixed(&mut self, value: &Value) {
        self.params = Params::new(value);
        self.volumes.clear();
        if let Value::Map(m) = value
            && let Some((_, Value::List(l))) = m.iter().find(|(k, _)| *k == Value::Text(GIVEN))
        {
            let span = |v: &Value| if let Value::Span { source, offset, length } = v { Some(Span { source: *source, offset: *offset, length: *length }) } else { None };
            self.volumes.extend(l.iter().filter_map(span).take(VOLUMES - 1));
        }
    }
    pub fn step<'a>(&'a mut self, input: &Input) -> Output<'a> {
        let volumes = &self.volumes;
        self.live.step(input, |cx, st| step(cx, st, volumes, input))
    }

    /// For [`Plugin::map`](crate::Plugin::map).
    pub fn map<'a>(&'a mut self, offset: u64, length: u64, input: &'a Input) -> Mapping<'a> {
        let params = &self.params;
        mapped(length, input, &mut self.places, |files| T::map(&Ask { offset, length, params }, files))
    }
}

/// The answer to a question of spec/step-contract.md, "Maps": `find` gives the places from the offset on. It is called again when more was read, so it is only made of the bytes.
pub(crate) fn mapped<'a>(length: u64, input: &'a Input, places: &'a mut Vec<Place>, find: impl FnOnce(&[File]) -> Result<Vec<Place>, Stop>) -> Mapping<'a> {
    const ID: u64 = 1;
    // What a question may ask for, which isn't bounded by the budget of a step.
    const ASKED: u64 = 1 << 20;
    let failed = |code, message| Mapping::Failed(StepError { code, message });
    let spans: Vec<Span> = [input.span].iter().chain(&input.inputs).copied().collect();
    let mut reads: Vec<Reads> = spans.iter().map(|_| Reads::default()).collect();
    for (r, s) in reads.iter_mut().zip(&spans) {
        r.take_from(input, ID, s.offset + s.length, s.source);
    }
    let files: Vec<File> = reads.iter().zip(&spans).map(|(r, s)| File::new(r, s.offset, s.length)).collect();
    match find(&files) {
        Ok(p) => *places = p,
        Err(Stop::Miss(Miss::Need)) => {
            // What is there is let go with this step.
            let mut ranges: Vec<Range> = input.windows.iter().map(|w| w.range).collect();
            for (r, s) in reads.iter().zip(&spans).filter(|(r, _)| r.waits()) {
                if let PReq::Bytes { ranges: more, .. } = r.request_within(ASKED, ID, s.source) {
                    ranges.extend(more);
                }
            }
            ranges.sort_unstable_by_key(|r| (r.source, r.offset, r.length));
            ranges.dedup();
            return Mapping::Read(ranges, Vec::new());
        }
        Err(Stop::Miss(Miss::Cut)) => *places = vec![Place { length: length.max(1), from: Src::Missing(ErrorCode::Truncated, "the image ends before its tables do".into()) }],
        Err(Stop::Bad(code, message)) => return failed(code, message),
    }
    let inside = |file: &usize, offset: u64, length: u64| spans.get(*file).filter(|s| offset.checked_add(length).is_some_and(|e| e <= s.length)).map(|s| Span { offset: s.offset + offset, length, ..*s });
    let cut = map::From::Missing(StepError { code: ErrorCode::Truncated, message: "the image ends before these bytes" });
    let mut out = Vec::new();
    for p in &*places {
        if out.len() >= map::MOST_PIECES {
            break;
        }
        let from = match &p.from {
            // What of it is there comes first.
            Src::File(f, offset) => match (inside(f, *offset, p.length), spans.get(*f)) {
                (Some(s), _) => map::From::Span(s),
                (None, Some(s)) if *offset < s.length => {
                    let n = s.length - offset;
                    out.push(map::Piece { length: n, from: map::From::Span(Span { offset: s.offset + offset, length: n, ..*s }) });
                    out.push(map::Piece { length: p.length - n, from: cut.clone() });
                    continue;
                }
                _ => cut.clone(),
            },
            Src::Zeros => map::From::Fill(0),
            Src::Ones => map::From::Fill(0xff),
            Src::Packed { codec, format, file, offset, length, skip } => {
                // The last sector of a packed cluster needn't be there.
                let have = spans.get(*file).map_or(0, |s| s.length.saturating_sub(*offset)).min(*length);
                match inside(file, *offset, have).filter(|_| have > 0) {
                    Some(span) => {
                        let params = format.map_or(Value::Null, |f| Value::Map(vec![(Value::Text("format"), Value::Text(f))]));
                        map::From::Codec { codec, params, span, skip: *skip }
                    }
                    None => cut.clone(),
                }
            }
            Src::Coded { codec, params, file, offset, length, skip } => match inside(file, *offset, *length) {
                Some(span) => map::From::Codec { codec, params: params.clone(), span, skip: *skip },
                None => cut.clone(),
            },
            Src::Missing(code, message) => map::From::Missing(StepError { code: *code, message }),
        };
        out.push(map::Piece { length: p.length, from });
    }
    out.truncate(map::MOST_PIECES);
    Mapping::Are(out)
}
