//! `pparse scan DIR`: every file under a directory identified and loaded, each in a store of its own that is dropped after its line
//! is printed, so memory is bounded by one file's tree per job, not by the directory. With `--memory-cap N` a file is parsed one level
//! deeper at a time, each time afresh, and the deepest level whose store holds at most N bytes (`Store::footprint`) is kept; the file
//! is reported `capped` at that depth. Each level is a new parse: the price of a cap that holds.
//! `--jobs N` scans N files at once, each job with its own plugins. (A host that keeps one store can stay under a cap with
//! `Driver::unload` and `Store::compact`.)

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use pparse_core::{Driver, EndState, Extent, PluginProber, RunState, Sample, ScanPolicy, Store};
use pparse_platform::SourceSet;

use super::{Options, config, discover, os_error};

/// How deep a capped load goes at most.
const MAX_DEPTH: usize = 64;

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let t = e.file_type()?;
        if t.is_dir() {
            walk(&e.path(), out)?;
        } else if t.is_file() {
            out.push(e.path());
        }
    }
    Ok(())
}

struct Line {
    text: String,
    footprint: u64,
}

pub fn scan(o: Options) -> Result<ExitCode, String> {
    let [dir] = &o.positional[..] else { return Err(format!("scan takes one DIR; {}", super::help::hint(Some("scan")))) };
    let dir = PathBuf::from(dir);
    let mut files = Vec::new();
    walk(&dir, &mut files).map_err(|e| format!("{}: {}", dir.display(), os_error(e)))?;
    let jobs = o.jobs.unwrap_or(1).clamp(1, 64).min(files.len().max(1));
    let next = AtomicUsize::new(0);
    let lines: Mutex<Vec<Option<Line>>> = Mutex::new((0..files.len()).map(|_| None).collect());
    let failed: Mutex<Option<String>> = Mutex::new(None);
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                if let Err(e) = job(&o, &dir, &files, &next, &lines) {
                    failed.lock().unwrap().get_or_insert(e);
                }
            });
        }
    });
    if let Some(e) = failed.into_inner().unwrap() {
        return Err(e);
    }
    let lines = lines.into_inner().unwrap();
    let (mut peak, mut over) = (0, 0);
    for l in lines.iter().flatten() {
        println!("{}", l.text);
        if o.memory_cap.is_some_and(|c| l.footprint > c) {
            over += 1;
        } else {
            peak = peak.max(l.footprint);
        }
    }
    let rss = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmHWM:")).and_then(|l| l.split_whitespace().nth(1).and_then(|n| n.parse::<u64>().ok())))
        .unwrap_or(0);
    let cap = o.memory_cap.map_or_else(|| String::from("none"), |c| c.to_string());
    // peak_footprint: the largest store kept within the cap; over_cap: files whose root alone holds more.
    println!("files={} jobs={jobs} memory_cap={cap} peak_footprint={peak} over_cap={over} peak_rss_kib={rss}", files.len());
    Ok(ExitCode::SUCCESS)
}

fn job(o: &Options, dir: &Path, files: &[PathBuf], next: &AtomicUsize, lines: &Mutex<Vec<Option<Line>>>) -> Result<(), String> {
    let reg = discover(o)?;
    let scanner = reg.scanner();
    let (mut set, _) = reg.plugin_set();
    loop {
        let i = next.fetch_add(1, Ordering::Relaxed);
        let Some(file) = files.get(i) else { return Ok(()) };
        let name = file.strip_prefix(dir).unwrap_or(file).display().to_string();
        let (line, back) = one(o, &reg, &scanner, set, file, &name);
        set = back;
        lines.lock().unwrap()[i] = Some(line);
    }
}

struct Loaded {
    store: Store,
    text: String,
}

/// The file parsed afresh, in a store of its own, to `depth` (`None`: all of it).
fn load<P: pparse_core::Plugins>(o: &Options, reg: &pparse_platform::Registry, scanner: &pparse_core::Scanner, set: P, file: &Path, chosen: &pparse_core::Match, depth: Option<usize>) -> (Loaded, P) {
    let mut store = Store::new();
    let mut sources = SourceSet::new();
    let span = match sources.add_file(&mut store, file) {
        Ok(src) => Extent { source: src, offset: 0, length: length(&store, src) },
        Err(e) => return (Loaded { store, text: format!("unreadable: {}", os_error(e)) }, set),
    };
    let mut driver = Driver::new(store, set, sources, ScanPolicy::default(), config(o));
    let data = reg.profile(&chosen.name).and_then(|p| p.data());
    let mut bundle_file = |_: &str| data.clone();
    driver.policy_mut().depth = depth;
    let text = match scanner.open(&mut driver, chosen, span, &mut bundle_file) {
        Ok((root, RunState::Idle)) => {
            driver.policy_mut().depth = depth;
            state(driver.load_all(root))
        }
        Ok((_, s)) => state(Ok(s)),
        Err(e) => format!("cannot open: {e:?}"),
    };
    let (store, set, _) = driver.into_parts();
    (Loaded { store, text }, set)
}

/// Whether a thunk is left unloaded anywhere in the store: below it there is more to read.
fn unloaded(store: &Store) -> bool {
    let mut any = false;
    for root in store.roots() {
        let _ = store.walk(root, |n, _| {
            if store.thunk(n).ok().flatten().is_some() && store.node(n).is_ok_and(|v| !v.loaded) {
                any = true;
            }
            !any
        });
    }
    any
}

fn length(store: &Store, src: u64) -> u64 {
    match store.source(src).map(|s| s.end) {
        Ok(EndState::Final(n) | EndState::Pending(n)) => n,
        _ => 0,
    }
}

/// One file: identified, then loaded whole, or with a cap a level deeper at a time while the store holds less than the cap. A level that
/// goes over the cap is not kept: the store of the level before is what is reported.
fn one<P: pparse_core::Plugins>(o: &Options, reg: &pparse_platform::Registry, scanner: &pparse_core::Scanner, mut set: P, file: &Path, name: &str) -> (Line, P) {
    let report = |state: &str, parser: &str, nodes: usize, footprint: u64, depth: &str| Line { text: format!("{name}\t{parser}\t{state}\t{nodes}\t{footprint}\t{depth}"), footprint };
    let chosen = {
        let mut store = Store::new();
        let mut sources = SourceSet::new();
        let src = match sources.add_file(&mut store, file) {
            Ok(s) => s,
            Err(e) => return (report(&format!("unreadable: {}", os_error(e)), "-", 0, 0, "-"), set),
        };
        let span = Extent { source: src, offset: 0, length: length(&store, src) };
        let want = (scanner.sample_len().max(16).min(1 << 16) as u64).min(span.length);
        let head = pparse_core::Sources::read_up_to(&mut sources, Extent { source: src, offset: 0, length: want });
        let base = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let mut bundle_file = |e: &pparse_core::Entry| reg.profile(&e.name)?.data();
        let mut prober = PluginProber { plugins: &mut set, sources: &mut sources, span, bundle_file: &mut bundle_file };
        let mut winners = scanner.identify(&Sample { name: base, head: &head }, &mut prober);
        match winners.len() {
            0 => return (report("unidentified", "-", 0, 0, "-"), set),
            1 => winners.remove(0),
            _ => return (report("ambiguous", &winners.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(","), 0, 0, "-"), set),
        }
    };
    let Some(cap) = o.memory_cap else {
        let (l, set) = load(o, reg, scanner, set, file, &chosen, o.depth);
        let reached = o.depth.map_or_else(|| String::from("all"), |d| d.to_string());
        return (report(&l.text, &chosen.name, l.store.node_count(), l.store.footprint(), &reached), set);
    };
    let limit = o.depth.unwrap_or(MAX_DEPTH).min(MAX_DEPTH);
    let (mut kept, mut set) = load(o, reg, scanner, set, file, &chosen, Some(0));
    if kept.store.footprint() > cap {
        return (report("over the cap at its root", &chosen.name, kept.store.node_count(), kept.store.footprint(), "0"), set);
    }
    if !unloaded(&kept.store) {
        return (report(&kept.text, &chosen.name, kept.store.node_count(), kept.store.footprint(), "all"), set);
    }
    let mut reached = String::from("0");
    for d in 1..=limit {
        let (next, back) = load(o, reg, scanner, set, file, &chosen, Some(d));
        set = back;
        if next.store.footprint() > cap {
            kept.text = String::from("capped");
            break;
        }
        let whole = !unloaded(&next.store);
        kept = next;
        reached = d.to_string();
        if whole {
            reached = String::from("all");
            break;
        }
    }
    (report(&kept.text, &chosen.name, kept.store.node_count(), kept.store.footprint(), &reached), set)
}

fn state(r: Result<RunState, pparse_core::DriverError>) -> String {
    match r {
        Ok(RunState::Done) => "done".into(),
        Ok(RunState::Failed) => "failed".into(),
        Ok(RunState::Waiting) => "waiting".into(),
        Ok(other) => format!("{other:?}").to_lowercase(),
        Err(e) => format!("load failed: {e:?}"),
    }
}
