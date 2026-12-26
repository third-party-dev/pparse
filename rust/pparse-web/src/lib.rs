//! pparse in a browser (yannt-bf5g; plan 10): the host core (store, driver, scanner) compiled to `wasm32v1-none`, with the platform
//! layer supplied by the embedder through imports. The embedder is JavaScript: `web/pparse.mjs` gives the bytes of the source (a
//! File, an ArrayBuffer, or ranges fetched over HTTP in a Worker) and instantiates the WASM plugins, one instance per context, as
//! the native host does on wasmi.
//!
//! Imports, module `pparse`:
//! - `source_read(offset: u64, length: u32, dst: *mut u8) -> u32`: copy up to `length` bytes of the source at `offset`; how many.
//! - `plugin_new(name, name_len) -> i32`: a fresh context of the plugin with that id; negative if there is none.
//! - `plugin_step(handle, input, input_len) -> i32`: run one step; the length of its output, negative for a trap.
//! - `plugin_take(handle, dst)`: copy the output of the last step.
//! - `plugin_free(handle)`.
//!
//! Exports: `pparse_web_alloc`, `pparse_web_free`, `pparse_web_add_manifest` (one per plugin, before parsing), `pparse_web_parse`
//! and `pparse_web_dump` (the binary dump of the last parse, as `--dump bin` writes it).
#![cfg_attr(target_arch = "wasm32", no_std)]
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code, unused_imports))]

extern crate alloc;

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use pparse_cbor::Limits;
use pparse_core::{Config, Context, Driver, EndState, Extent, PluginProber, Plugins, RunState, Sample, ScanPolicy, Scanner, SourceKind, Sources, Store, Trap};
use pparse_msg::Manifest;

#[cfg(target_arch = "wasm32")]
mod imports {
    #[link(wasm_import_module = "pparse")]
    unsafe extern "C" {
        pub fn source_read(offset: u64, length: u32, dst: *mut u8) -> u32;
        pub fn plugin_new(name: *const u8, name_len: u32) -> i32;
        pub fn plugin_step(handle: i32, input: *const u8, input_len: u32) -> i32;
        pub fn plugin_take(handle: i32, dst: *mut u8);
        pub fn plugin_free(handle: i32);
    }
}

/// The one source: the file the embedder holds.
struct WebSource {
    id: u64,
    length: u64,
}

impl Sources for WebSource {
    fn read(&mut self, range: Extent) -> Option<Vec<u8>> {
        let got = self.read_up_to(range);
        (got.len() as u64 == range.length).then_some(got)
    }

    fn read_up_to(&mut self, range: Extent) -> Vec<u8> {
        if range.source != self.id || range.offset >= self.length {
            return Vec::new();
        }
        let n = range.length.min(self.length - range.offset).min(u32::MAX as u64) as usize;
        let mut buf = vec![0u8; n];
        #[cfg(target_arch = "wasm32")]
        // SAFETY: `buf` has room for `n` bytes; the embedder writes at most that many.
        let got = unsafe { imports::source_read(range.offset, n as u32, buf.as_mut_ptr()) } as usize;
        #[cfg(not(target_arch = "wasm32"))]
        let got = 0;
        buf.truncate(got.min(n));
        buf
    }
}

/// A plugin context in the embedder.
struct WebContext {
    handle: i32,
    dead: bool,
}

impl Context for WebContext {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        if self.dead {
            return Err(Trap);
        }
        #[cfg(target_arch = "wasm32")]
        {
            // SAFETY: `input` is valid for its length; the output buffer has the length the embedder reported.
            let n = unsafe { imports::plugin_step(self.handle, input.as_ptr(), input.len() as u32) };
            if n < 0 {
                self.dead = true;
                return Err(Trap);
            }
            let mut out = vec![0u8; n as usize];
            unsafe { imports::plugin_take(self.handle, out.as_mut_ptr()) };
            Ok(out)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = input;
            Err(Trap)
        }
    }
}

impl Drop for WebContext {
    fn drop(&mut self) {
        #[cfg(target_arch = "wasm32")]
        // SAFETY: the handle came from plugin_new and is freed once.
        unsafe {
            imports::plugin_free(self.handle)
        };
    }
}

/// The plugins the embedder registered: id, version, manifest.
#[derive(Default)]
struct WebPlugins {
    list: Vec<(String, String)>,
    /// Of the codecs that take several.
    inputs: Vec<(String, u64)>,
    scanner: Option<Rc<Scanner>>,
}

impl Plugins for WebPlugins {
    fn version(&self, parser: &str) -> Option<String> {
        self.list.iter().find(|(id, _)| id == parser).map(|(_, v)| v.clone())
    }

    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        self.version(parser)?;
        #[cfg(target_arch = "wasm32")]
        {
            // SAFETY: the name is valid UTF-8 for its length.
            let handle = unsafe { imports::plugin_new(parser.as_ptr(), parser.len() as u32) };
            (handle >= 0).then(|| Box::new(WebContext { handle, dead: false }) as Box<dyn Context>)
        }
        #[cfg(not(target_arch = "wasm32"))]
        None
    }

    fn scanner(&self) -> Option<Rc<Scanner>> {
        self.scanner.clone()
    }

    fn inputs(&self, codec: &str) -> u64 {
        self.inputs.iter().find(|(id, _)| id == codec).map_or(1, |(_, n)| *n)
    }
}

struct State {
    plugins: WebPlugins,
    manifests: Vec<Vec<u8>>,
    dump: Vec<u8>,
}

struct Global(core::cell::UnsafeCell<Option<State>>);
// SAFETY: this module is single-threaded (wasm32v1-none has no threads); exports never run reentrantly.
unsafe impl Sync for Global {}
static STATE: Global = Global(core::cell::UnsafeCell::new(None));

fn state() -> &'static mut State {
    // SAFETY: see Global; every export takes the state once and does not call another export.
    let s = unsafe { &mut *STATE.0.get() };
    s.get_or_insert_with(|| State { plugins: WebPlugins::default(), manifests: Vec::new(), dump: Vec::new() })
}

fn slice<'a>(ptr: *const u8, len: u32) -> &'a [u8] {
    if len == 0 {
        return &[];
    }
    // SAFETY: the embedder passes memory it got from pparse_web_alloc (or the module's own), valid for `len` bytes.
    unsafe { core::slice::from_raw_parts(ptr, len as usize) }
}

/// Memory for the embedder to write into: `len` bytes, freed with `pparse_web_free`.
#[unsafe(no_mangle)]
pub extern "C" fn pparse_web_alloc(len: u32) -> *mut u8 {
    let mut v = vec![0u8; len.max(1) as usize];
    let p = v.as_mut_ptr();
    core::mem::forget(v);
    p
}

#[unsafe(no_mangle)]
pub extern "C" fn pparse_web_free(ptr: *mut u8, len: u32) {
    // SAFETY: `ptr` and `len` are what pparse_web_alloc returned and was given.
    drop(unsafe { Vec::from_raw_parts(ptr, len.max(1) as usize, len.max(1) as usize) });
}

/// Register a plugin by its manifest (the bytes its `pparse_manifest` returns). 0, or -1 if it does not decode.
#[unsafe(no_mangle)]
pub extern "C" fn pparse_web_add_manifest(ptr: *const u8, len: u32) -> i32 {
    let bytes = slice(ptr, len).to_vec();
    let Ok(m) = Manifest::decode(&bytes, &Limits::DEFAULT) else { return -1 };
    let st = state();
    st.plugins.list.retain(|(id, _)| id != m.id);
    st.plugins.list.push((m.id.to_string(), m.version.to_string()));
    st.plugins.inputs.retain(|(id, _)| id != m.id);
    st.plugins.inputs.push((m.id.to_string(), m.inputs));
    st.manifests.push(bytes.clone());
    let mut scanner = Scanner::new();
    for b in &st.manifests {
        if let Ok(m) = Manifest::decode(b, &Limits::DEFAULT) {
            scanner.add_manifest(&m);
        }
    }
    st.plugins.scanner = Some(Rc::new(scanner));
    0
}

/// Parse the source: `unipath` names it in the store (`file:///NAME`), `name` is used to identify it, and `parser`, when not empty,
/// is the parser or profile to use instead. Returns 0 when the parse is done, 1 when it failed, 3 when it waits for more of the
/// source; -1 when nothing identifies it, -2 when several parsers do, -3 when the parser named is not known, -4 when it cannot be
/// opened. The dump is then read with `pparse_web_dump`.
#[unsafe(no_mangle)]
pub extern "C" fn pparse_web_parse(unipath: *const u8, unipath_len: u32, name: *const u8, name_len: u32, parser: *const u8, parser_len: u32, length: u64) -> i32 {
    let (Ok(unipath), Ok(name), Ok(parser)) =
        (core::str::from_utf8(slice(unipath, unipath_len)), core::str::from_utf8(slice(name, name_len)), core::str::from_utf8(slice(parser, parser_len)))
    else {
        return -4;
    };
    let st = state();
    st.dump.clear();
    let scanner = st.plugins.scanner.clone().unwrap_or_else(|| Rc::new(Scanner::new()));
    let mut store = Store::new();
    let id = store.source_add(unipath, SourceKind::File, EndState::Final(length));
    let mut sources = WebSource { id, length };
    let span = Extent { source: id, offset: 0, length };
    let mut plugins = core::mem::take(&mut st.plugins);
    let chosen = if parser.is_empty() {
        let want = (scanner.sample_len().clamp(16, 1 << 16) as u64).min(length);
        let head = sources.read_up_to(Extent { source: id, offset: 0, length: want });
        let mut bundle_file = |_: &pparse_core::Entry| None;
        let mut prober = PluginProber { plugins: &mut plugins, sources: &mut sources, span, bundle_file: &mut bundle_file };
        let mut winners = scanner.identify(&Sample { name, head: &head }, &mut prober);
        match winners.len() {
            1 => Ok(winners.remove(0)),
            0 => Err(-1),
            _ => Err(-2),
        }
    } else {
        scanner.match_for(parser).ok_or(-3)
    };
    let m = match chosen {
        Ok(m) => m,
        Err(code) => {
            st.plugins = plugins;
            return code;
        }
    };
    let mut driver = Driver::new(store, plugins, sources, ScanPolicy::default(), Config::default());
    let mut bundle_file = |_: &str| None;
    let result = scanner.open(&mut driver, &m, span, &mut bundle_file).and_then(|(root, state)| if state == RunState::Idle { driver.load_all(root) } else { Ok(state) });
    let (store, plugins, _) = driver.into_parts();
    st.plugins = plugins;
    let Ok(state) = result else { return -4 };
    st.dump = store.dump();
    match state {
        RunState::Done => 0,
        RunState::Failed => 1,
        _ => 3,
    }
}

/// The binary dump of the last parse: `offset << 32 | length` in this module's memory, valid until the next parse.
#[unsafe(no_mangle)]
pub extern "C" fn pparse_web_dump() -> u64 {
    let d = &state().dump;
    ((d.as_ptr() as u64) << 32) | d.len() as u64
}

#[cfg(target_arch = "wasm32")]
#[global_allocator]
static ALLOC: pparse_sdk::glue::WasmAlloc = pparse_sdk::glue::WasmAlloc::new();

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}
