//! WASM plugins (build feature `wasm-wasmi`), on the engine of `pparse-wasm`, which is set to exactly the pparse WASM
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
use pparse_wasm::{Bounds, Export, Instance, Kind, Module, Refused};
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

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

const BOUNDS: Bounds = Bounds { fuel: STEP_FUEL, memory: MAX_MEMORY, table: usize::MAX };

/// A validated module with no imports and the required exports. Cheap to clone.
#[derive(Clone)]
pub struct WasmModule {
    module: Arc<dyn Module>,
    id: String,
    version: String,
    manifest: Arc<[u8]>,
}

struct Funcs {
    free: Export,
    alloc: Export,
    step: Export,
    manifest: Export,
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
        let module = pparse_wasm::engine().module(bytes).map_err(|e| match e {
            Refused::Invalid(text) => WasmError::Invalid(text),
            Refused::Imports { count, .. } => WasmError::Imports(count),
        })?;
        let m = WasmModule { module: module.into(), id: String::new(), version: String::new(), manifest: Arc::from(&[][..]) };
        let mut ctx = m.new_context_checked()?;
        let packed = ctx.instance.call(ctx.funcs.manifest, &[ctx.handle]).map_err(|_| WasmError::BadManifest)?;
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
        let mut instance = self.module.instance(BOUNDS).map_err(|e| WasmError::Invalid(e.text))?;
        if !instance.has_memory() {
            return Err(WasmError::Export("memory"));
        }
        let mut export = |name, arguments, result| instance.export(name, arguments, result).ok_or(WasmError::Export(name));
        let version = export("pparse_abi_version", 0, Kind::I32)?;
        let new = export("pparse_new", 0, Kind::I32)?;
        let funcs = Funcs {
            free: export("pparse_free", 1, Kind::Nothing)?,
            alloc: export("pparse_alloc", 2, Kind::I32)?,
            step: export("pparse_step", 3, Kind::I64)?,
            manifest: export("pparse_manifest", 1, Kind::I64)?,
        };
        let v = instance.call(version, &[]).map_err(|_| WasmError::AbiVersion(0))? as i32;
        if v != 1 {
            return Err(WasmError::AbiVersion(v));
        }
        let handle = instance.call(new, &[]).map_err(|_| WasmError::BadManifest)? as i32;
        if handle == 0 {
            return Err(WasmError::BadManifest);
        }
        Ok(WasmContext { instance, funcs, handle, dead: false })
    }
}

/// One wasm instance holding one plugin context.
pub struct WasmContext {
    instance: Box<dyn Instance>,
    funcs: Funcs,
    handle: i32,
    dead: bool,
}

impl WasmContext {
    /// Copy a packed `(offset << 32 | length)` result out of linear memory.
    fn read(&self, packed: i64) -> Option<Vec<u8>> {
        let packed = packed as u64;
        if packed == 0 {
            return None;
        }
        let (off, len) = ((packed >> 32) as usize, (packed & 0xffff_ffff) as usize);
        if off == 0 { None } else { self.instance.read(off, len) }
    }

    fn run(&mut self, input: &[u8]) -> Option<Vec<u8>> {
        let len = i32::try_from(input.len()).ok()?;
        self.instance.refuel();
        let off = self.instance.call(self.funcs.alloc, &[self.handle, len]).ok()? as i32;
        if off <= 0 || !self.instance.write(off as usize, input) {
            return None;
        }
        let packed = self.instance.call(self.funcs.step, &[self.handle, off, len]).ok()?;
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
            let _ = self.instance.call(self.funcs.free, &[self.handle]);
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
