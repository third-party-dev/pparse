//! What the views share: the selection and the way it came, and the answers to what they ask.

use crate::engine::{Engine, Fail, Stop, Tick};
use crate::export::{self, Export};
use crate::fields::{self, Fields, Known};
use crate::notes::{self, Notes};
use crate::overview::{self, Overview};
use crate::places::Places;
use crate::rows::{self, Formats, Tree, node_id, range};
use crate::search::Pattern;
use crate::value::{self, num};
use pparse_core::{Extent, NodeRef, Store};
use pparse_platform::Registry;
use serde_json::{Map, Value as Json, json};
use std::path::{Path, PathBuf};

pub const PROTOCOL: u64 = 1;
/// The most bytes in one answer.
pub const MOST_BYTES: u64 = 64 << 10;
/// The most rows in one answer.
pub const MOST_ROWS: u64 = 1000;
/// The most rows that a search gives. It still counts all.
const MOST_FOUND: usize = 10_000;
/// The most nodes that one search opens: an archive can hold itself, again and again.
const MOST_OPENED: usize = 5000;
/// How long one request may look for something. Then others have their turn.
const TURN: std::time::Duration = std::time::Duration::from_millis(100);
/// Bytes that are read at once while something is looked for.
const PIECE: u64 = 1 << 20;
/// The most lanes in one answer.
const MOST_LANES: usize = 40;
/// The most that a view may keep with `keep`.
const MOST_KEPT: usize = 64 << 10;

#[derive(Clone)]
struct Selection {
    count: u64,
    by: String,
    node: Option<NodeRef>,
    /// `exact`: the bytes of the node. `frame`: the node is around a byte that no node has for its own. `range`: bytes that somebody marked.
    /// `none`: the node has no bytes. `field`: the bytes that a value of the node was read from.
    link: &'static str,
    /// The places from the file to the selected bytes, one for each layer.
    trail: Vec<Extent>,
    /// Which of them is looked at.
    active: usize,
    /// The byte that was clicked.
    at: Option<u64>,
    /// With the link `field`: which one.
    field: Option<Json>,
}

pub enum Answer {
    Json(Json),
    Bytes(Json, Vec<u8>),
}

pub struct Session {
    registry: Registry,
    formats: Formats,
    stop: Stop,
    tick: Tick,
    engine: Option<Engine>,
    places: Option<Places>,
    overview: Option<Overview>,
    explorer: crate::explorer::Explorer,
    selection: Option<Selection>,
    known: Known,
    /// Whether the parsers are asked where values were read.
    asking: bool,
    count: u64,
    /// Every node is a row: nothing is folded.
    all: bool,
    kept: std::collections::BTreeMap<String, Json>,
    notes: Notes,
    /// Why notes are not saved, if they are not.
    unsaved: Option<String>,
    /// The folder where notes are saved.
    data: Option<PathBuf>,
    /// What an export said about its file; there if this is a parse out of one.
    about: Option<Json>,
    /// What was looked at of each layer: from, to; sorted and apart.
    seen: std::collections::BTreeMap<u64, Vec<(u64, u64)>>,
    /// What all views have to be told after an answer.
    pub news: Vec<Json>,
}

type Res<T> = Result<T, Fail>;

fn bad(s: impl Into<String>) -> Fail {
    Fail::Message(s.into())
}

fn uint(v: &Json) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

fn want(q: &Json, key: &str) -> Res<u64> {
    uint(&q[key]).ok_or_else(|| bad(format!("{key} has to be a whole number")))
}

fn pair(q: &Json, key: &str) -> Res<(u64, u64)> {
    match q[key].as_array().map(|a| &a[..]) {
        Some([a, b]) => uint(a).zip(uint(b)),
        _ => None,
    }
    .ok_or_else(|| bad(format!("{key} has to be two whole numbers")))
}

impl Session {
    pub fn new(registry: Registry, stop: Stop, tick: Tick) -> Self {
        Session { formats: Formats::new(&registry), registry, stop, tick, engine: None, places: None, overview: None, explorer: Default::default(), selection: None, known: Known::default(), asking: true, count: 0, all: false, kept: Default::default(), notes: Notes::default(), unsaved: None, data: None, about: None, seen: Default::default(), news: Vec::new() }
    }

    /// Save notes in this folder. Without it they last as long as the session.
    pub fn with_data(mut self, folder: Option<PathBuf>) -> Self {
        self.data = folder;
        self
    }

    fn engine(&mut self) -> Res<&mut Engine> {
        self.engine.as_mut().ok_or_else(|| bad("no file is open"))
    }

    fn store(&self) -> Res<Tree<'_>> {
        Ok(Tree { store: self.engine.as_ref().ok_or_else(|| bad("no file is open"))?.store(), all: self.all, formats: &self.formats })
    }

    fn node(&self, q: &Json, key: &str) -> Res<NodeRef> {
        let (id, generation) = pair(q, key)?;
        let n = NodeRef { id, generation };
        if self.store()?.is_current(n) { Ok(n) } else { Err(bad("this node is not there any more")) }
    }

    fn layer(&self, q: &Json) -> Res<u64> {
        let layer = want(q, "layer")?;
        self.store()?.source(layer).map(|_| layer).map_err(|_| bad(format!("there is no layer {layer}")))
    }

    fn file_name(&self) -> String {
        self.engine.as_ref().and_then(|e| e.file.file_name()).map(|n| value::name(&pparse_cbor::Value::Text(&n.to_string_lossy()), 300)).unwrap_or_default()
    }

    pub fn answer(&mut self, view: &str, q: &Json) -> Res<Answer> {
        if let Some(e) = &self.engine {
            e.begin();
        }
        let json = match q["ask"].as_str().unwrap_or("") {
            "open" => self.open(q)?,
            "attach" => self.attach(view)?,
            "rows" => self.rows(q)?,
            "node" => self.details(q)?,
            "load" => self.load(q)?,
            "path" => self.path(q)?,
            "bytes" => return self.bytes(q),
            "claims" => self.claims(q)?,
            "search" => self.search(q)?,
            "overview" => self.overview(q)?,
            "gap" => self.gap(q)?,
            "fields" => self.fields(q)?,
            "field" => self.field(q)?,
            "select" => self.select(view, q)?,
            "step" => self.step(view, q)?,
            "go" => self.go(view, q)?,
            "layers" => self.layers()?,
            "measure" => self.measure(q)?,
            "explore" => self.explore(q)?,
            "locate" => self.locate(q)?,
            "address" => self.address(q)?,
            "breadcrumb" => self.breadcrumb(q)?,
            "save" => self.save(q)?,
            "fold" => self.fold(q)?,
            "find" => self.find(q)?,
            "note" => self.note(q)?,
            "unnote" => self.unnote(q)?,
            "notes" => self.told_notes()?,
            "visit" => self.visit(q)?,
            "export" => self.export(q)?,
            "file" => self.bring_file(q)?,
            "keep" => self.keep(view, q)?,
            "" => return Err(bad("a request has to say what it asks")),
            other => return Err(bad(format!("unknown request: {}", value::cut(other, 40)))),
        };
        Ok(Answer::Json(json))
    }

    fn open(&mut self, q: &Json) -> Res<Json> {
        if self.engine.is_some() {
            return Err(bad("a file is open already: one session, one parse"));
        }
        let path = q["path"].as_str().ok_or_else(|| bad("path is missing"))?;
        self.open_file(Path::new(path), q["parser"].as_str())?;
        self.attach("")
    }

    pub fn open_file(&mut self, path: &Path, parser: Option<&str>) -> Res<()> {
        if parser.is_none() && export::is_one(path) {
            return self.import(path);
        }
        let engine = Engine::open(path, parser, &self.registry, self.stop.clone(), self.tick.clone())?;
        self.explorer = Default::default();
        let root = engine.root;
        self.explorer = Default::default();
        self.engine = Some(engine);
        let key = notes::sample(path);
        self.open_notes(key.map_err(|e| e.to_string()), None);
        self.choose("", root, None)?;
        Ok(())
    }

    fn open_notes(&mut self, key: Result<String, String>, given: Option<std::collections::BTreeMap<String, Json>>) {
        let folder = if key.is_ok() { self.data.as_deref() } else { None };
        (self.notes, self.unsaved) = Notes::open(folder, key.as_deref().unwrap_or(""), given);
        if let Err(e) = key {
            self.unsaved = Some(format!("Notes are not saved: {e}"));
        }
    }

    /// Everything that a view needs to begin.
    fn attach(&mut self, view: &str) -> Res<Json> {
        let mut out = json!({"protocol": PROTOCOL, "open": self.engine.is_some(), "kept": self.kept.get(view), "all": self.all, "fields": self.asking});
        if let Some(e) = &self.engine {
            let file = self.file_name();
            out["file"] = json!(file);
            out["root"] = rows::row(self.store()?, e.root, &file);
            out["parse"] = json!(e.store().parse_id().map(|u| u.to_string()));
            out["away"] = json!(e.away.is_some());
            out["about"] = self.about.as_ref().map(|a| json!({"name": a["name"], "length": a["length"], "sha256": a["sha256"], "others": self.other_parsers(a), "wrong": a["wrong"]})).unwrap_or_default();
            out["unidentified"] = json!(e.unidentified);
            out["skipped"] = self.registry.skipped().iter().filter(|s| crate::engine::matters(s)).take(100).filter_map(|s| s.path.file_name()).map(|n| json!(n.to_string_lossy())).collect();
            out["selection"] = self.selection()?;
        }
        Ok(out)
    }

    fn rows(&mut self, q: &Json) -> Res<Json> {
        let node = self.node(q, "node")?;
        let start = uint(&q["start"]).unwrap_or(0);
        let count = uint(&q["count"]).unwrap_or(100).min(MOST_ROWS);
        let (store, file) = (self.store()?, self.file_name());
        let last = *rows::chain(store, rows::row_of(store, node)).last().unwrap_or(&node);
        let total = store.child_count(last).unwrap_or(0) as u64;
        let list = (start..start.saturating_add(count).min(total)).filter_map(|i| store.child_at(last, i as usize).ok().flatten());
        let list: Vec<Json> = list.map(|n| rows::row(store, n, &file)).collect();
        Ok(json!({"total": total, "start": num(start), "rows": list}))
    }

    /// The rows from the root to a node, each with its position in the one before.
    fn path(&mut self, q: &Json) -> Res<Json> {
        let node = self.node(q, "node")?;
        let (store, file) = (self.store()?, self.file_name());
        let mut out = Vec::new();
        for n in rows::path(store, node) {
            let mut row = rows::row(store, n, &file);
            row["position"] = json!(position(store, n));
            out.push(row);
        }
        // For `go`, which always counts folded rows.
        let folded = Tree { all: false, ..store };
        let positions: Vec<usize> = rows::path(folded, node).into_iter().skip(1).map(|n| position(folded, n)).collect();
        Ok(json!({"path": out, "positions": positions}))
    }

    fn details(&mut self, q: &Json) -> Res<Json> {
        let node = self.node(q, "node")?;
        let (store, file) = (self.store()?, self.file_name());
        let first = rows::row_of(store, node);
        let chain = rows::chain(store, first);
        let mut nodes = Vec::new();
        for n in &chain {
            let Ok(v) = store.node(*n) else { continue };
            let fields = match &v.value {
                pparse_cbor::Value::Null => Vec::new(),
                pparse_cbor::Value::Map(m) => m.iter().take(500).map(|(k, x)| json!([value::name(k, 200), value::line(x, 2000)])).collect(),
                x => vec![json!(["value", value::line(x, 2000)])],
            };
            let errors: Vec<String> = store.errors(*n).unwrap_or_default().iter().map(|(_, e)| value::cut(&format!("{}: {}", e.code, e.message), 1000)).collect();
            nodes.push(json!({
                "node": node_id(*n), "kind": v.kind, "parser": [v.parser.id, v.parser.version], "fields": fields, "errors": errors,
                "layer": v.span.map(|s| num(s.source)), "range": v.span.map(range), "failed": v.failed, "cut": v.truncated,
            }));
        }
        // Where it starts in each frame around it that is in the same layer.
        let mut starts = Vec::new();
        if let Some(p) = rows::place(store, &chain) {
            for n in rows::path(store, first).into_iter().rev().skip(1) {
                match rows::place(store, &rows::chain(store, n)) {
                    Some(f) if f.source == p.source && f.offset <= p.offset => starts.push(json!([rows::title(store, n, &file), num(p.offset - f.offset)])),
                    _ => break,
                }
            }
        }
        Ok(json!({"row": rows::row(store, first, &file), "nodes": nodes, "starts": starts}))
    }

    fn load(&mut self, q: &Json) -> Res<Json> {
        let node = self.node(q, "node")?;
        let closed = |s: &Store, n| s.node(n).is_ok_and(|v| !v.loaded && !v.failed);
        let first = rows::row_of(self.store()?, node);
        let mut did = false;
        // Opening one node can show that the only thing in it is another closed one, of the same row.
        loop {
            let store = self.store()?;
            let last = *rows::chain(store, first).last().unwrap_or(&first);
            if !closed(&store, last) {
                // Nothing to do, and so nothing to tell.
                if !did {
                    return Ok(json!({"row": rows::row(store, first, &self.file_name())}));
                }
                break;
            }
            did = true;
            let done = self.engine()?.load(last);
            self.forget();
            done?;
            if self.store()?.is_current(last) && self.store()?.node(last).is_ok_and(|v| !v.loaded && !v.failed) {
                break;
            }
        }
        let row = rows::row(self.store()?, first, &self.file_name());
        self.news.push(json!({"tell": "changed", "row": row}));
        // Places of notes can be there now.
        if !self.notes.all.is_empty() {
            self.tell_notes()?;
        }
        // The row that is selected may have a place in a layer now that was not there.
        if let Some(s) = self.selection.clone().filter(|s| s.link != "range" && s.node.is_some_and(|n| self.store().is_ok_and(|st| rows::row_of(st, n) == first))) {
            self.choose(&s.by, first, None)?;
            self.news.push(self.told()?);
        }
        Ok(json!({"row": row}))
    }

    fn bytes(&mut self, q: &Json) -> Res<Answer> {
        let layer = self.layer(q)?;
        let (offset, length) = (want(q, "offset")?, want(q, "length")?.min(MOST_BYTES));
        let range = Extent { source: layer, offset, length };
        let engine = self.engine()?;
        if engine.away.is_some() {
            let (data, missing) = engine.read_away(range);
            let holes: Vec<Json> = missing.iter().map(|h| json!([num(h.0), num(h.1), crate::engine::AWAY])).collect();
            return Ok(Answer::Bytes(json!({"layer": num(layer), "offset": num(offset), "end": engine.end(layer).map(num), "short": false, "why": null, "holes": holes}), data));
        }
        let data = engine.read(range)?;
        let end = engine.end(layer);
        let short = data.len() as u64 != length && end.is_none_or(|n| offset + (data.len() as u64) < n);
        let holes: Vec<Json> = engine.store().source(layer).map(|s| &s.holes[..]).unwrap_or_default().iter()
            .filter(|h| h.offset < offset.saturating_add(length) && h.offset + h.length > offset)
            .map(|h| json!([num(h.offset), num(h.length), value::cut(&h.error.message, 300)]))
            .collect();
        let why = engine.why_short(Extent { offset: offset + data.len() as u64, length: 1, ..range });
        looked(self.seen.entry(layer).or_default(), offset, offset + data.len() as u64);
        Ok(Answer::Bytes(json!({"layer": num(layer), "offset": num(offset), "end": end.map(num), "short": short, "why": why, "holes": holes}), data))
    }

    /// What was made from the tree: it is another one now.
    fn forget(&mut self) {
        (self.places, self.overview, self.known) = (None, None, Known::default());
    }

    /// Bytes from `offset` on, as many as there are up to `length`, and what of them is only filled in: from, to.
    fn piece(&mut self, layer: u64, offset: u64, length: u64) -> Res<(Vec<u8>, Vec<(u64, u64)>)> {
        let range = Extent { source: layer, offset, length };
        let engine = self.engine()?;
        if engine.away.is_some() {
            let (data, holes) = engine.read_away(range);
            return Ok((data, holes.into_iter().map(|h| (h.0, h.0 + h.1)).collect()));
        }
        let data = engine.read(range)?;
        engine.tick();
        let holes = engine.store().source(layer).map(|s| &s.holes[..]).unwrap_or_default();
        Ok((data, holes.iter().map(|h| (h.offset, h.offset.saturating_add(h.length))).filter(|h| h.0 < offset.saturating_add(length) && h.1 > offset).collect()))
    }

    /// Look for bytes in a layer from `from` on: the first match that begins there or later, or with `back` the last one that begins before.
    /// It goes on for a short time only: `next` is where to go on, if nothing was found so far.
    fn search(&mut self, q: &Json) -> Res<Json> {
        let layer = self.layer(q)?;
        let what = Pattern::new(q["what"].as_str().ok_or_else(|| bad("what is missing"))?).map_err(bad)?;
        let (back, more) = (q["back"] == true, what.length() as u64 - 1);
        let mut at = match uint(&q["from"]) {
            Some(n) => n,
            None if !back => 0,
            // From the end, which has to be known for that.
            None => self.engine()?.measure(layer)?.ok_or_else(|| bad("the end of this layer is not known"))?,
        };
        if let (true, Some(end)) = (back, self.engine()?.end(layer)) {
            at = at.min(end);
        }
        // Where a round is full.
        let until = uint(&q["until"]).unwrap_or(if back { 0 } else { u64::MAX });
        let mut out = json!({"at": null, "length": what.length(), "text": what.text, "bytes": what.shown(), "next": null, "missing": false});
        let began = std::time::Instant::now();
        loop {
            let (from, to) = if back { (at.saturating_sub(PIECE).max(until), at) } else { (at, at.saturating_add(PIECE).min(until)) };
            if from >= to {
                break;
            }
            let (data, holes) = self.piece(layer, from, (to - from).saturating_add(more))?;
            if !holes.is_empty() {
                out["missing"] = json!(true);
            }
            let there = |i: usize| {
                let (a, z) = (from + i as u64, from + i as u64 + more + 1);
                a < to && holes.iter().all(|h| z <= h.0 || a >= h.1)
            };
            if let Some(i) = what.find(&data, back, there) {
                out["at"] = json!(num(from + i as u64));
                break;
            }
            let got = from + data.len() as u64;
            if !back && got < to {
                // It ends here, or it cannot be decoded any further.
                if self.engine()?.end(layer).is_none_or(|end| got < end) {
                    out["missing"] = json!(true);
                }
                break;
            }
            at = if back { from } else { to };
            if at != until && began.elapsed() > TURN {
                out["next"] = json!(num(at));
                break;
            }
        }
        Ok(out)
    }

    fn laid(&mut self) -> Res<()> {
        if self.overview.as_ref().is_none_or(|o| self.store().is_ok_and(|s| o.old(s.store))) {
            self.overview = Some(Overview::new(self.store()?));
        }
        Ok(())
    }

    /// The rows of the tree over the bytes of a layer, for a picture that is `width` wide.
    fn overview(&mut self, q: &Json) -> Res<Json> {
        let layer = self.layer(q)?;
        self.laid()?;
        let end = self.engine()?.end(layer);
        let (store, file) = (self.store()?, self.file_name());
        let Some(l) = self.overview.as_ref().and_then(|o| o.layer(layer)) else { return Err(bad("this layer is new: ask again")) };
        let all = end.unwrap_or(l.reach);
        let from = uint(&q["offset"]).unwrap_or(0).min(all);
        let to = uint(&q["length"]).map_or(all, |n| from.saturating_add(n)).min(all);
        let width = uint(&q["width"]).unwrap_or(1000).clamp(10, 10_000);
        // So many bytes are one step of the picture.
        let cell = ((to - from) / width).max(1);
        let wanted = (uint(&q["lanes"]).unwrap_or(MOST_LANES as u64) as usize).clamp(1, MOST_LANES);
        let few = ((to - from).saturating_mul(3) / width).max(1);
        let block = |b: &overview::Block| {
            let row = b.node.map(|n| (rows::title(store, n, &file), store.node(*rows::chain(store, n).last().unwrap_or(&n)).ok()));
            let state = row.as_ref().and_then(|(_, v)| v.as_ref()).map(|v| if v.failed { "failed" } else if !v.loaded { "closed" } else { "open" });
            // A name that has no room is not worth the way.
            let name = row.map(|(name, _)| if (b.end - b.start) / cell < 12 && width > 200 { value::cut(&name, 60) } else { name });
            json!({"range": [num(b.start), num(b.end - b.start)], "node": b.node.map(node_id), "name": name, "state": state, "into": b.into.map(num)})
        };
        let lanes: Vec<Vec<Json>> = l.lanes.iter().take(wanted).map(|lane| {
            overview::drawn(lane, from, to, few).into_iter().map(|(a, z, what)| match what {
                Ok(b) => block(b),
                Err(n) => json!({"range": [num(a), num(z - a)], "many": n}),
            }).collect()
        }).collect();
        let gaps: Vec<Json> = overview::joined(&l.gaps, from, to, cell).into_iter().map(|(a, z)| json!([num(a), num(z - a)])).collect();
        let bytes: u64 = l.gaps.iter().map(|g| g.1 - g.0).sum();
        Ok(json!({
            "layer": num(layer), "depth": rows::depth(store, layer), "end": end.map(num), "known": num(all), "offset": num(from), "length": num(to - from),
            "lanes": lanes, "more": l.lanes.len().saturating_sub(wanted) + usize::from(l.deeper > 0), "gaps": gaps,
            "unexplained": {"count": l.gaps.len(), "bytes": num(bytes)}, "closed": l.closed,
        }))
    }

    /// The next bytes that no row explains, from `from` on, or with `back` before it. Gaps shorter than `least` are passed over, and with
    /// `zeros: false` those that have nothing but zeros. It goes on for a short time only, as `search`.
    fn gap(&mut self, q: &Json) -> Res<Json> {
        let layer = self.layer(q)?;
        let (back, least, zeros) = (q["back"] == true, uint(&q["least"]).unwrap_or(1).max(1), q["zeros"] != false);
        self.laid()?;
        let began = std::time::Instant::now();
        let mut at = uint(&q["from"]).unwrap_or(if back { u64::MAX } else { 0 });
        let mut passed = uint(&q["passed"]).unwrap_or(0);
        loop {
            let gaps = self.overview.as_ref().and_then(|o| o.layer(layer)).map(|l| &l.gaps[..]).unwrap_or_default();
            let found = match back {
                false => gaps[gaps.partition_point(|g| g.1 <= at)..].iter().find(|g| g.1 - g.0 >= least),
                true => gaps[..gaps.partition_point(|g| g.0 < at)].iter().rev().find(|g| g.1 - g.0 >= least),
            };
            let Some((start, end)) = found.copied() else { return Ok(json!({"range": null, "next": null, "passed": passed})) };
            let mut first = Some(start);
            if !zeros {
                first = None;
                // From where the last request stopped.
                let (mut a, mut z) = if back { (start, end.min(at)) } else { (start.max(at), end) };
                while a < z {
                    let n = (z - a).min(PIECE);
                    let from = if back { z - n } else { a };
                    let (data, holes) = self.piece(layer, from, n)?;
                    // What is not there is not known to be zeros.
                    if !holes.is_empty() || (data.len() as u64) < n || data.iter().any(|b| *b != 0) {
                        first = Some(from + data.iter().position(|b| *b != 0).unwrap_or(0) as u64);
                        break;
                    }
                    if back { z = from } else { a += n }
                    if a < z && began.elapsed() > TURN {
                        return Ok(json!({"range": null, "next": num(if back { z } else { a }), "passed": passed}));
                    }
                }
            }
            if let Some(first) = first {
                let around = self.found(layer, start, end)?.first().copied();
                let (store, file) = (self.store()?, self.file_name());
                let around = around.map(|n| rows::title(store, rows::row_of(store, n), &file));
                return Ok(json!({"range": [num(start), num(end - start)], "at": num(first), "around": around, "next": null, "passed": passed}));
            }
            passed += 1;
            at = if back { start } else { end };
            if began.elapsed() > TURN {
                return Ok(json!({"range": null, "next": num(at), "passed": passed}));
            }
        }
    }

    fn measure(&mut self, q: &Json) -> Res<Json> {
        let layer = self.layer(q)?;
        let end = self.engine()?.measure(layer)?;
        Ok(json!({"layer": num(layer), "end": end.map(num)}))
    }

    fn found(&mut self, layer: u64, offset: u64, end: u64) -> Res<Vec<NodeRef>> {
        if self.places.is_none() {
            self.places = Some(Places::new(self.store()?.store));
        }
        let Some(places) = &self.places else { return Ok(Vec::new()) };
        Ok(places.claims(self.store()?.store, layer, offset, end))
    }

    fn claims(&mut self, q: &Json) -> Res<Json> {
        let (layer, offset) = (self.layer(q)?, want(q, "offset")?);
        let found = self.found(layer, offset, offset.saturating_add(1))?;
        let next = self.places.as_ref().and_then(|p| p.next(layer, offset)).map(num);
        let (store, file) = (self.store()?, self.file_name());
        let mut rows_: Vec<NodeRef> = found.iter().map(|n| rows::row_of(store, *n)).collect();
        rows_.dedup();
        let rows_: Vec<Json> = rows_.into_iter().take(100).map(|n| rows::row(store, n, &file)).collect();
        Ok(json!({"claims": rows_, "next": next}))
    }

    /// `{node}`, or `{layer, offset}` for the node at a byte, `outward` rows further out (after the outermost it begins again), or `{layer, range}` for bytes that somebody marked.
    fn select(&mut self, view: &str, q: &Json) -> Res<Json> {
        // A view that wants to be taken there, too, as after a search.
        let view = if q["follow"] == true { "" } else { view };
        if !q["node"].is_null() {
            let node = self.node(q, "node")?;
            match uint(&q["field"]) {
                Some(i) => self.choose_field(view, node, i)?,
                None => self.choose(view, node, None)?,
            }
        } else if !q["range"].is_null() {
            let (layer, (offset, length)) = (self.layer(q)?, pair(q, "range")?);
            let around = self.found(layer, offset, offset.saturating_add(length.max(1)))?.first().copied();
            let trail = self.trail(Extent { source: layer, offset, length })?;
            self.set(view, around, "range", trail, None);
        } else {
            let (layer, offset) = (self.layer(q)?, want(q, "offset")?);
            let found = self.found(layer, offset, offset.saturating_add(1))?;
            let store = self.store()?;
            // Only rows whose own bytes are in this layer: a row can go on into the next one.
            let mut rows_: Vec<(NodeRef, NodeRef)> = found.iter().map(|n| (rows::row_of(store, *n), *n)).collect();
            rows_.dedup_by_key(|r| r.0);
            // Up the tree from the innermost row, as far as the rows have this byte. Rows of other branches over it, as a list of what is defined elsewhere, are no stops.
            if let Some((inner, _)) = rows_.first() {
                let up = rows::path(store, *inner);
                rows_.retain(|r| up.contains(&r.0));
                rows_.sort_by_key(|r| std::cmp::Reverse(up.iter().position(|u| *u == r.0)));
            }
            // After the outermost row comes the innermost again.
            let outward = uint(&q["outward"]).unwrap_or(0) % rows_.len().max(1) as u64;
            match rows_.get(outward as usize) {
                Some((row, node)) => {
                    let here = store.node(*node).ok().and_then(|v| v.span);
                    let wide = store.child_count(*node).unwrap_or(0) > 0;
                    let (row, inner) = (*row, rows::place(store, &rows::chain(store, *row)));
                    if inner.is_some_and(|p| p.source == layer) {
                        self.choose(view, row, Some(offset))?;
                    } else if let Some(here) = here {
                        // Its content is a layer further in. What was clicked is the encoded side or a frame around it.
                        let trail = self.trail(here)?;
                        self.set(view, Some(row), "exact", trail, Some(offset));
                    }
                    if wide && outward == 0 {
                        if let Some(s) = &mut self.selection {
                            s.link = "frame";
                        }
                    }
                }
                None => {
                    let trail = self.trail(Extent { source: layer, offset, length: 1 })?;
                    self.set(view, None, "range", trail, Some(offset));
                }
            }
        }
        let told = self.told()?;
        self.news.push(told.clone());
        Ok(told["selection"].clone())
    }

    /// Go along the map: `to` is a position on the trail, or `by` is how far to go, less than 0 for towards the file.
    fn step(&mut self, view: &str, q: &Json) -> Res<Json> {
        let s = self.selection.as_mut().ok_or_else(|| bad("nothing is selected"))?;
        let last = s.trail.len().saturating_sub(1);
        let to = match (uint(&q["to"]), q["by"].as_i64()) {
            (Some(to), _) => to.min(last as u64) as usize,
            (None, Some(by)) => (s.active as i64).saturating_add(by).clamp(0, last as i64) as usize,
            _ => return Err(bad("step needs to or by")),
        };
        if to != s.active {
            self.count += 1;
            (s.active, s.count, s.by) = (to, self.count, view.to_string());
            let told = self.told()?;
            self.news.push(told);
        }
        self.selection()
    }

    /// Select the row at these positions, from the root on (as `path` gives them), and open what is on the way. For a session that begins
    /// again: the numbers of nodes depend on what was opened first, and positions do not. Goes as far as there is something.
    fn go(&mut self, view: &str, q: &Json) -> Res<Json> {
        let to = q["positions"].as_array().filter(|p| p.len() < 1000).ok_or_else(|| bad("positions has to be a list"))?;
        let all = std::mem::replace(&mut self.all, false);
        let node = self.follow(to);
        self.all = all;
        let node = node?;
        self.select(view, &json!({"node": node_id(node)}))
    }

    fn follow(&mut self, to: &[Json]) -> Res<NodeRef> {
        let mut node = self.engine()?.root;
        for p in to {
            let p = uint(p).ok_or_else(|| bad("a position has to be a whole number"))?;
            self.load(&json!({"node": node_id(node)}))?;
            let store = self.store()?;
            let last = *rows::chain(store, node).last().unwrap_or(&node);
            match usize::try_from(p).ok().and_then(|p| store.child_at(last, p).ok().flatten()) {
                Some(n) => node = n,
                None => break,
            }
        }
        Ok(node)
    }

    /// Where the anchor of a note is in this parse: the row, and the trail. With `open`, what is on the way is opened. `Ok(None)`: it is not
    /// opened yet. `Err(())`: something else is there than when the note was made.
    fn anchored(&mut self, a: &Json, open: bool) -> Res<Result<Option<(NodeRef, Vec<Extent>)>, ()>> {
        let positions = a["positions"].as_array().cloned().unwrap_or_default();
        let mut node = self.engine()?.root;
        for p in &positions {
            if open {
                let all = std::mem::replace(&mut self.all, false);
                let done = self.load(&json!({"node": node_id(node)}));
                self.all = all;
                done?;
            }
            let store = Tree { all: false, ..self.store()? };
            let last = *rows::chain(store, node).last().unwrap_or(&node);
            match uint(p).and_then(|p| store.child_at(last, p as usize).ok().flatten()) {
                Some(n) => node = n,
                None if store.node(last).is_ok_and(|v| !v.loaded && !v.failed) => return Ok(Ok(None)),
                None => return Ok(Err(())),
            }
        }
        let store = Tree { all: false, ..self.store()? };
        let wanted = a["trail"].as_array().cloned().unwrap_or_default();
        let Some(place) = rows::path(store, node).into_iter().rev().find_map(|n| rows::place(store, &rows::chain(store, n))) else { return Ok(Err(())) };
        let way = self.trail(place)?;
        let Some(end) = wanted.len().checked_sub(1).and_then(|last| Some((way.get(last)?, pair(&wanted[last], "range").ok()?))) else {
            // The last row can hold a layer that is made when it is opened.
            let closed = rows::chain(store, node).last().is_some_and(|n| store.node(*n).is_ok_and(|v| !v.loaded && !v.failed));
            return Ok(if closed && !open { Ok(None) } else { Err(()) });
        };
        let trail = self.trail(Extent { source: end.0.source, offset: end.1.0, length: end.1.1 })?;
        let same = trail.len() == wanted.len() && trail.iter().zip(&wanted).all(|(t, w)| pair(w, "range").is_ok_and(|r| r == (t.offset, t.length)));
        // What is exactly a node has to be where that node is now.
        let same = same && (a["link"] == "range" || a["link"] == "none" || a["node"] != true || place == *trail.last().unwrap_or(&place));
        Ok(if same { Ok(Some((node, trail))) } else { Err(()) })
    }

    /// All notes, in the order of the file, each with where it is in this session.
    fn told_notes(&mut self) -> Res<Json> {
        let mut all: Vec<Json> = self.notes.all.values().cloned().collect();
        all.sort_by_cached_key(|n| {
            let places: Vec<u64> = n["anchor"]["trail"].as_array().into_iter().flatten().filter_map(|t| t["range"][0].as_u64()).collect();
            (places, n["number"].as_u64())
        });
        for n in &mut all {
            let anchor = n["anchor"].clone();
            let active = anchor["active"].as_u64().unwrap_or(0) as usize;
            (n["state"], n["here"]) = match self.anchored(&anchor, false)? {
                Ok(Some((node, trail))) => {
                    let row = rows::row_of(self.store()?, node);
                    let on = trail.get(active).copied();
                    (json!("here"), json!({"node": (anchor["node"] == true).then(|| node_id(row)), "depth": active, "layer": on.map(|p| num(p.source)), "range": on.map(range)}))
                }
                Ok(None) => (json!("closed"), Json::Null),
                Err(()) => (json!("changed"), Json::Null),
            };
        }
        Ok(json!({"notes": all, "unsaved": self.unsaved}))
    }

    fn tell_notes(&mut self) -> Res<()> {
        let mut v = self.told_notes()?;
        v["tell"] = json!("notes");
        self.news.push(v);
        Ok(())
    }

    fn notes_changed(&mut self) -> Res<()> {
        // A file of notes that could not be read stays as it is, and that was said.
        if self.data.is_some() && self.unsaved.as_ref().is_none_or(|u| u.starts_with("Not saved")) {
            self.unsaved = self.notes.save().err().map(|e| format!("Not saved: {e}"));
        }
        self.tell_notes()
    }

    /// Without `note`: a bookmark of what is selected, with a copy of what is known about it. With `note`, its id: what is written in a note.
    fn note(&mut self, q: &Json) -> Res<Json> {
        let (title, text, tags) = notes::written(q).ok_or_else(|| bad("a title has at most 500 characters, a text 100,000, and there can be 50 tags"))?;
        let mut note = match q["note"].as_str() {
            Some(id) => self.notes.all.get(id).cloned().ok_or_else(|| bad("this note is not there any more"))?,
            None => {
                if self.notes.all.len() >= notes::MOST {
                    return Err(bad("there are too many notes"));
                }
                let (anchor, context) = self.anchor()?;
                let made = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                json!({"id": pparse_platform::new_uuid().to_string(), "number": self.notes.next_number(), "made": made, "anchor": anchor, "context": context})
            }
        };
        (note["title"], note["text"], note["tags"]) = (json!(title), json!(text), json!(tags));
        let note = notes::clean(&note).ok_or_else(|| bad("this place cannot be noted"))?;
        self.notes.all.insert(note["id"].as_str().unwrap_or_default().to_string(), note.clone());
        self.notes_changed()?;
        Ok(json!({"note": note}))
    }

    fn unnote(&mut self, q: &Json) -> Res<Json> {
        let gone = self.notes.all.remove(q["note"].as_str().unwrap_or("")).ok_or_else(|| bad("this note is not there any more"))?;
        self.notes_changed()?;
        Ok(json!({"note": gone}))
    }

    /// What is selected, in words that another session understands, and a copy of what is known about it here.
    fn anchor(&mut self) -> Res<(Json, Json)> {
        let s = self.selection.clone().ok_or_else(|| bad("nothing is selected"))?;
        let on = *s.trail.get(s.active).ok_or_else(|| bad("nothing is selected"))?;
        let last = s.trail.last().copied().unwrap_or(on);
        // Bytes that no node has are found by a node that has its place in the same layer.
        let folded = Tree { all: false, ..self.store()? };
        let node = match s.node {
            Some(n) => rows::row_of(folded, n),
            None => {
                let mut found = None;
                let root = self.engine.as_ref().map(|e| e.root).ok_or_else(|| bad("no file is open"))?;
                let _ = folded.walk(root, |n, _| {
                    if found.is_none() && folded.node(n).is_ok_and(|v| v.span.is_some_and(|x| x.source == last.source)) {
                        let row = rows::row_of(folded, n);
                        if rows::place(folded, &rows::chain(folded, row)).is_some_and(|p| p.source == last.source) {
                            found = Some(row);
                        }
                    }
                    found.is_none()
                });
                found.unwrap_or(root)
            }
        };
        let way = rows::path(folded, node);
        let positions: Vec<usize> = way.iter().skip(1).map(|n| position(folded, *n)).collect();
        let sha = if on.length <= 1 << 20 { self.engine()?.read(on).ok().filter(|d| d.len() as u64 == on.length).map(|d| notes::hex(&pparse_digest::sha256(&d))) } else { None };
        let (store, file) = (Tree { all: false, ..self.store()? }, self.file_name());
        let trail: Vec<Json> = s.trail.iter().map(|p| {
            let codec = store.source(p.source).ok().and_then(|r| r.derivation.as_ref()).map(|d| named(&store, d));
            json!({"range": [p.offset, p.length], "codec": codec, "end": self.engine.as_ref().and_then(|e| e.end(p.source))})
        }).collect();
        // The bytes of a field are kept as bytes that somebody marked: the numbers of fields can change with the plugin.
        let link = if s.link == "field" { "range" } else { s.link };
        let anchor = json!({"positions": positions, "node": s.node.is_some() && link != "range", "link": link, "active": s.active, "at": s.at, "trail": trail, "sha256": sha});
        let chain = rows::chain(store, node);
        let row = rows::row(store, node, &file);
        let mut parsers: Vec<String> = Vec::new();
        for n in way.iter().flat_map(|n| rows::chain(store, *n)) {
            if let Ok(v) = store.node(n) {
                let p = format!("{} {}", v.parser.id, v.parser.version);
                if !parsers.contains(&p) {
                    parsers.push(p);
                }
            }
        }
        let fields: Vec<Json> = chain.iter().filter_map(|n| store.node(*n).ok()).filter_map(|v| match v.value {
            pparse_cbor::Value::Map(m) => Some(m),
            _ => None,
        }).flatten().take(30).map(|(k, x)| json!([value::name(&k, 100), value::line(&x, 300)])).collect();
        let path = self.engine.as_ref().and_then(|e| e.address_from(node, &file));
        let context = json!({
            "name": row["name"], "brief": row["brief"], "path": path, "way": way.iter().map(|n| rows::title(store, *n, &file)).collect::<Vec<_>>(), "parsers": parsers, "fields": fields,
        });
        Ok((anchor, context))
    }

    /// Go to a note: the same layer, side and range as when it was made. Opens what is on the way.
    fn visit(&mut self, q: &Json) -> Res<Json> {
        let note = self.notes.all.get(q["note"].as_str().unwrap_or("")).cloned().ok_or_else(|| bad("this note is not there any more"))?;
        let a = &note["anchor"];
        let Ok(Some((node, trail))) = self.anchored(a, true)? else {
            return Err(bad("something else is there now than when the note was made"));
        };
        let active = a["active"].as_u64().unwrap_or(0) as usize;
        let link = ["exact", "frame", "range", "none"].into_iter().find(|l| a["link"] == *l).unwrap_or("range");
        let row = rows::row_of(self.store()?, node);
        let around = (a["node"] == true || link == "range" && a["at"].is_null()).then_some(row);
        self.set("", around, link, trail, a["at"].as_u64());
        if let Some(s) = &mut self.selection {
            s.active = active.min(s.trail.len().saturating_sub(1));
        }
        let told = self.told()?;
        self.news.push(told);
        Ok(json!({}))
    }

    /// Write the parse and its notes into a file for another analyst. For the shell only, as `save`.
    fn export(&mut self, q: &Json) -> Res<Json> {
        let to = PathBuf::from(q["path"].as_str().ok_or_else(|| bad("path is missing"))?);
        let name = self.file_name();
        let e = self.engine()?;
        if to.canonicalize().ok().is_some_and(|t| e.file.canonicalize().is_ok_and(|f| f == t)) {
            return Err(bad("this is the file that is open"));
        }
        let old = self.about.clone();
        let mut about = json!({"name": name, "parsers": self.parsers()?, "made_by": concat!("pparse-view ", env!("CARGO_PKG_VERSION"))});
        let e = self.engine()?;
        if e.away.is_some() {
            // Passed on without the file: what the first export said still holds.
            let old = old.unwrap_or_default();
            (about["name"], about["length"], about["sample"], about["sha256"], about["parsers"]) = (old["name"].clone(), old["length"].clone(), old["sample"].clone(), old["sha256"].clone(), old["parsers"].clone());
        } else {
            let file = e.store().sources().find(|s| s.kind == pparse_core::SourceKind::File).map(|s| s.id).unwrap_or(1);
            let length = e.end(file).unwrap_or(0);
            about["length"] = json!(length);
            about["sample"] = json!(notes::sample(&e.file).map_err(|e| bad(e.to_string()))?);
            if q["hash"] == true {
                let mut h = pparse_digest::Sha256::new();
                let mut at = 0;
                while at < length {
                    let data = e.read(Extent { source: file, offset: at, length: (length - at).min(4 << 20) })?;
                    if data.is_empty() {
                        return Err(bad("the file has become shorter"));
                    }
                    h.update(&data);
                    at += data.len() as u64;
                    e.tick();
                }
                about["sha256"] = json!(notes::hex(&h.finalize()));
            }
        }
        let mut seen = Vec::new();
        if q["bytes"] == true {
            if let Some(pieces) = &self.engine()?.away {
                seen = pieces.clone();
            } else {
                let mut left = export::MOST_SEEN;
                let ranges: Vec<(u64, u64, u64)> = self.seen.iter().flat_map(|(l, r)| r.iter().map(|(a, b)| (*l, *a, *b))).collect();
                for (layer, from, to) in ranges {
                    let length = (to - from).min(left);
                    left -= length;
                    if length > 0 {
                        seen.push((layer, from, self.engine()?.read(Extent { source: layer, offset: from, length })?));
                    }
                }
            }
        }
        let dump = export::dump_without_folder(self.store()?.store, &name);
        let most = pparse_cbor::Limits::DEFAULT.total_bytes;
        if dump.len() > most {
            return Err(bad(format!("too much of the file is opened: this parse has {} MB, and pparse reads no more than {} MB again. Start again, and open less of it", dump.len() >> 20, most >> 20)));
        }
        let view = self.selection.as_ref().and_then(|s| s.node).map(|n| {
            let store = self.store()?;
            let folded = Tree { all: false, ..store };
            Ok::<_, Fail>(rows::path(folded, n).into_iter().skip(1).map(|n| position(folded, n)).collect::<Vec<_>>())
        }).transpose()?;
        let bytes: u64 = seen.iter().map(|s| s.2.len() as u64).sum();
        let e = Export { about, dump, notes: self.notes.all.clone(), view: json!({"positions": view, "active": self.selection.as_ref().map(|s| s.active)}), seen };
        let part = to.with_file_name(format!("{}.part", to.file_name().unwrap_or_default().to_string_lossy()));
        let out = std::fs::OpenOptions::new().write(true).create_new(true).open(&part).map_err(|e| bad(format!("it could not be written: {e}")))?;
        let done = export::write(std::io::BufWriter::new(out), &e).and_then(|()| std::fs::rename(&part, &to).map_err(|e| e.to_string()));
        if let Err(e) = done {
            let _ = std::fs::remove_file(&part);
            return Err(bad(format!("it could not be written: {e}")));
        }
        Ok(json!({"saved": std::fs::metadata(&to).map(|m| m.len()).unwrap_or(0), "notes": e.notes.len(), "bytes": bytes, "sha256": e.about["sha256"]}))
    }

    /// The parsers that this parse was made with: id and version.
    fn parsers(&self) -> Res<Json> {
        let store = self.store()?;
        let mut all = Map::new();
        for root in store.roots() {
            let _ = store.walk(root, |n, _| {
                if let Ok(v) = store.node(n) {
                    if !all.contains_key(v.parser.id) {
                        all.insert(v.parser.id.into(), json!(v.parser.version));
                    }
                }
                true
            });
        }
        Ok(Json::Object(all))
    }

    /// Of the parsers of an export, those that are not here in the same version.
    fn other_parsers(&self, about: &Json) -> Vec<String> {
        let here = |id: &str| self.registry.plugin(id).map(|p| p.version.clone());
        about["parsers"].as_object().into_iter().flatten().take(500).filter_map(|(id, v)| {
            let (theirs, ours) = (v.as_str()?, here(id));
            (ours.as_deref() != Some(theirs)).then(|| format!("{} {} ({})", value::cut(id, 40), value::cut(theirs, 40), ours.map(|o| format!("here {o}")).unwrap_or_else(|| "not here".into())))
        }).collect()
    }

    /// Open an export: with the file, if it lies beside it, and else without.
    fn import(&mut self, path: &Path) -> Res<()> {
        let (e, wrong) = export::read(path)?;
        let key = notes::sample(path).map_err(|e| e.to_string());
        let mut about = e.about;
        about["wrong"] = json!(wrong);
        let name = about["name"].as_str().unwrap_or("").to_string();
        // Only a plain name: an export must not choose another file on this computer.
        let plain = Path::new(&name).file_name().is_some_and(|f| f == name.as_str());
        let beside = path.parent().map(|p| p.join(&name)).filter(|p| plain && p.is_file() && notes::sample(p).is_ok_and(|s| about["sample"] == s.as_str()));
        let file = match &beside {
            Some(p) => Ok(p.as_path()),
            None => Err((name.as_str(), e.seen)),
        };
        let engine = Engine::reopen(&e.dump, file, &self.registry, self.stop.clone(), self.tick.clone())?;
        let root = engine.root;
        self.explorer = Default::default();
        self.engine = Some(engine);
        self.about = Some(about);
        // Its notes are apart from one's own on the same file. What is changed here is saved here, and the export stays as it is.
        self.open_notes(key, Some(e.notes));
        self.choose("", root, None)?;
        if let Some(to) = e.view["positions"].as_array() {
            if let Ok(node) = self.follow(to) {
                self.choose("", node, None)?;
                if let (Some(s), Some(a)) = (&mut self.selection, e.view["active"].as_u64()) {
                    s.active = (a as usize).min(s.trail.len().saturating_sub(1));
                }
            }
        }
        self.news.clear();
        Ok(())
    }

    /// The file of an export that was opened without it. For the shell only.
    fn bring_file(&mut self, q: &Json) -> Res<Json> {
        let path = PathBuf::from(q["path"].as_str().ok_or_else(|| bad("path is missing"))?);
        let e = self.engine()?;
        if e.away.is_none() {
            return Err(bad("the file is here already"));
        }
        let dump = e.store().dump();
        let about = self.about.clone().unwrap_or_default();
        let length = std::fs::metadata(&path).map_err(|e| bad(e.to_string()))?.len();
        if about["length"] != length || notes::sample(&path).map_err(|e| bad(e.to_string()))? != about["sample"].as_str().unwrap_or("") {
            return Err(bad(format!("this is another file than the one of the export ({} bytes, and not {})", length, about["length"])));
        }
        self.engine = Some(Engine::reopen(&dump, Ok(&path), &self.registry, self.stop.clone(), self.tick.clone())?);
        self.forget();
        self.news.push(json!({"tell": "refresh"}));
        Ok(json!({}))
    }

    /// The path that pparse takes for a node (`pparse get`).
    fn address(&mut self, q: &Json) -> Res<Json> {
        let node = self.node(q, "node")?;
        let row = rows::row_of(self.store()?, node);
        let path = self.engine()?.address(row).ok_or_else(|| bad("pparse has no path for this node"))?;
        Ok(json!({"path": path}))
    }

    fn locate(&mut self, q: &Json) -> Res<Json> {
        let explorer_id = q["node"].as_array().filter(|id| id.len() == 3).map(|_| crate::explorer::Entry::parse(&q["node"])).transpose().map_err(bad)?;
        let target = if q["node"].is_null() { None } else if let Some(id) = &explorer_id { Some(id.node) } else { Some(self.node(q, "node")?) };
        let joined = q["unipath"].as_array().map(|parts| parts.iter().map(|part| part.as_str().ok_or_else(|| bad("unipath parts must be strings"))).collect::<Res<Vec<_>>>()).transpose()?.map(|parts| parts.join("#"));
        let address = joined.as_deref().or_else(|| q["unipath"].as_str());
        if target.is_none() && address.is_none() {
            return Err(bad("locate takes a parse node or a unipath"));
        }
        let fold = crate::explorer::Fold::parse(q["fold"].as_str().unwrap_or("auto")).map_err(bad)?;
        let mut ancestors = std::collections::HashSet::new();
        if let Some(mut node) = target {
            if !self.store()?.is_current(node) { return Err(bad("this Explorer node is not there any more")); }
            ancestors.insert(node);
            while let Ok(Some(parent)) = self.store()?.parent(node) {
                ancestors.insert(parent);
                node = parent;
            }
        }
        let is_prefix = |prefix: &str, address: &str| {
            address.starts_with(prefix) || prefix.contains("?id.parser=")
                && address.split('#').next() == prefix.split('#').next()
        };
        let requested_parts = address.map(|address| pparse_core::parse_unipath(&[address]).map_err(|error| bad(error.text()))).transpose()?;
        let mut target_names = std::collections::HashMap::<NodeRef, Option<String>>::new();
        let mut furthest = String::new();
        let mut pending = std::collections::VecDeque::from([(None::<crate::explorer::Entry>, Vec::<Json>::new(), Vec::<usize>::new())]);
        let mut visited = std::collections::HashSet::new();
        let mut examined = 0;
        let mut raw_match = None;
        while let Some((parent, path, positions)) = pending.pop_front() {
            if examined >= MOST_OPENED { return Err(bad("Explorer locate reached its search limit")); }
            examined += 1;
            if let (Some(parent), Some(address)) = (&parent, address) {
                let engine = self.engine.as_ref().ok_or_else(|| bad("no file is open"))?;
                let should_open = engine.away.is_none() && engine.store().node(parent.node).is_ok_and(|node| !node.loaded && !node.failed)
                    && engine.address(parent.node).is_some_and(|prefix| is_prefix(&prefix, address));
                if should_open {
                    self.engine()?.load(parent.node)?;
                    self.forget();
                }
            }
            let engine = self.engine.as_ref().ok_or_else(|| bad("no file is open"))?;
            let mut start = 0;
            loop {
                let page = self.explorer.page(engine, self.store()?, parent.as_ref(), fold, start, 1000).map_err(bad)?;
                for (offset, entry) in page["entries"].as_array().unwrap().iter().enumerate() {
                    let id = crate::explorer::Entry::parse(&entry["id"]).map_err(bad)?;
                    if let (Some(wanted), Some(prefix)) = (address, entry["unipath"].as_str()) {
                        if is_prefix(prefix, wanted) && prefix.len() > furthest.len() { furthest = prefix.into(); }
                    }
                    let mut way = path.clone();
                    way.push(entry.clone());
                    let mut at = positions.clone();
                    at.push(start + offset);
                    let matches = if let Some(wanted) = &explorer_id {
                        wanted.id() == id.id()
                    } else {
                        target == Some(id.node) && entry["kind"] != "node-tree" && entry["kind"] != "fold"
                            || address.is_some_and(|value| entry["unipath"].as_str() == Some(value))
                    };
                    if matches {
                        let result = json!({"path": way, "positions": at});
                        if entry["kind"] == "field" && explorer_id.is_none() { raw_match = Some(result); }
                        else { return Ok(result); }
                    }
                    let key = entry["id"].to_string();
                    let mut leads = if id.node == engine.root { true } else if let Some(address) = address {
                        entry["unipath"].as_str().is_none_or(|prefix| is_prefix(prefix, address))
                    } else { ancestors.contains(&id.node) };
                    if leads && id.kind == crate::explorer::Kind::Fold && !id.prefix.is_empty() {
                        if let Some(wanted) = explorer_id.as_ref().filter(|wanted| wanted.node == id.node && wanted.kind == crate::explorer::Kind::Fold) {
                            leads = wanted.prefix.starts_with(&id.prefix);
                        } else {
                            let wanted = target_names.entry(id.node).or_insert_with(|| {
                                if let Some(mut child) = target {
                                    while let Ok(Some(parent)) = engine.store().parent(child) {
                                        if parent == id.node {
                                            return crate::explorer::exact(Tree { store: engine.store(), all: self.all, formats: &self.formats }, child);
                                        }
                                        child = parent;
                                    }
                                }
                                let parts = requested_parts.as_ref()?;
                                let root = engine.address(id.node)?;
                                let root_parts = pparse_core::parse_unipath(&[&root]).ok()?;
                                let scope = root_parts.last()?;
                                let part = parts.get(root_parts.len() - 1)?;
                                if scope.driver == part.driver && scope.driver != "pparse" {
                                    String::from_utf8(part.name.clone()).ok()
                                } else { None }
                            });
                            if let Some(wanted) = wanted { leads = wanted.starts_with(&id.prefix.concat()); }
                        }
                    }
                    if leads && path.len() < 64 && (entry["children"] != 0 || entry["state"] == "closed") && visited.insert(key) {
                        pending.push_back((Some(id), way, at));
                    }
                }
                start += page["entries"].as_array().unwrap().len();
                if start >= page["total"].as_u64().unwrap_or(0) as usize { break; }
            }
        }
        raw_match.ok_or_else(|| bad(format!("the requested location is not in the loaded Explorer tree (last parsed prefix {})", value::name(&pparse_cbor::Value::Text(&furthest), 300))))
    }

    fn explore(&mut self, q: &Json) -> Res<Json> {
        let entry = if q["node"].is_null() { None } else { Some(crate::explorer::Entry::parse(&q["node"]).map_err(bad)?) };
        let fold = crate::explorer::Fold::parse(q["fold"].as_str().unwrap_or("auto")).map_err(bad)?;
        let start = if q["start"].is_null() { 0 } else { want(q, "start")? };
        let count = if q["count"].is_null() { 100 } else { want(q, "count")? }.min(MOST_ROWS);
        let engine = self.engine.as_ref().ok_or_else(|| bad("no file is open"))?;
        self.explorer.page(engine, self.store()?, entry.as_ref(), fold, usize::try_from(start).unwrap_or(usize::MAX), count as usize).map_err(bad)
    }

    fn breadcrumb(&mut self, q: &Json) -> Res<Json> {
        if q["node"].as_array().is_some_and(|node| node.len() == 3) {
            let located = self.locate(q)?;
            let parts: Vec<_> = located["path"].as_array().unwrap().iter().map(|entry| {
                json!({"label": entry["name"], "unipath": entry["unipath"], "node": entry["id"],
                    "virtual": matches!(entry["kind"].as_str(), Some("fold" | "node-tree"))})
            }).collect();
            return Ok(json!({"parts": parts}));
        }
        let node = self.node(q, "node")?;
        let store = self.store()?;
        let file = self.file_name();
        let parts: Vec<Json> = rows::path(store, node).into_iter().map(|row| {
            json!({
                "label": rows::title(store, row, &file),
                "unipath": self.engine.as_ref().and_then(|engine| engine.address(row)),
                "node": node_id(row),
                "virtual": false,
            })
        }).collect();
        Ok(json!({"parts": parts}))
    }

    /// Write bytes of a layer into a file. The shell asks this, after it asked the person where.
    fn save(&mut self, q: &Json) -> Res<Json> {
        let (layer, (offset, length)) = (self.layer(q)?, pair(q, "range")?);
        let to = PathBuf::from(q["path"].as_str().ok_or_else(|| bad("path is missing"))?);
        let engine = self.engine()?;
        let same = |a: &Path, b: &Path| a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(a, b)| a == b);
        if same(&to, &engine.file) {
            return Err(bad("this is the file that is open"));
        }
        // Under another name until all of it is there.
        let part = to.with_file_name(format!("{}.part", to.file_name().unwrap_or_default().to_string_lossy()));
        let said = |e: std::io::Error| bad(format!("it could not be written: {e}"));
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&part).map_err(said)?;
        let mut done = 0;
        let mut write = || -> Res<()> {
            while done < length {
                let data = engine.read(Extent { source: layer, offset: offset.saturating_add(done), length: (length - done).min(1 << 20) })?;
                if data.is_empty() {
                    let why = engine.why_short(Extent { source: layer, offset: offset.saturating_add(done), length: 1 });
                    return Err(bad(format!("only {done} of {length} bytes are there{}", why.map(|w| format!(": {w}")).unwrap_or_default())));
                }
                std::io::Write::write_all(&mut out, &data).map_err(said)?;
                done += data.len() as u64;
            }
            Ok(())
        };
        if let Err(e) = write().and_then(|()| std::fs::rename(&part, &to).map_err(said)) {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        Ok(json!({"saved": num(done)}))
    }

    /// `all`: whether every node is a row, or those that only hold another one are folded into it.
    fn fold(&mut self, q: &Json) -> Res<Json> {
        let all = q["all"].as_bool().ok_or_else(|| bad("all has to be true or false"))?;
        if all != self.all {
            self.all = all;
            self.known = Known::default();
            self.news.push(json!({"tell": "folded", "all": all}));
            // The same bytes stay selected.
            if let Some(n) = self.selection.as_ref().filter(|s| s.link != "range").and_then(|s| s.node) {
                self.choose("", n, None)?;
                self.news.push(self.told()?);
            }
        }
        Ok(json!({"all": all}))
    }

    /// Rows with a text in their name, their values or the name of their format, in the order of the tree. Only nodes that were opened are
    /// known; with `open`, the others are opened first, as far as `MOST_OPENED` goes.
    fn find(&mut self, q: &Json) -> Res<Json> {
        let text = q["text"].as_str().filter(|t| !t.is_empty() && t.len() < 1000).ok_or_else(|| bad("text is missing"))?.to_lowercase();
        if q["open"] == true {
            let mut opened = 0;
            loop {
                let closed = self.closed()?;
                if closed.is_empty() || opened >= MOST_OPENED {
                    break;
                }
                for n in closed.into_iter().take(MOST_OPENED - opened) {
                    opened += 1;
                    // It can be gone, or open by now, since a parser can need others.
                    if self.store()?.node(n).is_ok_and(|v| !v.loaded && !v.failed) {
                        self.forget();
                        match self.engine()?.load(n) {
                            Err(Fail::Cancelled) => return Err(Fail::Cancelled),
                            // What cannot be opened says so in the tree.
                            _ => continue,
                        }
                    }
                }
            }
        }
        let (store, file) = (self.store()?, self.file_name());
        let engine = self.engine.as_ref().ok_or_else(|| bad("no file is open"))?;
        let here = self.selection.as_ref().and_then(|s| s.node).map(|n| rows::row_of(store, n));
        let (mut total, mut closed, mut before, mut passed) = (0usize, 0usize, 0usize, here.is_none());
        let mut found: Vec<NodeRef> = Vec::new();
        let mut last = None;
        let mut seen = 0u64;
        let mut stopped = false;
        let _ = store.walk(engine.root, |n, _| {
            seen += 1;
            stopped = stopped || seen % 4096 == 0 && engine.stopped();
            if stopped {
                return false;
            }
            let Ok(v) = store.node(n) else { return true };
            closed += usize::from(!v.loaded && !v.failed);
            let format = || matches!(store.thunk(n), Ok(Some(_))) && (v.parser.id.to_lowercase().contains(&text) || store.formats.name(&v.parser).to_lowercase().contains(&text));
            let hit = value::contains(&v.value, &text) || format() || n == engine.root && file.to_lowercase().contains(&text);
            passed = passed || here == Some(n);
            if hit {
                let row = rows::row_of(store, n);
                if last != Some(row) {
                    last = Some(row);
                    total += 1;
                    before += usize::from(!passed);
                    if found.len() < MOST_FOUND {
                        found.push(row);
                    }
                }
            }
            true
        });
        if stopped {
            return Err(Fail::Cancelled);
        }
        Ok(json!({"total": total, "closed": closed, "before": before, "found": found.into_iter().map(node_id).collect::<Vec<_>>()}))
    }

    fn closed(&self) -> Res<Vec<NodeRef>> {
        let store = self.store()?;
        let mut all = Vec::new();
        let root = self.engine.as_ref().ok_or_else(|| bad("no file is open"))?.root;
        let _ = store.walk(root, |n, _| {
            if store.node(n).is_ok_and(|v| !v.loaded && !v.failed) {
                all.push(n);
            }
            true
        });
        Ok(all)
    }

    fn trail(&self, place: Extent) -> Res<Vec<Extent>> {
        let store = self.store()?;
        let mut trail = vec![place];
        while let Some(input) = trail.last().and_then(|p| rows::made_from(store, p.source)) {
            trail.push(input);
        }
        trail.reverse();
        Ok(trail)
    }

    fn choose(&mut self, view: &str, node: NodeRef, at: Option<u64>) -> Res<()> {
        let store = self.store()?;
        let row = rows::row_of(store, node);
        let (link, place) = match rows::place(store, &rows::chain(store, row)) {
            Some(p) => ("exact", Some(p)),
            // It has no bytes of its own. The map still shows where it is: in the frame around it.
            None => ("none", rows::path(store, row).into_iter().rev().find_map(|n| rows::place(store, &rows::chain(store, n)))),
        };
        let trail = place.map(|p| self.trail(p)).transpose()?.unwrap_or_default();
        self.set(view, Some(row), link, trail, at);
        Ok(())
    }

    fn set(&mut self, view: &str, node: Option<NodeRef>, link: &'static str, trail: Vec<Extent>, at: Option<u64>) {
        self.count += 1;
        let active = trail.len().saturating_sub(1);
        self.selection = Some(Selection { count: self.count, by: view.into(), node, link, trail, active, at, field: None });
    }

    fn choose_field(&mut self, view: &str, node: NodeRef, i: u64) -> Res<()> {
        let row = rows::row_of(self.store()?, node);
        let all = self.fields_of(row)?;
        let f = usize::try_from(i).ok().and_then(|i| all.get(i)).ok_or_else(|| bad("this field is not there"))?;
        let trail = self.trail(f.1.span)?;
        let told = fields::told(self.store()?, i as usize, f);
        self.set(view, Some(row), "field", trail, None);
        if let Some(s) = &mut self.selection {
            s.field = Some(told);
        }
        Ok(())
    }

    /// Where the values of a row were read. Empty if its parsers do not say, or are not to be asked.
    fn fields_of(&mut self, row: NodeRef) -> Res<Fields> {
        if !self.asking {
            return Ok(Fields::default());
        }
        if let Some(f) = self.known.get(row) {
            return Ok(f);
        }
        let chain = rows::chain(self.store()?, row);
        let e = self.engine()?;
        let all: Fields = std::rc::Rc::new(chain.into_iter().flat_map(|n| e.fields(n).into_iter().map(move |f| (n, f))).collect());
        self.known.put(row, all.clone());
        Ok(all)
    }

    /// The fields of a `node`; or `on`, whether views get any.
    fn fields(&mut self, q: &Json) -> Res<Json> {
        if let Some(on) = q["on"].as_bool() {
            if on != self.asking {
                self.asking = on;
                self.known = Known::default();
                self.news.push(json!({"tell": "fields", "on": on}));
                if let Some(n) = self.selection.as_ref().filter(|s| s.link == "field").and_then(|s| s.node) {
                    self.choose("", n, None)?;
                    self.news.push(self.told()?);
                }
            }
            return Ok(json!({"on": on}));
        }
        let node = self.node(q, "node")?;
        let row = rows::row_of(self.store()?, node);
        let all = self.fields_of(row)?;
        let store = self.store()?;
        Ok(json!({"on": self.asking, "node": node_id(row), "fields": all.iter().enumerate().map(|(i, f)| fields::told(store, i, f)).collect::<Vec<_>>()}))
    }

    /// The field that a byte belongs to. Asked are the rows that have the byte, from the narrowest on as long as they come from the same parser, and what lies beside it
    /// there: a header is often outside of what it describes. Then the others in that row, one after the other, for a short time.
    fn field(&mut self, q: &Json) -> Res<Json> {
        let (layer, offset) = (self.layer(q)?, want(q, "offset")?);
        let nothing = json!({"field": null});
        if !self.asking {
            return Ok(nothing);
        }
        let Some(around) = self.found(layer, offset, offset.saturating_add(1))?.first().copied() else { return Ok(nothing) };
        let store = self.store()?;
        let mut rows_ = vec![rows::row_of(store, around)];
        for n in self.places.as_ref().map(|p| p.beside(store.store, layer, offset)).unwrap_or_default() {
            let above = fields::up_to(store, n, around);
            // One that is somewhere else in the tree says nothing about this place.
            if above.last().is_some_and(|top| store.parent(*top).ok().flatten().is_some_and(|p| rows::row_of(store, p) == rows_[0])) {
                rows_.extend(above.into_iter().rev());
            }
        }
        let began = std::time::Instant::now();
        let mut others = store.children(around).map(|c| c.take(10_000).collect::<Vec<_>>()).unwrap_or_default().into_iter();
        let mut i = 0;
        loop {
            let row = match rows_.get(i) {
                Some(r) => *r,
                None if began.elapsed() > TURN / 2 => return Ok(nothing),
                None => match others.next() {
                    Some(n) => rows::row_of(self.store()?, n),
                    None => return Ok(nothing),
                },
            };
            i += 1;
            let all = self.fields_of(row)?;
            let hit = all.iter().enumerate().filter(|(_, (_, f))| fields::has(f, layer, offset)).min_by_key(|(_, (_, f))| f.span.length);
            if let Some((i, f)) = hit {
                let (store, file) = (self.store()?, self.file_name());
                return Ok(json!({"field": fields::told(store, i, f), "node": node_id(row), "name": rows::title(store, row, &file)}));
            }
        }
    }

    fn told(&self) -> Res<Json> {
        Ok(json!({"tell": "selection", "selection": self.selection()?}))
    }

    /// The selection as the views get it, with what the map shows of each layer.
    fn selection(&self) -> Res<Json> {
        let Some(s) = &self.selection else { return Ok(Json::Null) };
        let (store, file) = (self.store()?, self.file_name());
        let path = s.node.map(|n| rows::path(store, n)).unwrap_or_default();
        let places: Vec<Option<Extent>> = path.iter().map(|n| rows::place(store, &rows::chain(store, *n))).collect();
        let last = s.trail.len().saturating_sub(1);
        let trail: Vec<Json> = s.trail.iter().enumerate().map(|(i, p)| {
            let row = store.source(p.source).ok();
            let codec = row.and_then(|r| r.derivation.as_ref());
            let mut frames: Vec<Json> = Vec::new();
            for (n, place) in path.iter().zip(&places) {
                let Some(place) = place.filter(|f| f.source == p.source) else { continue };
                frames.push(json!({"node": node_id(*n), "name": rows::title(store, *n, &file), "range": range(place)}));
            }
            // What the next layer is made from is the last frame of this one.
            if i < last {
                let next = path.iter().zip(&places).find(|(_, f)| f.is_some_and(|f| f.source == s.trail[i + 1].source));
                let name = next.map(|(n, _)| rows::title(store, *n, &file)).unwrap_or_else(|| "encoded".into());
                frames.push(json!({"name": name, "range": range(*p), "encoded": true}));
            }
            json!({
                "layer": num(p.source), "depth": i, "range": range(*p), "end": self.engine.as_ref().and_then(|e| e.end(p.source)).map(num),
                "codec": codec.map(|d| named(&store, d)), "inputs": codec.map(|d| d.inputs.len()), "frames": frames,
            })
        }).collect();
        Ok(json!({
            "count": s.count, "by": s.by, "node": s.node.map(node_id), "link": if s.active < last { "encoded" } else { s.link },
            "address": s.node.and_then(|node| self.engine.as_ref().and_then(|engine| engine.address(rows::row_of(store, node)))),
            "active": s.active, "at": s.at.filter(|_| s.active == last).map(num), "trail": trail, "field": s.field,
        }))
    }

    fn layers(&mut self) -> Res<Json> {
        let store = self.store()?;
        let all: Vec<Json> = store.sources().take(MOST_ROWS as usize).map(|s| {
            let end = match s.end {
                pparse_core::EndState::Final(n) => Some(num(n)),
                _ => None,
            };
            json!({"layer": num(s.id), "depth": rows::depth(store, s.id), "end": end, "codec": s.derivation.as_ref().map(|d| named(&store, d)),
                   "from": s.derivation.as_ref().map(|d| d.inputs.iter().take(100).map(|i| json!([num(i.source), num(i.offset), num(i.length)])).collect::<Vec<_>>())})
        }).collect();
        let closed = self.closed()?.len();
        Ok(json!({"total": store.sources().count(), "layers": all, "closed": closed}))
    }

    fn keep(&mut self, view: &str, q: &Json) -> Res<Json> {
        if view.is_empty() {
            return Err(bad("only a view with a name can keep something"));
        }
        if q["data"].to_string().len() > MOST_KEPT || self.kept.len() >= 100 && !self.kept.contains_key(view) {
            return Err(bad("this is too much to keep"));
        }
        self.kept.insert(view.into(), q["data"].clone());
        Ok(Json::Object(Map::new()))
    }

    pub fn dump(&self) -> Option<Vec<u8>> {
        self.engine.as_ref().map(|e| e.store().dump())
    }

    /// A session on a parse that was saved.
    pub fn reopen(&mut self, dump: &[u8], file: PathBuf) -> Res<()> {
        let engine = Engine::reopen(dump, Ok(&file), &self.registry, self.stop.clone(), self.tick.clone())?;
        let root = engine.root;
        self.explorer = Default::default();
        self.engine = Some(engine);
        self.choose("", root, None)
    }
}

/// Add a range to those that were looked at.
fn looked(all: &mut Vec<(u64, u64)>, from: u64, to: u64) {
    if from >= to {
        return;
    }
    let (mut from, mut to) = (from, to);
    all.retain(|(a, b)| {
        let apart = *b < from || *a > to;
        if !apart {
            (from, to) = (from.min(*a), to.max(*b));
        }
        apart
    });
    all.push((from, to));
    all.sort();
}

/// What a codec is called for people: the name that its parser gave it (gzip), else its own (deflate).
fn named(store: &Store, d: &pparse_core::Derivation) -> String {
    let params = store.values().get(d.params);
    value::get(&params, "name").map(|n| value::name(n, 40)).unwrap_or_else(|| d.codec.clone())
}

fn position(store: Tree<'_>, n: NodeRef) -> usize {
    let Ok(Some(p)) = store.parent(n) else { return 0 };
    // Children are in the order of their ordinals, and mostly at the place that the ordinal says.
    let ordinal = store.node(n).map(|v| v.ordinal as usize).unwrap_or(0);
    if store.child_at(p, ordinal) == Ok(Some(n)) {
        return ordinal;
    }
    store.children(p).ok().and_then(|mut c| c.position(|x| x == n)).unwrap_or(0)
}
