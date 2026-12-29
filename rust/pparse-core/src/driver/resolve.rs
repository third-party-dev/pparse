//! Following a unipath over a driver (spec/unipath.md). Only what the path goes through is loaded, and
//! nothing about the path is kept in the store.

use super::*;
use crate::scanner::{Companion, Entry, Parts, ScanPolicy};
use crate::unipath::{Part, PartKind, SOURCE, UnipathError, decimal, parse_part, parse_unipath, slice_of};
use alloc::borrow::Cow;
use alloc::format;
use alloc::string::ToString;
use deref::Role;
use pparse_digest::{Crc32, Sha256};

/// How many references to other files one path may go through.
const MAX_REFS: usize = 8;
/// Links inside a file that one name may go through.
const MAX_LINKS: usize = 32;
/// Files that the names of a tree of files may go through.
const MAX_DEPTH: usize = 64;
/// How much is read at a time to check an object's bytes.
const CHUNK: u64 = 1 << 20;

type Res<T> = core::result::Result<T, UnipathError>;
/// Adds the file at a path (as the file system spells it) to the store and the sources; returns the source and
/// its length, or why it cannot be opened.
pub type OpenFile<'a, S> = &'a mut dyn FnMut(&mut Store, &mut S, &[u8]) -> core::result::Result<(u64, u64), String>;

/// Where a path has led: a node, or a range of a source that nothing has opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct At {
    pub place: Place,
    /// What the object is called there, for identification.
    pub name: String,
    /// For an object whose bytes are in another file: the place of the file it is in.
    base: Vec<Hop>,
}

impl At {
    fn node(n: NodeRef, name: String) -> At {
        At { place: Place::Node(n), name, base: Vec::new() }
    }
    fn bytes(range: Extent, name: String) -> At {
        At { place: Place::Bytes(range), name, base: Vec::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Node(NodeRef),
    Bytes(Extent),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Hop {
    Part(Part),
    /// Made for a reference to another file: open what is there with the parser that identifies it, and
    /// select `name` in it.
    Reference { name: Vec<u8>, text: String },
}

impl Hop {
    fn text(&self) -> &str {
        match self {
            Hop::Part(p) => &p.text,
            Hop::Reference { text, .. } => text,
        }
    }
}

enum Reached {
    At(At),
    /// A reference: the parts to follow instead.
    Chain(Vec<Hop>),
}

fn fail<T>(part: &str, message: impl Into<String>) -> Res<T> {
    Err(UnipathError::new(part, message))
}

fn field<'v, 'a>(value: &'v Value<'a>, key: &str) -> Option<&'v Value<'a>> {
    match value {
        Value::Map(pairs) => pairs.iter().find(|(k, _)| matches!(k, Value::Text(t) if *t == key)).map(|(_, v)| v),
        _ => None,
    }
}

/// How a path writes a value: names, keys and what `id.*` compares with.
fn spelled<'v>(v: &'v Value) -> Option<Cow<'v, [u8]>> {
    Some(match v {
        Value::Bool(true) => Cow::Borrowed(b"true"),
        Value::Bool(false) => Cow::Borrowed(b"false"),
        Value::Int(i) => Cow::Owned(i.to_string().into_bytes()),
        Value::Text(s) => Cow::Borrowed(s.as_bytes()),
        Value::EncodedText { raw, .. } => Cow::Borrowed(raw),
        _ => return None,
    })
}

fn shown(name: &[u8]) -> String {
    format!("\"{}\"", String::from_utf8_lossy(name))
}

fn last_name(name: &[u8]) -> String {
    String::from_utf8_lossy(name.rsplit(|c| *c == b'/').next().unwrap_or(name)).into_owned()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The parts up to the last one that names something among others: a file, or an entry of an archive.
fn place(before: &[Hop]) -> &[Hop] {
    let names = |h: &Hop| match h {
        Hop::Part(p) => p.kind == PartKind::File || (p.kind == PartKind::Ns && p.driver != "pparse" && !p.name.is_empty()),
        Hop::Reference { .. } => false,
    };
    before.iter().rposition(names).map_or(&[], |i| &before[..=i])
}

/// The place of a file named relative to the one at `place`.
fn beside(place: &[Hop], file: &[u8]) -> Vec<Hop> {
    let mut out = place.to_vec();
    if let Some(Hop::Part(last)) = out.last_mut() {
        if last.driver == SOURCE {
            // What opens it sees that this is no slice, and says that memory has no files.
            last.name = [&last.name[..], b"#", file].concat();
            return out;
        }
        let dir = last.name.iter().rposition(|c| *c == b'/').map_or(0, |i| i + 1);
        last.name.truncate(dir);
        last.name.extend_from_slice(file);
        last.filters.clear();
        // An error about a file has to say which one.
        if last.kind == PartKind::File {
            last.text = String::from_utf8_lossy(&last.name).into_owned();
        }
    }
    out
}

/// The name of the file or entry at a place, without its folders.
fn own_name(place: &[Hop]) -> &[u8] {
    match place.last() {
        Some(Hop::Part(p)) => p.name.rsplit(|c| *c == b'/').next().unwrap_or(&p.name),
        _ => &[],
    }
}

/// Is an absolute reference the file that the relative one means?
fn same_file(base: &[Hop], name: &[u8], url: &str) -> bool {
    let Ok(there) = parse_part(url) else { return false };
    matches!(&beside(base, name)[..], [Hop::Part(p)] if there.kind == PartKind::File && p.name == there.name)
}

/// Follows unipaths over one driver.
pub struct Resolver<'d, P: Plugins, S: Sources> {
    driver: &'d mut Driver<P, S, ScanPolicy>,
    open_file: OpenFile<'d, S>,
    files: BTreeMap<Vec<u8>, Extent>,
    unchecked: Vec<String>,
    /// The bytes of objects in pieces, and the objects whose pieces are being found.
    joins: BTreeMap<NodeRef, Extent>,
    within: Vec<NodeRef>,
}

impl<'d, P: Plugins, S: Sources> Resolver<'d, P, S> {
    /// `open_file` is called once for each file that paths go through.
    pub fn new(driver: &'d mut Driver<P, S, ScanPolicy>, open_file: OpenFile<'d, S>) -> Self {
        Resolver { driver, open_file, files: BTreeMap::new(), unchecked: Vec::new(), joins: BTreeMap::new(), within: Vec::new() }
    }

    /// Give the bytes of these objects to parsers that take them ([`Driver::give`]).
    pub fn give(&mut self, name: &str, paths: &[&str]) -> Res<()> {
        let mut spans = Vec::new();
        for path in paths {
            let at = self.resolve(&[path])?;
            spans.push(self.data(&at)?);
        }
        self.driver.give(name, spans);
        Ok(())
    }

    pub fn driver(&self) -> &Driver<P, S, ScanPolicy> {
        self.driver
    }

    /// The `is.*` keys of the last path that pparse has no way to check.
    pub fn unchecked(&self) -> &[String] {
        &self.unchecked
    }

    // ---------- what a caller asks for ----------

    /// Follow the chain. Nothing but what it goes through is loaded.
    pub fn resolve(&mut self, chain: &[&str]) -> Res<At> {
        let parts = parse_unipath(chain)?.into_iter().map(Hop::Part).collect();
        self.unchecked.clear();
        self.on_the_path(|r| r.follow_all(parts))
    }

    /// The node a chain leads to. One that ends at bytes (a file, a slice) gives the root of what they are
    /// identified as.
    pub fn node(&mut self, chain: &[&str]) -> Res<NodeRef> {
        let at = self.resolve(chain)?;
        if let Place::Node(n) = at.place {
            return Ok(n);
        }
        let parts = parse_unipath(chain)?;
        let text = parts.last().map_or("", |p| &p.text);
        self.on_the_path(|r| r.open_identified(&at, text))
    }

    /// The bytes of the object: decoded for an archive's entry, the elements for a tensor.
    pub fn data(&mut self, at: &At) -> Res<Extent> {
        Ok(self.on_the_path(|r| r.data_of(at, ""))?.1)
    }

    /// Hand the bytes of a range to `f`, a piece at a time, until it returns false; it ends early where the
    /// source does. Returns how many bytes there were.
    pub fn pieces(&mut self, range: Extent, mut f: impl FnMut(&[u8]) -> bool) -> u64 {
        let mut done = 0;
        while done < range.length {
            let r = Extent { source: range.source, offset: range.offset + done, length: (range.length - done).min(CHUNK) };
            let b = self.driver.read_range(r);
            done += b.len() as u64;
            if b.is_empty() || !f(&b) {
                break;
            }
        }
        done
    }

    /// The SHA-256 of a range of bytes, for [`crate::identity::data_id`]. It is worked out once and remembered. `None` if the bytes
    /// are not all there.
    pub fn digest(&mut self, range: Extent) -> Option<Digest> {
        let key = (range.source, range.offset, range.length);
        if let Some(d) = self.driver.digests.get(&key) {
            return Some(*d);
        }
        let mut h = pparse_digest::Sha256::new();
        let done = self.pieces(range, |b| {
            h.update(b);
            true
        });
        if done != range.length {
            return None;
        }
        let d = h.finalize();
        self.driver.digests.insert(key, d);
        Some(d)
    }

    /// Why the bytes of `range` end early, when a codec under them failed: its error message.
    pub fn why_short(&mut self, range: Extent) -> Option<String> {
        self.driver.why_short(range).map(|(_, message)| message)
    }

    /// Run `f` with a policy that loads only what is asked for.
    fn on_the_path<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let depth = self.driver.policy.depth.replace(0);
        let out = f(self);
        self.driver.policy.depth = depth;
        out
    }

    // ---------- the walk ----------

    fn follow_all(&mut self, mut parts: Vec<Hop>) -> Res<At> {
        for _ in 0..=MAX_REFS {
            match self.follow(&parts)? {
                Reached::At(at) => return Ok(at),
                Reached::Chain(next) => parts = next,
            }
        }
        let text = parts.last().map_or("", Hop::text);
        fail(text, format!("it leads through more than {MAX_REFS} references to other files"))
    }

    fn follow(&mut self, parts: &[Hop]) -> Res<Reached> {
        let mut at = At::bytes(Extent { source: 0, offset: 0, length: 0 }, String::new());
        for (i, hop) in parts.iter().enumerate() {
            let reached = match hop {
                Hop::Reference { name, text } => {
                    let root = self.open_identified(&at, text)?;
                    self.select(root, name, &[], text, &parts[..i])?
                }
                Hop::Part(p) => self.step(p, &at, &parts[..i])?,
            };
            match reached {
                Reached::At(next) => at = next,
                Reached::Chain(mut chain) => {
                    chain.extend_from_slice(&parts[i + 1..]);
                    return Ok(Reached::Chain(chain));
                }
            }
            if let Hop::Part(p) = hop {
                self.check(p, &at)?;
            }
        }
        Ok(Reached::At(at))
    }

    fn step(&mut self, p: &Part, at: &At, before: &[Hop]) -> Res<Reached> {
        let name = at.name.clone();
        Ok(Reached::At(match (p.kind, p.driver.as_str()) {
            (PartKind::File, _) => self.file(p)?,
            (PartKind::Dat, "") => {
                no_ids(p)?;
                at.clone()
            }
            (PartKind::Dat, "slice") => {
                no_ids(p)?;
                let range = self.data_of(at, &p.text)?.1;
                At::bytes(slice(p, range)?, name)
            }
            (_, "pparse") => self.indexes(p, at)?,
            _ => {
                let table = self.driver.table();
                let Some(entry) = table.as_ref().and_then(|t| t.driver(p.kind.name(), &p.driver)) else {
                    return fail(&p.text, format!("no plugin provides {}+{}", p.kind.name(), p.driver));
                };
                let root = self.open(at, entry, &p.text)?;
                if p.kind == PartKind::Dat {
                    self.decoded(root, p, name)?
                } else if p.kind == PartKind::Dev && p.ids().next().is_some() {
                    self.part_of_disk(root, p, name)?
                } else if p.name.is_empty() && ((entry.parts.is_none() && entry.tree.is_none()) || p.ids().next().is_none()) {
                    no_ids(p)?;
                    At::node(root, name)
                } else {
                    let ids: Vec<_> = p.ids().collect();
                    return self.select(root, &p.name, &ids, &p.text, before);
                }
            }
        }))
    }

    fn file(&mut self, p: &Part) -> Res<At> {
        no_ids(p)?;
        let range = match self.files.get(&p.name) {
            Some(r) => *r,
            None => {
                let (source, length) =
                    (self.open_file)(&mut self.driver.store, &mut self.driver.sources, &p.name).map_err(|e| UnipathError::new(&p.text, e))?;
                let r = Extent { source, offset: 0, length };
                self.files.insert(p.name.clone(), r);
                r
            }
        };
        let name = p.name.split(|b| *b == b'#').next().filter(|_| p.driver == SOURCE).unwrap_or(&p.name);
        Ok(At::bytes(range, last_name(name)))
    }

    // ---------- the tree ----------

    fn children(&self, n: NodeRef) -> Vec<NodeRef> {
        self.driver.store.children(n).map(Iterator::collect).unwrap_or_default()
    }

    fn value(&self, n: NodeRef) -> Value<'_> {
        self.driver.store.value_of(n).unwrap_or(Value::Null)
    }

    fn is_data(&self, n: NodeRef) -> bool {
        self.driver.store.kind_of(n) == Ok("data")
    }

    fn is_thunk(&self, n: NodeRef) -> bool {
        matches!(self.driver.store.thunk(n), Ok(Some(_)))
    }

    /// Run the node, if it has not: its children are there after it.
    fn settle(&mut self, n: NodeRef, part: &str) -> Res<()> {
        if self.is_thunk(n) && self.driver.run_state(n) == RunState::Idle {
            self.driver.load(n).map_err(|_| UnipathError::new(part, "it cannot be loaded"))?;
        }
        Ok(())
    }

    /// The bytes an object stands for, with the node that holds them if there is one.
    fn data_of(&mut self, at: &At, part: &str) -> Res<(Option<NodeRef>, Extent)> {
        let node = match at.place {
            Place::Bytes(r) => return Ok((None, r)),
            Place::Node(n) => n,
        };
        let mut n = self.driver.value_node(node).unwrap_or(node);
        self.settle(n, part)?;
        if !self.is_data(n) {
            if let Some(c) = self.children(n).into_iter().find(|c| self.is_data(*c)) {
                self.settle(c, part)?;
                n = c;
            }
        }
        match self.driver.store.node(n).ok().and_then(|v| v.span) {
            Some(range) => Ok((Some(n), range)),
            None => match self.piece(n, &at.base, part)? {
                Some(range) => Ok((None, range)),
                None => match self.joined(n, &at.base, part)? {
                    Some(range) => Ok((None, range)),
                    None => fail(part, "it has no bytes of its own"),
                },
            },
        }
    }

    /// The fields of a node's value that name a companion of the file it is in.
    fn companions(&mut self, n: NodeRef) -> Vec<Companion> {
        self.entry_of(n).map(|e| e.companions).unwrap_or_default()
    }

    /// The table's entry for the parser of a node.
    fn entry_of(&mut self, n: NodeRef) -> Option<Entry> {
        let plugin = self.driver.store.node(n).ok()?.parser.id.to_string();
        self.driver.table()?.entry(&plugin).cloned()
    }

    /// The bytes of an object that says in which file beside its own they are, from `offset` on.
    fn elsewhere(&mut self, n: NodeRef, base: &[Hop], part: &str) -> Res<Option<Extent>> {
        let companions = self.companions(n);
        let (file, offset, length) = {
            let value = self.value(n);
            let Some(offset) = whole(&value, "offset") else { return Ok(None) };
            let Some((c, f)) = companions.iter().find_map(|c| if let Some(Value::Text(f)) = field(&value, &c.field) { Some((c, f)) } else { None }) else {
                return Ok(None);
            };
            (companion(c, f, base, part)?, offset, whole(&value, "length"))
        };
        let Reached::At(at) = self.follow(&beside(base, &file))? else { return Ok(None) };
        let all = self.data_of(&at, part)?.1;
        let length = length.unwrap_or(all.length.saturating_sub(offset));
        if offset > all.length || length > all.length - offset {
            return fail(part, format!("its bytes reach past the end of {}: there are {} bytes", shown(&file), all.length));
        }
        Ok(Some(Extent { source: all.source, offset: all.offset + offset, length }))
    }

    /// Whether a node's value says where its bytes are: a companion and an `offset` in it, or elements of an `object`, or that
    /// they are all the value `fill`.
    fn names_piece(&mut self, n: NodeRef) -> bool {
        let companions = self.companions(n);
        let value = self.value(n);
        let named = |k: &str| field(&value, k).is_some();
        named("length") && (named("object") || named("fill")) || whole(&value, "offset").is_some() && companions.iter().any(|c| matches!(field(&value, &c.field), Some(Value::Text(_))))
    }

    /// The bytes that a node's value names.
    fn piece(&mut self, n: NodeRef, base: &[Hop], part: &str) -> Res<Option<Extent>> {
        if !self.names_piece(n) {
            return Ok(None);
        }
        let companions = self.companions(n);
        let (object, fill, at, length, file) = {
            let v = self.value(n);
            let at: Option<Vec<u64>> = if let Some(Value::List(l)) = field(&v, "at") { l.iter().map(|x| if let Value::Int(n) = x { u64::try_from(*n).ok() } else { None }).collect() } else { None };
            let fill = if let Some(Value::Bytes(b)) = field(&v, "fill") { Some(b.to_vec()) } else { None };
            let file = companions.iter().find_map(|c| if let Some(Value::Text(f)) = field(&v, &c.field) { Some(companion(c, f, base, part)) } else { None }).transpose()?;
            (field(&v, "object").and_then(spelled).map(Cow::into_owned), fill, at.unwrap_or_default(), whole(&v, "length").unwrap_or(0), file)
        };
        if let Some(value) = fill {
            let made = self.driver.derive_create("fill", &Value::List(Vec::from([Value::Bytes(&value), Value::Int(length.into())])), &[]);
            return made.map(|source| Some(Extent { source, offset: 0, length })).map_err(|e| UnipathError::new(part, e));
        }
        let Some(object) = object else { return self.elsewhere(n, base, part) };
        let Ok(Some(owner)) = self.driver.store.parent(n) else { return Ok(None) };
        let found = match &file {
            Some(f) => {
                let mut chain = beside(base, f);
                chain.push(Hop::Reference { name: object.clone(), text: part.to_string() });
                self.follow_all(chain)?
            }
            None => {
                let mut root = owner;
                while let Ok(Some(up)) = self.driver.store.parent(root) {
                    if self.driver.store.node(up).ok().map(|v| v.parser.id) != self.driver.store.node(owner).ok().map(|v| v.parser.id) {
                        break;
                    }
                    root = up;
                }
                match self.find(root, &object, &[], part, base)? {
                    Some(Reached::At(at)) => at,
                    Some(Reached::Chain(chain)) => self.follow_all(chain)?,
                    None => return fail(part, format!("nothing is named {}{}", shown(&object), self.problem(root))),
                }
            }
        };
        let Place::Node(target) = found.place else { return fail(part, format!("{} is no object", shown(&object))) };
        let all = self.data_of(&found, part)?.1;
        let (ours, theirs) = (self.value(owner), self.value(target));
        for k in ["dtype", "itemsize", "byte_order", "type"] {
            if field(&ours, k) != field(&theirs, k) {
                return fail(part, format!("a part of it is of {}, whose elements are stored in another way", shown(&object)));
            }
        }
        let past = || UnipathError::new(part, format!("a part of it is not inside {}", shown(&object)));
        let shape: Vec<u64> = if let Some(Value::List(l)) = field(&theirs, "shape") { l.iter().map(|x| if let Value::Int(n) = x { u64::try_from(*n).ok() } else { None }).collect::<Option<_>>().unwrap_or_default() } else { Vec::new() };
        // One number is a place in the order of the elements, several are one for each dimension.
        let element = match at[..] {
            [one] => Some(one),
            _ if at.len() == shape.len() => at.iter().zip(&shape).try_fold(0u64, |n, (i, d)| if i < d { n.checked_mul(*d)?.checked_add(*i) } else { None }),
            _ => None,
        };
        let offset = element.and_then(|e| e.checked_mul(whole(&theirs, "itemsize")?)).ok_or_else(past)?;
        if offset > all.length || length > all.length - offset {
            return Err(past());
        }
        Ok(Some(Extent { source: all.source, offset: all.offset + offset, length }))
    }

    /// The bytes of an object in several pieces: those of its children of one kind that each say where theirs are, joined in their
    /// order (spec/unipath.md, "References to other files").
    fn joined(&mut self, n: NodeRef, base: &[Hop], part: &str) -> Res<Option<Extent>> {
        if whole(&self.value(n), "offset").is_some() {
            return Ok(None);
        }
        if let Some(e) = self.joins.get(&n) {
            return Ok(Some(*e));
        }
        let children = self.children(n);
        let Some(kind) = children.iter().copied().find(|c| self.names_piece(*c)).and_then(|c| self.driver.store.kind_of(c).ok().map(str::to_string)) else {
            return Ok(None);
        };
        let pieces: Vec<NodeRef> = children.into_iter().filter(|c| self.driver.store.kind_of(*c).ok() == Some(kind.as_str())).collect();
        if !pieces.iter().all(|c| self.names_piece(*c)) {
            return Ok(None);
        }
        if self.within.contains(&n) || self.within.len() >= MAX_REFS {
            return fail(part, format!("it is made of itself, or leads through more than {MAX_REFS} objects"));
        }
        self.within.push(n);
        let spans = pieces.into_iter().map(|c| self.piece(c, base, part)).collect::<Res<Option<Vec<_>>>>();
        self.within.pop();
        let Some(spans) = spans? else { return Ok(None) };
        let length = spans.iter().map(|s| s.length).sum();
        match self.driver.derive_create("join", &Value::Null, &spans) {
            Ok(source) => {
                let all = Extent { source, offset: 0, length };
                self.joins.insert(n, all);
                Ok(Some(all))
            }
            Err(e) => fail(part, format!("its pieces cannot be joined: {e}")),
        }
    }

    /// The node that already holds the object's bytes opened with a parser (any, for `None`).
    fn opened(&mut self, at: &At, part: &str, parser: Option<(&str, Digest)>) -> Res<(Option<NodeRef>, Extent)> {
        let (data, range) = self.data_of(at, part)?;
        let mut around = Vec::new();
        if let Some(d) = data {
            around = self.children(d);
            if at.place != Place::Node(d) {
                if let Place::Node(n) = at.place {
                    around.extend(self.children(n));
                }
            }
        }
        around.extend(self.driver.store.roots());
        let store = &self.driver.store;
        let found = around.into_iter().find(|c| {
            let Ok(Some(t)) = store.thunk(*c) else { return false };
            // The range it was opened with: a parser may have set the node's own span to less.
            !self.is_data(*c)
                && t.span == range
                && parser.as_ref().is_none_or(|(id, fixed)| t.parser.id == *id && t.parser.fixed == *fixed)
        });
        Ok((found, range))
    }

    /// The object's bytes read as one format: what the tree has of it, or else a new root.
    fn open(&mut self, at: &At, entry: &Entry, part: &str) -> Res<NodeRef> {
        let Some(raw) = self.driver.profile_fixed(&entry.plugin, &entry.name) else {
            return fail(part, format!("the schema bundle of {} is not there", entry.name));
        };
        let fixed = dec(&raw);
        let (found, range) = self.opened(at, part, Some((&entry.plugin, crate::store::fixed_digest(&fixed))))?;
        let node = match found {
            Some(n) => n,
            None => self.driver.add_root(&entry.plugin, &fixed, &Value::Null, range).map_err(|_| UnipathError::new(part, "it cannot be loaded"))?,
        };
        self.settle(node, part)?;
        Ok(node)
    }

    fn open_identified(&mut self, at: &At, part: &str) -> Res<NodeRef> {
        let (found, range) = self.opened(at, part, None)?;
        if let Some(n) = found {
            self.settle(n, part)?;
            return Ok(n);
        }
        let kinds = self.driver.identify(&at.name, range);
        let names: Vec<&str> = kinds.iter().map(|(plugin, profile)| profile.as_deref().unwrap_or(plugin)).collect();
        match (&names[..], self.driver.table()) {
            ([name], Some(table)) => match table.entry(name) {
                Some(entry) => self.open(at, entry, part),
                None => fail(part, "no plugin identifies it"),
            },
            ([], _) | (_, None) => fail(part, "no plugin identifies it"),
            _ => fail(part, format!("several parsers fit it ({}): name one with an ns+ part", names.join(", "))),
        }
    }

    /// What went wrong while reading a format, to add to a message.
    fn problem(&self, n: NodeRef) -> String {
        match self.driver.store.errors(n).unwrap_or_default().first() {
            Some((_, e)) => format!(" (reading it failed: {})", e.message),
            None => String::new(),
        }
    }

    fn fits(&self, n: NodeRef, ids: &[(&str, &str)], base: &[Hop], companions: &[Companion]) -> bool {
        let value = self.value(n);
        ids.iter().all(|(key, want)| {
            let Some(have) = field(&value, key).and_then(spelled) else { return false };
            let elsewhere = |c: &Companion| c.field == *key && core::str::from_utf8(&have).ok().and_then(|f| c.file(own_name(base), f)).is_some_and(|f| same_file(base, &f, want));
            *have == *want.as_bytes() || companions.iter().any(elsewhere)
        })
    }

    /// The bytes a codec gives: those of its only stream, or of the one `id.*` chooses.
    fn decoded(&mut self, root: NodeRef, p: &Part, name: String) -> Res<At> {
        let ids: Vec<_> = p.ids().collect();
        let streams: Vec<_> = self.children(root).into_iter().filter(|c| self.fits(*c, &ids, &[], &[])).collect();
        let stream = match streams[..] {
            [one] => one,
            [] => return fail(&p.text, format!("there is no such stream{}", self.problem(root))),
            _ => return fail(&p.text, format!("it holds {} streams: choose one with id.index", streams.len())),
        };
        match self.data_of(&At::node(stream, String::new()), &p.text)?.0 {
            Some(data) if self.is_data(data) => Ok(At::node(data, name)),
            _ => fail(&p.text, format!("the stream could not be decoded{}", self.problem(stream))),
        }
    }

    /// The entry of a partition table, a volume group or a disk image that `id.*` chooses.
    fn part_of_disk(&mut self, root: NodeRef, p: &Part, name: String) -> Res<At> {
        self.settle(root, &p.text)?;
        let ids: Vec<_> = p.ids().collect();
        let fit: Vec<_> = self.children(root).into_iter().filter(|c| self.driver.store.kind_of(*c) == Ok("entry") && self.fits(*c, &ids, &[], &[])).collect();
        match fit[..] {
            [one] => Ok(At::node(one, name)),
            [] => fail(&p.text, format!("nothing in it fits the id. keys{}", self.problem(root))),
            _ => fail(&p.text, format!("{} parts fit the id. keys", fit.len())),
        }
    }

    fn named(&self, nodes: &[NodeRef], name: &[u8]) -> Vec<NodeRef> {
        let is = |n: &NodeRef| field(&self.value(*n), "name").and_then(spelled).is_some_and(|s| *s == *name);
        nodes.iter().copied().filter(is).collect()
    }

    /// The object called `name` in a format, or the parts to follow if it is a reference. If the file is one of several
    /// numbered parts, the others are searched too, or only the one that `id.part` says.
    fn select(&mut self, root: NodeRef, name: &[u8], ids: &[(&str, &str)], part: &str, before: &[Hop]) -> Res<Reached> {
        let entry = self.entry_of(root);
        if let Some((entry, tree)) = entry.as_ref().and_then(|e| Some((e, e.tree.as_deref()?))) {
            return self.in_tree(entry, tree, root, name, ids, part, before);
        }
        let parts = entry.as_ref().and_then(|e| e.parts.as_ref());
        let asked = parts.and_then(|_| ids.iter().find(|(k, _)| *k == "part")).map(|(_, v)| *v);
        let ids: Vec<_> = ids.iter().copied().filter(|(k, _)| asked.is_none() || *k != "part").collect();
        if let (true, Some((k, _))) = (name.is_empty(), ids.first()) {
            return fail(part, format!("id.{k} has nothing to choose here"));
        }
        if asked.is_none() {
            if let Some(found) = self.find(root, name, &ids, part, before)? {
                return Ok(found);
            }
        }
        // What the file is called has to be about the bytes that were opened, not about an archive around them.
        let at = place(before);
        let named = parts.filter(|_| at.len() == before.len()).and_then(|p| p.split(own_name(at)).map(|(base, no, count)| (p, base, no, count)));
        let family = match named {
            Some((p, _, no, count)) if self.is_part(root, p, no, count, part)? => named,
            _ => None,
        };
        let missing = |s: &Self| format!("nothing is named {}{}", shown(name), s.problem(root));
        let (Some(entry), Some((p, base, own, count))) = (&entry, family) else {
            return match asked {
                Some(_) => fail(part, "id.part has nothing to choose here: the file is not one of several parts"),
                None => fail(part, missing(self)),
            };
        };
        let open = |s: &mut Self, no: u64| -> Res<(NodeRef, Vec<Hop>)> {
            if no == own {
                return Ok((root, before.to_vec()));
            }
            let there = beside(at, &p.name(base, no, count));
            let lost = |why: String| UnipathError::new(part, format!("part {no} of {count} cannot be read: {why}"));
            let Reached::At(at) = s.follow(&there).map_err(|e| lost(e.message))? else { return Err(lost(String::from("it is a reference"))) };
            let node = s.open(&at, entry, part).map_err(|e| lost(e.message))?;
            if !s.is_part(node, p, no, count, part)? {
                return Err(lost(format!("{} does not say that it is this part{}", shown(&p.name(base, no, count)), s.problem(node))));
            }
            Ok((node, there))
        };
        if let Some(asked) = asked {
            let Some(no) = decimal(asked.as_bytes()).filter(|n| (1..=count).contains(n)) else {
                return fail(part, format!("id.part is a number from 1 to {count} here"));
            };
            let (node, there) = open(self, no)?;
            return match self.find(node, name, &ids, part, &there)? {
                Some(found) => Ok(found),
                None => fail(part, format!("nothing is named {} in part {no}{}", shown(name), self.problem(node))),
            };
        }
        let mut lost: Option<(String, u64)> = None;
        for no in (1..=count).filter(|n| *n != own) {
            match open(self, no) {
                Ok((node, there)) => {
                    if let Some(found) = self.find(node, name, &ids, part, &there)? {
                        return Ok(found);
                    }
                }
                Err(e) => lost = Some(lost.map_or((e.message, 0), |(first, n)| (first, n + 1))),
            }
        }
        match lost {
            None => fail(part, format!("{} in any of the {count} parts", missing(self))),
            Some((first, 0)) => fail(part, format!("{}; {first}", missing(self))),
            Some((first, n)) => fail(part, format!("{}; {first} (and {n} more)", missing(self))),
        }
    }

    /// The object called `name` in a tree of files (spec/unipath.md, "Names in a tree of files").
    #[allow(clippy::too_many_arguments)]
    fn in_tree(&mut self, entry: &Entry, tree: &str, root: NodeRef, name: &[u8], ids: &[(&str, &str)], part: &str, before: &[Hop]) -> Res<Reached> {
        let (mut node, mut rest, mut there) = (root, name, place(before).to_vec());
        let is_tree = |s: &Self, n: NodeRef| s.driver.store.kind_of(n).is_ok_and(|k| k == tree);
        let child = |s: &Self, node: NodeRef, i: usize| s.driver.store.child_at(node, i).ok().flatten();
        if name.is_empty() {
            for (k, v) in ids {
                if *k != "tree" {
                    return fail(part, format!("id.{k} has nothing to choose here"));
                }
                // Positions: the object that a tree leads to.
                for step in v.split('/') {
                    self.settle(node, part)?;
                    let n = decimal(step.as_bytes()).and_then(|i| child(self, node, usize::try_from(i).ok()?)).filter(|n| is_tree(self, *n));
                    let below = if let Some(n) = n { self.below(entry, n, &there, part)? } else { None };
                    let Some(below) = below else { return fail(part, format!("there is no tree at id.tree{}", self.problem(node))) };
                    (node, there) = below;
                }
            }
            return Ok(Reached::At(At::node(node, String::new())));
        }
        for _ in 0..MAX_DEPTH {
            self.settle(node, part)?;
            let problem = self.problem(node);
            let n = if !ids.is_empty() && node == root {
                // Which of several trees.
                match self.children(node).into_iter().rfind(|c| is_tree(self, *c) && self.fits(*c, ids, &there, &[])) {
                    None => return fail(part, format!("nothing in it fits the id. keys{problem}")),
                    n => n,
                }
            } else {
                // The last one whose name is not after this one.
                let (mut low, mut high) = (0, self.driver.store.child_count(node).unwrap_or(0));
                while low < high {
                    let mid = (low + high) / 2;
                    let before = child(self, node, mid).is_none_or(|c| field(&self.value(c), "name").and_then(spelled).is_none_or(|s| *s <= *rest));
                    (low, high) = if before { (mid + 1, high) } else { (low, mid) };
                }
                low.checked_sub(1).and_then(|i| child(self, node, i))
            };
            let missing = || fail(part, format!("nothing is named {}{problem}", shown(name)));
            let Some(n) = n else { return missing() };
            let (own, prefix) = {
                let v = self.value(n);
                (field(&v, "name").and_then(spelled).map(Cow::into_owned).unwrap_or_default(), whole(&v, "prefix"))
            };
            if !problem.is_empty() || !is_tree(self, n) {
                return if own == rest { self.reached(n, name, &entry.companions, part, &there) } else { missing() };
            }
            let Some(after) = prefix.and_then(|p| rest.strip_prefix(own.get(..usize::try_from(p).ok()?)?)) else { return missing() };
            rest = after;
            let Some(below) = self.below(entry, n, &there, part)? else { return missing() };
            (node, there) = below;
        }
        fail(part, format!("the tree is deeper than {MAX_DEPTH} files"))
    }

    /// The object that a tree leads to, and the place its files are named from; `None` if the tree is empty.
    fn below(&mut self, entry: &Entry, n: NodeRef, there: &[Hop], part: &str) -> Res<Option<(NodeRef, Vec<Hop>)>> {
        let (file, base, range) = {
            let v = self.value(n);
            let Some(file) = field(&v, "file").and_then(spelled).map(Cow::into_owned) else { return Ok(None) };
            (file, whole(&v, "base"), whole(&v, "offset").zip(whole(&v, "length")))
        };
        inside(&file, part)?;
        let Reached::At(at) = self.follow(&beside(there, &file))? else { return Ok(None) };
        let all = self.data_of(&at, part)?.1;
        let Some((offset, length)) = range.filter(|(o, n)| *o <= all.length && *n <= all.length - o) else {
            return fail(part, format!("a part of the tree reaches past the end of {}: there are {} bytes", shown(&file), all.length));
        };
        let node = self.open(&At::bytes(Extent { source: all.source, offset: all.offset + offset, length }, at.name), entry, part)?;
        let base = base.map_or(0, |b| usize::try_from(b).unwrap_or(usize::MAX).min(file.len()));
        Ok(Some((node, beside(there, &[&file[..base], own_name(there)].concat()))))
    }

    /// Does what is in a file say that it is part `no` of `count`?
    fn is_part(&mut self, root: NodeRef, p: &Parts, no: u64, count: u64, part: &str) -> Res<bool> {
        for (name, want) in [(&p.number, p.first.saturating_add(no - 1)), (&p.count, count)] {
            let Some(Reached::At(At { place: Place::Node(n), .. })) = self.find(root, name.as_bytes(), &[], part, &[])? else { return Ok(false) };
            if whole(&self.value(n), "value") != Some(want) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The object called `name` in one file; `None` if there is no such object.
    fn find(&mut self, root: NodeRef, name: &[u8], ids: &[(&str, &str)], part: &str, before: &[Hop]) -> Res<Option<Reached>> {
        if name.is_empty() {
            // A link in another file led to all of this one.
            return Ok(Some(Reached::At(At::node(root, String::new()))));
        }
        let companions = self.companions(root);
        let mut ordinal = ids.iter().find(|(k, _)| *k == "occurrence").map_or("last", |(_, v)| v);
        let mut ids: Vec<_> = ids.iter().copied().filter(|(k, _)| *k != "occurrence").collect();
        let mut top = root;
        let mut name = name.to_vec();
        let mut links = 0;
        loop {
            self.settle(top, part)?;
            let children = self.children(top);
            let mut named = self.named(&children, &name);
            if named.is_empty() {
                // A list beside the named things: an archive's entries in a format built on it, the tensors of
                // a model whose tree is that of its messages.
                let lists: Vec<_> = children.iter().copied().filter(|c| self.driver.role(*c) == Role::Array).collect();
                for c in &lists {
                    self.settle(*c, part)?;
                    named.extend(self.named(&self.children(*c), &name));
                }
            }
            let (node, rest, stay) = if !named.is_empty() {
                let found: Vec<_> = named.iter().copied().filter(|c| self.fits(*c, &ids, place(before), &companions)).collect();
                if found.is_empty() {
                    return fail(part, format!("none of the {} named {} fits the id. keys", named.len(), shown(&name)));
                }
                let nth = if ordinal == "last" { Some(found.len() as u64) } else { decimal(ordinal.as_bytes()) };
                let node = nth.and_then(|n| n.checked_sub(1)).and_then(|n| found.get(usize::try_from(n).ok()?));
                let Some(node) = node else {
                    return fail(part, format!("id.occurrence is \"last\" or a number from 1 to {} here", found.len()));
                };
                (Some(*node), Vec::new(), ids.iter().any(|(k, _)| *k == "link"))
            } else {
                let (node, rest) = self.linked_group(&children, &name);
                (node, rest, false)
            };
            if let Some((file, to)) = node.filter(|_| !stay).and_then(|n| self.link(n, &rest)) {
                links += 1;
                if links > MAX_LINKS {
                    return fail(part, format!("it leads through more than {MAX_LINKS} links"));
                }
                if let Some(file) = file {
                    inside(file.as_bytes(), part)?;
                    let mut chain = beside(place(before), file.as_bytes());
                    chain.push(Hop::Reference { name: to, text: part.to_string() });
                    return Ok(Some(Reached::Chain(chain)));
                }
                if to.is_empty() {
                    return Ok(Some(Reached::At(At::node(root, String::new()))));
                }
                (top, name, ordinal) = (root, to, "last");
                ids.clear();
                continue;
            }
            if let (Some(node), false) = (node, named.is_empty()) {
                return self.reached(node, &name, &companions, part, before).map(Some);
            }
            if matches!(self.driver.role(top), Role::Object | Role::Array) {
                let Some(node) = self.pointer(top, &name, part)? else { break };
                if !ids.is_empty() || ordinal != "last" {
                    return fail(part, format!("id.{} has nothing to choose here", ids.first().map_or("occurrence", |(k, _)| k)));
                }
                return Ok(Some(Reached::At(At::node(node, last_name(&name)))));
            }
            // A format whose objects have no names goes on in the one part that holds something: a document's
            // root, an archive's list of entries, the value of a pickle beside its opcodes.
            if children.iter().any(|c| field(&self.value(*c), "name").is_some()) {
                break;
            }
            let holds = |c: &NodeRef| self.is_thunk(*c) || self.driver.store.child_count(*c).unwrap_or(0) > 0;
            let mut inner: Vec<_> = children.iter().copied().filter(holds).collect();
            if inner.iter().any(|c| self.driver.role(*c) == Role::Object) {
                inner.retain(|c| self.driver.role(*c) != Role::Array);
            }
            match inner[..] {
                [one] if !self.is_data(one) => top = one,
                _ => {
                    // Several top values (a BSON file of two documents, a Java object stream): the first step is the
                    // position of one among the root's children, as in an array.
                    let (head, rest) = match name.iter().position(|b| *b == b'/') {
                        Some(i) => (&name[..i], &name[i + 1..]),
                        None => (&name[..], &[][..]),
                    };
                    let Some(k) = decimal(head).filter(|k| top == root && *k < children.len() as u64) else { break };
                    if !ids.is_empty() || ordinal != "last" {
                        return fail(part, format!("id.{} has nothing to choose here", ids.first().map_or("occurrence", |(k, _)| k)));
                    }
                    let mut node = Some(children[k as usize]);
                    if !rest.is_empty() {
                        // A leaf goes on in what was parsed from it, as everywhere in a pointer.
                        node = self.pointer(children[k as usize], rest, part)?;
                    }
                    let Some(node) = node else { break };
                    return Ok(Some(Reached::At(At::node(node, last_name(&name)))));
                }
            }
        }
        if links > 0 { fail(part, format!("nothing is named {}{}", shown(&name), self.problem(root))) } else { Ok(None) }
    }

    /// Where a link leads, as a file (`None` is this one) and a name; `None` if the node is not a link.
    fn link(&self, n: NodeRef, rest: &[u8]) -> Option<(Option<String>, Vec<u8>)> {
        let value = self.value(n);
        let Some(Value::Text(kind @ ("hard" | "soft" | "external"))) = field(&value, "link") else { return None };
        let mut target = field(&value, "target").and_then(spelled)?.to_vec();
        let name = field(&value, "name").and_then(spelled)?;
        let file = match (*kind, field(&value, "file")) {
            ("external", Some(Value::Text(f))) => Some(f.to_string()),
            ("external", _) => return None,
            _ => None,
        };
        if *kind == "soft" && !target.starts_with(b"/") {
            let group = name.iter().rposition(|c| *c == b'/').map_or(0, |i| i + 1);
            target.splice(..0, name[..group].iter().copied());
        }
        target.extend_from_slice(rest);
        let steps: Vec<&[u8]> = target.split(|c| *c == b'/').filter(|s| !s.is_empty() && *s != b".").collect();
        Some((file, steps.join(&b'/')))
    }

    /// The link that the longest beginning of a name is, and the rest of the name.
    fn linked_group(&self, children: &[NodeRef], name: &[u8]) -> (Option<NodeRef>, Vec<u8>) {
        let lists: Vec<_> = children.iter().copied().filter(|c| self.driver.role(*c) == Role::Array).collect();
        for cut in (1..name.len()).rev().filter(|i| name[*i] == b'/') {
            for c in &lists {
                let found = self.named(&self.children(*c), &name[..cut]);
                if let Some(n) = found.into_iter().rev().find(|n| field(&self.value(*n), "link").is_some()) {
                    return (Some(n), name[cut..].to_vec());
                }
            }
        }
        (None, Vec::new())
    }

    fn reached(&self, n: NodeRef, name: &[u8], companions: &[Companion], part: &str, before: &[Hop]) -> Res<Reached> {
        let value = self.value(n);
        for c in companions {
            let Some(Value::Text(file)) = field(&value, &c.field) else { continue };
            if whole(&value, "offset").is_some() {
                // Only its bytes are there, and they are read when they are asked for.
                return Ok(Reached::At(At { base: place(before).to_vec(), ..At::node(n, last_name(name)) }));
            }
            let mut chain = beside(place(before), &companion(c, file, place(before), part)?);
            chain.push(Hop::Reference { name: name.to_vec(), text: part.to_string() });
            return Ok(Reached::Chain(chain));
        }
        // The place of its file, for children that say in which file beside it their bytes are.
        Ok(Reached::At(At { base: place(before).to_vec(), ..At::node(n, last_name(name)) }))
    }

    /// Walk keys and positions, separated by `/` as in a JSON pointer (`~1` is a `/` in a key and `~0` a `~`).
    fn pointer(&mut self, top: NodeRef, name: &[u8], part: &str) -> Res<Option<NodeRef>> {
        let mut cur = top;
        for step in name.split(|c| *c == b'/') {
            let Some(n) = self.driver.value_node(cur) else { return Ok(None) };
            cur = n;
            self.settle(cur, part)?;
            while self.driver.role(cur) == Role::Leaf {
                // What was parsed from a value goes on inside it.
                let kids = self.children(cur);
                let [one] = kids[..] else { return Ok(None) };
                cur = one;
                self.settle(cur, part)?;
            }
            let number = decimal(step);
            let next = if self.driver.role(cur) == Role::Array {
                number.and_then(|i| self.driver.store.child_at(cur, usize::try_from(i).ok()?).ok().flatten())
            } else {
                let key = core::str::from_utf8(step).ok().map(|s| s.replace("~1", "/").replace("~0", "~"));
                key.and_then(|k| self.driver.member(cur, &k)).or_else(|| self.driver.member_at(cur, &Value::Int(number?.into())))
            };
            let Some(next) = next else { return Ok(None) };
            cur = next;
        }
        Ok(Some(cur))
    }

    /// `ns+pparse:/I0/I1`: positions in the tree of a parser.
    fn indexes(&mut self, p: &Part, at: &At) -> Res<At> {
        let known = p.ids().all(|(k, _)| ["parser", "pversion", "fixed"].contains(&k));
        let (Some(plugin), Some(version), true) = (p.id("parser").filter(|s| !s.is_empty()), p.id("pversion").filter(|s| !s.is_empty()), known) else {
            return fail(&p.text, "ns+pparse takes id.parser, id.pversion and perhaps id.fixed");
        };
        if self.driver.plugins.version(plugin).as_deref() != Some(version) {
            return fail(&p.text, format!("there is no plugin {plugin} of version {version}"));
        }
        let fixed = p.id("fixed").filter(|s| !s.is_empty());
        let table = self.driver.table();
        let entry = table.as_ref().and_then(|t| {
            t.entries().iter().find(|e| {
                let raw = if e.plugin == plugin { self.driver.profile_fixed(plugin, &e.name) } else { None };
                raw.is_some_and(|raw| match fixed {
                    Some(want) => hex(&sha256(&raw)) == want,
                    None => raw == enc(&Value::Null) || raw == self.driver.given(plugin),
                })
            })
        });
        let Some(entry) = entry else { return fail(&p.text, format!("no profile of {plugin} has this fixed state")) };
        let mut node = self.open(at, entry, &p.text)?;
        for step in p.name.split(|c| *c == b'/').filter(|_| !p.name.is_empty()) {
            let Some(index) = decimal(step) else { return fail(&p.text, "the path of ns+pparse is child positions") };
            self.settle(node, &p.text)?;
            let child = usize::try_from(index).ok().and_then(|i| self.driver.store.child_at(node, i).ok().flatten());
            match child {
                Some(c) => node = c,
                None => return fail(&p.text, format!("there is no child {index}{}", self.problem(node))),
            }
        }
        Ok(At::node(node, at.name.clone()))
    }

    // ---------- is.* ----------

    fn unchecked_key(&mut self, key: String) {
        if !self.unchecked.contains(&key) {
            self.unchecked.push(key);
        }
    }

    fn check(&mut self, p: &Part, at: &At) -> Res<()> {
        for (key, want) in &p.filters {
            match key.as_str() {
                "is.size" => {
                    let have = self.data_of(at, &p.text)?.1.length;
                    if decimal(want.as_bytes()) != Some(have) {
                        return fail(&p.text, format!("is.size is {want}, but it has {have} bytes"));
                    }
                }
                "is.hash" => {
                    for one in want.split(',') {
                        self.check_hash(p, at, one)?;
                    }
                }
                "is.variant" => self.check_variant(p, at, want)?,
                k if k.starts_with("is.") => self.unchecked_key(key.clone()),
                _ => {}
            }
        }
        Ok(())
    }

    /// The word that a hunt gives for the version or kind of a format.
    fn check_variant(&mut self, p: &Part, at: &At, want: &str) -> Res<()> {
        if let Place::Node(n) = at.place {
            self.settle(n, &p.text)?;
            let value = self.value(n);
            let text = |v: &Value| match v {
                Value::Text(t) => Some(t.to_string()),
                Value::Int(n) => Some(n.to_string()),
                _ => None,
            };
            let (key, rest) = want.split_once('-').unwrap_or((want, ""));
            let found = match field(&value, "variant").and_then(&text) {
                Some(have) => Some((have == want, have)),
                None => field(&value, key).and_then(&text).map(|have| (have == rest, format!("{key}-{have}"))),
            };
            match found {
                Some((true, _)) => return Ok(()),
                Some((false, have)) => return fail(&p.text, format!("is.variant is {want}, but it is {have}")),
                None => {}
            }
        }
        self.unchecked_key("is.variant".into());
        Ok(())
    }

    fn check_hash(&mut self, p: &Part, at: &At, one: &str) -> Res<()> {
        let fields: Vec<&str> = one.split(':').collect();
        let (algo, length, offset, want) = match fields[..] {
            [a, l, o, v] => (a, l, o, v),
            [a, v] => (a, "", "", v),
            _ => ("", "", "", ""),
        };
        let (size, start) = (decimal(length.as_bytes()), decimal(offset.as_bytes()));
        if algo.is_empty() || (!length.is_empty() && size.is_none()) || (!offset.is_empty() && start.is_none()) {
            return fail(&p.text, "is.hash is algorithm:length:offset:value");
        }
        if algo != "sha256" && algo != "crc32" {
            self.unchecked_key(format!("is.hash={algo}"));
            return Ok(());
        }
        let range = self.data_of(at, &p.text)?.1;
        let start = start.unwrap_or(0);
        let size = size.unwrap_or(range.length.saturating_sub(start));
        if start.checked_add(size).is_none_or(|end| end > range.length) {
            return fail(&p.text, format!("is.hash covers more than the {} bytes there are", range.length));
        }
        let (mut sha, mut crc) = (Sha256::new(), Crc32::new());
        let got = self.pieces(Extent { source: range.source, offset: range.offset + start, length: size }, |b| {
            if algo == "sha256" { sha.update(b) } else { crc.update(b) }
            true
        });
        let have = if algo == "sha256" { hex(&sha.finalize()) } else { format!("{:08x}", crc.value()) };
        if got != size || have != want {
            return fail(&p.text, format!("is.hash does not match: the {algo} is {have}"));
        }
        Ok(())
    }
}

/// The name of the companion that a field gives, relative to the file at `base`.
fn companion(c: &Companion, field: &str, base: &[Hop], part: &str) -> Res<Vec<u8>> {
    let Some(file) = c.file(own_name(base), field) else {
        return fail(part, format!("it refers to a file named after this one, and {} is not a name for that", shown(own_name(base))));
    };
    inside(&file, part)?;
    Ok(file)
}

/// A file names its companions: it must not lead out of its own directory.
fn inside(file: &[u8], part: &str) -> Res<()> {
    if file.is_empty() || file.starts_with(b"/") || file.contains(&0) || file.split(|c| matches!(c, b'/' | b'\\')).any(|s| s == b"..") {
        return fail(part, format!("it refers to {}, which is not a file beside this one", shown(file)));
    }
    Ok(())
}

/// A field that is a whole number.
fn whole(value: &Value, key: &str) -> Option<u64> {
    if let Some(Value::Int(n)) = field(value, key) { u64::try_from(*n).ok() } else { None }
}

fn no_ids(p: &Part) -> Res<()> {
    match p.ids().next() {
        Some((k, _)) => fail(&p.text, format!("id.{k} has nothing to choose here")),
        None => Ok(()),
    }
}

fn slice(p: &Part, range: Extent) -> Res<Extent> {
    let Some((offset, length)) = slice_of(p) else {
        return fail(&p.text, "a slice has one offset and one length, both decimal");
    };
    if offset > range.length || length > range.length - offset {
        return fail(&p.text, format!("the slice reaches past the end: there are {} bytes", range.length));
    }
    Ok(Extent { source: range.source, offset: range.offset + offset, length })
}
