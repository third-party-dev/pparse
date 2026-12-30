//! Plugin SDK (spec/abi-v1.md): an arena per context with a fixed-state watermark,
//! step dispatch (decode `Input`, call the plugin, encode `Output`), manifest encoding,
//! and the exports for shared libraries and wasm32.
//!
//! A plugin implements [`Plugin`] and calls [`export_plugin!`]. All unsafe code lives in
//! the [`glue`] module (exported symbols, the context table, the wasm allocator) and in `bare` (a native plugin without libc); the rest
//! of this crate is safe. Plugin crates that use the macro must use `#![deny(unsafe_code)]`
//! rather than `forbid`, because the expansion carries `#[allow(unsafe_code)]` for its
//! exported functions; the plugin's own code stays unsafe-free.
#![no_std]
#![deny(unsafe_code)]

extern crate alloc;
// A native plugin has its allocator and its panic handler from here, so that plugins can be `no_std` everywhere. Built with
// `--cfg pparse_bare` it has them from `bare`.
#[cfg(any(test, not(any(target_arch = "wasm32", pparse_bare))))]
extern crate std;

pub mod archive;
#[cfg(pparse_bare)]
pub mod bare;
pub mod codec;
mod context;
pub use pparse_digest::sha256;

pub mod disk;
pub mod flash;
pub mod dtype;
pub mod fields;
pub mod fs;
pub mod glue;
pub mod pool;
pub mod live;
pub mod look;
pub mod names;
pub mod nest;
pub mod reads;
pub mod tables;
pub mod udf;
pub mod walk;
mod sessions;
pub mod zip;

pub mod trial;
pub use context::{Arena, Context, Fields, Judged, Mapping, Plugin, Probe, Want};
pub use sessions::Sessions;
pub use pparse_cbor as cbor;
pub use pparse_msg as msg;

/// What a plugin's fixed state says: `read` gets the value itself, or the one in the file of a schema bundle of the format `value`.
pub fn from_fixed<T>(fixed: &cbor::Value, read: impl FnOnce(&cbor::Value) -> Option<T>) -> Option<T> {
    match fixed {
        cbor::Value::Bytes(b) => read(&cbor::decode_value(b, &cbor::Limits::DEFAULT).ok()?),
        v => read(v),
    }
}
