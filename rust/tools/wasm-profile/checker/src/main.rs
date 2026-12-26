//! Check modules against the pparse WASM profile (spec/wasm-profile.md) with
//! wasmi and wasmtime configured to exactly the profile, plus the host's
//! no-imports rule. Arguments: `accept:PATH` or `reject:PATH` (.wasm or .wat).
//! Exits 1 if any module is not judged as expected by both runtimes.
use std::process::ExitCode;

fn wasmi_engine() -> wasmi::Engine {
    let mut config = wasmi::Config::default();
    config
        .wasm_mutable_global(true)
        .wasm_sign_extension(true)
        .wasm_saturating_float_to_int(true)
        .wasm_multi_value(true)
        .wasm_bulk_memory(true)
        .wasm_reference_types(false)
        .wasm_multi_memory(false)
        .wasm_tail_call(false)
        .wasm_extended_const(false)
        .wasm_custom_page_sizes(false)
        .wasm_memory64(false)
        .wasm_wide_arithmetic(false);
    wasmi::Engine::new(&config)
}

fn wasmtime_engine() -> wasmtime::Engine {
    let mut config = wasmtime::Config::new();
    config
        .wasm_bulk_memory(true)
        .wasm_multi_value(true)
        .wasm_simd(false)
        .wasm_relaxed_simd(false)
        .wasm_threads(false)
        .wasm_memory64(false)
        .wasm_multi_memory(false)
        .wasm_reference_types(false)
        .wasm_function_references(false)
        .wasm_gc(false)
        .wasm_tail_call(false)
        .wasm_extended_const(false)
        .wasm_custom_page_sizes(false)
        .wasm_wide_arithmetic(false);
    wasmtime::Engine::new(&config).expect("wasmtime config")
}

/// The host's own rule, checked before instantiation: no imports at all.
fn wasmi_accepts(engine: &wasmi::Engine, bytes: &[u8]) -> Result<(), String> {
    let module = wasmi::Module::new(engine, bytes).map_err(|e| e.to_string())?;
    match module.imports().count() {
        0 => Ok(()),
        n => Err(format!("{n} import(s)")),
    }
}

fn wasmtime_accepts(engine: &wasmtime::Engine, bytes: &[u8]) -> Result<(), String> {
    let module = wasmtime::Module::new(engine, bytes).map_err(|e| e.to_string())?;
    match module.imports().count() {
        0 => Ok(()),
        n => Err(format!("{n} import(s)")),
    }
}

fn main() -> ExitCode {
    let (wasmi, wasmtime) = (wasmi_engine(), wasmtime_engine());
    let mut failed = false;
    for argument in std::env::args().skip(1) {
        let (expect, path) = argument.split_once(':').expect("accept:PATH or reject:PATH");
        let source = std::fs::read(path).expect("read module");
        let bytes = if path.ends_with(".wat") { wat::parse_bytes(&source).expect("wat").into_owned() } else { source };
        let want = expect == "accept";
        for (runtime, result) in [("wasmi", wasmi_accepts(&wasmi, &bytes)), ("wasmtime", wasmtime_accepts(&wasmtime, &bytes))] {
            let ok = result.is_ok() == want;
            failed |= !ok;
            let reason = result.err().map(|e| e.lines().next().unwrap_or("").to_string()).unwrap_or_default();
            println!("{} {runtime:8} {expect} {path} {reason}", if ok { "ok  " } else { "FAIL" });
        }
    }
    if failed { ExitCode::from(1) } else { ExitCode::SUCCESS }
}
