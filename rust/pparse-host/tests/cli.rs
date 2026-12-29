//! The `pparse` binary end to end with the conformance plugin as a native library, a WASM module
//! and an RPC plugin (the Python one).

use pparse_cbor::{Limits, Value};
use pparse_core::Store;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn build(args: &[&str], rustflags: Option<&str>, target_dir: Option<&Path>) {
    let mut c = Command::new(env!("CARGO"));
    c.args(["build", "--offline"]).args(args).current_dir(root().join("rust"));
    if let Some(f) = rustflags {
        c.env("RUSTFLAGS", f);
    }
    if let Some(t) = target_dir {
        c.env("CARGO_TARGET_DIR", t);
    }
    assert!(c.status().unwrap().success(), "build {args:?}");
}

/// Plugin directories for each kind of the conformance plugin, built once.
fn plugin_dirs() -> &'static [(&'static str, PathBuf); 3] {
    use std::sync::OnceLock;
    static CELL: OnceLock<[(&'static str, PathBuf); 3]> = OnceLock::new();
    CELL.get_or_init(|| {
        build(&["-p", "pparse-plugin-conformance"], None, None);
        let wasm_target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli-wasm-target");
        build(
            &["--release", "--target", "wasm32v1-none", "-p", "pparse-plugin-conformance"],
            Some("-C target-feature=+sign-ext,+nontrapping-fptoint,+bulk-memory,+multivalue"),
            Some(&wasm_target),
        );
        let native = scratch("native");
        std::fs::copy(root().join("rust/target/debug/libpparse_plugin_conformance.so"), native.join("conformance.so")).unwrap();
        let wasm = scratch("wasm");
        std::fs::copy(wasm_target.join("wasm32v1-none/release/pparse_plugin_conformance.wasm"), wasm.join("conformance.wasm")).unwrap();
        let rpc = scratch("rpc");
        std::fs::write(
            rpc.join("conformance.pparse-rpc"),
            format!("exec python3\narg -m\narg thirdparty.pparse.examples.conformance\nenv PYTHONPATH={}\n", root().join("python").canonicalize().unwrap().display()),
        )
        .unwrap();
        [("native", native), ("wasm", wasm), ("rpc", rpc)]
    })
}

fn pparse(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pparse")).args(args).output().unwrap()
}

fn text(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn lrec() -> String {
    root().join("fixtures/conformance/all.lrec").to_string_lossy().into_owned()
}

#[test]
fn the_tree_is_the_same_for_every_plugin_kind() {
    let mut trees = Vec::new();
    for (kind, dir) in plugin_dirs() {
        let o = pparse(&["parse", &lrec(), "--plugins", dir.to_str().unwrap()]);
        assert_eq!(o.status.code(), Some(0), "{kind}: {}", String::from_utf8_lossy(&o.stderr));
        let t = text(&o);
        assert!(t.contains("text"), "{kind}: {t}");
        trees.push((kind, t));
    }
    assert_eq!(trees[0].1, trees[1].1, "native and wasm");
    assert_eq!(trees[0].1, trees[2].1, "native and rpc");
}

#[test]
fn budget_and_fresh_contexts_do_not_change_the_tree() {
    let (_, dir) = &plugin_dirs()[0];
    let dir = dir.to_str().unwrap();
    let base = text(&pparse(&["parse", &lrec(), "--plugins", dir]));
    for extra in [vec!["--budget", "1"], vec!["--fresh-contexts"], vec!["--budget", "3", "--fresh-contexts"]] {
        let l = lrec();
        let mut args = vec!["parse", &l, "--plugins", dir];
        args.extend(extra.iter().copied());
        let o = pparse(&args);
        assert_eq!(o.status.code(), Some(0), "{extra:?}: {}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(text(&o), base, "{extra:?}");
    }
}

#[test]
fn dump_formats() {
    let (_, dir) = &plugin_dirs()[0];
    let dir = dir.to_str().unwrap();
    let l = lrec();
    // bin: the binary dump imports back into a store with the same tree.
    let bin = pparse(&["parse", &l, "--plugins", dir, "--dump", "bin"]);
    assert_eq!(bin.status.code(), Some(0));
    let store = Store::import(&bin.stdout).expect("the dump imports");
    assert!(store.node_count() > 5);
    // diag: one item per line; json: one array.
    let diag = text(&pparse(&["parse", &l, "--plugins", dir, "--dump", "diag"]));
    assert!(diag.lines().count() > 3 && diag.contains("\"text\""), "{diag}");
    let json = text(&pparse(&["parse", &l, "--plugins", dir, "--dump", "json"]));
    assert!(json.trim_start().starts_with('[') && json.contains("\"text\""), "{json}");
    // The same dump, read as CBOR, has the same item count as the diag lines.
    let mut d = pparse_cbor::Decoder::new(&bin.stdout, Limits::DEFAULT).unwrap();
    let mut items = 0;
    while d.remaining() > 0 {
        let _: Value = d.value().unwrap();
        items += 1;
    }
    assert_eq!(items, diag.lines().count());
}

#[test]
fn a_recording_replays_against_every_kind() {
    let dirs = plugin_dirs();
    let rec = scratch("record");
    let o = pparse(&["parse", &lrec(), "--plugins", dirs[0].1.to_str().unwrap(), "--record", rec.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let file = rec.join("conformance.steps");
    assert!(file.exists());
    for (kind, dir) in dirs {
        let o = pparse(&["replay", file.to_str().unwrap(), "--plugins", dir.to_str().unwrap()]);
        assert_eq!(o.status.code(), Some(0), "{kind}: {}{}", text(&o), String::from_utf8_lossy(&o.stderr));
        assert!(text(&o).contains("replayed against conformance"), "{kind}: {}", text(&o));
    }
}

#[test]
fn a_changed_recording_is_reported() {
    let dirs = plugin_dirs();
    let rec = scratch("tamper");
    pparse(&["parse", &lrec(), "--plugins", dirs[0].1.to_str().unwrap(), "--record", rec.to_str().unwrap()]);
    let file = rec.join("conformance.steps");
    let mut bytes = std::fs::read(&file).unwrap();
    // Flip a byte near the end: inside the last recorded output.
    let n = bytes.len();
    bytes[n - 2] ^= 0xff;
    std::fs::write(&file, bytes).unwrap();
    let o = pparse(&["replay", file.to_str().unwrap(), "--plugins", dirs[0].1.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("output differs"), "{}", text(&o));
}

#[test]
fn errors_are_clear() {
    let (_, dir) = &plugin_dirs()[0];
    let dir = dir.to_str().unwrap();
    let l = lrec();
    let err = |o: Output| String::from_utf8_lossy(&o.stderr).into_owned();
    // No plugin directory, and none beside the program, as there are where cargo built it.
    let alone = scratch("alone").join("pparse");
    std::fs::copy(env!("CARGO_BIN_EXE_pparse"), &alone).unwrap();
    let o = Command::new(&alone).args(["parse", &l]).env_remove("PPARSE_PLUGINS").output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(err(o).contains("no plugin directory"));
    // The PPARSE_PLUGINS variable stands in for --plugins.
    let o = Command::new(env!("CARGO_BIN_EXE_pparse")).args(["parse", &l]).env("PPARSE_PLUGINS", dir).output().unwrap();
    assert_eq!(o.status.code(), Some(0));
    // Nothing identifies the file.
    let other = scratch("other").join("data.xyz");
    std::fs::write(&other, b"hello").unwrap();
    let o = pparse(&["parse", other.to_str().unwrap(), "--plugins", dir]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(o).contains("no plugin identifies data.xyz"));
    // An unknown parser name, and a parser forced onto a file it rejects.
    let o = pparse(&["parse", &l, "--plugins", dir, "--parser", "nope"]);
    assert!(err(o).contains("no parser or profile named nope"));
    let o = pparse(&["parse", other.to_str().unwrap(), "--plugins", dir, "--parser", "conformance"]);
    assert_eq!(o.status.code(), Some(1), "a failed parse exits 1");
    // Bad options.
    let o = pparse(&["parse", &l, "--dump", "yaml"]);
    assert!(err(o).contains("--dump takes"));
    let o = pparse(&["frobnicate"]);
    assert!(err(o).contains("unknown command"));
    // Help, in every way to ask for it.
    let help = |args: &[&str]| { let o = pparse(args); assert!(o.status.success()); text(&o) };
    assert!(help(&[]).contains("Exit codes:"));
    assert_eq!(help(&["--help"]), help(&["help"]));
    assert!(help(&["help", "get"]).starts_with("pparse get:"));
    assert_eq!(help(&["get", "--help"]), help(&["help", "get"]));
    assert!(err(pparse(&["help", "nope"])).contains("no help about nope"));
    assert!(err(pparse(&["get", "--nope"])).contains("unknown option --nope; see: pparse help get"));
    let o = pparse(&["plugins", "--plugins", dir]);
    assert!(text(&o).contains("conformance 0.1.0 native"), "{}", text(&o));
}
