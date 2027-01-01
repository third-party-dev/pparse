//! One open parse: the driver of pparse with its plugins and sources, and what it takes to stop it in the middle.

use crate::value;
use pparse_cbor::Value;
use pparse_core::{
    Config, Context, Driver, EndState, Extent, NodeRef, PluginProber, Plugins, RunState, Sample, ScanPolicy, Scanner, SourceKind, Sources, Store, Trap,
};
use pparse_platform::{Discovery, PluginSet, Registry, SourceSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Tells a long piece of work to stop, from another thread.
pub type Stop = Arc<AtomicBool>;
/// Called now and then during long work, with the number of steps so far.
pub type Tick = Rc<dyn Fn(u64)>;

/// A step is at most so many units of a plugin's work, so that a load can be stopped soon.
const SUBSTEPS: u64 = 10_000;

/// Why something cannot be done with an export alone.
pub const AWAY: &str = "the file itself is not here, only the export";

/// Archives, whose entries have the same names whatever settings a parser around them has given.
const ARCHIVES: [&str; 2] = ["zip", "tar"];

struct Watch {
    stop: Stop,
    tick: Tick,
    steps: std::cell::Cell<u64>,
    last: std::cell::Cell<Instant>,
}

/// The plugins, but a step fails if the work has to stop. [`Engine::load`] then puts back what was before.
pub struct Watched {
    inner: PluginSet,
    watch: Rc<Watch>,
}

struct WatchedContext {
    inner: Box<dyn Context>,
    watch: Rc<Watch>,
}

impl Context for WatchedContext {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let w = &self.watch;
        if w.stop.load(Relaxed) {
            return Err(Trap);
        }
        w.steps.set(w.steps.get() + 1);
        if w.last.get().elapsed() > Duration::from_millis(200) {
            w.last.set(Instant::now());
            (w.tick)(w.steps.get());
        }
        self.inner.step(input)
    }
}

impl Plugins for Watched {
    fn version(&self, parser: &str) -> Option<String> {
        self.inner.version(parser)
    }
    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        Some(Box::new(WatchedContext { inner: self.inner.context(parser)?, watch: self.watch.clone() }))
    }
    fn scanner(&self) -> Option<Rc<Scanner>> {
        self.inner.scanner()
    }
    fn bundle_file(&self, profile: &str) -> Option<Vec<u8>> {
        self.inner.bundle_file(profile)
    }
    fn inputs(&self, codec: &str) -> u64 {
        self.inner.inputs(codec)
    }
    fn takes(&self, parser: &str) -> Vec<String> {
        self.inner.takes(parser)
    }
    fn fields(&self, parser: &str) -> bool {
        self.inner.fields(parser)
    }
}

type D = Driver<Watched, SourceSet, ScanPolicy>;

struct NameIndex {
    count: usize,
    objects: std::collections::HashMap<String, (NodeRef, usize)>,
    occurrences: std::collections::HashMap<NodeRef, usize>,
}

pub struct Engine {
    /// Always there but while the decoders are made anew.
    driver: Option<D>,
    watch: Rc<Watch>,
    scanner: Scanner,
    pub root: NodeRef,
    /// Only its name, if `away`.
    pub file: PathBuf,
    /// The file is not here: this is what an export has of the parse, and these are the bytes in it.
    pub away: Option<Vec<crate::export::Piece>>,
    /// Why the format was not found out, if the file was opened as plain bytes.
    pub unidentified: Option<String>,
    addresses: std::cell::RefCell<std::collections::HashMap<NodeRef, Option<String>>>,
    names: std::cell::RefCell<std::collections::HashMap<NodeRef, NameIndex>>,
}

fn config() -> Config {
    let mut c = Config::default();
    c.budget.substeps = SUBSTEPS;
    c
}

fn said(e: std::io::Error) -> String {
    let s = e.to_string();
    s.split(" (os error").next().unwrap_or(&s).to_string()
}

/// Whether something is missing because of it. In the folders of cargo each plugin lies twice, beside libraries that are none.
pub fn matters(s: &pparse_platform::Skipped) -> bool {
    !(s.reason.starts_with("duplicate plugin id") || s.reason.starts_with("exports no pparse_plugin"))
}

pub fn discover(dirs: &[PathBuf]) -> Registry {
    let mut d = Discovery::new();
    for dir in dirs {
        d.add_directory(dir);
    }
    d.scan()
}

/// A text in a URL.
fn escaped(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"/-._~:@!$'()*+,;=".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[derive(Debug)]
pub enum Fail {
    Cancelled,
    Message(String),
}

impl From<String> for Fail {
    fn from(s: String) -> Self {
        Fail::Message(s)
    }
}

impl Engine {
    /// Open a file. Its root is loaded and nothing under it that the root does not need.
    pub fn open(file: &Path, parser: Option<&str>, reg: &Registry, stop: Stop, tick: Tick) -> Result<Engine, Fail> {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (inner, _) = reg.plugin_set();
        let watch = Rc::new(Watch { stop, tick, steps: Default::default(), last: std::cell::Cell::new(Instant::now()) });
        let mut set = Watched { inner, watch: watch.clone() };
        let mut store = Store::new();
        store.set_parse_id(Some(pparse_platform::new_uuid()));
        let mut sources = SourceSet::new();
        if std::fs::metadata(file).map_err(said)?.is_dir() {
            return Err(Fail::Message("this is a folder".into()));
        }
        let source = sources.add_file(&mut store, file).map_err(said)?;
        let Ok(EndState::Final(length)) = store.source(source).map(|s| s.end) else { return Err(Fail::Message("the length of the file is not known".into())) };
        let span = Extent { source, offset: 0, length };

        let scanner = reg.scanner();
        let want = (scanner.sample_len().clamp(16, 1 << 16) as u64).min(length);
        let head = sources.read_up_to(Extent { length: want, ..span });
        let mut unidentified = None;
        let chosen = match parser {
            Some(p) => scanner.match_for(p).ok_or_else(|| format!("no parser or profile named {p}"))?,
            None => {
                let mut bundle_file = |e: &pparse_core::Entry| reg.profile(&e.name)?.data();
                let mut prober = PluginProber { plugins: &mut set, sources: &mut sources, span, bundle_file: &mut bundle_file };
                let mut found = scanner.identify(&Sample { name: &name, head: &head }, &mut prober);
                match found.len() {
                    1 => found.remove(0),
                    n => {
                        let names: Vec<&str> = found.iter().map(|m| m.name.as_str()).collect();
                        unidentified = Some(if n == 0 {
                            // It can be that the one for it is there and does not work.
                            let lost: Vec<_> = reg.skipped().iter().filter(|s| matters(s)).collect();
                            let name = |s: &pparse_platform::Skipped| s.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            match lost.first() {
                                None => "no parser knows this file".into(),
                                Some(s) => format!("no parser knows this file, but {} could not be loaded, as {} ({})", if lost.len() == 1 { "1 plugin or bundle".into() } else { format!("{} plugins or bundles", lost.len()) }, name(s), s.reason),
                            }
                        } else { format!("several parsers know this file: {}", names.join(", ")) });
                        scanner.match_for("bytes").ok_or("no parser knows this file, and the parser bytes is not there")
                            .map_err(|e| Fail::Message(e.into()))?
                    }
                }
            }
        };
        let mut driver = Driver::new(store, set, sources, ScanPolicy::default(), config());
        driver.policy_mut().depth = Some(0);
        let data = reg.profile(&chosen.name).and_then(|p| p.data());
        let (root, state) = scanner
            .open(&mut driver, &chosen, span, &mut |_: &str| data.clone())
            .map_err(|e| format!("cannot open it as {}: {e:?}", chosen.name))?;
        let mut engine = Engine { driver: Some(driver), watch, scanner, root, file: file.to_path_buf(), away: None, unidentified, addresses: Default::default(), names: Default::default() };
        engine.d().policy_mut().depth = Some(0);
        if engine.stopped() {
            return Err(Fail::Cancelled);
        }
        if state == RunState::Idle {
            engine.load(root)?;
        }
        Ok(engine)
    }

    /// A parse out of a dump, with its file. Layers get the same decoders again, which begin when bytes of them are asked for.
    pub fn reopen(dump: &[u8], file: Result<&Path, (&str, Vec<crate::export::Piece>)>, reg: &Registry, stop: Stop, tick: Tick) -> Result<Engine, Fail> {
        let store = Store::import(dump).map_err(|_| "this is not a dump, or a damaged one".to_string())?;
        if store.stopped.is_some() {
            return Err(Fail::Message("this parse was stopped halfway".into()));
        }
        let root = *store.roots().first().ok_or_else(|| "there is nothing in this dump".to_string())?;
        let (inner, _) = reg.plugin_set();
        let watch = Rc::new(Watch { stop, tick, steps: Default::default(), last: std::cell::Cell::new(Instant::now()) });
        let mut sources = SourceSet::new();
        let files: Vec<(u64, EndState)> = store.sources().filter(|s| s.kind == SourceKind::File).map(|s| (s.id, s.end)).collect();
        let [(first, end)] = files[..] else { return Err(Fail::Message("a parse of several files cannot be opened again yet".into())) };
        let EndState::Final(length) = end else { return Err(Fail::Message("the length of the file is not known".into())) };
        let (file, away) = match file {
            Ok(file) => {
                if std::fs::metadata(file).map_err(said)?.len() != length {
                    return Err(Fail::Message(format!("the file has another length than the {length} bytes that were parsed")));
                }
                sources.adopt_file(first, file, length).map_err(said)?;
                (file.to_path_buf(), None)
            }
            Err((name, seen)) => (PathBuf::from(name), Some(seen)),
        };
        let driver = with_decoders(store, Watched { inner, watch: watch.clone() }, sources)?;
        Ok(Engine { driver: Some(driver), watch, scanner: reg.scanner(), root, file, away, unidentified: None, addresses: Default::default(), names: Default::default() })
    }

    fn d(&mut self) -> &mut D {
        self.driver.as_mut().expect("only gone within `renew`")
    }

    pub fn store(&self) -> &Store {
        &self.driver.as_ref().expect("only gone within `renew`").store
    }

    /// A new piece of work begins: ticks come only if it takes long.
    pub fn begin(&self) {
        self.watch.last.set(Instant::now());
    }

    /// Long work goes on that takes no steps of a plugin.
    pub fn tick(&self) {
        if self.watch.last.get().elapsed() > Duration::from_millis(200) {
            self.watch.last.set(Instant::now());
            (self.watch.tick)(self.watch.steps.get());
        }
    }

    pub fn stopped(&self) -> bool {
        self.watch.stop.load(Relaxed)
    }

    pub fn version(&mut self, parser: &str) -> Option<String> {
        self.d().plugins_mut().version(parser)
    }

    /// Where the value of a node was read, if its parser says so.
    pub fn fields(&mut self, node: NodeRef) -> Vec<pparse_core::FieldOwned> {
        if self.away.is_some() { Vec::new() } else { self.d().fields(node).unwrap_or_default() }
    }

    /// Open a node: run its parser. What the parser needs is loaded, too, and the rest of its children stays closed.
    pub fn load(&mut self, node: NodeRef) -> Result<RunState, Fail> {
        self.addresses.get_mut().clear();
        if self.away.is_some() {
            return Err(Fail::Message(AWAY.into()));
        }
        let ended = |s: &Store| s.sources().filter(|s| matches!(s.end, EndState::Final(_))).map(|s| s.id).collect::<Vec<_>>();
        let before = ended(self.store());
        let state = self.d().load(node).map_err(|e| format!("this cannot be opened: {e:?}"))?;
        if !self.stopped() {
            return Ok(state);
        }
        // The step that was told to stop has failed, and with it the node. It is closed again. A decoder that was stopped believes that its
        // layer ends there: forget that, and go on from the last checkpoint when somebody asks.
        let wrong: Vec<u64> = ended(self.store()).into_iter().filter(|s| !before.contains(s)).collect();
        let _ = self.d().unload(node);
        self.renew(&wrong)?;
        Err(Fail::Cancelled)
    }

    fn renew(&mut self, unknown: &[u64]) -> Result<(), String> {
        let Some(driver) = self.driver.take() else { return Ok(()) };
        let (mut store, plugins, sources) = driver.into_parts();
        for s in unknown {
            let _ = store.source_set_end(*s, EndState::Unknown);
        }
        self.driver = Some(with_decoders(store, plugins, sources)?);
        Ok(())
    }

    /// Bytes of a layer, decoded if they have to be. Fewer where the layer ends or cannot be decoded.
    pub fn read(&mut self, range: Extent) -> Result<Vec<u8>, Fail> {
        if self.away.is_some() {
            // From the start on, as far as the export has them.
            let (mut data, holes) = self.read_away(range);
            data.truncate(holes.first().map_or(data.len(), |h| (h.0 - range.offset) as usize));
            return Ok(data);
        }
        self.decode(range.source, |d| d.read_range(range))
    }

    /// What an export has of these bytes, and offset and length of what it does not have.
    pub fn read_away(&self, range: Extent) -> (Vec<u8>, Vec<(u64, u64)>) {
        let end = range.offset.saturating_add(range.length).min(self.end(range.source).unwrap_or(u64::MAX));
        let mut data = vec![0; end.saturating_sub(range.offset) as usize];
        let mut there: Vec<(u64, u64)> = Vec::new();
        for (layer, offset, piece) in self.away.iter().flatten() {
            let (a, b) = ((*offset).max(range.offset), (offset + piece.len() as u64).min(end));
            if *layer == range.source && a < b {
                data[(a - range.offset) as usize..(b - range.offset) as usize].copy_from_slice(&piece[(a - offset) as usize..(b - offset) as usize]);
                there.push((a, b));
            }
        }
        there.sort();
        let (mut holes, mut at) = (Vec::new(), range.offset);
        for (a, b) in there.into_iter().chain([(end, end)]) {
            if a > at {
                holes.push((at, a - at));
            }
            at = at.max(b);
        }
        (data, holes)
    }

    /// Work that decodes a layer. If it was stopped, the decoder has given up for good: a new one goes on from the last checkpoint.
    fn decode<T>(&mut self, source: u64, work: impl FnOnce(&mut D) -> T) -> Result<T, Fail> {
        let ends: Vec<u64> = self.store().sources().filter(|s| !matches!(s.end, EndState::Final(_))).map(|s| s.id).collect();
        let out = work(self.d());
        if self.stopped() {
            debug_assert!(self.store().source(source).is_ok());
            self.renew(&ends)?;
            return Err(Fail::Cancelled);
        }
        Ok(out)
    }

    /// How long a layer is, once that is known.
    pub fn end(&self, source: u64) -> Option<u64> {
        match self.store().source(source).ok()?.end {
            EndState::Final(n) => Some(n),
            _ => None,
        }
    }

    /// Decode a layer to its end, to know how long it is.
    pub fn measure(&mut self, source: u64) -> Result<Option<u64>, Fail> {
        if self.end(source).is_none() && self.away.is_none() {
            self.decode(source, |d| {
                d.derived_finish(source);
            })?;
        }
        Ok(self.end(source))
    }

    /// The unipath of a row, given by its first node: what `pparse get` takes (spec/unipath.md of pparse). It is only written, not followed:
    /// pparse's resolver can read a part again as a new root, and that would change the parse that is looked at.
    pub fn address(&self, row: NodeRef) -> Option<String> {
        if let Some(address) = self.addresses.borrow().get(&row) {
            return address.clone();
        }
        let full = if self.away.is_some() { self.file.clone() } else { std::path::absolute(&self.file).ok()? };
        let address = self.address_from(row, full.to_str()?);
        let mut addresses = self.addresses.borrow_mut();
        if addresses.len() >= 4096 {
            addresses.clear();
        }
        addresses.insert(row, address.clone());
        address
    }

    pub fn address_from(&self, row: NodeRef, full: &str) -> Option<String> {
        let store = self.store();
        let mut way = vec![row];
        while let Some(p) = store.parent(*way.last()?).ok()? {
            way.push(p);
        }
        way.reverse();
        let mut chain = if full.contains(['#', '%']) { format!("file://{}", escaped(full)) } else { full.to_string() };
        // Where a parser began on bytes of its own. One that goes on in the middle, with a state from before, is no new part.
        let begins = |n: NodeRef| store.thunk(n).ok().flatten().is_some_and(|t| t.init_state == Value::Null);
        let starts: Vec<usize> = (0..way.len()).filter(|i| *i == 0 || begins(way[*i])).collect();
        for (k, at) in starts.iter().enumerate() {
            let end = match starts.get(k + 1) {
                None => way.len() - 1,
                // The next parser reads the bytes of the node above its own, or else of its own.
                Some(next) => {
                    let above = *next - 1;
                    let same = store.node(way[above]).ok()?.span.is_none_or(|s| store.thunk(way[*next]).ok().flatten().is_some_and(|t| t.span == s));
                    if above > *at && same { above } else { *next }
                }
            };
            chain = format!("{chain}#{}", self.part(&way[*at..=end], k + 1 == starts.len())?);
        }
        Some(chain)
    }

    /// The steps from the root of a parser to a node under it as one part: by names if they lead there, else by positions.
    fn part(&self, steps: &[NodeRef], last: bool) -> Option<String> {
        let store = self.store();
        let root = store.thunk(steps[0]).ok()??;
        let format = root.parser.id;
        let plain = root.parser.fixed == pparse_core::fixed_digest(&Value::Null);
        // What the plugin is called in paths: `ns+7z` and not `ns+sevenzip`.
        let drivers = self.scanner.entry(format).map(|e| e.drivers.clone()).unwrap_or_default();
        let ns = drivers.iter().find(|d| d.starts_with("ns+") && (plain || ARCHIVES.contains(&format)));
        let dat = drivers.iter().find(|d| d.starts_with("dat+") && plain);
        if let (Some(ns), 1) = (ns, steps.len()) {
            return Some(format!("{ns}:/"));
        }
        let name = |n: NodeRef| match value::get(&store.node(n).ok()?.value, "name")? {
            Value::Text(t) if !t.is_empty() => Some(t.to_string()),
            _ => None,
        };
        if let Some(dat) = dat.filter(|_| store.child_count(steps[0]) == Ok(1) && steps.len() == 3 && store.kind_of(steps[2]) == Ok("data")) {
            return Some(format!("{dat}:/"));
        }
        // A name leads to the last child of the root that has it, and to the content of that.
        let content = steps.len() == 2 || !last && steps.len() == 3 && store.kind_of(steps[2]) == Ok("data");
        if let Some(wanted) = steps.get(1).and_then(|n| name(*n)).filter(|_| content) {
            if let Some(ns) = ns {
                let count = store.child_count(steps[0]).ok()?;
                let mut indices = self.names.borrow_mut();
                if indices.get(&steps[0]).is_none_or(|index| index.count != count) {
                    if indices.len() >= 8 { indices.clear(); }
                    let mut index = NameIndex { count, objects: Default::default(), occurrences: Default::default() };
                    for node in store.children(steps[0]).ok()? {
                        if let Some(name) = name(node) {
                            let occurrence = index.objects.entry(name).or_insert((node, 0));
                            occurrence.0 = node;
                            occurrence.1 += 1;
                            index.occurrences.insert(node, occurrence.1);
                        }
                    }
                    indices.insert(steps[0], index);
                }
                let index = &indices[&steps[0]];
                let (last, _) = index.objects.get(&wanted)?;
                let occurrence = index.occurrences.get(&steps[1])?;
                let qualifier = if *last == steps[1] { String::new() } else { format!("?id.occurrence={occurrence}") };
                return Some(format!("{ns}:/{}{qualifier}", escaped(&wanted)));
            }
        }
        if let Some(keys) = self.keys(steps).filter(|_| plain && format == "json") {
            return Some(format!("ns+json:/{}", escaped(&keys)));
        }
        let mut positions = Vec::new();
        for two in steps.windows(2) {
            positions.push(store.children(two[0]).ok()?.position(|c| c == two[1])?.to_string());
        }
        let fixed = if plain { String::new() } else { format!("&id.fixed={}", root.parser.fixed.iter().map(|b| format!("{b:02x}")).collect::<String>()) };
        Some(format!("ns+pparse:/{}?id.parser={format}&id.pversion={}{fixed}", positions.join("/"), root.parser.version))
    }

    /// The way to a value in a JSON document, as in a JSON pointer, if it leads to the last of these nodes and no other.
    fn keys(&self, steps: &[NodeRef]) -> Option<String> {
        let store = self.store();
        let last = store.kind_of(*steps.last()?).ok()?;
        let mut keys = Vec::new();
        for two in steps.windows(2) {
            let child = store.node(two[1]).ok()?;
            match (store.kind_of(two[0]).ok()?, &child.value) {
                ("array", _) => keys.push(child.ordinal.to_string()),
                ("object", Value::Text(k)) if !k.is_empty() => {
                    let same = store.children(two[0]).ok()?.filter(|c| store.node(*c).is_ok_and(|v| v.value == Value::Text(k))).count();
                    if same != 1 {
                        return None;
                    }
                    keys.push(k.replace('~', "~0").replace('/', "~1"));
                }
                ("object", _) => return None,
                _ => {}
            }
        }
        // The value is what a pointer names, and the member around it has the same path.
        (!keys.is_empty() && last != "node").then(|| keys.join("/"))
    }

    /// Where pparse goes with a path: the bytes and the kind of what is there. This can add to the parse, so it is for tests.
    pub fn follow(&mut self, path: &str) -> Result<(String, Option<Extent>), String> {
        let mut open_file = |store: &mut Store, sources: &mut SourceSet, name: &[u8]| {
            let id = sources.add_file(store, Path::new(&String::from_utf8_lossy(name).into_owned())).map_err(said)?;
            match store.source(id).map(|s| s.end) {
                Ok(EndState::Final(n)) => Ok((id, n)),
                _ => Err("no length".into()),
            }
        };
        let mut resolver = pparse_core::Resolver::new(self.d(), &mut open_file);
        let at = resolver.resolve(&[path]).map_err(|e| e.text())?;
        match at.place {
            pparse_core::Place::Node(n) => {
                let v = self.store().node(n).map_err(|e| format!("{e:?}"))?;
                Ok((format!("{} {}", v.kind, value::line(&v.value, 300)), v.span))
            }
            pparse_core::Place::Bytes(b) => Ok(("bytes".into(), Some(b))),
        }
    }

    /// Why bytes are missing at a place, if the decoder said so.
    pub fn why_short(&mut self, range: Extent) -> Option<String> {
        if self.driver.is_some() && self.away.is_some() {
            return Some(AWAY.into());
        }
        let d = self.driver.as_mut()?;
        d.why_short(range).map(|(code, message)| format!("{}: {message}", code.name()))
    }
}

/// A driver over a store that has layers already. The driver makes the decoder of a layer when the layer is made, so they are made
/// again in a store of their own, in the order of their ids, and then the right store takes its place.
fn with_decoders(store: Store, plugins: Watched, sources: SourceSet) -> Result<D, String> {
    let other = "the layers of this parse cannot be made again";
    let mut driver = Driver::new(Store::new(), plugins, sources, ScanPolicy::default(), config());
    driver.policy_mut().depth = Some(0);
    for s in store.sources() {
        let id = match &s.derivation {
            None => driver.store.source_add(&s.unipath, s.kind, s.end),
            Some(d) => {
                let params: Value = store.values().get(d.params);
                driver.derive_create(&d.codec, &params, &d.inputs).map_err(|e| format!("{other}: {}: {e}", d.codec))?
            }
        };
        if id != s.id {
            return Err(other.into());
        }
    }
    driver.store = store;
    Ok(driver)
}
