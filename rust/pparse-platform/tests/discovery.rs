//! Directory discovery: finds native, RPC and bundle files, caches manifests by file hash, notices
//! added and changed files, and reports what it could not use.

use pparse_cbor::Limits;
use pparse_core::Plugins;
use pparse_digest::sha256;
use pparse_msg::{BundleFile, BundleFormat, BundleProfile, Identification, LoadPolicy, Rank, SchemaBundle};
use pparse_platform::{Discovery, ProfileSource, Registry};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Once;

fn rust_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn fresh_dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("discovery-{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn conformance_so() -> PathBuf {
    static BUILD: Once = Once::new();
    BUILD.call_once(|| {
        let ok = Command::new(env!("CARGO"))
            .args(["build", "--offline", "-p", "pparse-plugin-conformance"])
            .current_dir(rust_dir())
            .status()
            .unwrap()
            .success();
        assert!(ok);
    });
    rust_dir().join("target/debug/libpparse_plugin_conformance.so")
}

fn minimal_so() -> PathBuf {
    static BUILD: Once = Once::new();
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("discovery-libminimal_c.so");
    let dest = out.clone();
    BUILD.call_once(move || {
        let ok = Command::new("cc")
            .args(["-O2", "-std=c11", "-shared", "-fPIC", "-fvisibility=hidden", "-I"])
            .arg(rust_dir().join("../c/include"))
            .arg("-o")
            .arg(&dest)
            .arg(rust_dir().join("../c/examples/minimal/minimal.c"))
            .status()
            .unwrap()
            .success();
        assert!(ok);
    });
    out
}

fn python_path() -> String {
    rust_dir().join("../python").canonicalize().unwrap().to_string_lossy().into_owned()
}

fn echo_descriptor(extra: &str) -> String {
    format!("# the echo example\nexec python3\narg -m\narg thirdparty.pparse.examples.echo\nenv PYTHONPATH={}\n{extra}", python_path())
}

/// An RPC plugin "profiled": the echo plugin with one manifest profile carrying a fixed state.
fn profiled_descriptor(dir: &Path) -> String {
    let script = dir.join("profiled.py");
    std::fs::write(
        &script,
        r#"import dataclasses
from thirdparty.pparse import msg, sdk
from thirdparty.pparse.examples.echo import Echo


class Profiled(Echo):
    def manifest(self):
        m = super().manifest()
        ident = msg.Identification(extensions=[".prof"], magic=[], rank="extension", supersedes=[], load_policy=msg.Identify(), claims=[], container=None)
        return dataclasses.replace(m, id="profiled", version="2.0.0", profiles=[msg.Profile("prof_a", "hello", None, ident)])


raise SystemExit(sdk.serve(Profiled()))
"#,
    )
    .unwrap();
    format!("exec python3\narg {}\nenv PYTHONPATH={}\n", script.display(), python_path())
}

/// Replace a file the way a package manager does: write beside it, then rename over it. Writing
/// into a library that a process has mapped can crash that process.
fn replace_file(from: &Path, to: &Path) {
    let tmp = to.with_extension("new");
    std::fs::copy(from, &tmp).unwrap();
    std::fs::rename(&tmp, to).unwrap();
}

fn ids(reg: &Registry) -> Vec<String> {
    reg.plugins().map(|p| p.id.clone()).collect()
}

fn reasons(reg: &Registry) -> Vec<String> {
    reg.skipped().iter().map(|s| format!("{}: {}", s.path.file_name().unwrap().to_string_lossy(), s.reason)).collect()
}

#[test]
fn finds_native_and_rpc_plugins_and_caches_by_hash() {
    let dir = fresh_dir("basic");
    std::fs::copy(conformance_so(), dir.join("conf.so")).unwrap();
    std::fs::write(dir.join("echo.pparse-rpc"), echo_descriptor("")).unwrap();
    std::fs::write(dir.join("README.txt"), "not a plugin").unwrap();

    let mut d = Discovery::new();
    d.add_directory(&dir);
    let reg = d.scan();
    assert_eq!(ids(&reg), ["conformance", "echo"], "{:?}", reasons(&reg));
    assert_eq!(d.stats().loads, 2);
    assert_eq!(reg.plugin("echo").unwrap().version, "0.1.0");
    assert_eq!(reg.plugin("echo").unwrap().manifest().id, "echo");
    assert!(reg.skipped().is_empty(), "{:?}", reasons(&reg));

    // Nothing changed: no plugin is started, every manifest comes from the cache.
    let again = d.scan();
    assert_eq!(ids(&again), ["conformance", "echo"]);
    assert_eq!((d.stats().loads, d.stats().cache_hits), (0, 2));

    // A file added to the directory is picked up by the next scan; only it is loaded.
    std::fs::copy(minimal_so(), dir.join("minimal.so")).unwrap();
    let grown = d.scan();
    assert_eq!(ids(&grown), ["conformance", "echo", "minimal_c"], "{:?}", reasons(&grown));
    assert_eq!((d.stats().loads, d.stats().cache_hits), (1, 2));
}

#[test]
fn a_changed_file_invalidates_its_cache_entry() {
    let dir = fresh_dir("changed");
    std::fs::copy(conformance_so(), dir.join("p.so")).unwrap();
    std::fs::write(dir.join("echo.pparse-rpc"), echo_descriptor("")).unwrap();
    let mut d = Discovery::new();
    d.add_directory(&dir);
    assert_eq!(ids(&d.scan()), ["conformance", "echo"]);

    // The library is replaced by another plugin: a new hash, so its cached manifest is not used and
    // it is loaded again. A process cannot unload a library it has mapped, so it refuses the new
    // file at the same path instead of running the old code.
    replace_file(&minimal_so(), &dir.join("p.so"));
    let reg = d.scan();
    assert_eq!(ids(&reg), ["echo"]);
    assert_eq!((d.stats().loads, d.stats().cache_hits), (1, 1));
    let r = reasons(&reg).join("\n");
    assert!(r.contains("p.so: a different file was already loaded from this path"), "{r}");

    // A descriptor edit changes its hash even though the plugin behind it is the same.
    std::fs::write(dir.join("echo.pparse-rpc"), echo_descriptor("# edited\n")).unwrap();
    d.scan();
    // (The refused p.so is tried again on every scan, so it counts as a load too.)
    assert_eq!((d.stats().loads, d.stats().cache_hits), (2, 0));
}

#[test]
fn the_cache_directory_survives_the_process() {
    let dir = fresh_dir("diskcache");
    let cache = fresh_dir("diskcache-store");
    std::fs::copy(conformance_so(), dir.join("conf.so")).unwrap();
    std::fs::write(dir.join("echo.pparse-rpc"), echo_descriptor("")).unwrap();

    let mut first = Discovery::new().with_cache_dir(&cache);
    first.add_directory(&dir);
    assert_eq!(ids(&first.scan()), ["conformance", "echo"]);
    assert_eq!(first.stats().loads, 2);

    let mut second = Discovery::new().with_cache_dir(&cache);
    second.add_directory(&dir);
    assert_eq!(ids(&second.scan()), ["conformance", "echo"]);
    assert_eq!((second.stats().loads, second.stats().cache_hits), (0, 2));

    // A damaged cache file is not trusted: the plugin is loaded again.
    for entry in std::fs::read_dir(&cache).unwrap() {
        std::fs::write(entry.unwrap().path(), b"garbage").unwrap();
    }
    let mut third = Discovery::new().with_cache_dir(&cache);
    third.add_directory(&dir);
    assert_eq!(ids(&third.scan()), ["conformance", "echo"]);
    assert_eq!(third.stats().loads, 2);
}

#[test]
fn unusable_files_are_reported_not_dropped() {
    let dir = fresh_dir("bad");
    std::fs::write(dir.join("junk.so"), b"not an elf").unwrap();
    std::fs::write(dir.join("empty.pparse-rpc"), "# nothing\n").unwrap();
    std::fs::write(dir.join("weird.pparse-rpc"), "exec python3\nfrobnicate\n").unwrap();
    std::fs::write(dir.join("missing.pparse-rpc"), "exec /nonexistent/plugin\n").unwrap();
    // A shared library that is not a plugin.
    let lib_c = dir.join("other.c");
    std::fs::write(&lib_c, "int answer(void) { return 42; }\n").unwrap();
    assert!(Command::new("cc").args(["-shared", "-fPIC", "-o"]).arg(dir.join("other.so")).arg(&lib_c).status().unwrap().success());
    // Two files for one id: the first (by path) wins.
    std::fs::copy(conformance_so(), dir.join("a.so")).unwrap();
    std::fs::copy(conformance_so(), dir.join("b.so")).unwrap();

    let mut d = Discovery::new();
    d.add_directory(&dir);
    let reg = d.scan();
    assert_eq!(ids(&reg), ["conformance"]);
    let r = reasons(&reg).join("\n");
    assert!(r.contains("junk.so: not an ELF64"), "{r}");
    assert!(r.contains("empty.pparse-rpc: no `exec` line"), "{r}");
    assert!(r.contains("weird.pparse-rpc: line 2"), "{r}");
    assert!(r.contains("missing.pparse-rpc: cannot start the plugin process"), "{r}");
    assert!(r.contains("other.so: exports no pparse_plugin_v1_"), "{r}");
    assert!(r.contains("b.so: duplicate plugin id conformance"), "{r}");
    // A directory that does not exist is a reported problem, not a crash.
    let mut gone = Discovery::new();
    gone.add_directory(dir.join("nope"));
    assert!(gone.scan().skipped()[0].reason.contains("cannot read directory"));
}

fn bundle_bytes(plugin: &str, plugin_version: &str, data: &[u8], profile_file: &str) -> Vec<u8> {
    let ident = Identification {
        extensions: vec![".demo"],
        magic: vec![],
        rank: Rank::Extension,
        supersedes: vec![],
        load_policy: LoadPolicy::Identify,
        claims: vec![],
        container: None,
        ..Default::default()
    };
    let digest = sha256(data);
    let b = SchemaBundle {
        id: "demo-bundle",
        version: "1",
        plugin,
        plugin_version,
        profiles: vec![BundleProfile { name: "demo", file: profile_file, identification: ident }],
        files: vec![BundleFile { path: "demo.bfbs", format: BundleFormat::Bfbs, digest: &digest }],
    };
    let mut out = Vec::new();
    b.encode(&mut out);
    out
}

#[test]
fn manifest_profiles_and_schema_bundles_are_registered() {
    let dir = fresh_dir("profiles");
    std::fs::write(dir.join("profiled.pparse-rpc"), profiled_descriptor(&dir)).unwrap();
    std::fs::create_dir_all(dir.join("schemas")).unwrap();
    std::fs::write(dir.join("schemas/demo.bfbs"), b"schema bytes").unwrap();
    std::fs::write(dir.join("schemas/demo.pparse-bundle"), bundle_bytes("profiled", "2.0.0", b"schema bytes", "demo.bfbs")).unwrap();

    let mut d = Discovery::new();
    d.add_directory(&dir);
    let reg = d.scan();
    assert_eq!(ids(&reg), ["profiled"], "{:?}", reasons(&reg));
    assert!(reg.skipped().is_empty(), "{:?}", reasons(&reg));

    let a = reg.profile("prof_a").unwrap();
    assert_eq!((a.plugin.as_str(), &a.source), ("profiled", &ProfileSource::Manifest));
    assert_eq!(a.fixed.as_deref(), Some(&b"\x65hello"[..]));

    let demo = reg.profile("demo").unwrap();
    assert_eq!(demo.plugin, "profiled");
    assert_eq!(demo.source, ProfileSource::Bundle("demo-bundle".to_string()));
    assert_eq!(std::fs::read(demo.data_file.as_ref().unwrap()).unwrap(), b"schema bytes");
    assert_eq!(reg.bundles().len(), 1);
    assert_eq!(reg.bundles()[0].bundle().files.len(), 1);

    // The data file changes: the bundle no longer verifies and its profile disappears.
    std::fs::write(dir.join("schemas/demo.bfbs"), b"other bytes").unwrap();
    let reg = d.scan();
    assert!(reg.profile("demo").is_none());
    assert!(reg.profile("prof_a").is_some());
    assert!(reasons(&reg).join("\n").contains("does not match its digest"), "{:?}", reasons(&reg));
}

#[test]
fn bad_bundles_are_refused() {
    let dir = fresh_dir("badbundles");
    std::fs::write(dir.join("profiled.pparse-rpc"), profiled_descriptor(&dir)).unwrap();
    std::fs::write(dir.join("demo.bfbs"), b"schema bytes").unwrap();
    std::fs::write(dir.join("unknown.pparse-bundle"), bundle_bytes("nothing_here", "1", b"schema bytes", "demo.bfbs")).unwrap();
    std::fs::write(dir.join("oldplugin.pparse-bundle"), bundle_bytes("profiled", "1.0.0", b"schema bytes", "demo.bfbs")).unwrap();
    std::fs::write(dir.join("nofile.pparse-bundle"), bundle_bytes("profiled", "2.0.0", b"schema bytes", "other.bfbs")).unwrap();
    std::fs::write(dir.join("garbage.pparse-bundle"), b"\xa0").unwrap();

    let mut d = Discovery::new();
    d.add_directory(&dir);
    let reg = d.scan();
    assert!(reg.bundles().is_empty());
    assert!(reg.profile("demo").is_none());
    let r = reasons(&reg).join("\n");
    assert!(r.contains("unknown.pparse-bundle: bundle for unknown plugin nothing_here"), "{r}");
    assert!(r.contains("oldplugin.pparse-bundle: bundle is for profiled version 1.0.0, found 2.0.0"), "{r}");
    assert!(r.contains("nofile.pparse-bundle: profile demo names other.bfbs"), "{r}");
    assert!(r.contains("garbage.pparse-bundle: not a valid schema bundle"), "{r}");
}

#[test]
fn the_registry_builds_a_plugins_set() {
    let dir = fresh_dir("set");
    std::fs::copy(conformance_so(), dir.join("conf.so")).unwrap();
    std::fs::copy(minimal_so(), dir.join("minimal.so")).unwrap();
    std::fs::write(dir.join("echo.pparse-rpc"), echo_descriptor("")).unwrap();
    let mut d = Discovery::new();
    d.add_directory(&dir);
    let reg = d.scan();
    let (mut set, failed) = reg.plugin_set();
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(set.version("echo").as_deref(), Some("0.1.0"));
    for id in ["conformance", "minimal_c", "echo"] {
        assert!(set.version(id).is_some(), "{id}");
        assert!(set.context(id).is_some(), "{id}");
    }
    assert!(set.version("other").is_none());
    assert!(set.context("other").is_none());
}

/// Discovery, identification and opening together, with the real conformance plugin: the scanner
/// built from the discovered manifests identifies the recorded source by its magic and opens it.
#[test]
fn discovered_plugins_identify_and_open_a_source() {
    use pparse_core::{Config, Confidence, Driver, NoProbe, RunState, Sample, ScanPolicy, SourceKind, Store};

    let dir = fresh_dir("scan");
    std::fs::copy(conformance_so(), dir.join("conf.so")).unwrap();
    std::fs::copy(minimal_so(), dir.join("minimal.so")).unwrap();
    std::fs::write(dir.join("echo.pparse-rpc"), echo_descriptor("")).unwrap();
    let mut d = Discovery::new();
    d.add_directory(&dir);
    let reg = d.scan();
    let scanner = reg.scanner();
    assert_eq!(scanner.entries().len(), 3);

    let lrec = std::fs::read(rust_dir().join("../fixtures/conformance/all.lrec")).unwrap();
    let head = &lrec[..scanner.sample_len().min(lrec.len())];
    let m = scanner.identify(&Sample { name: "all.lrec", head }, &mut NoProbe);
    assert_eq!(m.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["conformance"]);
    assert_eq!(m[0].confidence, Confidence::Magic);
    // The name alone identifies the others, at extension confidence.
    let by_name = scanner.identify(&Sample { name: "x.echo", head: b"" }, &mut NoProbe);
    assert_eq!((by_name[0].name.as_str(), by_name[0].confidence), ("echo", Confidence::Extension));
    // Wrong content with the right extension still names the plugin: the extension is all it has.
    assert!(scanner.identify(&Sample { name: "x.unknown", head: b"zzzz" }, &mut NoProbe).is_empty());

    let (plugins, failed) = reg.plugin_set();
    assert!(failed.is_empty());
    let mut store = Store::new();
    let mut sources = pparse_platform::SourceSet::new();
    let src = sources.add_bytes(&mut store, "mem:///all.lrec", lrec.clone()).unwrap();
    assert_eq!(store.source(src).unwrap().kind, SourceKind::File);
    let mut driver = Driver::new(store, plugins, sources, ScanPolicy::default(), Config { budget: pparse_msg::Budget { substeps: 1, ops: 100, bytes: 1 << 20 }, ..Config::default() });
    let span = pparse_core::Extent { source: src, offset: 0, length: lrec.len() as u64 };
    let (root, state) = scanner.open(&mut driver, &m[0], span, &mut |_| None).unwrap();
    let errs: Vec<String> = driver.store.errors(root).unwrap().iter().map(|(_, e)| format!("{} {}", e.code, e.message)).collect();
    let reqs: Vec<String> = driver.store.requests(root).unwrap().iter().map(|(id, b)| format!("{id}: {}", format!("{:?}", pparse_cbor::decode_value(b, &Limits::DEFAULT).unwrap()))).collect();
    assert_eq!(state, RunState::Done, "{errs:?} {reqs:?}");
    let mut kinds = Vec::new();
    driver
        .store
        .walk(root, |n, _| {
            kinds.push(driver.store.node(n).unwrap().kind.to_string());
            true
        })
        .unwrap();
    assert!(kinds.len() > 3, "{kinds:?}");
}
