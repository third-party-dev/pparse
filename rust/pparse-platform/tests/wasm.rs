//! WASM loader (feature `wasm-wasmi`): the conformance plugin built for the pparse profile replays
//! the recorded steps byte for byte; modules that import anything, use SIMD or reference types, or
//! lack the ABI exports are refused.
#![cfg(feature = "wasm-wasmi")]

use pparse_cbor::{Limits, Value};
use pparse_core::{Context, Extent, NodeRef, Plugins, null_digest};
use pparse_msg::{Budget, EndState, Fixed, Input, Output, SourceEnd, Status};
use pparse_platform::{WasmError, WasmModule, WasmPlugins};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Once;

fn rust_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The conformance plugin as a wasm32v1-none module with exactly the profile's features.
fn conformance_wasm() -> PathBuf {
    static BUILD: Once = Once::new();
    built(&BUILD, &["-p", "pparse-plugin-conformance"]).join("pparse_plugin_conformance.wasm")
}

/// The folder with what cargo makes of these arguments.
fn built(once: &Once, what: &[&str]) -> PathBuf {
    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("wasm-target");
    once.call_once(|| {
        let ok = Command::new(env!("CARGO"))
            .args(["build", "--offline", "--release", "--target", "wasm32v1-none"])
            .args(what)
            .env("RUSTFLAGS", "-C target-feature=+sign-ext,+nontrapping-fptoint,+bulk-memory,+multivalue")
            .env("CARGO_TARGET_DIR", &target)
            .current_dir(rust_dir())
            .status()
            .unwrap()
            .success();
        assert!(ok, "building {what:?} for wasm failed");
    });
    target.join("wasm32v1-none/release")
}

/// Run a test body on a 16 MiB stack: wasmi's native frames in a debug build plus the CBOR
/// decoding here come close to the 2 MiB of a default test thread.
fn big_stack(body: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(16 << 20).spawn(body).unwrap().join().unwrap();
}

#[test]
fn conformance_plugin_replays_recorded_steps() {
    big_stack(replay);
}

fn replay() {
    let module = WasmModule::from_file(&conformance_wasm(), "conformance").unwrap();
    assert_eq!(module.id(), "conformance");
    let mut plugins = WasmPlugins::new();
    plugins.add(module);
    assert!(plugins.version("conformance").is_some());
    assert!(plugins.version("nothing").is_none());

    let log = std::fs::read(rust_dir().join("../fixtures/conformance/steps.log")).unwrap();
    let mut d = pparse_cbor::Decoder::new(&log, Limits::DEFAULT).unwrap();
    let mut scenarios = 0;
    while d.remaining() > 0 {
        let Value::List(entry) = d.value().unwrap() else { panic!("scenario is not a list") };
        let [Value::Text(name), fixed, Value::List(steps)] = &entry[..] else { panic!("bad scenario shape") };
        let mut ctx = plugins.context("conformance").expect("context");
        for (i, step) in steps.iter().enumerate() {
            let Value::List(parts) = step else { panic!("step is not a list") };
            let [Value::Bytes(_), Value::Bytes(input), Value::Bytes(output)] = &parts[..] else { panic!("bad step") };
            let mut sent = input.to_vec();
            if i == 0 {
                let mut inp = Input::decode(input, &Limits::DEFAULT).unwrap();
                let Fixed::Digest(dg) = inp.fixed else { panic!("recorded input is not by digest") };
                inp.fixed = Fixed::Full { digest: dg, value: fixed.clone() };
                sent.clear();
                inp.encode(&mut sent);
            }
            let got = ctx.step(&sent).unwrap_or_else(|_| panic!("{name} step {i} trapped"));
            assert_eq!(got.as_slice(), *output, "{name} step {i}");
        }
        scenarios += 1;
    }
    assert_eq!(scenarios, 8);
}

#[test]
fn a_garbage_step_traps_and_the_next_context_works() {
    big_stack(garbage_step);
}

fn garbage_step() {
    let module = WasmModule::from_file(&conformance_wasm(), "conformance").unwrap();
    let mut ctx = module.new_context().unwrap();
    assert!(ctx.step(b"not an input").is_err());
    // The instance is dead after a refusal; a new context is a new instance.
    assert!(ctx.step(b"not an input").is_err());
    assert!(module.new_context().is_some());
}

/// One step on `length` bytes of the plugin in pparse-sdk/examples/busy.rs.
fn busy_step(length: u64) -> Result<Vec<u8>, pparse_core::Trap> {
    static BUILD: Once = Once::new();
    let file = built(&BUILD, &["-p", "pparse-sdk", "--example", "busy"]).join("examples/busy.wasm");
    let mut ctx = WasmModule::from_file(&file, "busy").unwrap().new_context().unwrap();
    let input = Input {
        node: NodeRef { id: 1, generation: 0 },
        span: Extent { source: 1, offset: 0, length },
        fixed: Fixed::Full { digest: &null_digest(), value: Value::Null },
        state: Value::Null,
        live: false,
        save: false,
        windows: vec![],
        replies: vec![],
        ends: vec![SourceEnd { source: 1, end: EndState::Final(length) }],
        budget: Budget { substeps: 1, ops: 1, bytes: 1 },
        inputs: Vec::new(),
    };
    let mut sent = vec![];
    input.encode(&mut sent);
    ctx.step(&sent)
}

/// How the engine goes from one instruction to the next may not use the host's stack: with the default of wasmi it does, and a
/// step that only takes long ends the process (feature `portable-dispatch` in Cargo.toml).
#[test]
fn a_long_step_needs_no_stack() {
    big_stack(|| {
        let out = busy_step(1_000_000).unwrap_or_else(|_| panic!("it trapped"));
        assert_eq!(Output::decode(&out, &Limits::DEFAULT).unwrap().status, Status::Done(1_000_000));
    });
}

/// Work without end stops at the fuel of a step, also on this stack.
#[test]
#[ignore = "takes a while: cargo test --release -p pparse-platform --features wasm-wasmi --test wasm -- --ignored"]
fn a_step_ends_with_its_fuel() {
    big_stack(|| assert!(busy_step(u64::MAX).is_err()));
}

const HEADER: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];

fn module(sections: &[&[u8]]) -> Vec<u8> {
    let mut v = HEADER.to_vec();
    for s in sections {
        v.extend_from_slice(s);
    }
    v
}

const TYPE_VOID: [u8; 6] = [0x01, 0x04, 0x01, 0x60, 0x00, 0x00];
const FUNC_0: [u8; 4] = [0x03, 0x02, 0x01, 0x00];

#[test]
fn a_module_with_an_import_is_refused() {
    let import = [0x02, 0x09, 0x01, 0x03, b'e', b'n', b'v', 0x01, b'f', 0x00, 0x00];
    match WasmModule::from_bytes(&module(&[&TYPE_VOID, &import]), "x") {
        Err(e @ WasmError::Imports(1)) => assert!(e.to_string().contains("import")),
        other => panic!("expected an import refusal, got {:?}", other.err()),
    }
}

#[test]
fn simd_and_reference_types_are_refused() {
    // v128.const 0; drop
    let mut simd_body = vec![0x0a, 0x17, 0x01, 0x15, 0x00, 0xfd, 0x0c];
    simd_body.extend_from_slice(&[0u8; 16]);
    simd_body.extend_from_slice(&[0x1a, 0x0b]);
    assert!(matches!(WasmModule::from_bytes(&module(&[&TYPE_VOID, &FUNC_0, &simd_body]), "x"), Err(WasmError::Invalid(_))));
    // ref.null func; drop
    let reftypes = [0x0a, 0x07, 0x01, 0x05, 0x00, 0xd0, 0x70, 0x1a, 0x0b];
    assert!(matches!(WasmModule::from_bytes(&module(&[&TYPE_VOID, &FUNC_0, &reftypes]), "x"), Err(WasmError::Invalid(_))));
}

#[test]
fn an_empty_module_and_garbage_are_refused() {
    assert!(matches!(WasmModule::from_bytes(&HEADER, "x"), Err(WasmError::Export(_))));
    assert!(matches!(WasmModule::from_bytes(b"\0asm nonsense", "x"), Err(WasmError::Invalid(_))));
    assert!(matches!(WasmModule::from_bytes(&HEADER, ""), Err(WasmError::BadId)));
    assert!(matches!(WasmModule::from_file(Path::new("/nonexistent.wasm"), "x"), Err(WasmError::Io(_))));
}

#[test]
fn another_id_is_refused() {
    big_stack(|| {
        assert!(matches!(WasmModule::from_file(&conformance_wasm(), "something_else"), Err(WasmError::ManifestMismatch)));
    });
}

#[test]
fn discovery_finds_wasm_plugins() {
    big_stack(|| {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("discovery-wasm");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(conformance_wasm(), dir.join("conformance.wasm")).unwrap();
        std::fs::write(dir.join("bad.wasm"), b"\0asm\x01\0\0\0 junk").unwrap();
        let mut d = pparse_platform::Discovery::new();
        d.add_directory(&dir);
        let reg = d.scan();
        assert_eq!(reg.plugins().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["conformance"]);
        assert_eq!(reg.skipped().len(), 1, "{:?}", reg.skipped());
        assert_eq!(d.stats().loads, 2); // the good module and the bad one
        let (mut set, failed) = reg.plugin_set();
        assert!(failed.is_empty(), "{failed:?}");
        assert!(set.version("conformance").is_some());
        assert!(set.context("conformance").is_some());
        d.scan();
        // A refused file is tried again every scan; the good one comes from the cache.
        assert_eq!((d.stats().loads, d.stats().cache_hits), (1, 1));
    });
}

/// A schema bundle for the conformance plugin with one data file (yannt-heup).
fn conformance_bundle(data: &[u8], file: &str) -> Vec<u8> {
    use pparse_msg::{BundleFile, BundleFormat, BundleProfile, Identification, LoadPolicy, Rank, SchemaBundle};
    let ident = Identification { extensions: vec![".demo"], magic: vec![], rank: Rank::Extension, supersedes: vec![], load_policy: LoadPolicy::Identify, claims: vec![], container: None, ..Default::default() };
    let digest = pparse_digest::sha256(data);
    let b = SchemaBundle {
        id: "embedded-bundle",
        version: "1",
        plugin: "conformance",
        plugin_version: "0.1.0",
        files: vec![BundleFile { path: file, format: BundleFormat::Bfbs, digest: &digest }],
        profiles: vec![BundleProfile { name: "demo", file, identification: ident }],
    };
    let mut out = Vec::new();
    b.encode(&mut out);
    out
}

#[test]
fn discovery_finds_embedded_files() {
    big_stack(|| {
        let leak = |b: Vec<u8>| -> &'static [u8] { Box::leak(b.into_boxed_slice()) };
        let wasm = leak(std::fs::read(conformance_wasm()).unwrap());
        let files: Vec<(&str, &'static [u8])> = vec![
            ("plugins/conformance.wasm", wasm),
            ("plugins/bad.wasm", b"\0asm\x01\0\0\0 junk"),
            ("bundles/demo.pparse-bundle", leak(conformance_bundle(b"schema bytes", "demo.bfbs"))),
            ("bundles/demo.bfbs", b"schema bytes"),
            ("bundles/wrong.pparse-bundle", leak(conformance_bundle(b"other bytes", "wrong.bfbs"))),
            ("bundles/wrong.bfbs", b"changed bytes"),
        ];
        let mut d = pparse_platform::Discovery::new();
        d.add_embedded(&files);
        let reg = d.scan();
        assert_eq!(reg.plugins().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["conformance"]);
        assert!(matches!(reg.plugin("conformance").unwrap().source, pparse_platform::PluginSource::Embedded { .. }));
        let reasons: Vec<String> = reg.skipped().iter().map(|s| format!("{}: {}", s.path.display(), s.reason)).collect();
        assert_eq!(reasons.len(), 2, "{reasons:?}");
        assert!(reasons.iter().any(|r| r.starts_with("embedded:plugins/bad.wasm")), "{reasons:?}");
        assert!(reasons.iter().any(|r| r == "embedded:bundles/wrong.pparse-bundle: bundle file wrong.bfbs does not match its digest"), "{reasons:?}");
        let demo = reg.profile("demo").unwrap();
        assert_eq!(demo.data().unwrap(), b"schema bytes");
        let (mut set, failed) = reg.plugin_set();
        assert!(failed.is_empty(), "{failed:?}");
        assert!(set.context("conformance").is_some());
        assert_eq!(set.bundle_file("demo").unwrap(), b"schema bytes");

        // A directory with the same plugin takes the place of the embedded one.
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("discovery-embedded");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(conformance_wasm(), dir.join("conformance.wasm")).unwrap();
        let mut d = pparse_platform::Discovery::new();
        d.add_directory(&dir).add_embedded(&files);
        let reg = d.scan();
        assert!(matches!(reg.plugin("conformance").unwrap().source, pparse_platform::PluginSource::Wasm { .. }));
        assert!(reg.skipped().iter().any(|s| s.path.display().to_string() == "embedded:plugins/conformance.wasm" && s.reason.starts_with("duplicate plugin id conformance")));
    });
}
