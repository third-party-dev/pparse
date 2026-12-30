//! The truncation suite (plan section 12) on the Rust host: every parser runs on every prefix of every
//! fixture (a sample plus every structure boundary for big ones) and the results must be
//!
//! * free of panics and hangs (the run returns);
//! * prefix stable: each finished node of the tree of a prefix is in the tree of the whole file at the
//!   same place, with the same kind, span and value; nodes that were cut (failed, truncated, with an
//!   error) only need the same kind and a child list that is a prefix of the whole file's;
//! * positioned exactly: no span in the file's own source reaches past the prefix, a finished root
//!   uses no more bytes than it was given, and from the size the whole tree used on, the tree is
//!   the whole file's;
//! * monotone: a longer prefix never has less than a shorter one (the shorter tree is a prefix of the
//!   longer).
//!
//! A package says in a `Suite` what its plugins and fixtures are, in a test of its own (`tests/truncation.rs`), and calls `every_prefix`
//! and `empty`. `PPARSE_TRUNC_ONLY=tflite` runs only the cases whose parser or fixture contains the text.

use pparse_core::{Config, Driver, Extent, NodeRef, RunState, ScanPolicy, Store};
use pparse_platform::{Discovery, SourceSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// (parser, fixture, up to this many bytes every prefix is run; bigger files get a sample and the
/// boundaries), plus the boundaries to try: multiples of this many bytes (0 = none) and a byte either side.
pub type Case = (&'static str, &'static str, usize, usize);

pub struct Suite {
    pub cases: &'static [Case],
    /// Cargo workspaces, and the plugins of each that are built and put together for the suite.
    pub plugins: &'static [(&'static str, &'static [&'static str])],
    pub fixtures: &'static str,
    /// The schema bundles: profiles of the flatbuffers and the protobuf plugin.
    pub bundles: &'static str,
    /// `env!("CARGO_TARGET_TMPDIR")` of the test.
    pub tmp: &'static str,
    /// Which parsers are profiles of the flatbuffers plugin, and which of the protobuf plugin.
    pub tables: &'static [&'static str],
    pub messages: &'static [&'static str],
    /// Other parsers that find their parts by offsets: that a file is cut shows only in the parts.
    pub random_access: &'static [&'static str],
    /// The zeros that fill a file up belong to it, but it is whole without them.
    pub padded: &'static [&'static str],
    /// Files of nothing are whole ones for these.
    pub may_be_empty: &'static [&'static str],
    /// Can JSON be the end of this file, so that white space may follow?
    pub ends_in_json: fn(parser: &str, data: &[u8]) -> bool,
}

/// A fixture by its plain name. If it is committed encoded ([`pparse_sdk::trial::plain`]), it is decoded in memory only.
pub fn fixture(folder: impl AsRef<Path>, name: &str) -> Vec<u8> {
    let path = folder.as_ref().join(name);
    if let Ok(data) = std::fs::read(&path) {
        return data;
    }
    let start = format!("{}.", path.file_name().unwrap().to_str().unwrap());
    let mut found = std::fs::read_dir(path.parent().unwrap()).unwrap().map(|e| e.unwrap()).filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(&start) && n.ends_with(".xor")));
    let one = found.next().unwrap_or_else(|| panic!("no fixture {}", path.display()));
    assert!(found.next().is_none(), "{} is there more than once", path.display());
    let (plain, data) = pparse_sdk::trial::plain(one.file_name().to_str().unwrap(), std::fs::read(one.path()).unwrap());
    assert_eq!(plain, path.file_name().unwrap().to_str().unwrap());
    data
}

/// A directory with every plugin of the suite as a native library, and the bundles.
fn plugin_dir(suite: &Suite) -> &'static PathBuf {
    static CELL: OnceLock<PathBuf> = OnceLock::new();
    CELL.get_or_init(|| {
        // A directory of its own: another run may have the libraries in another one loaded.
        let tmp = PathBuf::from(suite.tmp);
        for e in std::fs::read_dir(&tmp).into_iter().flatten().flatten() {
            let old = || Some(e.metadata().ok()?.modified().ok()?.elapsed().ok()?.as_secs() > 24 * 3600);
            if e.file_name().to_string_lossy().starts_with("trunc-plugins") && old() == Some(true) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
        let start = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let d = tmp.join(format!("trunc-plugins-{}-{start}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for (workspace, plugins) in suite.plugins {
            let mut c = Command::new(std::env::var("CARGO").unwrap_or("cargo".into()));
            c.args(["build", "--offline"]).current_dir(workspace);
            for p in *plugins {
                c.args(["-p", &format!("pparse-plugin-{p}")]);
            }
            assert!(c.status().unwrap().success());
            for p in *plugins {
                // A link takes no space, and keeps this build when cargo puts another one in its place.
                let (from, to) = (PathBuf::from(workspace).join(format!("target/debug/libpparse_plugin_{p}.so")), d.join(format!("{p}.so")));
                std::fs::hard_link(&from, &to).or_else(|_| std::fs::copy(&from, &to).map(drop)).unwrap();
            }
        }
        for e in std::fs::read_dir(suite.bundles).unwrap() {
            let e = e.unwrap();
            std::fs::copy(e.path(), d.join(e.file_name())).unwrap();
        }
        d
    })
}

/// One node of a tree, flattened for comparison.
#[derive(Debug, Clone)]
struct N {
    kind: String,
    span: Option<Extent>,
    value: Vec<u8>,
    /// The items of a `vector`, each encoded: the numbers of a repeated field.
    items: Option<Vec<Vec<u8>>>,
    /// Failed, truncated or with an error: the node was cut.
    cut: bool,
    loaded: bool,
    children: Vec<N>,
}

fn tree(store: &Store, n: NodeRef) -> N {
    let v = store.node(n).unwrap();
    let mut value = Vec::new();
    pparse_cbor::encode_value(&mut value, &v.value);
    let errors = store.errors(n).map(|e| e.len()).unwrap_or(0);
    let items = match (&*v.kind, &v.value) {
        ("vector", pparse_cbor::Value::List(l)) => Some(
            l.iter()
                .map(|x| {
                    let mut b = Vec::new();
                    pparse_cbor::encode_value(&mut b, x);
                    b
                })
                .collect(),
        ),
        _ => None,
    };
    N {
        kind: v.kind.to_string(),
        span: v.span,
        value,
        items,
        cut: v.failed || v.truncated || errors > 0,
        loaded: v.loaded,
        children: store.children(n).unwrap().map(|c| tree(store, c)).collect(),
    }
}

struct Parsed {
    root: N,
    state: RunState,
    /// Length of the final end of each source.
    sources: Vec<(u64, u64)>,
}

/// The plugin directory is scanned once per test thread: a scan hashes and probes every plugin
/// (about 1.5 s), which is not work to repeat for every cut of every fixture.
fn registry(suite: &'static Suite) -> &'static pparse_platform::Registry {
    thread_local! {
        static REG: std::cell::OnceCell<&'static pparse_platform::Registry> = const { std::cell::OnceCell::new() };
    }
    REG.with(|r| {
        *r.get_or_init(|| {
            let mut disc = Discovery::new();
            disc.add_directory(plugin_dir(suite));
            Box::leak(Box::new(disc.scan()))
        })
    })
}

fn parse(suite: &'static Suite, parser: &str, data: &[u8]) -> Parsed {
    let reg = registry(suite);
    let scanner = reg.scanner();
    let chosen = scanner.match_for(parser).unwrap_or_else(|| panic!("no parser {parser}"));
    let (set, failed) = reg.plugin_set();
    assert!(failed.is_empty(), "{failed:?}");
    let mut store = Store::new();
    let mut sources = SourceSet::new();
    let src = sources.add_bytes(&mut store, "file:///truncation", data.to_vec()).unwrap();
    let mut driver = Driver::new(store, set, sources, ScanPolicy::default(), Config::default());
    let span = Extent { source: src, offset: 0, length: data.len() as u64 };
    let data = reg.profile(&chosen.name).and_then(|p| p.data());
    let mut bundle_file = |_: &str| data.clone();
    let (root, state) = scanner.open(&mut driver, &chosen, span, &mut bundle_file).expect("open");
    let state = if state == RunState::Idle { driver.load_all(root).expect("load") } else { state };
    let store = driver.store;
    let ends = store
        .sources()
        .map(|s| (s.id, match s.end {
            pparse_core::EndState::Final(n) | pparse_core::EndState::Pending(n) => n,
            pparse_core::EndState::Unknown => 0,
        }))
        .collect();
    Parsed { root: tree(&store, root), state, sources: ends }
}

/// Is `p` (a tree of a prefix) a prefix of `f` (the whole file's)? `Err` says where not.
/// A `vector` of `p` whose numbers are the first of those of the same vector in `f` is taken as that one.
fn fewer_numbers(p: &mut N, f: &N) {
    if let (Some(a), Some(b)) = (&p.items, &f.items) {
        if p.kind == f.kind && a.len() <= b.len() && b.starts_with(a) {
            p.value = f.value.clone();
            p.items = f.items.clone();
        }
    }
    for (a, b) in p.children.iter_mut().zip(&f.children) {
        fewer_numbers(a, b);
    }
}

/// `nested`: the root of a document in another one.
fn is_prefix(p: &N, f: &N, path: &str, nested: bool) -> Result<(), String> {
    // What an HDF5 object is, is not known before its header is there.
    if p.loaded && f.loaded && p.kind != f.kind && !(p.cut && p.kind == "unread") {
        return Err(format!("{path}: kind {} vs {}", p.kind, f.kind));
    }
    if !p.loaded && f.loaded {
        // A thunk that has not loaded yet: only the span has to agree.
        if p.span != f.span && !p.cut {
            return Err(format!("{path}: unloaded node span {:?} vs {:?}", p.span, f.span));
        }
        return Ok(());
    }
    if !p.cut {
        // The root of a document owns what fills it up behind its value: whitespace, or the zeros of a TAR's
        // last record. A prefix cut before it cannot have seen that: the span may only grow, at the same offset.
        let grows = (path == "root" || nested) && matches!((p.span, f.span), (Some(a), Some(b)) if a.offset == b.offset && a.length <= b.length);
        // Sources have numbers in the order in which they were made, and a cut file can lack one of the first.
        let shifts = matches!((p.span, f.span), (Some(a), Some(b)) if a.source > 1 && b.source > 1 && (a.offset, a.length) == (b.offset, b.length));
        if p.span != f.span && !grows && !shifts {
            return Err(format!("{path}: span {:?} vs {:?}", p.span, f.span));
        }
        // A root that ends cleanly between two children holds aggregates (a member count) that the
        // whole file has more of.
        let aggregate = path == "root" && p.children.len() < f.children.len();
        // A name in a cpio archive whose bytes come later, with another name of the file.
        let says = |n: &N, word: &str| n.value.windows(word.len()).any(|w| w == word.as_bytes());
        let waits = p.kind == "entry" && f.kind == "entry" && p.value != f.value && says(f, "hardlink") && !says(p, "hardlink") && says(p, "nlink");
        if p.value != f.value && !aggregate && !waits {
            return Err(format!("{path}: value differs"));
        }
    }
    if p.children.len() > f.children.len() {
        return Err(format!("{path}: {} children vs {}", p.children.len(), f.children.len()));
    }
    for (i, (a, b)) in p.children.iter().zip(&f.children).enumerate() {
        is_prefix(a, b, &format!("{path}/{i}"), a.kind == "node")?;
    }
    Ok(())
}

/// Which source of the whole file is which one of the prefix: the numbers differ if the cut file lacks one of the first, so the nodes that are in them tell.
fn same_sources(p: &N, f: &N, out: &mut Vec<(u64, u64)>) {
    if let (Some(a), Some(b)) = (p.span, f.span) {
        if !out.iter().any(|(id, _)| *id == a.source) {
            out.push((a.source, b.source));
        }
    }
    for (a, b) in p.children.iter().zip(&f.children) {
        same_sources(a, b, out);
    }
}

fn max_end(n: &N, source: u64) -> u64 {
    let own = n.span.filter(|s| s.source == source).map(|s| s.offset + s.length).unwrap_or(0);
    n.children.iter().map(|c| max_end(c, source)).fold(own, u64::max)
}

fn nodes(n: &N) -> usize {
    1 + n.children.iter().map(nodes).sum::<usize>()
}

/// A random access format cannot know it is whole from its root: it is whole when no node is cut.
fn any_cut(n: &N) -> bool {
    n.cut || n.children.iter().any(any_cut)
}

fn spans_inside(n: &N, source: u64, limit: u64, path: &str) -> Result<(), String> {
    // A tensor's span is its declared extent in the data region, which a cut file may not hold yet
    // (the root carries the truncation error); the parse never reads it.
    if let Some(s) = n.span.filter(|_| n.kind != "tensor" && n.kind != "chunk") {
        if s.source == source && s.offset + s.length > limit {
            return Err(format!("{path}: span {}+{} reaches past {limit}", s.offset, s.length));
        }
    }
    for (i, c) in n.children.iter().enumerate() {
        spans_inside(c, source, limit, &format!("{path}/{i}"))?;
    }
    Ok(())
}

const PAGE: usize = 4096;

/// The prefixes a case runs (the same in test_truncation.py): every one up to `every` bytes. Beyond that about 400
/// spread over the file, each page boundary (4096 bytes, where hosts read in blocks) and a byte either side of it, and
/// the boundaries of the case's own structures (multiples of `step`) with a byte either side.
fn cuts(len: usize, every: usize, step: usize) -> Vec<usize> {
    let mut v: Vec<usize> = if len <= every { (0..=len).collect() } else { (0..=len).step_by((len / 400).max(1)).collect() };
    if len > every {
        let mut k = PAGE;
        while k <= len {
            v.extend([k - 1, k, (k + 1).min(len)]);
            k += PAGE;
        }
    }
    if step > 0 {
        let mut k = 0;
        while k <= len {
            v.extend([k.saturating_sub(1), k, (k + 1).min(len)]);
            k += step;
        }
    }
    v.push(len);
    v.sort();
    v.dedup();
    v
}

/// Some of the prefixes of one fixture, in order.
fn check(suite: &'static Suite, parser: &str, fixture: &str, data: &[u8], whole: &Parsed, cuts: &[usize]) {
    let mut used = whole.root.span.map(|s| s.length as usize).unwrap_or(data.len());
    if parser == "tar" {
        // The end-of-archive blocks are optional: the archive is whole after its last entry's padding.
        used = whole.root.children.last().and_then(|c| c.span).map(|s| (s.offset + s.length).div_ceil(512) as usize * 512).unwrap_or(used);
    }
    if parser == "cpio" && !data.windows(2).any(|w| w == b"\x1f\x8b") {
        // So are the zeros behind the last header.
        used = data.windows(11).rposition(|w| w == b"TRAILER!!!\0").map_or(used, |at| at + 11);
    }
    // Profiles of the flatbuffers plugin.
    let tables = suite.tables.contains(&parser);
    if tables || suite.padded.contains(&parser) {
        // Alignment padding may follow the last thing the tree names.
        used = whole.root.children.iter().map(|c| max_end(c, 1)).max().unwrap_or(0) as usize;
    }
    if (suite.ends_in_json)(parser, data) {
        // Trailing whitespace belongs to the root's span but is not part of the value.
        while used > 0 && data[used - 1].is_ascii_whitespace() {
            used -= 1;
        }
    }
    // Profiles of the protobuf plugin.
    let messages = suite.messages.contains(&parser);
    let mut last: Option<(usize, N)> = None;
    for &cut in cuts {
        let mut p = parse(suite, parser, &data[..cut]);
        let ctx = format!("{parser} {fixture} prefix {cut}/{}", data.len());
        spans_inside(&p.root, 1, cut as u64, "root").unwrap_or_else(|e| panic!("{ctx}: {e}"));
        if messages {
            // A message may end after any of its fields: its span is what there is.
            for (a, b) in p.root.children.iter_mut().zip(&whole.root.children) {
                if a.span.is_some_and(|s| s.offset == 0 && s.length == cut as u64) {
                    a.span = b.span;
                }
            }
            // And after any of the numbers of a repeated field that are stored one by one: their vector may have
            // fewer of them (yannt-zhem).
            fewer_numbers(&mut p.root, &whole.root);
        }
        for (a, b) in p.root.children.iter_mut().zip(&whole.root.children) {
            // It goes to the end of the file, wherever that is.
            if a.kind == "trailing" && b.kind == "trailing" && !a.cut {
                (a.span, a.cut) = (b.span, a.children.is_empty());
            }
        }
        is_prefix(&p.root, &whole.root, "root", false).unwrap_or_else(|e| panic!("{ctx}: not a prefix of the whole tree: {e}"));
        // A source of the chain is never longer than the whole file's version of it.
        let mut same = vec![(1, 1)];
        same_sources(&p.root, &whole.root, &mut same);
        for (id, len) in &p.sources {
            let there = same.iter().find(|(a, _)| a == id).and_then(|(_, b)| whole.sources.iter().find(|(i, _)| i == b));
            if let Some((_, whole_len)) = there {
                assert!(len <= whole_len, "{ctx}: source {id} is longer than in the whole parse");
            }
        }
        if cut < used {
            let cut_root = p.root.cut || p.state != RunState::Done || ((tables || parser == "cpio" || suite.random_access.contains(&parser) || messages) && any_cut(&p.root));
            // A message can end after any of its fields.
            // And what is behind an archive has an end of its own.
            let behind = parser == "cpio" && p.root.children.last().is_some_and(|c| c.kind == "trailing");
            let between = (messages || behind) && nodes(&p.root) < nodes(&whole.root);
            let clean_boundary = !p.root.cut && p.root.span.is_some_and(|s| s.length as usize <= cut) && p.root.children.len() < whole.root.children.len();
            assert!(cut_root || clean_boundary || between, "{ctx}: the root looks complete: state {:?}", p.state);
        } else {
            assert_eq!(p.root.value, whole.root.value, "{ctx}: from {used} bytes on the tree is the whole file's");
            assert_eq!(p.root.children.len(), whole.root.children.len(), "{ctx}");
        }
        if let Some((c0, prev)) = &last {
            is_prefix(prev, &p.root, "root", false).unwrap_or_else(|e| panic!("{ctx}: the tree of prefix {c0} is not a prefix of this one: {e}"));
        }
        last = Some((cut, p.root));
    }
}

/// On all cores: each takes the next part of a fixture. Two parts share a prefix, so that each prefix is compared with the one before it.
pub fn every_prefix(suite: &'static Suite) {
    let only = std::env::var("PPARSE_TRUNC_ONLY").ok();
    let cases: Vec<_> = suite
        .cases
        .iter()
        .filter(|(p, f, ..)| only.as_ref().is_none_or(|o| p.contains(o.as_str()) || f.contains(o.as_str())))
        .map(|(parser, fixture, every, step)| {
            let data = self::fixture(suite.fixtures, fixture);
            let (whole, cuts) = (parse(suite, parser, &data), cuts(data.len(), *every, *step));
            (*parser, *fixture, data, whole, cuts)
        })
        .collect();
    const PART: usize = 24;
    let parts: Vec<_> = cases.iter().flat_map(|c| (0..c.4.len()).step_by(PART).map(move |i| (c, &c.4[i.saturating_sub(1)..(i + PART).min(c.4.len())]))).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::env::var("PPARSE_TRUNC_THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2)));
    std::thread::scope(|s| {
        for _ in 0..threads {
            let run = || {
                while let Some(((parser, fixture, data, whole, _), cuts)) = parts.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    check(suite, parser, fixture, data, whole, cuts);
                }
            };
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, run).unwrap();
        }
    });
}

/// The empty prefix parses to something, never a panic.
pub fn empty(suite: &'static Suite) {
    for (parser, fixture, _, _) in suite.cases {
        if suite.may_be_empty.contains(parser) {
            continue;
        }
        let data = self::fixture(suite.fixtures, fixture);
        let p = parse(suite, parser, &data[..0]);
        assert!(p.root.cut || p.state != RunState::Done, "{parser}: an empty file cannot be a complete {fixture}");
    }
}

#[cfg(test)]
mod tests {
    use pparse_sdk::trial::plain;

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    /// The same cases as in python/tests/test_xor_fixtures.py.
    #[test]
    fn encoded_fixtures() {
        for (name, data, want, clear) in [
            ("a.dll.01ab23cd.xor", "4cf1b3cd0003", "a.dll", "4d5a900001a8"),
            ("a.dll.fe.xor", "b3a46efeff56", "a.dll", "4d5a900001a8"),
            ("b.0102030405.xor", "010203040501", "b", "000000000000"),
            ("c.00ff.xor", "00ff00", "c", "000000"),
            ("d.xor.0a.xor", "", "d.xor", ""),
            ("a.dll", "4d5a", "a.dll", "4d5a"),
        ] {
            assert_eq!(plain(name, bytes(data)), (want.to_string(), bytes(clear)), "{name}");
        }
        for name in ["a.dll.xor", "a.dll.00.xor", "a.dll.0000.xor", "a.dll.abc.xor", "a.dll.AB.xor", "ab.xor"] {
            assert!(std::panic::catch_unwind(|| plain(name, vec![0])).is_err(), "{name}");
        }
    }
}
