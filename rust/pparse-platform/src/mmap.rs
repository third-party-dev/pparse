//! A read-only memory mapping: the only `unsafe` code in the host.

use std::ffi::{c_int, c_void};
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;

unsafe extern "C" {
    fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
}

const PROT_READ: c_int = 1;
const MAP_PRIVATE: c_int = 2;
const MAP_FAILED: *mut c_void = !0usize as *mut c_void;

/// A file mapped read-only for its whole length. An empty file maps to an empty slice.
///
/// Invariants the unsafe code relies on: `ptr` is either null with `len == 0`, or the start of a
/// live mapping of exactly `len` bytes made by `mmap` with `PROT_READ`, unmapped only in `Drop`.
/// The mapping is private and never written through, so sharing references across threads is
/// sound. Truncating the file while it is mapped can fault; callers must not do that.
pub struct Mmap {
    ptr: *mut c_void,
    len: usize,
}

// SAFETY: the mapping is read-only and owned; nothing aliases it mutably.
unsafe impl Send for Mmap {}
// SAFETY: as above; `&Mmap` only gives `&[u8]`.
unsafe impl Sync for Mmap {}

impl Mmap {
    pub fn map(file: &File) -> io::Result<Mmap> {
        let len = usize::try_from(file.metadata()?.len()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "file too large"))?;
        if len == 0 {
            return Ok(Mmap { ptr: std::ptr::null_mut(), len: 0 });
        }
        // SAFETY: a null hint, a nonzero length, a valid descriptor and PROT_READ | MAP_PRIVATE
        // request a fresh read-only mapping; the result is checked against MAP_FAILED.
        let ptr = unsafe { mmap(std::ptr::null_mut(), len, PROT_READ, MAP_PRIVATE, file.as_raw_fd(), 0) };
        if ptr == MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Mmap { ptr, len })
    }

    pub fn as_slice(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: by the struct invariant `ptr` is a live read-only mapping of `len` bytes that
        // outlives `&self`.
        unsafe { std::slice::from_raw_parts(self.ptr as *const u8, self.len) }
    }
}

impl Drop for Mmap {
    fn drop(&mut self) {
        if self.len != 0 {
            // SAFETY: `ptr`/`len` are exactly what `mmap` returned and nothing uses them after drop.
            unsafe {
                munmap(self.ptr, self.len);
            }
        }
    }
}
