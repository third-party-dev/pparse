//! One open parse: the driver of pparse with its plugins and sources, and what it takes to stop it in the middle.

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
}

type D = Driver<Watched, SourceSet, ScanPolicy>;

pub struct Engine {
    /// Always there but while the decoders are made anew.
    driver: Option<D>,
    watch: Rc<Watch>,
    pub root: NodeRef,
    pub file: PathBuf,
    /// Why the format was not found out, if the file was opened as plain bytes.
    pub unidentified: Option<String>,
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

pub fn discover(dirs: &[PathBuf]) -> Registry {
    let mut d = Discovery::new();
    for dir in dirs {
        d.add_directory(dir);
    }
    d.scan()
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
                        unidentified = Some(if n == 0 { "no parser knows this file".into() } else { format!("several parsers know this file: {}", names.join(", ")) });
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
        let mut engine = Engine { driver: Some(driver), watch, root, file: file.to_path_buf(), unidentified };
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
    pub fn reopen(dump: &[u8], file: &Path, reg: &Registry, stop: Stop, tick: Tick) -> Result<Engine, Fail> {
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
        if std::fs::metadata(file).map_err(said)?.len() != length {
            return Err(Fail::Message(format!("the file has another length than the {length} bytes that were parsed")));
        }
        sources.adopt_file(first, file, length).map_err(said)?;
        let driver = with_decoders(store, Watched { inner, watch: watch.clone() }, sources)?;
        Ok(Engine { driver: Some(driver), watch, root, file: file.to_path_buf(), unidentified: None })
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

    pub fn stopped(&self) -> bool {
        self.watch.stop.load(Relaxed)
    }

    pub fn version(&mut self, parser: &str) -> Option<String> {
        self.d().plugins_mut().version(parser)
    }

    /// Open a node: run its parser. What the parser needs is loaded, too, and the rest of its children stays closed.
    pub fn load(&mut self, node: NodeRef) -> Result<RunState, Fail> {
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
        self.decode(range.source, |d| d.read_range(range))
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
        if self.end(source).is_none() {
            self.decode(source, |d| {
                d.derived_finish(source);
            })?;
        }
        Ok(self.end(source))
    }

    /// Why bytes are missing at a place, if the decoder said so.
    pub fn why_short(&self, range: Extent) -> Option<String> {
        let d = self.driver.as_ref()?;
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
