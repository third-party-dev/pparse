//! The command `pparse`, as a library: parse a file with discovered plugins and print the tree, dump the store, record the
//! plugin steps, or replay a recording against a plugin.

#[cfg(feature = "hunt")]
mod hunt;
mod json;
mod record;
mod scan;
#[cfg(any(feature = "sources", feature = "hunt"))]
mod source;

use pparse_core::identity::{self, Uuid};
use pparse_cbor::{Decoder, Limits, Value};
use pparse_core::{Config, Driver, EndState, Extent, NodeRef, Order, PathOwned, Place, PluginProber, Plugins, Resolver, RunState, Sample, ScanPolicy, Store, stopped};
use pparse_platform::{Discovery, Registry, SourceId, SourceSet};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
usage:
  pparse parse FILE [--plugins DIR]... [--parser NAME] [--dump diag|json|bin|xml] [--fidelity index|values|resume]
                    [--budget N] [--size BYTES | --resume DUMP]
                    [--earlier UNIPATH]... [--shapes UNIPATH]
                    [--depth N] [--order breadth|depth] [--fresh-contexts] [--record DIR] [--stats] [-v]
  pparse get UNIPATH... [--plugins DIR]... [--bytes | --id | --fields | --dump FORMAT] [the other options of parse]
  pparse replay RECORDING --plugin ID [--plugins DIR]...
  pparse xml FILE [--fidelity index|values|resume]   (a binary dump to XML; FILE.xml to the binary dump)
  pparse plugins [--plugins DIR]... [--remote URL]... [--remote-trusted URL]... [--remote-cache DIR]
  pparse scan DIR [--plugins DIR]... [--memory-cap BYTES] [--jobs N] [--depth N]   (every file under DIR: parser, state, nodes, bytes held)

Plugin directories come from --plugins, or PPARSE_PLUGINS (separated as in PATH).
--signers FILE names the keys that may sign the plugins of the source given before it (--plugins, --remote), or if there is none those of
every source without keys of its own; --require-signatures refuses plugins that are not signed.
parse prints the tree; --dump prints the whole store instead. --budget N is the substeps a plugin
gets per step. --order picks which unloaded node loads next (default breadth). --stats prints bytes read from sources and peak RSS to stderr. --record DIR writes DIR/<plugin>.steps for every plugin that ran; replay checks a
recording against a plugin.
get opens the one object a unipath leads to (FILE#ns+zip:/name#ns+json:/key; spec/unipath.md) and prints
its tree, loading only that object and what the path goes through. Several UNIPATHs are the parts of one.
--bytes writes the object's bytes instead, --id its UUIDs (spec/identity.md): of the path, of the node and of the data.
--fields says which bytes the values of a node were read from, for formats that tell (spec/fields.md): offset, length, name and path.
get also opens memory that a source gives, if this pparse has one for it (a program pparse-source-SCHEME among the plugins, or one inside):
SCHEME:LOCATOR#dat+slice:/?offset=ADDRESS&length=N, such as dump:/tmp/core#dat+slice:/?offset=32512&length=512 (spec/source.md). --version says which are inside.
--parse-id UUID gives the parse this UUID instead of a new random one; --parse-id none leaves it out of the dump.
--earlier UNIPATH (once for each) names the updates that came before the file that is read, and --shapes UNIPATH the model whose
tensors have the shapes that the file leaves out, for formats that need them (NNR). They are never guessed.
--size BYTES says how long the file will be when all of it has arrived. A parse that needs bytes which are not there yet stops, with exit
code 3; --dump bin saves it. parse FILE --resume DUMP goes on from there, with what has arrived since.";

/// More than the usual 8 MiB of the main thread, for what recurses in a debug build: its frames are large. A long WASM step
/// needs no stack (feature `portable-dispatch` in pparse-platform). Virtual memory only; untouched pages cost nothing.
const STACK: usize = 1 << 30;

/// Run the command with the arguments after its name.
pub fn main(args: Vec<String>) -> ExitCode {
    let again = args.clone();
    match std::thread::Builder::new().stack_size(STACK).spawn(move || main_with(args)) {
        Ok(h) => h.join().unwrap_or(ExitCode::from(101)),
        Err(_) => main_with(again),
    }
}

/// The plugins and bundles that are part of the binary: linked into it, then embedded in it. After the directories, so that a file goes first.
pub fn add_inside(d: &mut Discovery) {
    #[cfg(feature = "static-plugins")]
    d.add_static();
    d.add_embedded(embedded::EMBEDDED);
}

fn main_with(args: Vec<String>) -> ExitCode {
    match run(args) {
        Ok(code) => code,
        Err(message) if message == QUIET => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("pparse: {message}");
            ExitCode::from(2)
        }
    }
}

#[derive(Default)]
struct Options {
    positional: Vec<String>,
    plugins: Vec<PathBuf>,
    parser: Option<String>,
    plugin: Option<String>,
    dump: Option<String>,
    fidelity: Option<String>,
    budget: Option<u64>,
    /// How long the file will be, and the dump of a parse to go on with.
    size: Option<u64>,
    resume: Option<PathBuf>,
    depth: Option<usize>,
    order: Option<Order>,
    fresh: bool,
    record: Option<PathBuf>,
    verbose: bool,
    stats: bool,
    #[cfg(feature = "hunt")]
    hunt: hunt::Choices,
    bytes: bool,
    fields: bool,
    ids: bool,
    parse_id: Option<String>,
    /// What the user gives beside the file: the option's name and a unipath.
    given: Vec<(&'static str, String)>,
    memory_cap: Option<u64>,
    jobs: Option<usize>,
    /// Remote stores: (URL, trusted).
    remotes: Vec<(String, bool)>,
    remote_cache: Option<PathBuf>,
    /// The keys that are trusted for a source: (what it is and which one, file).
    signers: Vec<(SourceId, PathBuf)>,
    require_signatures: bool,
    /// The source given last.
    source: Option<SourceId>,
    /// The programs beside the plugins that are sources, once `discover` looked for them.
    #[cfg(any(feature = "sources", feature = "hunt"))]
    programs: std::sync::OnceLock<source::Programs>,
}

fn parse_args(args: Vec<String>) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "--plugins" => {
                o.source = Some(SourceId::Directory(o.plugins.len()));
                o.plugins.push(PathBuf::from(value("--plugins")?));
            }
            "--parser" => o.parser = Some(value("--parser")?),
            "--plugin" => o.plugin = Some(value("--plugin")?),
            "--dump" => {
                let f = value("--dump")?;
                if !["diag", "json", "bin", "xml"].contains(&f.as_str()) {
                    return Err(format!("--dump takes diag, json, bin or xml, not {f}"));
                }
                o.dump = Some(f);
            }
            "--fidelity" => {
                let f = value("--fidelity")?;
                if pparse_xml::Fidelity::from_name(&f).is_none() {
                    return Err(format!("--fidelity takes index, values or resume, not {f}"));
                }
                o.fidelity = Some(f);
            }
            "--budget" => o.budget = Some(value("--budget")?.parse().map_err(|_| "--budget takes a number")?),
            "--depth" => o.depth = Some(value("--depth")?.parse().map_err(|_| "--depth takes a number")?),
            "--memory-cap" => o.memory_cap = Some(value("--memory-cap")?.parse().map_err(|_| "--memory-cap takes a number of bytes")?),
            "--jobs" => o.jobs = Some(value("--jobs")?.parse().map_err(|_| "--jobs takes a number")?),
            "--remote" | "--remote-trusted" => {
                o.source = Some(SourceId::Remote(o.remotes.len()));
                o.remotes.push((value(&a)?, a == "--remote-trusted"));
            }
            "--signers" | "--require-signatures" if !cfg!(feature = "plugin-signatures") => return Err(format!("{a}: this pparse was built without signatures (the feature plugin-signatures)")),
            "--signers" => {
                let file = PathBuf::from(value("--signers")?);
                o.signers.push((o.source.unwrap_or(SourceId::Any), file));
            }
            "--require-signatures" => o.require_signatures = true,
            "--remote-cache" => o.remote_cache = Some(PathBuf::from(value("--remote-cache")?)),
            "--order" => {
                o.order = Some(match value("--order")?.as_str() {
                    "breadth" => Order::Breadth,
                    "depth" => Order::Depth,
                    f => return Err(format!("--order takes breadth or depth, not {f}")),
                })
            }
            "--fresh-contexts" => o.fresh = true,
            "--record" => o.record = Some(PathBuf::from(value("--record")?)),
            "-v" | "--verbose" => o.verbose = true,
            "--stats" => o.stats = true,
            #[cfg(feature = "hunt")]
            "--judge" => o.hunt.judge = true,
            #[cfg(feature = "hunt")]
            "--raw" => o.hunt.raw = true,
            #[cfg(feature = "hunt")]
            "--everything" => o.hunt.everything = true,
            #[cfg(feature = "hunt")]
            "--memory" => o.hunt.memory = Some(hunt::size("--memory", &value("--memory")?)?),
            #[cfg(feature = "hunt")]
            "--decoded" => o.hunt.decoded = Some(hunt::size("--decoded", &value("--decoded")?)?),
            #[cfg(feature = "hunt")]
            "--contents" => o.hunt.contents = Some(hunt::count("--contents", &value("--contents")?)?),
            #[cfg(feature = "hunt")]
            "--levels" => o.hunt.levels = Some(hunt::count("--levels", &value("--levels")?)?),
            #[cfg(feature = "hunt")]
            "--least" => o.hunt.least = hunt::level(&value("--least")?)?,
            #[cfg(feature = "hunt")]
            "--as" => o.hunt.form = hunt::form(&value("--as")?)?,
            #[cfg(feature = "hunt")]
            "--reasons" => o.hunt.reasons = hunt::reasons(&value("--reasons")?)?,
            #[cfg(feature = "hunt")]
            "--map" => o.hunt.map = true,
            #[cfg(feature = "hunt")]
            "--all" => o.hunt.all = true,
            #[cfg(feature = "hunt")]
            "--paths" => o.hunt.paths = true,
            #[cfg(feature = "hunt")]
            "--range" => o.hunt.ranges.push(hunt::addresses("--range", &value("--range")?)?),
            #[cfg(feature = "hunt")]
            "--unsafe" => o.hunt.allowed.push(hunt::addresses("--unsafe", &value("--unsafe")?)?),
            #[cfg(feature = "hunt")]
            "--catalog" => o.hunt.catalogs.push(value("--catalog")?),
            #[cfg(feature = "hunt")]
            "--no-catalog" => o.hunt.no_catalog = true,
            #[cfg(feature = "hunt")]
            "--time" => o.hunt.time = Some(hunt::count("--time", &value("--time")?)?),
            #[cfg(feature = "hunt")]
            "--batch" => o.hunt.batch = Some(value("--batch")?.parse().map_err(|_| "--batch takes a number")?),
            "--bytes" => o.bytes = true,
            "--fields" => o.fields = true,
            "--id" => o.ids = true,
            // In the order of their names.
            "--earlier" => o.given.insert(o.given.iter().filter(|g| g.0 == "earlier").count(), ("earlier", value("--earlier")?)),
            "--shapes" => {
                let v = value("--shapes")?;
                o.given.retain(|(k, _)| *k != "shapes");
                o.given.push(("shapes", v));
            }
            "--size" => o.size = Some(value("--size")?.parse().map_err(|_| "--size takes a number of bytes")?),
            "--resume" => o.resume = Some(PathBuf::from(value("--resume")?)),
            "--parse-id" => o.parse_id = Some(value("--parse-id")?),
            "--version" => o.positional.insert(0, "version".into()),
            "-h" | "--help" => o.positional.push("help".into()),
            s if s.starts_with("--") => return Err(format!("unknown option {s}\n{USAGE}")),
            _ => o.positional.push(a),
        }
    }
    if o.plugins.is_empty() {
        if let Some(dirs) = std::env::var_os("PPARSE_PLUGINS") {
            o.plugins = std::env::split_paths(&dirs).filter(|d| !d.as_os_str().is_empty()).collect();
        }
    }
    Ok(o)
}

fn run(args: Vec<String>) -> Result<ExitCode, String> {
    let mut o = parse_args(args)?;
    if o.positional.is_empty() || o.positional[0] == "help" {
        println!("{USAGE}");
        #[cfg(feature = "hunt")]
        println!("{}", hunt::USAGE);
        return Ok(ExitCode::SUCCESS);
    }
    let command = o.positional.remove(0);
    match command.as_str() {
        "parse" => parse(o),
        "get" => get(o),
        "replay" => replay(o),
        "plugins" => list_plugins(o),
        "scan" => scan::scan(o),
        #[cfg(feature = "hunt")]
        "hunt" => hunt::hunt(o),
        #[cfg(not(feature = "hunt"))]
        "hunt" => Err("hunt: this pparse was built without it (the feature hunt)".into()),
        "xml" => xml_command(o),
        "version" => {
            println!("pparse {}", env!("CARGO_PKG_VERSION"));
            #[cfg(feature = "sources")]
            for (scheme, version, _) in source::INSIDE {
                println!("source {scheme} {version}");
            }
            Ok(ExitCode::SUCCESS)
        }
        other => Err(format!("unknown command {other}\n{USAGE}")),
    }
}

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

fn discover(o: &Options) -> Result<Registry, String> {
    if o.plugins.is_empty() && embedded::EMBEDDED.is_empty() && o.remotes.is_empty() && !cfg!(feature = "static-plugins") {
        return Err("no plugin directory: use --plugins DIR or set PPARSE_PLUGINS".into());
    }
    let mut d = Discovery::new();
    for dir in &o.plugins {
        d.add_directory(dir);
    }
    // Remote stores are mirrored into the cache and searched after the directories.
    let cache = o.remote_cache.clone().unwrap_or_else(|| {
        let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")));
        base.unwrap_or_else(std::env::temp_dir).join("pparse").join("remote")
    });
    for (url, trusted) in &o.remotes {
        d.add_remote(url, *trusted, &cache);
    }
    #[cfg(feature = "plugin-signatures")]
    {
        for (source, file) in &o.signers {
            d.trust_keys(*source, file);
        }
        if o.require_signatures {
            d.require_signatures();
        }
    }
    add_inside(&mut d);
    let reg = d.scan();
    if o.verbose {
        for s in reg.skipped() {
            eprintln!("skipped {}: {}", s.path.display(), s.reason);
        }
    }
    #[cfg(any(feature = "sources", feature = "hunt"))]
    let _ = o.programs.set(reg.sources().clone());
    Ok(reg)
}

/// An empty store with the UUID of this parse: that of `--parse-id` (or PPARSE_PARSE_ID), else a new one.
fn new_store(o: &Options) -> Result<Store, String> {
    let given = o.parse_id.clone().or_else(|| std::env::var("PPARSE_PARSE_ID").ok().filter(|v| !v.is_empty()));
    let id = match given.as_deref() {
        None => Some(pparse_platform::new_uuid()),
        Some("none") => None,
        Some(t) => Some(Uuid::parse(t).ok_or_else(|| format!("--parse-id takes a UUID or none, not {t}"))?),
    };
    let mut store = Store::new();
    store.set_parse_id(id);
    Ok(store)
}

fn list_plugins(o: Options) -> Result<ExitCode, String> {
    let reg = discover(&o)?;
    for p in reg.plugins() {
        println!("{} {} {}", p.id, p.version, p.kind.name());
    }
    for p in reg.profiles() {
        println!("profile {} ({})", p.name, p.plugin);
    }
    Ok(ExitCode::SUCCESS)
}

fn parse(o: Options) -> Result<ExitCode, String> {
    let [file] = &o.positional[..] else { return Err(format!("parse takes one FILE\n{USAGE}")) };
    let file = PathBuf::from(file);
    if o.resume.is_some() {
        return resume(o, file);
    }
    let reg = discover(&o)?;
    let scanner = reg.scanner();

    let (mut set, failed) = reg.plugin_set();
    for (id, why) in &failed {
        eprintln!("plugin {id} unavailable: {why}");
    }
    let mut store = new_store(&o)?;
    let mut sources = SourceSet::new();
    let url = file.to_str().filter(|f| f.starts_with("http://") || f.starts_with("https://"));
    if o.size.is_some() && url.is_some() {
        return Err("--size is for a file, not for a URL".into());
    }
    if let Some(size) = o.size {
        let there = std::fs::metadata(&file).map_err(|e| format!("{}: {}", file.display(), os_error(e)))?.len();
        if there > size {
            return Err(format!("{} has {there} bytes already, more than --size {size}", file.display()));
        }
    }
    let src = match (url, o.size) {
        (Some(u), _) => sources.add_url(&mut store, u),
        (None, Some(size)) => sources.add_file_expected(&mut store, &file, size),
        (None, None) => sources.add_file(&mut store, &file),
    }
    .map_err(|e| format!("{}: {}", file.display(), os_error(e)))?;
    let length = match store.source(src).map_err(|_| "source vanished")?.end {
        EndState::Final(n) | EndState::Pending(n) => n,
        EndState::Unknown => 0,
    };
    let span = Extent { source: src, offset: 0, length };

    // Identify from the name, the first bytes and what the plugins say about the content.
    let want = (scanner.sample_len().max(16).min(1 << 16) as u64).min(length);
    let head = pparse_core::Sources::read_up_to(&mut sources, Extent { source: src, offset: 0, length: want });
    let name = match url {
        Some(u) => u.rsplit('/').next().unwrap_or(""),
        None => file.file_name().and_then(|n| n.to_str()).unwrap_or(""),
    };
    #[cfg_attr(not(feature = "hunt"), allow(unused_mut))]
    let mut chosen = match &o.parser {
        Some(p) => scanner.match_for(p).ok_or_else(|| format!("no parser or profile named {p}"))?,
        None => {
            let mut bundle_file = |e: &pparse_core::Entry| reg.profile(&e.name)?.data();
            let short = std::cell::Cell::new(pparse_core::Sources::missing(&sources, Extent { source: src, offset: 0, length: want }));
            let mut watched = Watched { sources: &mut sources, short: &short };
            let mut prober = PluginProber { plugins: &mut set, sources: &mut watched, span, bundle_file: &mut bundle_file };
            let mut winners = scanner.identify(&Sample { name, head: &head }, &mut prober);
            if short.get() {
                // With more of it there, the answer could be another.
                return Err(format!("too little of {name} is there to say what it is; name its format with --parser, or wait for more"));
            }
            match winners.len() {
                0 => return Err(format!("no plugin identifies {name}; name one with --parser")),
                1 => winners.remove(0),
                _ => {
                    let names: Vec<&str> = winners.iter().map(|m| m.name.as_str()).collect();
                    return Err(format!("{name} is identified by several parsers ({}); choose one with --parser", names.join(", ")));
                }
            }
        }
    };
    #[cfg(feature = "hunt")]
    hunt::choose(&o, &mut chosen, name.as_bytes(), &scanner)?;
    if o.verbose {
        eprintln!("parser {} (plugin {}) confidence {:?}", chosen.name, chosen.plugin, chosen.confidence);
    }

    let config = config(&o);
    let (code, store) = match &o.record {
        Some(dir) => {
            let plugins = record::RecordingPlugins::new(set, dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            drive(Driver::new(store, plugins, sources, ScanPolicy::default(), config), &chosen, span, &reg, &o)?
        }
        None => drive(Driver::new(store, set, sources, ScanPolicy::default(), config), &chosen, span, &reg, &o)?,
    };

    print_stats(&o);
    show(&o, &store, code.0)?;
    Ok(exit(code.1))
}

fn exit(state: RunState) -> ExitCode {
    match state {
        RunState::Done => ExitCode::SUCCESS,
        RunState::Failed => ExitCode::from(1),
        _ => ExitCode::from(3),
    }
}

/// Sources that note whether bytes were asked for that are not there yet.
struct Watched<'a> {
    sources: &'a mut SourceSet,
    short: &'a std::cell::Cell<bool>,
}

impl pparse_core::Sources for Watched<'_> {
    fn read(&mut self, range: Extent) -> Option<Vec<u8>> {
        self.short.set(self.short.get() || self.sources.missing(range));
        self.sources.read(range)
    }

    fn read_up_to(&mut self, range: Extent) -> Vec<u8> {
        self.short.set(self.short.get() || self.sources.missing(range));
        self.sources.read_up_to(range)
    }
}

/// Go on with a parse that has stopped, from its dump and what is there of the file now.
fn resume(mut o: Options, file: PathBuf) -> Result<ExitCode, String> {
    let given = o.given.first().map(|(name, _)| format!("--{name}"));
    let others = [
        ("--size", o.size.is_some()),
        ("--parser", o.parser.is_some()),
        ("--depth", o.depth.is_some()),
        ("--order", o.order.is_some()),
        ("--budget", o.budget.is_some()),
        ("--parse-id", o.parse_id.is_some()),
        (given.as_deref().unwrap_or(""), given.is_some()),
    ];
    if let Some((name, _)) = others.iter().find(|(_, is)| *is) {
        return Err(format!("--resume takes what {name} says from the dump"));
    }
    if file.to_str().is_some_and(|f| f.starts_with("http://") || f.starts_with("https://")) {
        return Err("--resume is for a file, not for a URL".into());
    }
    let dump = o.resume.take().unwrap_or_default();
    let at = |why: String| format!("{}: {why}", dump.display());
    let store = Store::import(&std::fs::read(&dump).map_err(|e| at(os_error(e)))?).map_err(|_| at("not a dump, or a damaged one".into()))?;
    let (set, failed) = discover(&o)?.plugin_set();
    for (id, why) in &failed {
        eprintln!("plugin {id} unavailable: {why}");
    }
    let settings = stopped::settings(&store).map_err(at)?;
    (o.order, o.depth, o.budget) = (Some(settings.order), settings.depth, Some(settings.substeps));
    let mut sources = SourceSet::new();
    let mut main = Some(file);
    for f in stopped::files(&store).map_err(at)? {
        let path = match (main.take(), f.unipath.strip_prefix("file://")) {
            (Some(p), Some(_)) => p,
            (None, Some(p)) => PathBuf::from(p),
            _ => return Err(at(format!("{} cannot be read again for it", f.unipath))),
        };
        let there = sources.adopt_file(f.source, &path, f.length).map_err(|e| format!("{}: {}", path.display(), os_error(e)))?;
        if there > f.length {
            return Err(at(format!("{} has {there} bytes, and the dump says that it will have {}", path.display(), f.length)));
        }
        if there < f.there {
            return Err(at(format!("{} has {there} bytes, fewer than the {} that were there", path.display(), f.there)));
        }
        let mut digest = |(offset, length)| pparse_digest::sha256(&pparse_core::Sources::read_up_to(&mut sources, Extent { source: f.source, offset, length }));
        if !stopped::stretches(f.there).into_iter().map(&mut digest).eq(f.digests.iter().copied()) {
            return Err(at(format!("{} has changed: what was there of it is not the same", path.display())));
        }
    }
    let policy = ScanPolicy { depth: o.depth };
    let ((root, state), store) = match &o.record {
        Some(dir) => {
            let plugins = record::RecordingPlugins::new(set, dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            go_on(Driver::new(store, plugins, sources, policy, config(&o)), o.depth, &at)?
        }
        None => go_on(Driver::new(store, set, sources, policy, config(&o)), o.depth, &at)?,
    };
    print_stats(&o);
    show(&o, &store, root)?;
    Ok(exit(state))
}

fn go_on<P: Plugins>(mut driver: Driver<P, SourceSet, ScanPolicy>, depth: Option<usize>, at: &dyn Fn(String) -> String) -> Result<((NodeRef, RunState), Store), String> {
    let root = driver.thaw().map_err(at)?;
    let state = match driver.go_on() {
        Ok(true) => driver.load_all(root),
        Ok(false) => Ok(driver.run_state(root)),
        Err(e) => Err(e),
    };
    let state = end(&mut driver, root, state.map_err(|e| format!("load failed: {e:?}"))?, depth);
    Ok(((root, state), driver.store))
}

/// What is said of a parse that has ended or stopped; its state.
fn end<P: Plugins>(driver: &mut Driver<P, SourceSet, ScanPolicy>, root: NodeRef, state: RunState, depth: Option<usize>) -> RunState {
    if driver.stopped() || state == RunState::Waiting {
        eprintln!("pparse: the parse is waiting for more of the source");
    }
    driver.freeze(root, depth);
    if driver.stopped() { RunState::Waiting } else { state }
}

fn config(o: &Options) -> Config {
    let mut config = Config { reuse_contexts: !o.fresh, order: o.order.unwrap_or_default(), ..Config::default() };
    if let Some(n) = o.budget {
        config.budget.substeps = n;
    }
    #[cfg(feature = "hunt")]
    {
        config.hunt = o.hunt.on;
        config.hunt_memory = o.hunt.memory.unwrap_or(config.hunt_memory);
        config.hunt_decoded = o.hunt.decoded;
        config.hunt_contents = o.hunt.contents.unwrap_or(config.hunt_contents);
        config.hunt_levels = o.hunt.levels.map_or(config.hunt_levels, |n| n as usize);
        // The innermost one may be packed, too.
        config.derived_depth = config.derived_depth.max(config.hunt_levels.saturating_add(1));
    }
    config
}

fn print_stats(o: &Options) {
    if o.stats {
        // Peak resident set size from the kernel (Linux); 0 where it is not available.
        let rss = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| s.lines().find(|l| l.starts_with("VmHWM:")).and_then(|l| l.split_whitespace().nth(1).and_then(|n| n.parse::<u64>().ok())))
            .unwrap_or(0);
        eprintln!("bytes_read={} peak_rss_kib={rss}", pparse_platform::bytes_read());
    }
}

/// Print the tree under `root`, or the whole store in the format `--dump` names.
fn show(o: &Options, store: &Store, root: NodeRef) -> Result<(), String> {
    if store.stopped.is_some() && o.dump.as_deref() == Some("xml") {
        return Err("a parse that has stopped has no XML form: save it with --dump bin".into());
    }
    let out = std::io::stdout();
    let mut out = out.lock();
    match o.dump.as_deref() {
        #[cfg(feature = "hunt")]
        None if o.hunt.on && o.depth.is_none() => {
            let reg = discover(o)?;
            hunt::print(&mut out, store, root, o, &reg.scanner(), &|id| reg.plugin(id).map(|p| p.version.clone()));
        }
        None => print_tree(&mut out, store, root),
        Some("bin") => out.write_all(&store.dump()).map_err(written)?,
        Some("xml") => {
            let fid = pparse_xml::Fidelity::from_name(o.fidelity.as_deref().unwrap_or("resume")).unwrap_or(pparse_xml::Fidelity::Resume);
            let mut buf = std::io::BufWriter::new(&mut out);
            pparse_xml::write_store(store, fid, &mut buf).map_err(xml_written)?;
            buf.flush().map_err(written)?;
        }
        Some(format) => {
            let bytes = store.dump();
            // It is our own, and as large and as deep as it is.
            let limits = Limits { depth: 1024, items: usize::MAX, string_bytes: usize::MAX, total_bytes: usize::MAX };
            let mut d = Decoder::new(&bytes, limits).map_err(|_| "the dump does not decode")?;
            let mut items = Vec::new();
            while d.remaining() > 0 {
                items.push(d.value().map_err(|_| "the dump does not decode")?);
            }
            if format == "diag" {
                for item in &items {
                    writeln!(out, "{}", pparse_cbor::diag::print(item)).map_err(written)?;
                }
            } else {
                writeln!(out, "{}", json::to_string(&Value::List(items))).map_err(written)?;
            }
        }
    }
    Ok(())
}

fn get(o: Options) -> Result<ExitCode, String> {
    if o.positional.is_empty() {
        return Err(format!("get takes a UNIPATH\n{USAGE}"));
    }
    if o.bytes && o.dump.is_some() {
        return Err("--bytes and --dump exclude each other".into());
    }
    if o.ids && (o.bytes || o.dump.is_some()) {
        return Err("--id excludes --bytes and --dump".into());
    }
    if o.fields && (o.ids || o.bytes || o.dump.is_some()) {
        return Err("--fields excludes --bytes, --id and --dump".into());
    }
    let (set, failed) = discover(&o)?.plugin_set();
    for (id, why) in &failed {
        eprintln!("plugin {id} unavailable: {why}");
    }
    let (store, sources) = (new_store(&o)?, SourceSet::new());
    match &o.record {
        Some(dir) => {
            let plugins = record::RecordingPlugins::new(set, dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            get_with(Driver::new(store, plugins, sources, ScanPolicy::default(), config(&o)), &o)
        }
        None => get_with(Driver::new(store, set, sources, ScanPolicy::default(), config(&o)), &o),
    }
}

/// An I/O error as the system words it, without Rust's error number.
/// The error of a write to the output that the reader closed early (pparse ... | head): its choice, so the command
/// ends quietly and successfully.
const QUIET: &str = "\0the reader stopped";

/// An error writing the output.
fn written(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::BrokenPipe { QUIET.into() } else { e.to_string() }
}

fn xml_written(e: pparse_xml::Error) -> String {
    match e {
        pparse_xml::Error::Io(e) => written(e),
        other => other.to_string(),
    }
}

fn os_error(e: std::io::Error) -> String {
    let s = e.to_string();
    s.split(" (os error").next().unwrap_or(&s).to_string()
}

/// A path of a unipath as the system has it. On Windows both separators are fine, and a path is Unicode.
fn path_of(bytes: &[u8]) -> PathBuf {
    #[cfg(unix)]
    return PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(bytes));
    #[cfg(not(unix))]
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// Open what a source gives: a locator, and the slice behind it if there is one.
#[cfg(feature = "sources")]
fn open_source(o: &Options, store: &mut Store, sources: &mut SourceSet, part: &str) -> Result<(u64, u64), String> {
    let none = source::Programs::new();
    let window = source::open(o.programs.get().unwrap_or(&none), part.split('#').next().unwrap_or(part))?.named(part)?;
    let length = window.to - window.from;
    Ok((sources.add_reader(store, part, Box::new(window), false).map_err(os_error)?, length))
}

#[cfg(not(feature = "sources"))]
fn open_source(_: &Options, _: &mut Store, _: &mut SourceSet, part: &str) -> Result<(u64, u64), String> {
    Err(pparse_platform::memory::unknown(part))
}

/// Open a file or a URL that a unipath names.
fn open_file(o: &Options, store: &mut Store, sources: &mut SourceSet, path: &[u8]) -> Result<(u64, u64), String> {
    if let Some(part) = std::str::from_utf8(path).ok().filter(|p| pparse_core::is_source(p)) {
        return open_source(o, store, sources, part);
    }
    let id = match std::str::from_utf8(path).ok().filter(|p| p.starts_with("http://") || p.starts_with("https://")) {
        Some(url) => sources.add_url(store, url),
        None => sources.add_file(store, &path_of(path)),
    }
    .map_err(os_error)?;
    match store.source(id).map(|s| s.end) {
        Ok(EndState::Final(n) | EndState::Pending(n)) => Ok((id, n)),
        _ => Ok((id, 0)),
    }
}

/// Find what `--earlier` and `--shapes` name, and give it to the parsers that take it.
fn give<P: Plugins>(driver: &mut Driver<P, SourceSet, ScanPolicy>, o: &Options) -> Result<(), String> {
    let mut names: Vec<&str> = o.given.iter().map(|(name, _)| *name).collect();
    names.dedup();
    let mut open = |store: &mut Store, sources: &mut SourceSet, path: &[u8]| open_file(o, store, sources, path);
    let mut resolver = Resolver::new(driver, &mut open);
    for name in names {
        let paths: Vec<&str> = o.given.iter().filter(|(n, _)| *n == name).map(|(_, path)| path.as_str()).collect();
        resolver.give(name, &paths).map_err(|e| format!("--{name}: {}", e.text()))?;
    }
    Ok(())
}

/// Nothing that was given may be without effect.
fn taken<P: Plugins>(driver: &Driver<P, SourceSet, ScanPolicy>, o: &Options) -> Result<(), String> {
    match o.given.iter().find(|(name, _)| !driver.was_taken(name)) {
        Some((name, _)) => Err(format!("--{name}: no parser that was used takes it")),
        None => Ok(()),
    }
}

fn get_with<P: Plugins>(mut driver: Driver<P, SourceSet, ScanPolicy>, o: &Options) -> Result<ExitCode, String> {
    give(&mut driver, o)?;
    let mut open_file = |store: &mut Store, sources: &mut SourceSet, path: &[u8]| open_file(o, store, sources, path);
    let chain: Vec<&str> = o.positional.iter().map(String::as_str).collect();
    let mut resolver = Resolver::new(&mut driver, &mut open_file);
    let unchecked = |r: &Resolver<P, SourceSet>| {
        if !r.unchecked().is_empty() {
            eprintln!("pparse: not checked: {}", r.unchecked().join(", "));
        }
    };
    if o.bytes {
        let at = resolver.resolve(&chain).map_err(|e| e.text())?;
        let range = resolver.data(&at).map_err(|e| e.text())?;
        taken(resolver.driver(), o)?;
        let mut out = std::io::stdout().lock();
        let mut failed = None;
        let done = resolver.pieces(range, |b| {
            failed = out.write_all(b).err();
            failed.is_none()
        });
        if let Some(e) = failed.or(out.flush().err()) {
            // The reader stopped early (pparse ... | head): its choice, not an error.
            if e.kind() == std::io::ErrorKind::BrokenPipe {
                return Ok(ExitCode::SUCCESS);
            }
            return Err(os_error(e));
        }
        if done != range.length {
            let rest = Extent { offset: range.offset + done, length: range.length - done, ..range };
            return Err(match resolver.why_short(rest) {
                Some(why) => format!("only {done} of {} bytes are there: {why}", range.length),
                None => format!("only {done} of {} bytes are there", range.length),
            });
        }
        unchecked(&resolver);
        print_stats(o);
        return Ok(ExitCode::SUCCESS);
    }
    if o.ids {
        let folder = std::env::current_dir().map_err(os_error)?;
        let path = identity::canonical(&chain, folder.as_os_str().as_encoded_bytes()).map_err(|e| e.text())?;
        let at = resolver.resolve(&chain).map_err(|e| e.text())?;
        taken(resolver.driver(), o)?;
        println!("locator {} {path}", identity::locator(&path));
        let range = resolver.data(&at);
        if let Ok(range) = range {
            let d = resolver.digest(range).ok_or("the bytes are not all there, so the data has no id")?;
            let hex: String = d.iter().map(|b| format!("{b:02x}")).collect();
            println!("data {} sha256:{hex} {}", identity::data_id(&d), range.length);
        }
        unchecked(&resolver);
        if let Place::Node(n) = at.place {
            if let Ok(Some(id)) = driver.store.node_id(n) {
                println!("node {id}");
            }
        }
        print_stats(o);
        return Ok(ExitCode::SUCCESS);
    }
    let node = resolver.node(&chain).map_err(|e| e.text())?;
    unchecked(&resolver);
    if o.fields {
        driver.policy_mut().depth = Some(0);
        if let Some((owner, _)) = driver.owner(node) {
            driver.load(owner).map_err(|e| format!("load failed: {e:?}"))?;
        }
        print_stats(o);
        taken(&driver, o)?;
        let found = driver.fields(node).map_err(|e| format!("no fields: {}", e.name()))?;
        let mut out = std::io::stdout().lock();
        for f in &found {
            let path = f.path.as_ref().map_or(Value::Null, |p| {
                Value::List(p.iter().map(|s| match s {
                    PathOwned::Key(k) => Value::Text(k.as_str()),
                    PathOwned::Item(i) => Value::Int((*i).into()),
                }).collect())
            });
            writeln!(out, "{} {} {} {}", f.span.offset, f.span.length, pparse_cbor::diag::print(&Value::Text(&f.name)), pparse_cbor::diag::print(&path)).map_err(written)?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    driver.policy_mut().depth = o.depth;
    let state = driver.load_all(node).map_err(|e| format!("load failed: {e:?}"))?;
    if state == RunState::Waiting {
        eprintln!("pparse: the parse is waiting for more of the source");
    }
    print_stats(o);
    taken(&driver, o)?;
    show(o, &driver.store, node)?;
    // A node that a parser made while it built another one has no run of its own.
    let part = matches!(driver.store.thunk(node), Ok(None));
    Ok(match state {
        RunState::Done => ExitCode::SUCCESS,
        _ if part => ExitCode::SUCCESS,
        RunState::Failed => ExitCode::from(1),
        _ => ExitCode::from(3),
    })
}

/// Open the chosen parser over the file and load it; returns (root, final state) and the store.
fn drive<P: Plugins>(
    mut driver: Driver<P, SourceSet, ScanPolicy>,
    chosen: &pparse_core::Match,
    span: Extent,
    reg: &Registry,
    o: &Options,
) -> Result<((pparse_core::NodeRef, RunState), Store), String> {
    give(&mut driver, o)?;
    let data = reg.profile(&chosen.name).and_then(|p| p.data());
    let mut bundle_file = |_: &str| data.clone();
    // The command line asks for the tree: load it, to the depth given or all of it.
    let depth = o.depth;
    // Of a finding, only the root of its format.
    #[cfg(feature = "hunt")]
    let depth = depth.or(o.hunt.on.then_some(2));
    driver.policy_mut().depth = depth;
    let (root, state) = reg.scanner().open(&mut driver, chosen, span, &mut bundle_file).map_err(|e| format!("cannot open {}: {e:?}", chosen.name))?;
    let state = if state == RunState::Idle {
        driver.policy_mut().depth = depth;
        driver.load_all(root).map_err(|e| format!("load failed: {e:?}"))?
    } else {
        state
    };
    let depth = driver.policy_mut().depth;
    let state = end(&mut driver, root, state, depth);
    if !driver.stopped() {
        taken(&driver, o)?;
    }
    Ok(((root, state), driver.store))
}

fn print_tree(out: &mut impl Write, store: &Store, root: pparse_core::NodeRef) {
    let _ = store.walk(root, |n, depth| {
        if let Ok(v) = store.node(n) {
            let span = v.span.map(|s| format!(" @{}:{}+{}", s.source, s.offset, s.length)).unwrap_or_default();
            let flags = format!("{}{}", if v.failed { " [failed]" } else { "" }, if v.truncated { " [truncated]" } else { "" });
            let value = match v.value {
                Value::Null => String::new(),
                other => format!(" = {}", pparse_cbor::diag::print(&other)),
            };
            let _ = writeln!(out, "{}{}{span}{value}{flags}", "  ".repeat(depth), v.kind);
            for (_, e) in store.errors(n).unwrap_or_default() {
                let _ = writeln!(out, "{}  ! {}: {}", "  ".repeat(depth), e.code, e.message);
            }
        }
        true
    });
}

fn replay(o: Options) -> Result<ExitCode, String> {
    let [file] = &o.positional[..] else { return Err(format!("replay takes one RECORDING\n{USAGE}")) };
    let file = PathBuf::from(file);
    let id = match &o.plugin {
        Some(id) => id.clone(),
        None => file.file_stem().and_then(|s| s.to_str()).map(str::to_string).ok_or("name the plugin with --plugin ID")?,
    };
    let reg = discover(&o)?;
    let (mut set, failed) = reg.plugin_set();
    if let Some((_, why)) = failed.iter().find(|(i, _)| *i == id) {
        return Err(format!("plugin {id} unavailable: {why}"));
    }
    if set.version(&id).is_none() {
        return Err(format!("no plugin {id} found"));
    }
    let report = record::replay(&file, &id, &mut set)?;
    println!("{} step(s) in {} context(s) replayed against {id}", report.steps, report.contexts);
    for p in &report.problems {
        println!("{p}");
    }
    Ok(if report.problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(1) })
}

/// `pparse xml FILE`: a binary dump becomes XML (at `--fidelity`, default resume); an XML document becomes
/// the binary dump (resume fidelity only).
fn xml_command(o: Options) -> Result<ExitCode, String> {
    let [file] = &o.positional[..] else { return Err(format!("xml takes one FILE\n{USAGE}")) };
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let out = std::io::stdout();
    let mut out = out.lock();
    if bytes.first().is_some_and(|b| *b == b'<') {
        let dump = pparse_xml::read_dump(&bytes[..]).map_err(|e| e.to_string())?;
        out.write_all(&dump).map_err(written)?;
    } else {
        let fid = pparse_xml::Fidelity::from_name(o.fidelity.as_deref().unwrap_or("resume")).unwrap_or(pparse_xml::Fidelity::Resume);
        let mut buf = std::io::BufWriter::new(&mut out);
        pparse_xml::write_dump_bytes(&bytes, fid, &mut buf).map_err(xml_written)?;
        buf.flush().map_err(written)?;
    }
    Ok(ExitCode::SUCCESS)
}
