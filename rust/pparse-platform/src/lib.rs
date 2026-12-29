//! Platform integration for pparse: byte sources for the host core.
//!
//! The core is `no_std`; everything that touches the operating system lives here. Sources are
//! reads at an offset: in-memory bytes, a file read with `pread`, a resource on a web server read in byte ranges, and a read-only memory
//! mapping. A growing file reports a pending end until it is sealed. Ranges the core is about
//! to read can be prefetched in coalesced batches.
//!
//! This crate holds the only `unsafe` code of the host: the `mmap` call and the slice over it
//! (module `mmap`), and loading native plugins (module `native`).
#![deny(unsafe_code)]

mod http;
mod remote;
pub mod memory;
pub mod source;
#[cfg(feature = "plugin-signatures")]
mod signature;

#[cfg(all(unix, target_pointer_width = "64"))]
#[allow(unsafe_code)]
mod mmap;

#[cfg(all(unix, target_pointer_width = "64"))]
pub use mmap::Mmap;

#[cfg(feature = "wasm-wasmi")]
mod wasm;
#[cfg(feature = "wasm-wasmi")]
pub use wasm::{MAX_MEMORY, STEP_FUEL, WasmContext, WasmError, WasmModule, WasmPlugins};

/// A new random UUID (version 4). The randomness is that which the standard library asks the system for when it seeds its hash
/// tables; the time and the process are mixed in. It has to be unique, not secret.
pub fn new_uuid() -> pparse_digest::Uuid {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let mut h = pparse_digest::Sha256::new();
    for _ in 0..4 {
        h.update(&RandomState::new().build_hasher().finish().to_le_bytes());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    h.update(&now.to_le_bytes());
    h.update(&std::process::id().to_le_bytes());
    let mut b = [0; 16];
    b.copy_from_slice(&h.finalize()[..16]);
    pparse_digest::Uuid::v4(b)
}

/// Have the allocator give large blocks back to the system when they are freed. glibc raises the size from which it does that with
/// each one, up to 32 MiB, and what is smaller stays in pieces between others: after a few hundred streams of all sizes, that was a
/// fifth of the memory of a hunt.
pub fn give_back_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[allow(unsafe_code)]
    {
        unsafe extern "C" {
            fn mallopt(param: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
        }
        const M_MMAP_THRESHOLD: std::ffi::c_int = -3;
        // SAFETY: it only sets a number of the allocator, under its lock.
        unsafe { mallopt(M_MMAP_THRESHOLD, 1 << 20) };
    }
}

mod discovery;
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
mod elf;
mod object;
mod rpc;
pub use discovery::{plugins_beside, BundleInfo, Discovery, DiscoveryStats, PluginInfo, PluginSet, PluginSource, ProfileInfo, ProfileSource, Registry, Skipped, SourceId};
pub use remote::{INDEX as REMOTE_INDEX, RemoteSource};
pub use rpc::{FRAME_CAP, read_frame, write_frame, RpcCommand, RpcContext, RpcError, RpcPlugins};

#[cfg(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64"))]
#[allow(unsafe_code)]
mod native;

#[cfg(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64"))]
pub use native::{Entry, LoadError, NativeLibrary, NativePlugins};

use pparse_core::{EndState, Extent, SourceKind, Sources, Store};
use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::Path;

/// Positional reads from something with a length.
pub trait ReadAt {
    /// The current length in bytes.
    fn len(&self) -> io::Result<u64>;
    /// Read into `buf` at `offset`; returns how many bytes were read (0 at or past the end).
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
}

impl ReadAt for Vec<u8> {
    fn len(&self) -> io::Result<u64> {
        Ok(<[u8]>::len(self) as u64)
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let start = (offset as usize).min(<[u8]>::len(self));
        let n = buf.len().min(<[u8]>::len(self) - start);
        buf[..n].copy_from_slice(&self[start..start + n]);
        Ok(n)
    }
}

#[cfg(unix)]
impl ReadAt for File {
    fn len(&self) -> io::Result<u64> {
        let m = self.metadata()?;
        // A disk says 0 there.
        if m.is_file() { Ok(m.len()) } else { io::Seek::seek(&mut &*self, io::SeekFrom::End(0)) }
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        std::os::unix::fs::FileExt::read_at(self, buf, offset)
    }
}

#[cfg(windows)]
impl ReadAt for File {
    fn len(&self) -> io::Result<u64> {
        Ok(self.metadata()?.len())
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        // Behind the end it is an error (ERROR_HANDLE_EOF).
        std::os::windows::fs::FileExt::seek_read(self, buf, offset).or_else(|e| if e.raw_os_error() == Some(38) { Ok(0) } else { Err(e) })
    }
}

#[cfg(all(unix, target_pointer_width = "64"))]
impl ReadAt for Mmap {
    fn len(&self) -> io::Result<u64> {
        Ok(self.as_slice().len() as u64)
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let s = self.as_slice();
        let start = (offset as usize).min(s.len());
        let n = buf.len().min(s.len() - start);
        buf[..n].copy_from_slice(&s[start..start + n]);
        Ok(n)
    }
}

/// Bytes read from sources by this process (every read of a reader, including prefetch).
static BYTES_READ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many bytes sources have been read for so far (for `pparse --stats` and the lazy-parse tests).
pub fn bytes_read() -> u64 {
    BYTES_READ.load(std::sync::atomic::Ordering::Relaxed)
}

/// Count bytes the host reads itself (identification).
pub fn count_read(n: u64) {
    BYTES_READ.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
}

/// Block size of the small-read cache.
const BLOCK: u64 = 64 << 10;
/// The block read after a jump: a read far from the last one (a parser that skips the elements of a tensor to the next
/// header) may well be followed by another jump, so it does not take a whole block with it.
const JUMP_BLOCK: u64 = 8 << 10;
/// Blocks kept per source. A parser that goes back and forth (a zip's directory, each member's header, the
/// member) must find all the places it is at, or it reads a block of the file for every few bytes.
const BLOCKS: usize = 8;

/// Neighbouring prefetch ranges closer than this are read as one.
const MERGE_GAP: u64 = 4096;
/// The largest single prefetched read, and the most prefetched bytes kept per source.
const PREFETCH_READ_MAX: u64 = 1 << 20;
const PREFETCH_KEEP_MAX: u64 = 16 << 20;

/// One source: a reader, whether its end can still move, and prefetched data.
pub struct Source {
    reader: Box<dyn ReadAt>,
    growing: bool,
    sealed: bool,
    /// The length it will have, while it is not all there.
    expected: Option<u64>,
    prefetched: Vec<(u64, Vec<u8>)>,
    /// The last blocks read for small requests, the latest used at the end, so a run of small neighbouring
    /// reads (a parser stepping through a header) touches the file once per block.
    blocks: std::sync::Mutex<Vec<(u64, Vec<u8>)>>,
    /// Where the last small read ended: a read near it or near a block kept gets a whole block, one far from them a
    /// small one.
    last_end: std::sync::atomic::AtomicU64,
}

impl Source {
    fn new(reader: Box<dyn ReadAt>, growing: bool) -> Self {
        Source { reader, growing, sealed: false, expected: None, prefetched: Vec::new(), blocks: std::sync::Mutex::new(Vec::new()), last_end: std::sync::atomic::AtomicU64::new(0) }
    }

    fn end(&self) -> io::Result<EndState> {
        if let Some(n) = self.expected {
            return Ok(EndState::Final(n));
        }
        let n = self.reader.len()?;
        Ok(if self.growing && !self.sealed { EndState::Pending(n) } else { EndState::Final(n) })
    }

    /// `length`, or what the source has from `offset` on if so much cannot be there. Offsets and lengths come from files: a sum
    /// may not overflow, and no memory is taken for bytes that do not exist. The length of the source is only looked up for a read that is large or far out.
    fn clipped(&self, offset: u64, length: u64) -> u64 {
        if length <= PREFETCH_READ_MAX && offset <= i64::MAX as u64 - length {
            return length;
        }
        self.reader.len().unwrap_or(0).saturating_sub(offset).min(length)
    }

    /// Up to `length` bytes at `offset`, fewer at the end of the source.
    fn read_up_to(&self, offset: u64, length: u64) -> Vec<u8> {
        let length = self.clipped(offset, length);
        for (at, data) in &self.prefetched {
            if offset >= *at && offset + length <= at + data.len() as u64 {
                let s = (offset - at) as usize;
                return data[s..s + length as usize].to_vec();
            }
        }
        self.read_up_to_direct(offset, length)
    }

    /// Read `ranges` ahead, coalescing near neighbours into single reads.
    fn prefetch(&mut self, ranges: &[(u64, u64)]) {
        let mut sorted: Vec<(u64, u64)> = ranges.iter().copied().filter(|r| r.1 > 0 && self.clipped(r.0, r.1) == r.1).collect();
        sorted.sort_unstable();
        let mut merged: Vec<(u64, u64)> = Vec::new();
        for (off, len) in sorted {
            match merged.last_mut() {
                Some(last) if off <= last.0 + last.1 + MERGE_GAP && (off + len).max(last.0 + last.1) - last.0 <= PREFETCH_READ_MAX => {
                    last.1 = (off + len).max(last.0 + last.1) - last.0;
                }
                _ => merged.push((off, len)),
            }
        }
        self.prefetched.clear();
        let mut kept = 0;
        for (off, len) in merged {
            if len > PREFETCH_READ_MAX || kept + len > PREFETCH_KEEP_MAX {
                continue;
            }
            let data = self.read_up_to_direct(off, len);
            kept += data.len() as u64;
            self.prefetched.push((off, data));
        }
    }

    /// Read from the reader itself, ignoring prefetched data.
    fn read_up_to_direct(&self, offset: u64, length: u64) -> Vec<u8> {
        // Offsets come from files, so any can be asked for: one so large that the sums below would overflow has no block.
        if length <= BLOCK / 2 && !self.growing && self.expected.is_none() && offset <= u64::MAX - 2 * BLOCK {
            // A small read goes through a cache of a few blocks. A growing source is not cached: its end
            // moves, and a short block would stay short.
            let mut blocks = self.blocks.lock().unwrap_or_else(|e| e.into_inner());
            let within = |(at, d): &(u64, Vec<u8>)| offset >= *at && offset + length <= at + d.len() as u64;
            let last = self.last_end.swap(offset + length, std::sync::atomic::Ordering::Relaxed);
            match blocks.iter().rposition(within) {
                Some(i) => blocks[i..].rotate_left(1),
                None => {
                    let start = offset / 4096 * 4096;
                    // Going on where the last read ended, or a little back, or where one of the blocks kept ends (one
                    // of the places the parser goes back and forth between): a whole block. Ahead of them all: a jump.
                    let goes_on = |at: u64, end: u64| offset <= end + 4096 && offset + BLOCK >= at;
                    let near = goes_on(last, last) || blocks.iter().any(|(at, d)| goes_on(*at, at + d.len() as u64));
                    let size = if near { BLOCK } else { (offset + length - start).next_multiple_of(4096).max(JUMP_BLOCK) };
                    let block = (start, self.read_raw(start, size));
                    if !within(&block) {
                        // The request runs past the end of the source: read it as it is.
                        drop(blocks);
                        return self.read_raw(offset, length);
                    }
                    if blocks.len() == BLOCKS {
                        blocks.remove(0);
                    }
                    blocks.push(block);
                }
            }
            return blocks.last().map(|(at, d)| d[(offset - at) as usize..][..length as usize].to_vec()).unwrap_or_default();
        }
        self.read_raw(offset, length)
    }

    fn read_raw(&self, offset: u64, length: u64) -> Vec<u8> {
        let mut out = vec![0u8; length as usize];
        let mut got = 0;
        while got < out.len() {
            match self.reader.read_at(offset + got as u64, &mut out[got..]) {
                Ok(0) | Err(_) => break,
                Ok(n) => got += n,
            }
        }
        out.truncate(got);
        count_read(got as u64);
        out
    }
}

/// The sources of a host, by store source id. Implements the core's `Sources`.
#[derive(Default)]
pub struct SourceSet {
    sources: BTreeMap<u64, Source>,
}

fn unipath_of(path: &Path) -> String {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    format!("file://{}", abs.display())
}

impl SourceSet {
    pub fn new() -> Self {
        Self::default()
    }

    fn register(&mut self, store: &mut Store, unipath: &str, kind: SourceKind, source: Source) -> io::Result<u64> {
        let end = source.end()?;
        let id = store.source_add(unipath, kind, end);
        self.sources.insert(id, source);
        Ok(id)
    }

    /// An in-memory source; its end is final.
    pub fn add_bytes(&mut self, store: &mut Store, unipath: &str, data: Vec<u8>) -> io::Result<u64> {
        self.register(store, unipath, SourceKind::File, Source::new(Box::new(data), false))
    }

    /// Any reader, for tests and for sources the host builds itself.
    pub fn add_reader(&mut self, store: &mut Store, unipath: &str, reader: Box<dyn ReadAt>, growing: bool) -> io::Result<u64> {
        self.register(store, unipath, SourceKind::File, Source::new(reader, growing))
    }

    /// A resource on a web server (`http:`), read in byte ranges; its end is final at the length the server gives.
    pub fn add_url(&mut self, store: &mut Store, url: &str) -> io::Result<u64> {
        let reader = http::Http::open(url)?;
        self.register(store, url, SourceKind::File, Source::new(Box::new(reader), false))
    }

    /// A file read with `pread`; its end is final.
    #[cfg(any(unix, windows))]
    pub fn add_file(&mut self, store: &mut Store, path: &Path) -> io::Result<u64> {
        let file = File::open(path)?;
        self.register(store, &unipath_of(path), SourceKind::File, Source::new(Box::new(file), false))
    }

    /// A file that will have `length` bytes. A parse stops where it needs what is not there yet (`pparse_core::stopped`).
    #[cfg(any(unix, windows))]
    pub fn add_file_expected(&mut self, store: &mut Store, path: &Path, length: u64) -> io::Result<u64> {
        let id = store.source_add(&unipath_of(path), SourceKind::File, EndState::Final(length));
        self.adopt_file(id, path, length)?;
        Ok(id)
    }

    /// The bytes of a source that is in a store already, and will have `length` bytes; how many the file has.
    #[cfg(any(unix, windows))]
    pub fn adopt_file(&mut self, id: u64, path: &Path, length: u64) -> io::Result<u64> {
        let mut source = Source::new(Box::new(File::open(path)?), false);
        let there = source.reader.len()?;
        source.expected = (there < length).then_some(length);
        self.sources.insert(id, source);
        Ok(there)
    }

    /// A file mapped read-only. The file must not be truncated while it is mapped.
    #[cfg(all(unix, target_pointer_width = "64"))]
    pub fn add_mmap(&mut self, store: &mut Store, path: &Path) -> io::Result<u64> {
        let map = Mmap::map(&File::open(path)?)?;
        self.register(store, &unipath_of(path), SourceKind::File, Source::new(Box::new(map), false))
    }

    /// A file that may still grow (test mode): its end is pending at the current length until
    /// [`SourceSet::seal`].
    #[cfg(any(unix, windows))]
    pub fn add_growing_file(&mut self, store: &mut Store, path: &Path) -> io::Result<u64> {
        let file = File::open(path)?;
        self.register(store, &unipath_of(path), SourceKind::File, Source::new(Box::new(file), true))
    }

    /// Re-read the length of a source and record its end state in the store. Returns the new
    /// state; call `Driver::source_changed` when it moved.
    pub fn refresh(&mut self, store: &mut Store, id: u64) -> io::Result<EndState> {
        let end = self.sources.get(&id).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such source"))?.end()?;
        store.source_set_end(id, end).map_err(|_| io::Error::new(io::ErrorKind::NotFound, "no such source"))?;
        Ok(end)
    }

    /// The source will not grow any more: its end becomes final at its current length.
    pub fn seal(&mut self, store: &mut Store, id: u64) -> io::Result<EndState> {
        self.sources.get_mut(&id).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such source"))?.sealed = true;
        self.refresh(store, id)
    }
}

impl Sources for SourceSet {
    fn read(&mut self, range: Extent) -> Option<Vec<u8>> {
        let data = self.read_up_to(range);
        (data.len() as u64 == range.length).then_some(data)
    }

    fn read_up_to(&mut self, range: Extent) -> Vec<u8> {
        match self.sources.get(&range.source) {
            Some(s) => s.read_up_to(range.offset, range.length),
            None => Vec::new(),
        }
    }

    fn there(&self, source: u64) -> Option<u64> {
        let s = self.sources.get(&source)?;
        s.expected.map(|n| s.reader.len().unwrap_or(0).min(n))
    }

    fn missing(&self, range: Extent) -> bool {
        let Some(there) = self.there(range.source) else { return false };
        let length = self.sources.get(&range.source).and_then(|s| s.expected).unwrap_or(0);
        range.length > 0 && there < range.offset.saturating_add(range.length).min(length)
    }

    fn prefetch(&mut self, ranges: &[Extent]) {
        let mut by_source: BTreeMap<u64, Vec<(u64, u64)>> = BTreeMap::new();
        for r in ranges {
            by_source.entry(r.source).or_default().push((r.offset, r.length));
        }
        for (id, rs) in by_source {
            if let Some(s) = self.sources.get_mut(&id) {
                s.prefetch(&rs);
            }
        }
    }
}
