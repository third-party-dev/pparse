//! The hdf5 parser plugin (M5): superblock versions 0 to 3, groups and attributes in the old and the new way, all
//! chunk indexes. It is also the codec that puts the chunks of a dataset together (`codec.rs`).
//!
//! An HDF5 file is a graph: groups have links to objects, and several links can lead to one object, or back up.
//! The tree has each object once, under the root and with its path as its name, in the order of a breadth-first
//! walk in which the links of a group are sorted by name. So an object's name is the shortest of its paths, and
//! the first of those; it does not depend on what is loaded, or when.
//!
//! * Root node: value `{superblock, address[, base][, attributes]}`, of the file and its root group.
//! * Its first child is an `array` with the value `"links"`: a `link` node for each link that is not the one an object
//!   is named after. Its value is `{name, link: "hard" or "soft", target}`, or `{name, link: "external", file, target}`.
//!   A target that begins with `/` starts at the root, else at the group that has the link.
//! * Then the objects. `group`: `{name, address[, attributes]}`.
//!   `tensor`, a dataset: `{name, address, dtype, itemsize, shape, nbytes, layout[, type][, byte_order][, max_shape]
//!   [, chunk_shape][, filters][, attributes]}`; `type` says more where `dtype` does not say it all. `type`, a named
//!   datatype: `{name, address, dtype, itemsize[, type][, attributes]}`. `unread`: an object that could not be read,
//!   with the error.
//! * The bytes of a dataset are its `data`, a span: a format built on this one reads them there. They are the node's span if they are in one piece. Else it has a `data` child whose source is the
//!   decoded elements in order (made when it is read), and an `array` `chunks`, loaded on demand: a `chunk` node
//!   for each with its bytes as they are stored and `{index, offset[, skipped_filters]}`.
//! * `attributes` maps names to values: numbers, text, and lists of them (nested as the shape is). Text over 1 KiB is
//!   a span. What is not shown, by its type or because it is longer than 64 KiB, is `{dtype, itemsize, shape, data}`.
//!
//! The filters that are undone: deflate, shuffle, fletcher32, szip, nbit, scaleoffset (`filters.rs`) and lzf.
//!
//! * A dataset whose bytes are in other files has the `layout` `external` and an `external` child `{index, file, offset[, length]}` for each
//!   piece, in order. In one piece, the dataset has `file`, `offset` and `length` too: the manifest claims `file`, so the host reads its
//!   bytes from that file when they are asked for. The bytes of several pieces are theirs one after another: the host joins them
//!   (spec/unipath.md, "References to other files").
//!
//! * A virtual dataset has the `layout` `virtual` and a `virtual` child `{index, file, dataset, source_selection, selection}` for each part:
//!   which elements of which dataset (`file` `.` is this one) are which of its own. Its bytes are those of its `piece` children, one after
//!   another: `{index[, file], object, at, length}` are `length` bytes of the dataset `object`, without a `file` in this one, from the element
//!   `at` on (its place in each dimension, or one number in the order of all), and `{index, fill, length}` are elements that no part has.
//!   Where parts have the same elements the last one counts. A source whose elements are stored in another way is not converted, and
//!   one that is missing is an error (HDF5 gives the fill value).
//!
//! Not read: virtual datasets whose sources have numbers in their names (`%b`), tables of shared messages, compressed heaps, layouts of versions 1 and 2.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod codec;
mod dataset;
mod file;
mod filters;
mod judge;
mod pieces;
mod trees;
mod types;

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::Reads;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

use codec::Params;
use dataset::*;
use file::*;
use trees::{Link, To};
use types::*;

const SIGNATURE: &[u8] = b"\x89HDF\r\n\x1a\n";
const R_READS: u64 = 1;
const R_DERIVE: u64 = 2;
/// Objects that are looked at together, so that they are asked for together.
const AHEAD: usize = 64;
/// What is kept of the file between objects.
const KEEP: u64 = 4 << 20;
const PAGE: usize = 1024;
const MAX_NAME: usize = 64 << 10;

/// The place of a superblock: behind a user block of 512 bytes, or twice that, and so on.
fn places(from: u64) -> impl Iterator<Item = u64> {
    core::iter::once(from).chain((9..48).map(move |k| from.saturating_add(1 << k)))
}

struct Super {
    version: u64,
    sizes: Sizes,
    root: u64,
    /// Where the file ends, by its own account.
    end: Option<u64>,
}

fn superblock(r: &Reads, from: u64) -> Res<Super> {
    let end = r.end();
    let mut at = None;
    for p in places(from).take_while(|p| *p < end) {
        if r.near(p, 8, 1024)? == SIGNATURE {
            at = Some(p);
            break;
        }
    }
    let Some(base) = at else { return if end - from < 8 { Err(E::Cut) } else { bad("there is no HDF5 superblock") } };
    let look = File::new(r, Sizes { base, o: 8, l: 8 });
    let version = look.get(base + 8, 1)?[0] as u64;
    let (o, l) = match version {
        0 | 1 => (look.get(base + 13, 1)?[0] as u64, look.get(base + 14, 1)?[0] as u64),
        2 | 3 => (look.get(base + 9, 1)?[0] as u64, look.get(base + 10, 1)?[0] as u64),
        _ => return unsupported("the superblock has an unknown version"),
    };
    let good = |n| matches!(n, 2 | 4 | 8);
    if !good(o) || !good(l) {
        return bad("the superblock has sizes that cannot be");
    }
    let f = File::new(r, Sizes { base, o, l });
    let (end, root) = if version < 2 {
        let head = if version == 0 { 24 } else { 28 };
        let mut c = Cur::new(f.get(base, head + 6 * o)?);
        c.take(head + 2 * o)?;
        let end = c.u(o)?;
        c.take(2 * o)?;
        (end, f.to(&mut c)?)
    } else {
        let mut c = Cur::new(f.sealed(base, 12 + 4 * o + 4, SIGNATURE)?);
        c.take(12 + 2 * o)?;
        (c.u(o)?, f.to(&mut c)?)
    };
    if f.damaged.get() {
        return bad("the checksum of the superblock does not match");
    }
    // It counts from the start of the file, unlike the addresses.
    Ok(Super { version, sizes: f.sizes, root, end: from.checked_add(end).filter(|_| end != u64::MAX >> (64 - 8 * o)) })
}

/// What an object is and has.
struct Object {
    what: What,
    attributes: Vec<Attribute>,
    links: Vec<Link>,
    /// What is wrong with a part of it.
    errors: Vec<(ErrorCode, &'static str)>,
}

enum What {
    Group,
    Dataset(Dataset),
    Type(Type),
    /// Its shape and type, if these can be told, but not the way it is stored.
    Unknown,
}

fn object(f: &File, at: u64) -> Res<Object> {
    let messages = messages(f, at)?;
    let mut o = Object { what: What::Unknown, attributes: Vec::new(), links: Vec::new(), errors: Vec::new() };
    let mut waits = false;
    // A part that cannot be read does not take the others with it.
    let mut keep = |r: Res<()>, errors: &mut Vec<_>| match r {
        Err(E::Need) => {
            waits = true;
            Ok(())
        }
        Err(E::Bad(code, message)) => {
            errors.push((code, message));
            Ok(())
        }
        r => r,
    };
    let (attributes, links) = (&mut o.attributes, &mut o.links);
    let mut group = false;
    let mut old = None;
    let mut fresh = false;
    for m in &messages {
        let mut c = Cur::new(&m.body);
        let read = match m.kind {
            0x0c => Attribute::parse(f, m.at, &m.body).map(|a| attributes.push(a)),
            0x06 => {
                fresh = true;
                Link::parse(f, &m.body).map(|l| links.push(l))
            }
            0x02 | 0x15 => (|| {
                fresh |= m.kind == 2;
                c.take(1)?;
                let flags = c.u(1)?;
                c.take(if flags & 1 == 0 { 0 } else if m.kind == 2 { 8 } else { 2 })?;
                let (heap, tree) = (f.addr(&mut c)?, f.addr(&mut c)?);
                let Some((heap, tree)) = heap.zip(tree) else { return Ok(()) };
                for (at, b) in trees::dense(f, heap, tree, if m.kind == 2 { 5 } else { 8 })? {
                    if m.kind == 2 { links.push(Link::parse(f, &b)?) } else { attributes.push(Attribute::parse(f, at, &b)?) }
                }
                Ok(())
            })(),
            0x11 => (|| {
                old = Some((f.to(&mut c)?, f.to(&mut c)?));
                Ok(())
            })(),
            _ => Ok(()),
        };
        group |= matches!(m.kind, 0x02 | 0x06 | 0x0a | 0x11);
        keep(read, &mut o.errors)?;
    }
    if let Some((tree, heap)) = old.filter(|_| !fresh) {
        keep(trees::symbols(f, tree, heap).map(|l| *links = l), &mut o.errors)?;
    }
    links.sort_by(|a, b| a.name.cmp(&b.name));
    let what = if Dataset::is(&messages) {
        Dataset::parse(f, &messages).map(What::Dataset)
    } else if group {
        Ok(What::Group)
    } else if let Some(m) = messages.iter().find(|m| m.kind == 3) {
        Type::parse(&mut Cur::new(&m.body), 0).map(What::Type)
    } else {
        Ok(What::Unknown)
    };
    let read = what.map(|w| o.what = w);
    keep(read, &mut o.errors)?;
    if f.damaged.get() {
        o.errors.push((ErrorCode::Malformed, "a checksum does not match"));
    }
    if waits { Err(E::Need) } else { Ok(o) }
}

fn slashed(group: &[u8], name: &[u8]) -> Vec<u8> {
    if group.is_empty() { name.to_vec() } else { [group, b"/", name].concat() }
}

enum St {
    Tree(Tree),
    Chunks { sizes: Sizes, object: u64, end: u64, done: usize, reads: Reads, all: Option<(Vec<Chunk>, Vec<u64>)> },
}

/// The walk over the objects.
#[derive(Default)]
struct Tree {
    sizes: Option<Sizes>,
    version: u64,
    end: Option<u64>,
    /// The objects that were found, in order: the place of the header, and the name.
    found: Vec<(u64, Vec<u8>)>,
    /// Which of them has its header at a place.
    known: BTreeMap<u64, usize>,
    next: usize,
    /// The links of a group are not all known, so what comes after them would not be in its place.
    cut: bool,
    /// The name of the node with the links in this step's output.
    list: Option<u64>,
    reads: Reads,
}

impl State for St {
    fn decode(v: &Value, _span: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::Tree(Tree::default()));
        }
        let sizes = |r: &mut StateReader| Some(Sizes { base: r.u64()?, o: r.u64()?, l: r.u64()? });
        if let Some(mut r) = StateReader::new(v, "chunks") {
            let sizes = sizes(&mut r)?;
            return Some(St::Chunks { sizes, object: r.u64()?, end: r.u64()?, done: r.u64()? as usize, reads: Reads::read(&mut r)?, all: None });
        }
        let mut r = StateReader::new(v, "tree")?;
        let s = sizes(&mut r)?;
        let mut t = Tree {
            sizes: Some(s).filter(|s| s.o != 0),
            version: r.u64()?,
            end: Some(r.u64()?).filter(|e| *e != u64::MAX),
            next: r.u64()? as usize,
            cut: r.u64()? != 0,
            reads: Reads::read(&mut r)?,
            ..Tree::default()
        };
        let places = r.list()?.to_vec();
        let names = r.chunks()?;
        let mut c = Cur::new(&names);
        for p in places {
            let Value::Int(p) = p else { return None };
            let n = c.u(4).ok()?;
            let at = u64::try_from(p).ok()?;
            t.known.insert(at, t.found.len());
            t.found.push((at, c.take(n).ok()?.to_vec()));
        }
        Some(St::Tree(t))
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        match self {
            St::Chunks { sizes, object, end, done, reads, .. } => chunks_state(*sizes, *object, *end, *done, reads.encode(pool)),
            St::Tree(t) => {
                let s = t.sizes.unwrap_or(Sizes { base: 0, o: 0, l: 0 });
                let numbers = [s.base, s.o, s.l, t.version, t.end.unwrap_or(u64::MAX), t.next as u64, t.cut as u64];
                let mut v = vec![PV::Str("tree")];
                v.extend(numbers.map(PV::int));
                v.push(t.reads.encode(pool));
                v.push(PV::List(t.found.iter().map(|(at, _)| PV::int(*at)).collect()));
                let names: Vec<u8> = t.found.iter().flat_map(|(_, n)| (n.len() as u32).to_le_bytes().into_iter().chain(n.iter().copied())).collect();
                v.push(pool.chunks(&names));
                PV::List(v)
            }
        }
    }
}

fn chunks_state(s: Sizes, object: u64, end: u64, done: usize, reads: PV) -> PV {
    PV::List(vec![PV::Str("chunks"), PV::int(s.base), PV::int(s.o), PV::int(s.l), PV::int(object), PV::int(end), PV::int(done as u64), reads])
}

fn add(cx: &mut Cx, parent: NodeTarget, kind: &'static str, span: Option<Span>, value: PV) -> u64 {
    let local = cx.ops.len() as u64;
    cx.ops.push(POp::Add { local, parent, kind, span, value });
    local
}

impl Tree {
    fn step(&mut self, cx: &mut Cx, input: &Input) -> Flow {
        self.list = None;
        let span = input.span;
        self.reads.take(input, R_READS, span.offset.saturating_add(span.length));
        let sizes = match self.sizes {
            Some(s) => s,
            None => match superblock(&self.reads, span.offset) {
                Ok(s) => {
                    (self.version, self.end, self.sizes) = (s.version, s.end, Some(s.sizes));
                    self.found.push((s.root, Vec::new()));
                    self.known.insert(s.root, 0);
                    let links = add(cx, NodeTarget::SelfNode, "array", Some(Span { length: 0, ..span }), PV::Str("links"));
                    cx.ops.push(POp::Open { local: links });
                    self.list = Some(links);
                    s.sizes
                }
                Err(E::Need) => return self.reads.ask(input, R_READS),
                Err(E::Cut) => return Flow::Fail(ErrorCode::Truncated, "the file ends inside the superblock"),
                Err(E::Bad(code, message)) => return Flow::Fail(code, message),
            },
        };
        for _ in 0..input.budget.substeps.clamp(1, AHEAD as u64) {
            let Some((at, name)) = self.found.get(self.next).cloned() else { return self.finish(cx, span) };
            let f = File::new(&self.reads, sizes);
            let read = object(&f, at);
            if read.as_ref().err() == Some(&E::Need) {
                // What the next ones need is asked for with it.
                for (at, _) in self.found.iter().skip(self.next + 1).take(AHEAD) {
                    let _ = object(&File::new(&self.reads, sizes), *at);
                }
                return self.reads.ask(input, R_READS);
            }
            // The texts of attributes can be elsewhere again.
            let attributes = match &read {
                Ok(o) => {
                    let mut waits = false;
                    let mut out = Vec::new();
                    let mut errors = Vec::new();
                    for a in &o.attributes {
                        match a.value(&f, cx.pool, span.source) {
                            Ok(v) => out.push((cx.pool.text(&a.name), v)),
                            Err(E::Need) => waits = true,
                            Err(E::Bad(code, message)) => errors.push((code, message)),
                            Err(E::Cut) => errors.push((ErrorCode::Truncated, "the file ends before the text of an attribute")),
                        }
                    }
                    if waits {
                        return self.reads.ask(input, R_READS);
                    }
                    (out, errors)
                }
                Err(_) => (Vec::new(), Vec::new()),
            };
            // Elements that are not in one piece get a source of their own.
            let mut decoded = None;
            if let Ok(Object { what: What::Dataset(d), .. }) = &read {
                let pieces = matches!(d.layout, Layout::Chunked { .. } | Layout::Contiguous { at: None, .. });
                if pieces && d.length > 0 {
                    let params = Params { sizes, object: at };
                    match input.replies.iter().find(|r| r.id == R_DERIVE) {
                        Some(Reply { result: ReplyResult::Source(id), .. }) => decoded = Some(*id),
                        Some(_) => {}
                        None => return Flow::Wait(vec![PReq::Derive { id: R_DERIVE, codec: "hdf5", params: params.pv(), inputs: vec![span] }]),
                    }
                }
            }
            let links = self.report(cx, input, at, &name, read, attributes, decoded);
            self.follow(cx, &name, links);
            self.next += 1;
            if self.reads.size() > KEEP {
                self.reads.clear();
            }
            if decoded.is_some() {
                // The reply was this object's.
                return Flow::Again;
            }
        }
        Flow::Again
    }

    /// The node of an object. Gives its links, `None` if they are not known.
    #[allow(clippy::type_complexity)]
    fn report(&self, cx: &mut Cx, input: &Input, at: u64, name: &[u8], read: Res<Object>, attributes: (Vec<(PV, PV)>, Vec<(ErrorCode, &'static str)>), decoded: Option<u64>) -> Option<Vec<Link>> {
        let span = input.span;
        let sizes = self.sizes.unwrap_or(Sizes { base: 0, o: 8, l: 8 });
        let root = self.next == 0;
        let mut v = if root { vec![("superblock", PV::int(self.version))] } else { vec![("name", cx.pool.text(name))] };
        v.push(("address", PV::int(at - sizes.base)));
        if root && sizes.base != span.offset {
            v.push(("base", PV::int(sizes.base - span.offset)));
        }
        let mut errors = attributes.1;
        let mut place = None;
        let mut pieces = false;
        let mut parts: Vec<PV> = Vec::new();
        let mut virtual_parts: Vec<PV> = Vec::new();
        let mut runs: Vec<PV> = Vec::new();
        let mut links = Some(Vec::new());
        let kind = match read {
            Err(e) => {
                errors.push(match e {
                    E::Bad(code, message) => (code, message),
                    _ => (ErrorCode::Truncated, "the file ends before a part of this object"),
                });
                if e == E::Cut {
                    links = None;
                }
                "unread"
            }
            Ok(o) => {
                errors.extend(o.errors);
                links = Some(o.links);
                match o.what {
                    What::Group => "group",
                    What::Unknown => "unread",
                    What::Type(t) => {
                        v.extend([("dtype", PV::Str(t.name())), ("itemsize", PV::int(t.size()))]);
                        v.extend(t.details(cx.pool).map(|d| ("type", d)));
                        "type"
                    }
                    What::Dataset(d) => {
                        pieces = matches!(d.layout, Layout::Chunked { .. });
                        dataset(cx, &mut v, &d);
                        place = match d.layout {
                            _ if d.length == 0 => None,
                            Layout::Compact { at, length } => Some((at, length)),
                            Layout::Contiguous { at: Some(at), .. } => Some((at, d.length)),
                            _ => None,
                        };
                        if let Layout::Compact { length, .. } | Layout::Contiguous { at: Some(_), length } = d.layout {
                            if length < d.length {
                                place = None;
                                errors.push((ErrorCode::Malformed, "there is less data than the shape needs"));
                            }
                        }
                        if let Layout::External(list) = &d.layout {
                            for (i, p) in list.iter().enumerate() {
                                let mut e = vec![("index", PV::int(i as u64)), ("file", cx.pool.text(&p.file)), ("offset", PV::int(p.offset))];
                                e.extend(p.size.map(|n| ("length", PV::int(n))));
                                parts.push(PV::map(e));
                            }
                            // In one piece: the dataset is where its bytes are, as a field of ONNX that names another file.
                            if let [p] = list.as_slice() {
                                v.extend([("file", cx.pool.text(&p.file)), ("offset", PV::int(p.offset))]);
                                v.push(("length", PV::int(p.size.unwrap_or(d.length).min(d.length))));
                            }
                            let total = list.iter().try_fold(0u64, |n, p| p.size.map(|s| n.saturating_add(s)));
                            if total.is_some_and(|t| t < d.length) {
                                errors.push((ErrorCode::Malformed, "there is less data than the shape needs"));
                            }
                        }
                        if let Layout::Virtual(list) = &d.layout {
                            for (i, m) in list.iter().enumerate() {
                                let (source, selection) = (selection(&m.source), selection(&m.selection));
                                let e = vec![("index", PV::int(i as u64)), ("file", cx.pool.text(&m.file)), ("dataset", cx.pool.text(&m.dataset)), ("source_selection", source), ("selection", selection)];
                                virtual_parts.push(PV::map(e));
                            }
                            match pieces::pieces(list, &d.space.dims) {
                                _ if d.length == 0 => {}
                                Ok(found) => {
                                    let size = d.ty.size();
                                    for (i, (n, from)) in found.into_iter().enumerate() {
                                        let mut e = vec![("index", PV::int(i as u64))];
                                        match from {
                                            Some(p) => {
                                                let m = &list[p.mapping];
                                                if m.file != b"." {
                                                    e.push(("file", cx.pool.text(&m.file)));
                                                }
                                                let names: Vec<&[u8]> = m.dataset.split(|c| *c == b'/').filter(|s| !s.is_empty() && *s != b".").collect();
                                                e.extend([("object", cx.pool.text(&names.join(&b'/'))), ("at", ints(&p.at))]);
                                            }
                                            None if d.fill.len() as u64 == size => e.push(("fill", cx.pool.bytes(&d.fill))),
                                            None => e.push(("fill", cx.pool.bytes(&[0]))),
                                        }
                                        e.push(("length", PV::int(n * size)));
                                        runs.push(PV::map(e));
                                    }
                                }
                                Err(E::Bad(code, message)) => errors.push((code, message)),
                                Err(_) => errors.push((ErrorCode::Internal, "the parts of a virtual dataset cannot be put together")),
                            }
                        }
                        if place.is_some_and(|(at, n)| at.saturating_add(n) > self.reads.end()) {
                            errors.push((ErrorCode::Truncated, "the data is not all inside the file"));
                        }
                        "tensor"
                    }
                }
            }
        };
        let length = decoded.map_or(0, |_| self.length_of(at, sizes));
        let decoded = decoded.filter(|_| !root).map(|source| Span { source, offset: 0, length });
        let place = place.map(|(offset, length)| Span { source: span.source, offset, length });
        v.extend(decoded.or(place).filter(|_| !root).map(|d| ("data", PV::Span(d))));
        if !attributes.0.is_empty() {
            v.push(("attributes", PV::Map(attributes.0)));
        }
        let node = if root {
            cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: Vec::new(), value: PV::map(v) });
            NodeTarget::SelfNode
        } else {
            NodeTarget::Local(add(cx, NodeTarget::SelfNode, kind, place, PV::map(v)))
        };
        if decoded.is_some() {
            add(cx, node, "data", decoded, PV::Null);
        }
        // The pieces in other files: the host reads each from its file when its bytes are asked for.
        for p in parts {
            add(cx, node, "external", None, p);
        }
        // What a virtual dataset is made of.
        for p in virtual_parts {
            add(cx, node, "virtual", None, p);
        }
        for p in runs {
            add(cx, node, "piece", None, p);
        }
        if pieces && !root {
            let local = cx.ops.len() as u64;
            let reads = Reads::default().encode(cx.pool);
            let init = chunks_state(sizes, at, span.offset.saturating_add(span.length), 0, reads);
            let span = Span { offset: at, length: 0, ..span };
            cx.ops.push(POp::Thunk { local, parent: node, parser: "hdf5".into(), fixed: PFixed::Inherit, init, span, required: false, kind: Some("array") });
        }
        for (code, message) in errors {
            cx.ops.push(POp::Error { node, code, message });
        }
        links
    }

    /// The decoded length of a dataset that was just read.
    fn length_of(&self, at: u64, sizes: Sizes) -> u64 {
        let f = File::new(&self.reads, sizes);
        messages(&f, at).and_then(|m| Dataset::parse(&f, &m)).map_or(0, |d| d.length)
    }

    /// The links of a group: objects that are new are looked at later, the other links are reported.
    fn follow(&mut self, cx: &mut Cx, group: &[u8], links: Option<Vec<Link>>) {
        let Some(links) = links else {
            self.cut = true;
            return;
        };
        if self.cut {
            return;
        }
        for l in links {
            let name = slashed(group, &l.name);
            let mut v = vec![("name", cx.pool.text(&name))];
            let mut error = None;
            match l.to {
                To::Hard(at) => {
                    if name.len() > MAX_NAME {
                        error = Some((ErrorCode::Limit, "the path is longer than 64 KiB"));
                    } else if !self.known.contains_key(&at) {
                        self.known.insert(at, self.found.len());
                        self.found.push((at, name));
                        continue;
                    }
                    let own = self.known.get(&at).map_or(&[][..], |i| &self.found[*i].1);
                    v.extend([("link", PV::Str("hard")), ("target", cx.pool.text(&[b"/", own].concat()))]);
                }
                To::Soft(to) => v.extend([("link", PV::Str("soft")), ("target", cx.pool.text(&to))]),
                To::External(file, to) => v.extend([("link", PV::Str("external")), ("file", cx.pool.text(&file)), ("target", cx.pool.text(&to))]),
                To::Other => v.push(("link", PV::Str("other"))),
            }
            let list = self.list(cx);
            let node = add(cx, list, "link", None, PV::map(v));
            if let Some((code, message)) = error {
                cx.ops.push(POp::Error { node: NodeTarget::Local(node), code, message });
            }
        }
    }

    fn list(&mut self, cx: &mut Cx) -> NodeTarget {
        NodeTarget::Local(*self.list.get_or_insert_with(|| {
            let local = cx.ops.len() as u64;
            cx.ops.push(POp::At { local, parent: NodeTarget::SelfNode, ordinal: 0 });
            local
        }))
    }

    fn finish(&mut self, cx: &mut Cx, span: Span) -> Flow {
        let node = self.list(cx);
        cx.ops.push(POp::Close { node, length: 0 });
        if self.end.is_some_and(|e| e > self.reads.end()) {
            // For a format built on this one.
            cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str("truncated")], value: PV::Bool(true) });
            cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Truncated, message: "the file is shorter than its superblock says" });
        }
        Flow::Done(span.length)
    }
}

/// What the value of a dataset's node says about it.
/// A selection: `{type: "all"}`, `"none"`, `{type: "points", points}`, `{type: "hyperslab", start, stride, count, block}` (null: no end) or
/// `{type: "blocks", blocks: [[first, last], ...]}`.
fn selection(s: &Selection) -> PV {
    let opt = |v: Option<u64>| v.map_or(PV::Null, PV::int);
    match s {
        Selection::All => PV::map(vec![("type", PV::Str("all"))]),
        Selection::None => PV::map(vec![("type", PV::Str("none"))]),
        Selection::Points(p) => PV::map(vec![("type", PV::Str("points")), ("points", PV::List(p.iter().map(|x| ints(x)).collect()))]),
        Selection::Regular(d) => PV::map(vec![
            ("type", PV::Str("hyperslab")),
            ("start", PV::List(d.iter().map(|x| opt(x[0])).collect())),
            ("stride", PV::List(d.iter().map(|x| opt(x[1])).collect())),
            ("count", PV::List(d.iter().map(|x| opt(x[2])).collect())),
            ("block", PV::List(d.iter().map(|x| opt(x[3])).collect())),
        ]),
        Selection::Blocks(b) => PV::map(vec![("type", PV::Str("blocks")), ("blocks", PV::List(b.iter().map(|(a, z)| PV::List(vec![ints(a), ints(z)])).collect()))]),
    }
}

fn dataset(cx: &mut Cx, v: &mut Vec<(&'static str, PV)>, d: &Dataset) {
    v.extend([("dtype", PV::Str(d.ty.name())), ("itemsize", PV::int(d.ty.size()))]);
    v.push(("shape", if d.space.null { PV::Null } else { ints(&d.space.dims) }));
    v.push(("nbytes", PV::int(d.length)));
    v.push(("layout", PV::Str(match d.layout {
        Layout::Compact { .. } => "compact",
        Layout::Contiguous { .. } => "contiguous",
        Layout::Chunked { .. } => "chunked",
        Layout::External(_) => "external",
        Layout::Virtual(_) => "virtual",
    })));
    v.extend(d.ty.details(cx.pool).map(|t| ("type", t)));
    if d.ty.is_big() {
        v.push(("byte_order", PV::Str("big")));
    }
    if d.space.most.iter().zip(&d.space.dims).any(|(m, n)| *m != Some(*n)) {
        v.push(("max_shape", PV::List(d.space.most.iter().map(|m| m.map_or(PV::Null, PV::int)).collect())));
    }
    if let Layout::Chunked { shape, .. } = &d.layout {
        v.push(("chunk_shape", ints(shape)));
    }
    if !d.filters.is_empty() {
        v.push(("filters", PV::List(d.filters.iter().map(|f| f.name().map_or(PV::int(f.id), PV::Str)).collect())));
    }
}

fn list_chunks(cx: &mut Cx, input: &Input, sizes: Sizes, object: u64, done: &mut usize, reads: &mut Reads, all: &mut Option<(Vec<Chunk>, Vec<u64>)>) -> Flow {
    if all.is_none() {
        let f = File::new(reads, sizes);
        let found = messages(&f, object).and_then(|m| Dataset::parse(&f, &m)).and_then(|d| Ok((d.chunks(&f, 0, u64::MAX)?, d.chunk_shape().to_vec())));
        match found {
            Ok(found) => {
                if *done == 0 {
                    cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: Vec::new(), value: PV::Str("chunks") });
                    if f.damaged.get() {
                        cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Malformed, message: "a checksum does not match" });
                    }
                }
                *all = Some(found);
            }
            Err(E::Need) => return reads.ask(input, R_READS),
            Err(E::Cut) => return Flow::Fail(ErrorCode::Truncated, "the file ends before the list of chunks does"),
            Err(E::Bad(code, message)) => return Flow::Fail(code, message),
        }
    }
    let Some((chunks, shape)) = all else { return Flow::Fail(ErrorCode::Internal, "no chunks") };
    for c in chunks.iter().skip(*done).take(PAGE) {
        let offset: Vec<u64> = c.index.iter().zip(shape.iter()).map(|(i, n)| i * n).collect();
        let mut v = vec![("index", ints(&c.index)), ("offset", ints(&offset))];
        if c.mask != 0 {
            v.push(("skipped_filters", PV::int(c.mask)));
        }
        let end = c.at.checked_add(c.size);
        let node = add(cx, NodeTarget::SelfNode, "chunk", end.map(|_| Span { source: input.span.source, offset: c.at, length: c.size }), PV::map(v));
        if end.is_none_or(|e| e > reads.end()) {
            cx.ops.push(POp::Error { node: NodeTarget::Local(node), code: ErrorCode::Truncated, message: "the data is not all inside the file" });
        }
    }
    *done += PAGE;
    if *done >= chunks.len() { Flow::Done(input.span.length) } else { Flow::Again }
}

#[derive(Default)]
pub struct Hdf5 {
    live: Live<St>,
    /// Set for the codec.
    params: Option<Params>,
    pool: Pool,
}

impl Plugin for Hdf5 {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "hdf5",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Codec],
            identification: Identification {
                extensions: vec![".h5", ".hdf5", ".hd5", ".he5", ".hkl", ".mat"],
                magic: vec![(0, SIGNATURE)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                // What an external link leads to.
                claims: vec![Claim { anchor: "*.h5", members: vec![("file", "*")], required: vec![], parts: None, tree: None, by_name: false, by_id: None }],
                container: None,
                judge: Some(pparse_sdk::msg::hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+hdf5"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Hdf5::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.params = Params::decode(value);
        if self.params.is_none() && *value != Value::Null {
            return Err(StepError { code: ErrorCode::Unsupported, message: "hdf5 takes no such fixed state" });
        }
        Ok(())
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        let span = input.span;
        let end = span.offset.saturating_add(span.length);
        // The first place, then the ones behind a user block of a usual size.
        let is = |w: &Window| w.data == SIGNATURE;
        if input.windows.iter().any(is) {
            return Probe::Is(true);
        }
        let read = |at: u64| (at, Range { source: span.source, offset: span.offset + at, length: 8 });
        if input.windows.is_empty() && end - span.offset >= 8 {
            return Probe::Read([0, 512, 1024, 2048, 4096].into_iter().filter(|at| span.length >= at + 8).map(read).collect());
        }
        Probe::Is(false)
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(offset, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        if let Some(p) = &self.params {
            return codec::step(p, input, &mut self.pool);
        }
        self.live.step(input, |cx, st| match st {
            St::Tree(t) => t.step(cx, input),
            St::Chunks { sizes, object, end, done, reads, all } => {
                reads.take(input, R_READS, *end);
                list_chunks(cx, input, *sizes, *object, done, reads, all)
            },
        })
    }
}

export_plugin!(pparse_plugin_v1_hdf5, Hdf5);
