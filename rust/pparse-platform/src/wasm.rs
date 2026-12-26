//! WASM plugins on wasmi (build feature `wasm-wasmi`), configured to exactly the pparse WASM
//! profile (spec/wasm-profile.md).
//!
//! Loading validates the module under the profile, rejects any import (so a plugin has no way out
//! of its linear memory), checks the exports and their signatures, and reads the manifest from a
//! fresh instance. A context is one instance. Fuel is a safety net against runaway code, separate
//! from the host's step budget. After a trap the instance is dead (its memory may be inconsistent);
//! the driver's retry asks for a fresh context, which is a fresh instance.

use pparse_cbor::Limits;
use pparse_core::{Context, Plugins, Trap};
use pparse_msg::Manifest;
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use wasmi::{Config, Engine, Instance, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TypedFunc};

/// Fuel a single step may burn (roughly instructions). A runaway loop traps instead of hanging
/// the host; real budgets are the host's `substeps`/`ops`/`bytes`.
pub const STEP_FUEL: u64 = 1 << 34;

/// Most linear memory one instance may grow to.
pub const MAX_MEMORY: usize = 256 << 20;

/// Why a module was refused.
#[derive(Debug)]
pub enum WasmError {
    Io(std::io::Error),
    /// Not valid WebAssembly under the pparse profile; the engine's message.
    Invalid(String),
    /// The module declares imports (the profile allows none).
    Imports(usize),
    /// A required export is missing or has the wrong type.
    Export(&'static str),
    /// `pparse_abi_version` did not return 1.
    AbiVersion(i32),
    /// The manifest could not be read from a fresh instance.
    BadManifest,
    /// The manifest names another plugin id or ABI version.
    ManifestMismatch,
    BadId,
}

impl fmt::Display for WasmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WasmError::Io(e) => write!(f, "cannot read the module: {e}"),
            WasmError::Invalid(m) => write!(f, "not a valid module under the pparse WASM profile: {m}"),
            WasmError::Imports(n) => write!(f, "the module declares {n} import(s); pparse plugins import nothing"),
            WasmError::Export(name) => write!(f, "the module does not export {name} with the expected type"),
            WasmError::AbiVersion(v) => write!(f, "unsupported plugin ABI version {v} (this host speaks 1)"),
            WasmError::BadManifest => write!(f, "the plugin's manifest could not be read"),
            WasmError::ManifestMismatch => write!(f, "the manifest does not match the plugin id or ABI version"),
            WasmError::BadId => write!(f, "invalid plugin id"),
        }
    }
}

impl std::error::Error for WasmError {}

/// The engine configured to exactly the profile: MVP plus mutable globals, sign extension,
/// non-trapping float-to-int, bulk memory and multi-value. SIMD and memory64 are off by building
/// wasmi without its `simd` and `memory64` features.
fn engine() -> Engine {
    let mut config = Config::default();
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
        .wasm_wide_arithmetic(false)
        .consume_fuel(true);
    Engine::new(&config)
}

/// A validated module with no imports and the required exports. Cheap to clone.
#[derive(Clone)]
pub struct WasmModule {
    module: Module,
    id: String,
    version: String,
    manifest: std::sync::Arc<[u8]>,
}

struct Funcs {
    new: TypedFunc<(), i32>,
    free: TypedFunc<i32, ()>,
    alloc: TypedFunc<(i32, i32), i32>,
    step: TypedFunc<(i32, i32, i32), i64>,
    manifest: TypedFunc<i32, i64>,
    memory: Memory,
}

impl WasmModule {
    pub fn from_file(path: &Path, id: &str) -> Result<WasmModule, WasmError> {
        Self::from_bytes(&std::fs::read(path).map_err(WasmError::Io)?, id)
    }

    /// Validate `bytes` and check it is the plugin `id`.
    pub fn from_bytes(bytes: &[u8], id: &str) -> Result<WasmModule, WasmError> {
        if id.is_empty() || id.len() > 63 {
            return Err(WasmError::BadId);
        }
        let m = Self::open(bytes)?;
        if m.id != id {
            return Err(WasmError::ManifestMismatch);
        }
        Ok(m)
    }

    /// Validate `bytes` and take the plugin id from its manifest (discovery).
    pub fn open(bytes: &[u8]) -> Result<WasmModule, WasmError> {
        let module = Module::new(&engine(), bytes).map_err(|e| WasmError::Invalid(first_line(&e.to_string())))?;
        let n = module.imports().count();
        if n != 0 {
            return Err(WasmError::Imports(n));
        }
        let m = WasmModule { module, id: String::new(), version: String::new(), manifest: std::sync::Arc::from(&[][..]) };
        let mut ctx = m.new_context_checked()?;
        let packed = ctx.funcs.manifest.call(&mut ctx.store, ctx.handle).map_err(|_| WasmError::BadManifest)?;
        let manifest = ctx.read(packed).ok_or(WasmError::BadManifest)?;
        let parsed = Manifest::decode(&manifest, &Limits::DEFAULT).map_err(|_| WasmError::BadManifest)?;
        if parsed.abi_version != 1 {
            return Err(WasmError::ManifestMismatch);
        }
        let (id, version) = (parsed.id.to_string(), parsed.version.to_string());
        Ok(WasmModule { id, version, manifest: manifest.into(), ..m })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    /// The manifest message the plugin reported, as bytes.
    pub fn manifest_bytes(&self) -> &[u8] {
        &self.manifest
    }

    /// A fresh instance and context.
    pub fn new_context(&self) -> Option<WasmContext> {
        self.new_context_checked().ok()
    }

    fn new_context_checked(&self) -> Result<WasmContext, WasmError> {
        let engine = self.module.engine();
        let limits = StoreLimitsBuilder::new().memory_size(MAX_MEMORY).instances(1).memories(1).tables(1).trap_on_grow_failure(false).build();
        let mut store = Store::new(engine, limits);
        store.limiter(|l: &mut StoreLimits| l);
        store.set_fuel(STEP_FUEL).map_err(|_| WasmError::Export("fuel"))?;
        let instance: Instance =
            Linker::<StoreLimits>::new(engine).instantiate_and_start(&mut store, &self.module).map_err(|e| WasmError::Invalid(first_line(&e.to_string())))?;
        let memory = instance.get_memory(&store, "memory").ok_or(WasmError::Export("memory"))?;
        let version: TypedFunc<(), i32> =
            instance.get_typed_func(&store, "pparse_abi_version").map_err(|_| WasmError::Export("pparse_abi_version"))?;
        let funcs = Funcs {
            new: instance.get_typed_func(&store, "pparse_new").map_err(|_| WasmError::Export("pparse_new"))?,
            free: instance.get_typed_func(&store, "pparse_free").map_err(|_| WasmError::Export("pparse_free"))?,
            alloc: instance.get_typed_func(&store, "pparse_alloc").map_err(|_| WasmError::Export("pparse_alloc"))?,
            step: instance.get_typed_func(&store, "pparse_step").map_err(|_| WasmError::Export("pparse_step"))?,
            manifest: instance.get_typed_func(&store, "pparse_manifest").map_err(|_| WasmError::Export("pparse_manifest"))?,
            memory,
        };
        let v = version.call(&mut store, ()).map_err(|_| WasmError::AbiVersion(0))?;
        if v != 1 {
            return Err(WasmError::AbiVersion(v));
        }
        let handle = funcs.new.call(&mut store, ()).map_err(|_| WasmError::BadManifest)?;
        if handle == 0 {
            return Err(WasmError::BadManifest);
        }
        Ok(WasmContext { store, funcs, handle, dead: false })
    }
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").to_string()
}

/// One wasm instance holding one plugin context.
pub struct WasmContext {
    store: Store<StoreLimits>,
    funcs: Funcs,
    handle: i32,
    dead: bool,
}

impl WasmContext {
    /// Copy a packed `(offset << 32 | length)` result out of linear memory.
    fn read(&mut self, packed: i64) -> Option<Vec<u8>> {
        let packed = packed as u64;
        if packed == 0 {
            return None;
        }
        let (off, len) = ((packed >> 32) as usize, (packed & 0xffff_ffff) as usize);
        if off == 0 || len > (1 << 30) || off.checked_add(len)? > self.funcs.memory.data_size(&self.store) {
            return None;
        }
        let mut out = vec![0u8; len];
        self.funcs.memory.read(&self.store, off, &mut out).ok()?;
        Some(out)
    }

    fn run(&mut self, input: &[u8]) -> Option<Vec<u8>> {
        let len = i32::try_from(input.len()).ok()?;
        self.store.set_fuel(STEP_FUEL).ok()?;
        let off = self.funcs.alloc.call(&mut self.store, (self.handle, len)).ok()?;
        if off <= 0 {
            return None;
        }
        self.funcs.memory.write(&mut self.store, off as usize, input).ok()?;
        let packed = self.funcs.step.call(&mut self.store, (self.handle, off, len)).ok()?;
        self.read(packed)
    }
}

impl Context for WasmContext {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        if self.dead {
            return Err(Trap);
        }
        // A trap, a refusal or a bad result all end this instance: nothing it holds can be trusted.
        match self.run(input) {
            Some(out) => Ok(out),
            None => {
                self.dead = true;
                Err(Trap)
            }
        }
    }
}

impl Drop for WasmContext {
    fn drop(&mut self) {
        if !self.dead {
            let _ = self.funcs.free.call(&mut self.store, self.handle);
        }
    }
}

/// The WASM plugins of a host, by plugin id. Parsers are named by plugin id.
#[derive(Default)]
pub struct WasmPlugins {
    modules: BTreeMap<String, WasmModule>,
}

impl WasmPlugins {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, module: WasmModule) {
        self.modules.insert(module.id().to_string(), module);
    }
}

impl Plugins for WasmPlugins {
    fn version(&self, parser: &str) -> Option<String> {
        self.modules.get(parser).map(|m| m.version().to_string())
    }

    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        Some(Box::new(self.modules.get(parser)?.new_context()?))
    }
}
