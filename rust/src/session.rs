//! What the views share: the selection and the way it came, and the answers to what they ask.

use crate::engine::{Engine, Fail, Stop, Tick};
use crate::places::Places;
use crate::rows::{self, node_id, range};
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
/// The most that a view may keep with `keep`.
const MOST_KEPT: usize = 64 << 10;

#[derive(Clone)]
struct Selection {
    count: u64,
    by: String,
    node: Option<NodeRef>,
    /// `exact`: the bytes of the node. `frame`: the node is around a byte that no node has for its own. `range`: bytes that somebody marked.
    /// `none`: the node has no bytes.
    link: &'static str,
    /// The places from the file to the selected bytes, one for each layer.
    trail: Vec<Extent>,
    /// Which of them is looked at.
    active: usize,
    /// The byte that was clicked.
    at: Option<u64>,
}

pub enum Answer {
    Json(Json),
    Bytes(Json, Vec<u8>),
}

pub struct Session {
    registry: Registry,
    stop: Stop,
    tick: Tick,
    engine: Option<Engine>,
    places: Option<Places>,
    selection: Option<Selection>,
    count: u64,
    kept: std::collections::BTreeMap<String, Json>,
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
        Session { registry, stop, tick, engine: None, places: None, selection: None, count: 0, kept: Default::default(), news: Vec::new() }
    }

    fn engine(&mut self) -> Res<&mut Engine> {
        self.engine.as_mut().ok_or_else(|| bad("no file is open"))
    }

    fn store(&self) -> Res<&Store> {
        Ok(self.engine.as_ref().ok_or_else(|| bad("no file is open"))?.store())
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
            "select" => self.select(view, q)?,
            "step" => self.step(view, q)?,
            "go" => self.go(view, q)?,
            "layers" => self.layers()?,
            "measure" => self.measure(q)?,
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
        let engine = Engine::open(path, parser, &self.registry, self.stop.clone(), self.tick.clone())?;
        let root = engine.root;
        self.engine = Some(engine);
        self.choose("", root, None)?;
        Ok(())
    }

    /// Everything that a view needs to begin.
    fn attach(&mut self, view: &str) -> Res<Json> {
        let mut out = json!({"protocol": PROTOCOL, "open": self.engine.is_some(), "kept": self.kept.get(view)});
        if let Some(e) = &self.engine {
            let file = self.file_name();
            out["file"] = json!(file);
            out["root"] = rows::row(e.store(), e.root, &file);
            out["parse"] = json!(e.store().parse_id().map(|u| u.to_string()));
            out["unidentified"] = json!(e.unidentified);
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
        Ok(json!({"path": out}))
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
        let first = rows::row_of(self.store()?, node);
        // Opening one node can show that the only thing in it is another closed one, of the same row.
        loop {
            let store = self.store()?;
            let last = *rows::chain(store, first).last().unwrap_or(&first);
            let closed = store.node(last).is_ok_and(|v| !v.loaded && !v.failed);
            if !closed {
                break;
            }
            let done = self.engine()?.load(last);
            self.places = None;
            done?;
            if self.store()?.is_current(last) && self.store()?.node(last).is_ok_and(|v| !v.loaded && !v.failed) {
                break;
            }
        }
        let row = rows::row(self.store()?, first, &self.file_name());
        self.news.push(json!({"tell": "changed", "row": row}));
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
        let data = engine.read(range)?;
        let end = engine.end(layer);
        let short = data.len() as u64 != length && end.is_none_or(|n| offset + (data.len() as u64) < n);
        let holes: Vec<Json> = engine.store().source(layer).map(|s| &s.holes[..]).unwrap_or_default().iter()
            .filter(|h| h.offset < offset.saturating_add(length) && h.offset + h.length > offset)
            .map(|h| json!([num(h.offset), num(h.length), value::cut(&h.error.message, 300)]))
            .collect();
        let why = engine.why_short(Extent { offset: offset + data.len() as u64, length: 1, ..range });
        Ok(Answer::Bytes(json!({"layer": num(layer), "offset": num(offset), "end": end.map(num), "short": short, "why": why, "holes": holes}), data))
    }

    fn measure(&mut self, q: &Json) -> Res<Json> {
        let layer = self.layer(q)?;
        let end = self.engine()?.measure(layer)?;
        Ok(json!({"layer": num(layer), "end": end.map(num)}))
    }

    fn found(&mut self, layer: u64, offset: u64, end: u64) -> Res<Vec<NodeRef>> {
        if self.places.is_none() {
            self.places = Some(Places::new(self.store()?));
        }
        let Some(places) = &self.places else { return Ok(Vec::new()) };
        Ok(places.claims(self.store()?, layer, offset, end))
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

    /// `{node}`, or `{layer, offset}` for the node at a byte, `outward` rows further out, or `{layer, range}` for bytes that somebody marked.
    fn select(&mut self, view: &str, q: &Json) -> Res<Json> {
        if !q["node"].is_null() {
            let node = self.node(q, "node")?;
            self.choose(view, node, None)?;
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
            match rows_.get((uint(&q["outward"]).unwrap_or(0) as usize).min(rows_.len().saturating_sub(1))) {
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
                    if wide && uint(&q["outward"]).unwrap_or(0) == 0 {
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
        self.select(view, &json!({"node": node_id(node)}))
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
        self.selection = Some(Selection { count: self.count, by: view.into(), node, link, trail, active, at });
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
                "codec": codec.map(|d| named(store, d)), "inputs": codec.map(|d| d.inputs.len()), "frames": frames,
            })
        }).collect();
        Ok(json!({
            "count": s.count, "by": s.by, "node": s.node.map(node_id), "link": if s.active < last { "encoded" } else { s.link },
            "active": s.active, "at": s.at.filter(|_| s.active == last).map(num), "trail": trail,
        }))
    }

    fn layers(&mut self) -> Res<Json> {
        let store = self.store()?;
        let all: Vec<Json> = store.sources().take(MOST_ROWS as usize).map(|s| {
            let end = match s.end {
                pparse_core::EndState::Final(n) => Some(num(n)),
                _ => None,
            };
            json!({"layer": num(s.id), "depth": rows::depth(store, s.id), "end": end, "codec": s.derivation.as_ref().map(|d| named(store, d)),
                   "from": s.derivation.as_ref().map(|d| d.inputs.iter().take(100).map(|i| json!([num(i.source), num(i.offset), num(i.length)])).collect::<Vec<_>>())})
        }).collect();
        Ok(json!({"total": store.sources().count(), "layers": all}))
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
        let engine = Engine::reopen(dump, &file, &self.registry, self.stop.clone(), self.tick.clone())?;
        let root = engine.root;
        self.engine = Some(engine);
        self.choose("", root, None)
    }
}

/// What a codec is called for people: the name that its parser gave it (gzip), else its own (deflate).
fn named(store: &Store, d: &pparse_core::Derivation) -> String {
    let params = store.values().get(d.params);
    value::get(&params, "name").map(|n| value::name(n, 40)).unwrap_or_else(|| d.codec.clone())
}

fn position(store: &Store, n: NodeRef) -> usize {
    let Ok(Some(p)) = store.parent(n) else { return 0 };
    // Children are in the order of their ordinals, and mostly at the place that the ordinal says.
    let ordinal = store.node(n).map(|v| v.ordinal as usize).unwrap_or(0);
    if store.child_at(p, ordinal) == Ok(Some(n)) {
        return ordinal;
    }
    store.children(p).ok().and_then(|mut c| c.position(|x| x == n)).unwrap_or(0)
}
