//! Native plugins: shared libraries that export `pparse_plugin_v1_<id>` (spec/abi-v1.md).
//!
//! Loading is: check the file is a library for this system and CPU (ELF, PE or Mach-O), `dlopen` or `LoadLibrary` it, resolve the one
//! entry symbol, call it, check the table's `abi_version`, then ask a fresh context for the
//! manifest and check its id. A library stays loaded for the life of the process: unloading a
//! Rust or C++ plugin can run destructors and thread-local cleanup that no longer exist, so the
//! host never calls `dlclose` (`FreeLibrary`). That is what lets the function table be `&'static`.
//!
//! Native plugins run in the host's process without a sandbox; a crash ends the host. Untrusted
//! plugins run as WASM or RPC.

use pparse_cbor::Limits;
use pparse_core::{Context, Plugins, Trap};
use pparse_msg::Manifest;
use std::collections::BTreeMap;
use std::ffi::{CString, c_void};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Files loaded so far, by path, as (device, inode), on Windows as the times of creation and last change. glibc answers a second `dlopen` of the same
/// path with the library it already has, so a replaced file would silently run the old code.
static LOADED: Mutex<BTreeMap<PathBuf, (u64, u64)>> = Mutex::new(BTreeMap::new());

/// The loader of the system: a library that stays loaded, and the address of a symbol.
#[cfg(unix)]
mod system {
    use super::*;
    use std::ffi::{CStr, c_char, c_int};
    use std::os::unix::fs::MetadataExt;

    #[cfg_attr(target_os = "linux", link(name = "dl"))]
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlerror() -> *mut c_char;
    }

    const RTLD_NOW: c_int = 2;
    const RTLD_LOCAL: c_int = if cfg!(target_os = "macos") { 4 } else { 0 };

    pub fn identity(meta: &std::fs::Metadata) -> (u64, u64) {
        (meta.dev(), meta.ino())
    }

    pub fn open(path: &Path) -> Result<*mut c_void, LoadError> {
        let c_path = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| LoadError::NotSharedObject)?;
        // SAFETY: `c_path` is a valid NUL-terminated string. dlopen has no other preconditions;
        // a library's initializers run here, which is the trust the host places in a native plugin.
        let handle = unsafe { dlopen(c_path.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
        if handle.is_null() { Err(LoadError::Dlopen(last_error())) } else { Ok(handle) }
    }

    pub fn symbol(handle: *mut c_void, name: &CStr) -> *mut c_void {
        // SAFETY: `handle` came from `open` and is never closed; the symbol name is NUL-terminated.
        unsafe { dlsym(handle, name.as_ptr()) }
    }

    fn last_error() -> String {
        // SAFETY: dlerror returns null or a NUL-terminated string valid until the next dl* call.
        let p = unsafe { dlerror() };
        if p.is_null() {
            return String::from("unknown error");
        }
        // SAFETY: as above; copied out immediately.
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::ffi::{CStr, c_char};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    /// Libraries that the plugin needs are looked for beside it and in the system's folders, not in the current one.
    const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x100;
    const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x1000;

    pub fn identity(meta: &std::fs::Metadata) -> (u64, u64) {
        (meta.creation_time(), meta.last_write_time())
    }

    pub fn open(path: &Path) -> Result<*mut c_void, LoadError> {
        // The search flags want a whole path.
        let mut wide: Vec<u16> = std::path::absolute(path)?.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(LoadError::NotSharedObject);
        }
        wide.push(0);
        // SAFETY: `wide` is a NUL-terminated string of UTF-16 units and the file handle is null as required. The library's
        // initializers run here, which is the trust the host places in a native plugin.
        let handle = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) };
        if handle.is_null() { Err(LoadError::Dlopen(std::io::Error::last_os_error().to_string())) } else { Ok(handle) }
    }

    pub fn symbol(handle: *mut c_void, name: &CStr) -> *mut c_void {
        // SAFETY: `handle` came from `open` and is never freed; the symbol name is NUL-terminated.
        unsafe { GetProcAddress(handle, name.as_ptr()) }
    }
}

/// `struct pparse_plugin_v1` of `pparse_plugin_v1.h`.
#[repr(C)]
/// The function table of the ABI (`struct pparse_plugin_v1`); only the platform layer reads it.
pub struct Table {
    abi_version: u32,
    new_context: extern "C" fn() -> u32,
    free_context: extern "C" fn(u32),
    alloc: extern "C" fn(u32, u32) -> u32,
    step: extern "C" fn(u32, u32, u32) -> u64,
    manifest: extern "C" fn(u32) -> u64,
    arena_base: extern "C" fn(u32) -> *mut u8,
}

/// Why a library was refused. `Display` gives the message for a user.
#[derive(Debug)]
pub enum LoadError {
    /// The file could not be read.
    Io(std::io::Error),
    /// The id is not `[a-z][a-z0-9_]{0,62}`.
    BadId,
    /// The file is not a shared library of this system.
    NotSharedObject,
    /// The file is for another word size or byte order.
    WrongClass,
    /// The file was built for another CPU (the numbers that the format has for them).
    WrongArchitecture { file: u32, host: u32 },
    /// It says that it is a library, but it is damaged.
    Damaged(&'static str),
    /// `dlopen` refused it; the loader's message.
    Dlopen(String),
    /// The library has no `pparse_plugin_v1_<id>` symbol.
    NoSymbol(String),
    /// The entry returned no table.
    NoTable,
    /// The table's `abi_version` is not 1.
    AbiVersion(u32),
    /// A table function is missing or the manifest could not be read from a fresh context.
    BadManifest,
    /// The manifest names another plugin or ABI version.
    ManifestMismatch,
    /// A different file was already loaded from this path in this process. A loaded library is
    /// never unloaded and the system loader would hand back the old one; restart to use the new file.
    Replaced,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Io(e) => write!(f, "cannot read the plugin file: {e}"),
            LoadError::BadId => write!(f, "plugin ids are lowercase letters, digits and underscores, starting with a letter, at most 63 characters"),
            LoadError::NotSharedObject => write!(f, "not {} for this system", if cfg!(windows) { "a 64-bit DLL" } else if cfg!(target_os = "macos") { "a 64-bit Mach-O library" } else { "an ELF shared object" }),
            LoadError::Damaged(m) => write!(f, "{m}"),
            LoadError::WrongClass => write!(f, "the plugin is not a 64-bit little-endian binary like this host"),
            LoadError::WrongArchitecture { file, host } => {
                write!(f, "the plugin was built for another CPU (machine {file}, this host is {host})")
            }
            LoadError::Dlopen(m) => write!(f, "the system loader refused the plugin: {m}"),
            LoadError::NoSymbol(s) => write!(f, "the library does not export {s}"),
            LoadError::NoTable => write!(f, "the plugin entry returned no function table"),
            LoadError::AbiVersion(v) => write!(f, "unsupported plugin ABI version {v} (this host speaks 1)"),
            LoadError::BadManifest => write!(f, "the plugin's manifest could not be read"),
            LoadError::ManifestMismatch => write!(f, "the manifest does not match the plugin id or ABI version"),
            LoadError::Replaced => write!(f, "a different file was already loaded from this path in this process (libraries are never unloaded); restart to use the new file"),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<std::io::Error> for LoadError {
    fn from(e: std::io::Error) -> Self {
        LoadError::Io(e)
    }
}

#[cfg(windows)]
use crate::object::{PE_HOST, pe_plugin_ids};
#[cfg(target_os = "macos")]
use crate::object::{MACHO_HOST, macho_plugin_ids};

/// The plugins that a library for this system and CPU exports, without loading it.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn own_plugin_ids(bytes: &[u8]) -> Result<Vec<String>, LoadError> {
    use crate::object::Refusal;
    #[cfg(windows)]
    let ids = pe_plugin_ids(bytes, PE_HOST);
    #[cfg(target_os = "macos")]
    let ids = macho_plugin_ids(bytes, MACHO_HOST);
    ids.map_err(|e| match e {
        Refusal::Not(m) if m.starts_with("its ") => LoadError::Damaged(m),
        Refusal::Not(_) => LoadError::NotSharedObject,
        Refusal::Machine { file, host } => LoadError::WrongArchitecture { file, host },
    })
}

/// Done before loading, so a wrong file gets a clear error instead of a loader message.
#[cfg(any(windows, target_os = "macos"))]
fn check(path: &Path) -> Result<(), LoadError> {
    own_plugin_ids(&std::fs::read(path)?).map(|_| ())
}

#[cfg(target_os = "linux")]
fn check(path: &Path) -> Result<(), LoadError> {
    use std::io::Read;
    let mut header = [0u8; 20];
    let n = std::fs::File::open(path)?.read(&mut header)?;
    check_elf(&header[..n])
}

#[cfg(target_os = "linux")]
#[cfg(target_arch = "x86_64")]
const HOST_MACHINE: u16 = 62;
#[cfg(target_os = "linux")]
#[cfg(target_arch = "aarch64")]
const HOST_MACHINE: u16 = 183;
#[cfg(target_os = "linux")]
#[cfg(target_arch = "riscv64")]
const HOST_MACHINE: u16 = 243;
#[cfg(target_os = "linux")]
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "riscv64")))]
const HOST_MACHINE: u16 = 0;

#[cfg(target_os = "linux")]
/// Check the ELF header: a 64-bit little-endian shared object for this CPU. Done before
/// `dlopen` so a wrong file gets a clear error instead of a loader message.
fn check_elf(header: &[u8]) -> Result<(), LoadError> {
    if header.len() < 20 || header[..4] != *b"\x7fELF" {
        return Err(LoadError::NotSharedObject);
    }
    if header[4] != 2 || header[5] != 1 {
        return Err(LoadError::WrongClass);
    }
    let kind = u16::from_le_bytes([header[16], header[17]]);
    if kind != 3 {
        return Err(LoadError::NotSharedObject);
    }
    let machine = u16::from_le_bytes([header[18], header[19]]);
    if machine != HOST_MACHINE {
        return Err(LoadError::WrongArchitecture { file: machine.into(), host: HOST_MACHINE.into() });
    }
    Ok(())
}

fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    !b.is_empty() && b.len() <= 63 && b[0].is_ascii_lowercase() && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// A loaded plugin library: its function table, id and version. Cheap to copy; the library is
/// never unloaded.
#[derive(Clone, Copy)]
pub struct NativeLibrary {
    table: &'static Table,
    id: &'static str,
    version: &'static str,
    manifest: &'static [u8],
}

impl std::fmt::Debug for NativeLibrary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NativeLibrary({} {})", self.id, self.version)
    }
}

impl NativeLibrary {
    /// Load `path`, expecting the plugin `id`.
    pub fn open(path: &Path, id: &str) -> Result<NativeLibrary, LoadError> {
        if !valid_id(id) {
            return Err(LoadError::BadId);
        }
        check(path)?;
        let identity = system::identity(&std::fs::metadata(path)?);
        {
            let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
            match loaded.get(path) {
                Some(prev) if *prev != identity => return Err(LoadError::Replaced),
                _ => {
                    loaded.insert(path.to_path_buf(), identity);
                }
            }
        }
        let handle = system::open(path)?;
        let symbol = format!("pparse_plugin_v1_{id}");
        let c_symbol = CString::new(symbol.clone()).map_err(|_| LoadError::BadId)?;
        let entry = system::symbol(handle, &c_symbol);
        if entry.is_null() {
            return Err(LoadError::NoSymbol(symbol));
        }
        // SAFETY: by the ABI the symbol is `const struct pparse_plugin_v1 *(*)(void)`.
        let entry: Entry = unsafe { std::mem::transmute::<*mut c_void, Entry>(entry) };
        NativeLibrary::from_entry(entry, Some(id))
    }

    /// A plugin from its entry function (a library's symbol, or a statically linked plugin's entry in the section
    /// `pparse_plugins`). With `id`, the manifest must name it.
    pub fn from_entry(entry: Entry, id: Option<&str>) -> Result<NativeLibrary, LoadError> {
        let table = entry();
        if table.is_null() {
            return Err(LoadError::NoTable);
        }
        // SAFETY: the ABI says the entry returns a pointer to an immutable table with static
        // storage duration; the library stays loaded (or is linked in) for the life of the process, so the
        // reference is valid for 'static. `abi_version` is read first so an unknown layout is
        // refused before any function pointer is used.
        let table: &'static Table = unsafe { &*table };
        if table.abi_version != 1 {
            return Err(LoadError::AbiVersion(table.abi_version));
        }
        let lib = NativeLibrary { table, id: "", version: "", manifest: &[] };
        let (manifest, manifest_id, version, abi) = lib.read_manifest()?;
        if id.is_some_and(|id| id != manifest_id) || abi != 1 || !valid_id(&manifest_id) {
            return Err(LoadError::ManifestMismatch);
        }
        Ok(NativeLibrary {
            id: Box::leak(manifest_id.into_boxed_str()),
            version: Box::leak(version.into_boxed_str()),
            manifest: Box::leak(manifest.into_boxed_slice()),
            ..lib
        })
    }

    /// The plugin id.
    pub fn id(&self) -> &str {
        self.id
    }

    /// The plugin version from its manifest.
    pub fn version(&self) -> &str {
        self.version
    }

    /// A fresh context, or `None` if the plugin could not make one.
    pub fn new_context(&self) -> Option<NativeContext> {
        let handle = (self.table.new_context)();
        (handle != 0).then_some(NativeContext { table: self.table, handle })
    }

    /// The manifest message the plugin reported, as bytes.
    pub fn manifest_bytes(&self) -> &[u8] {
        self.manifest
    }

    fn read_manifest(&self) -> Result<(Vec<u8>, String, String, u32), LoadError> {
        let ctx = self.new_context().ok_or(LoadError::BadManifest)?;
        let packed = (self.table.manifest)(ctx.handle);
        let bytes = ctx.read_packed(packed).ok_or(LoadError::BadManifest)?;
        let m = Manifest::decode(&bytes, &Limits::DEFAULT).map_err(|_| LoadError::BadManifest)?;
        let (id, version, abi) = (m.id.to_string(), m.version.to_string(), m.abi_version as u32);
        Ok((bytes, id, version, abi))
    }
}

/// One context of a native plugin: an arena the plugin owns. Freed on drop.
pub struct NativeContext {
    table: &'static Table,
    handle: u32,
}

impl NativeContext {
    /// Copy a packed `(offset << 32 | length)` result out of the arena.
    fn read_packed(&self, packed: u64) -> Option<Vec<u8>> {
        if packed == 0 {
            return None;
        }
        let (off, len) = ((packed >> 32) as usize, (packed & 0xffff_ffff) as usize);
        if off == 0 || len > (1 << 30) {
            return None;
        }
        // The arena may have moved during the call: read its base again.
        let base = (self.table.arena_base)(self.handle);
        if base.is_null() {
            return None;
        }
        // SAFETY: the ABI says the result lies inside the context's arena, which starts at `base`
        // and stays valid until the next alloc or free_context; we copy before either.
        Some(unsafe { std::slice::from_raw_parts(base.add(off), len) }.to_vec())
    }
}

impl Context for NativeContext {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let len = u32::try_from(input.len()).map_err(|_| Trap)?;
        let off = (self.table.alloc)(self.handle, len);
        if off == 0 {
            return Err(Trap);
        }
        // The arena may have moved during alloc: read its base after it.
        let base = (self.table.arena_base)(self.handle);
        if base.is_null() {
            return Err(Trap);
        }
        // SAFETY: `alloc` reserved `len` bytes at `off` in the arena that starts at `base`.
        unsafe { std::ptr::copy_nonoverlapping(input.as_ptr(), base.add(off as usize), input.len()) };
        let packed = (self.table.step)(self.handle, off, len);
        self.read_packed(packed).ok_or(Trap)
    }
}

impl Drop for NativeContext {
    fn drop(&mut self) {
        (self.table.free_context)(self.handle);
    }
}

/// The native plugins of a host, by plugin id. Parsers are named by plugin id.
#[derive(Default)]
pub struct NativePlugins {
    libs: BTreeMap<String, NativeLibrary>,
}

impl NativePlugins {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a plugin already loaded (a statically linked one).
    pub fn insert(&mut self, lib: NativeLibrary) {
        self.libs.insert(lib.id().to_string(), lib);
    }

    /// Load a library and register it under `id`.
    pub fn add(&mut self, path: &Path, id: &str) -> Result<&NativeLibrary, LoadError> {
        let lib = NativeLibrary::open(path, id)?;
        Ok(self.libs.entry(id.to_string()).insert_entry(lib).into_mut())
    }
}

impl Plugins for NativePlugins {
    fn version(&self, parser: &str) -> Option<String> {
        self.libs.get(parser).map(|l| l.version().to_string())
    }

    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        Some(Box::new(self.libs.get(parser)?.new_context()?))
    }
}

/// The entry function of a plugin: `const struct pparse_plugin_v1 *(*)(void)`.
pub type Entry = extern "C" fn() -> *const Table;

/// The plugins linked into this binary (plan 8.8): the entries in the section `pparse_plugins`, each loaded, with the ones that
/// fail. A plugin object is made by a partial link that keeps only its entry symbol global (tools/static/link.sh); the host links
/// the objects in and finds them here without generated code.
#[cfg(all(feature = "static-plugins", target_os = "linux"))]
pub fn static_plugins() -> (Vec<NativeLibrary>, Vec<String>) {
    // The host's own entry, null, so that the section and its bounds exist when no plugin is linked in.
    #[used]
    #[unsafe(link_section = "pparse_plugins")]
    static NONE: Option<Entry> = None;
    unsafe extern "C" {
        static __start_pparse_plugins: Option<Entry>;
        static __stop_pparse_plugins: Option<Entry>;
    }
    let _ = &NONE;
    // SAFETY: the linker defines both bounds of the section, which holds only `Option<Entry>` values (the plugins' entries, put
    // there by pparse-sdk's glue, and the host's null), so the range is a valid slice of them for the life of the process.
    let entries: &[Option<Entry>] = unsafe {
        let start = &raw const __start_pparse_plugins;
        let stop = &raw const __stop_pparse_plugins;
        std::slice::from_raw_parts(start, (stop as usize - start as usize) / std::mem::size_of::<Option<Entry>>())
    };
    let (mut ok, mut failed) = (Vec::new(), Vec::new());
    for entry in entries.iter().flatten() {
        match NativeLibrary::from_entry(*entry, None) {
            Ok(lib) if !ok.iter().any(|l: &NativeLibrary| l.id() == lib.id()) => ok.push(lib),
            Ok(lib) => failed.push(format!("{} is linked in twice", lib.id())),
            Err(e) => failed.push(e.to_string()),
        }
    }
    (ok, failed)
}
