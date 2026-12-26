//! Native plugin loader: the conformance plugin replays the recorded steps byte for byte, the C
//! example plugin loads, and wrong files are refused with a clear error.

use pparse_cbor::{Limits, Value};
use pparse_core::{Context, Plugins};
use pparse_msg::{Fixed, Input, Output, Status};
use pparse_platform::{LoadError, NativeLibrary, NativePlugins};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Once;

fn rust_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

/// The conformance plugin as a shared library, built once per test run.
fn conformance_so() -> PathBuf {
    static BUILD: Once = Once::new();
    BUILD.call_once(|| {
        let ok = Command::new(env!("CARGO"))
            .args(["build", "--offline", "-p", "pparse-plugin-conformance"])
            .current_dir(rust_dir())
            .status()
            .unwrap()
            .success();
        assert!(ok, "building the conformance plugin failed");
    });
    rust_dir().join("target/debug/libpparse_plugin_conformance.so")
}

/// A C source compiled into a shared library in the scratch dir.
fn cc_shared(name: &str, source: &Path, extra: &[&str]) -> PathBuf {
    let out = scratch(name);
    let inc = rust_dir().join("../c/include");
    let ok = Command::new("cc")
        .args(["-shared", "-fPIC", "-fvisibility=hidden", "-I"])
        .arg(&inc)
        .args(extra)
        .arg("-o")
        .arg(&out)
        .arg(source)
        .status()
        .expect("cc")
        .success();
    assert!(ok, "cc failed for {name}");
    out
}

#[test]
fn conformance_plugin_replays_recorded_steps() {
    let so = conformance_so();
    let lib = NativeLibrary::open(&so, "conformance").unwrap();
    assert_eq!(lib.id(), "conformance");

    let log = std::fs::read(rust_dir().join("../fixtures/conformance/steps.log")).unwrap();
    let mut d = pparse_cbor::Decoder::new(&log, Limits::DEFAULT).unwrap();
    let mut scenarios = 0;
    let mut steps_total = 0;
    while d.remaining() > 0 {
        let Value::List(entry) = d.value().unwrap() else { panic!("scenario is not a list") };
        let [Value::Text(name), fixed, Value::List(steps)] = &entry[..] else { panic!("bad scenario shape") };
        let mut ctx = lib.new_context().expect("context");
        for (i, step) in steps.iter().enumerate() {
            let Value::List(parts) = step else { panic!("step is not a list") };
            let [Value::Bytes(_digest), Value::Bytes(input), Value::Bytes(output)] = &parts[..] else {
                panic!("bad step shape in {name}")
            };
            // The first step of a fresh context carries the fixed state in full.
            let mut sent = input.to_vec();
            if i == 0 {
                let mut inp = Input::decode(input, &Limits::DEFAULT).unwrap();
                let Fixed::Digest(dg) = inp.fixed else { panic!("recorded input has a full fixed state") };
                inp.fixed = Fixed::Full { digest: dg, value: fixed.clone() };
                sent.clear();
                inp.encode(&mut sent);
            }
            let got = ctx.step(&sent).unwrap_or_else(|_| panic!("{name} step {i} trapped"));
            assert_eq!(got.as_slice(), *output, "{name} step {i}");
            steps_total += 1;
        }
        scenarios += 1;
    }
    assert_eq!(scenarios, 8);
    assert!(steps_total > 8);
}

#[test]
fn plugins_table_names_parsers_by_id() {
    let so = conformance_so();
    let mut plugins = NativePlugins::new();
    plugins.add(&so, "conformance").unwrap();
    assert!(plugins.version("conformance").is_some());
    assert!(plugins.context("conformance").is_some());
    assert!(plugins.version("nothing").is_none());
    assert!(plugins.context("nothing").is_none());
}

#[test]
fn c_plugin_loads_and_finishes_a_node() {
    let src = rust_dir().join("../c/examples/minimal/minimal.c");
    let so = cc_shared("libminimal_c.so", &src, &["-O2", "-std=c11"]);
    let lib = NativeLibrary::open(&so, "minimal_c").unwrap();
    assert_eq!(lib.id(), "minimal_c");
    let mut ctx = lib.new_context().unwrap();

    let mut input = Vec::new();
    Input {
        node: pparse_msg::NodeRef { id: 1, generation: 0 },
        span: pparse_msg::Span { source: 0, offset: 0, length: 0 },
        fixed: Fixed::Full { digest: &[0u8; 32], value: Value::Null },
        state: Value::Null,
        live: false,
        save: false,
        windows: vec![],
        replies: vec![],
        ends: vec![],
        budget: pparse_msg::Budget { substeps: 1000, ops: 1000, bytes: 1 << 20 },
        inputs: Vec::new(),
    }
    .encode(&mut input);
    let out = ctx.step(&input).unwrap();
    let o = Output::decode(&out, &Limits::DEFAULT).unwrap();
    assert!(matches!(o.status, Status::Done(0)), "{:?}", o.status);
}

#[test]
fn wrong_abi_version_is_refused() {
    let src = scratch("abi2.c");
    std::fs::write(
        &src,
        r#"#include <stdint.h>
struct t { uint32_t abi_version; void *f[6]; };
static const struct t table = { 2, {0,0,0,0,0,0} };
__attribute__((visibility("default"))) const struct t *pparse_plugin_v1_abi2(void) { return &table; }
"#,
    )
    .unwrap();
    let so = cc_shared("libabi2.so", &src, &[]);
    match NativeLibrary::open(&so, "abi2") {
        Err(e @ LoadError::AbiVersion(2)) => assert!(e.to_string().contains("ABI version 2")),
        other => panic!("expected an ABI refusal, got {:?}", other.err()),
    }
}

#[test]
fn missing_symbol_is_refused() {
    let so = conformance_so();
    match NativeLibrary::open(&so, "other_id") {
        Err(e @ LoadError::NoSymbol(_)) => assert!(e.to_string().contains("pparse_plugin_v1_other_id")),
        other => panic!("expected a missing symbol, got {:?}", other.err()),
    }
}

#[test]
fn wrong_architecture_is_refused_before_dlopen() {
    let mut bytes = std::fs::read(conformance_so()).unwrap();
    // e_machine: 40 is ARM, never this host's CPU on a 64-bit x86 or aarch64 / riscv machine.
    bytes[18..20].copy_from_slice(&40u16.to_le_bytes());
    let path = scratch("libwrongarch.so");
    std::fs::write(&path, &bytes).unwrap();
    match NativeLibrary::open(&path, "conformance") {
        Err(e @ LoadError::WrongArchitecture { file: 40, .. }) => assert!(e.to_string().contains("another CPU")),
        other => panic!("expected an architecture refusal, got {:?}", other.err()),
    }
}

#[test]
fn non_elf_and_bad_ids_are_refused() {
    let path = scratch("notelf.so");
    std::fs::write(&path, b"this is not a library at all").unwrap();
    assert!(matches!(NativeLibrary::open(&path, "x"), Err(LoadError::NotSharedObject)));
    assert!(matches!(NativeLibrary::open(&path, "Bad-Id"), Err(LoadError::BadId)));
    assert!(matches!(NativeLibrary::open(Path::new("/nonexistent/lib.so"), "x"), Err(LoadError::Io(_))));
}
