//! The json plugin end to end through the `pparse` binary: native and WASM builds, every load
//! option, windows, big values, duplicate keys and malformed input.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("json-{name}"));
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

/// (native dir, wasm dir), built once.
fn dirs() -> &'static (PathBuf, PathBuf) {
    static CELL: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
    CELL.get_or_init(|| {
        build(&["-p", "pparse-plugin-json"], None, None);
        let wasm_target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("json-wasm-target");
        build(
            &["--release", "--target", "wasm32v1-none", "-p", "pparse-plugin-json"],
            Some("-C target-feature=+sign-ext,+nontrapping-fptoint,+bulk-memory,+multivalue"),
            Some(&wasm_target),
        );
        let native = scratch("native");
        std::fs::copy(root().join("rust/target/debug/libpparse_plugin_json.so"), native.join("json.so")).unwrap();
        let wasm = scratch("wasm");
        std::fs::copy(wasm_target.join("wasm32v1-none/release/pparse_plugin_json.wasm"), wasm.join("json.wasm")).unwrap();
        (native, wasm)
    })
}

fn run(dir: &Path, file: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pparse"))
        .args(["parse", file.to_str().unwrap(), "--plugins", dir.to_str().unwrap()])
        .args(extra)
        .output()
        .unwrap()
}

fn tree(dir: &Path, file: &Path, extra: &[&str]) -> String {
    let o = run(dir, file, extra);
    assert_eq!(o.status.code(), Some(0), "{extra:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn write(name: &str, data: &[u8]) -> PathBuf {
    let p = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("json-in-{name}"));
    std::fs::write(&p, data).unwrap();
    p
}

fn doc(text: &str) -> String {
    let mut s = String::from("{\"name\": \"caf\\u00e9 \\ud83d\\ude00\", \"n\": [0, -1, 2.5e-3, 12345678901234567890123, true, false, null],");
    s.push_str("\"nest\": {\"a\": {\"b\": [[], {}, [{}]]}}, \"k\": \"");
    s.push_str(text);
    s.push_str("\", \"k\": 2}\n");
    s
}

#[test]
fn native_wasm_and_every_option_give_one_tree() {
    let (native, wasm) = dirs();
    // Long enough to cross several windows and to hold a string over 64 KiB.
    let big = doc(&"x".repeat(70_000));
    let f = write("big", big.as_bytes());
    let base = tree(native, &f, &[]);
    assert!(base.contains("member") && base.contains("array") && base.contains("2(h'"), "{}", &base[..400]);
    for (d, extra) in [
        (wasm, vec![]),
        (native, vec!["--budget", "1"]),
        (native, vec!["--fresh-contexts"]),
        (native, vec!["--budget", "2", "--fresh-contexts"]),
        (native, vec!["--order", "depth"]),
        (wasm, vec!["--budget", "1", "--fresh-contexts"]),
    ] {
        assert_eq!(tree(d, &f, &extra), base, "{extra:?}");
    }
}

#[test]
fn fixtures_parse() {
    let (native, _) = dirs();
    let nested = tree(native, &root().join("fixtures/nested.json"), &[]);
    assert!(nested.lines().count() > 100, "100 levels of arrays");
    let dup = tree(native, &root().join("fixtures/duplicates.json"), &["--dump", "diag"]);
    assert!(dup.contains("overlay") && dup.contains("supersedes"), "{dup}");
}

#[test]
fn every_prefix_ends_cleanly() {
    let (native, _) = dirs();
    let text = doc("abc");
    for n in 0..text.len() - 2 {
        let f = write("prefix", &text.as_bytes()[..n]);
        let o = run(native, &f, &["--budget", "3", "--parser", "json"]);
        let out = String::from_utf8_lossy(&o.stdout);
        // A prefix is either a parse with a failed node (truncated) or, for the empty and
        // whitespace-only ones, not identified as json; never a crash or a hang.
        assert!(o.status.code().is_some_and(|c| c <= 1), "prefix {n}: {out} {}", String::from_utf8_lossy(&o.stderr));
        if n > 1 {
            // Ending inside a string or between tokens is "truncated"; ending inside a literal or
            // number ("-", "tru") is "malformed", as the token cannot be completed.
            assert!(out.contains("[failed]") && (out.contains("truncated") || out.contains("malformed")), "prefix {n}: {out}");
        }
    }
}

#[test]
fn malformed_input_is_reported() {
    let (native, _) = dirs();
    for (text, what) in [
        ("[1,]", "expected an array item"),
        ("{\"a\":1,}", "expected an object key"),
        ("{\"a\" 1}", "expected ':'"),
        ("{1:2}", "expected an object key"),
        ("[1 2]", "expected ',' or ']'"),
        ("[01]", "malformed"),
        ("[\"\\x\"]", "malformed"),
        ("[\"a\nb\"]", "malformed"),
        ("{\"a\":}", "expected a member value"),
        ("[nul]", "malformed"),
    ] {
        let f = write("bad.json", text.as_bytes());
        let out = String::from_utf8_lossy(&run(native, &f, &[]).stdout).into_owned();
        assert!(out.contains("[failed]") && out.contains(what), "{text}: {out}");
    }
    // Data after the value is an error on the document node, and the tree is still there.
    let f = write("tail", b"[1] x");
    let out = tree(native, &f, &[]);
    assert!(out.contains("data after the JSON value") && out.contains("int"), "{out}");
}

#[test]
fn values_are_decoded() {
    let (native, _) = dirs();
    let f = write("vals", br#"{"s":"a\u00e9\ud83d\ude00\n","i":-42,"f":1.5,"b":true,"z":null,"big":-123456789012345678901234567890}"#);
    let out = tree(native, &f, &[]);
    for want in ["\"s\"", "\"aé😀\\n\"", "= -42", "= true", "3(h'018ee90ff6c373e0ee4e3f0ad1')"] {
        assert!(out.contains(want), "missing {want}: {out}");
    }
}
