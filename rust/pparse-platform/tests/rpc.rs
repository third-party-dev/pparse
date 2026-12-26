//! RPC plugin loader, against the Python SDK plugins: the conformance plugin replays the recorded
//! steps byte for byte, and misbehaving processes (crash, hang, oversize frame) trap the step and
//! leave the next context working.

use pparse_cbor::{Limits, Value};
use pparse_core::Plugins;
use pparse_msg::{Budget, Extent, Fixed, Input, NodeRef};
use pparse_platform::{RpcCommand, RpcError, RpcPlugins};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn python(module_or_script: &[&str]) -> RpcCommand {
    let pythonpath = root().join("python");
    RpcCommand::new("python3", module_or_script).env("PYTHONPATH", pythonpath.to_str().unwrap())
}

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

/// A plugin that serves the echo plugin through the SDK session until `mode` says to misbehave.
fn misbehaving(mode: &str) -> RpcCommand {
    let script = scratch("misbehave.py");
    std::fs::write(
        &script,
        r#"import sys, time
from thirdparty.pparse import sdk
from thirdparty.pparse.examples.echo import Echo

mode = sys.argv[1]
session = sdk.Session(Echo())
rin, rout = sys.stdin.buffer, sys.stdout.buffer
while True:
    frame = sdk.read_frame(rin)
    if frame is None:
        break
    if frame[:6] == b"\x82\x64step":
        if mode == "die":
            sys.exit(1)
        if mode == "hang":
            time.sleep(60)
        if mode == "huge":
            rout.write(b"\xff\xff\xff\xff")
            rout.flush()
            time.sleep(60)
        if mode == "error":
            sdk.write_frame(rout, sdk.error_frame("malformed", "no"))
            continue
    reply = session.handle(frame)
    if reply is None:
        break
    sdk.write_frame(rout, reply)
"#,
    )
    .unwrap();
    python(&[script.to_str().unwrap(), mode])
}

fn sample_input(fixed: Fixed<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    Input {
        node: NodeRef { id: 1, generation: 0 },
        span: Extent { source: 0, offset: 0, length: 0 },
        fixed,
        state: Value::Null,
        live: false,
        save: false,
        windows: vec![],
        replies: vec![],
        ends: vec![],
        budget: Budget { substeps: 1000, ops: 1000, bytes: 1 << 20 },
        inputs: Vec::new(),
    }
    .encode(&mut out);
    out
}

/// The 32-byte fixed digest of `null`, as the SDK computes it.
fn null_digest() -> Vec<u8> {
    let mut enc = Vec::new();
    pparse_cbor::encode_value(&mut enc, &Value::Null);
    pparse_digest::sha256(&enc).to_vec()
}

#[test]
fn conformance_plugin_replays_recorded_steps() {
    let mut plugins = RpcPlugins::new();
    plugins.add("conformance", python(&["-m", "thirdparty.pparse.examples.conformance"])).unwrap();
    assert!(plugins.version("conformance").is_some());

    let log = std::fs::read(root().join("fixtures/conformance/steps.log")).unwrap();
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
fn unknown_parsers_and_bad_manifests() {
    let mut plugins = RpcPlugins::new();
    plugins.add("echo", python(&["-m", "thirdparty.pparse.examples.echo"])).unwrap();
    assert_eq!(plugins.version("echo").as_deref(), Some("0.1.0"));
    assert!(plugins.context("other").is_none());
    // The manifest says "echo", not "something_else".
    let mut other = RpcPlugins::new();
    assert!(matches!(other.add("something_else", python(&["-m", "thirdparty.pparse.examples.echo"])), Err(RpcError::ManifestMismatch)));
    // A process that exits at once gives no manifest; a missing program cannot start.
    assert!(matches!(other.add("x", RpcCommand::new("python3", &["-c", "pass"])), Err(RpcError::NoManifest)));
    assert!(matches!(other.add("x", RpcCommand::new("/nonexistent/plugin", &[])), Err(RpcError::Spawn(_))));
}

#[test]
fn a_step_without_the_fixed_state_traps() {
    let mut plugins = RpcPlugins::new();
    plugins.add("echo", python(&["-m", "thirdparty.pparse.examples.echo"])).unwrap();
    let mut ctx = plugins.context("echo").unwrap();
    assert!(ctx.step(&sample_input(Fixed::Digest(&[7u8; 32]))).is_err());
}

fn check_trap_then_restart(mode: &str, timeout: Duration) {
    let mut plugins = RpcPlugins::new().with_timeout(timeout);
    plugins.add("echo", misbehaving(mode)).unwrap();
    let digest = null_digest();
    let input = sample_input(Fixed::Full { digest: &digest, value: Value::Null });
    let started = Instant::now();
    let mut ctx = plugins.context("echo").unwrap();
    assert!(ctx.step(&input).is_err(), "{mode}: the step must trap");
    assert!(started.elapsed() < Duration::from_secs(20), "{mode}: the host waited too long");
    // A dead session stays dead; a fresh context is a fresh process and answers the manifest.
    assert!(ctx.step(&input).is_err());
    assert!(plugins.context("echo").is_some(), "{mode}: no fresh context after the failure");
}

#[test]
fn a_crash_traps_the_step_and_a_fresh_context_works() {
    check_trap_then_restart("die", Duration::from_secs(10));
}

#[test]
fn a_hang_times_out() {
    check_trap_then_restart("hang", Duration::from_millis(500));
}

#[test]
fn an_oversize_frame_traps() {
    check_trap_then_restart("huge", Duration::from_secs(10));
}

#[test]
fn an_error_frame_ends_the_session() {
    check_trap_then_restart("error", Duration::from_secs(10));
}
