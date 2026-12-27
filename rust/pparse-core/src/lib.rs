//! pparse host core: the graph store (this crate grows the driver and scanner in later tasks).
//!
//! `no_std` + `alloc`, no `core::fmt`: errors are plain codes.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod driver;
mod dump;
mod probe;
mod scanner;
mod store;
mod unipath;
mod values;

pub mod identity;
pub use driver::*;
#[cfg(feature = "hunt")]
pub use pparse_digest as digest;
#[cfg(feature = "hunt")]
pub use pparse_hunt as matcher;
pub use probe::*;
pub use scanner::*;
pub use store::*;
pub use unipath::{Part, PartKind, UnipathError, is_source, parse_part, parse_unipath, slice_of};
pub use values::{ValueId, Values};

/// Why a store operation failed. Stable codes, formatted by the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The reference names a row that was replaced or removed (its generation moved on).
    Stale,
    /// The id names no row.
    NoSuchNode,
    /// The id names no source.
    NoSuchSource,
    /// A value could not be encoded or decoded within the profile.
    Cbor(pparse_cbor::Error),
    /// A `set` path does not lead into the node's value.
    BadPath,
    /// A row with this key already exists.
    Duplicate,
    /// The node has no thunk (it was added by a step, not requested), so it cannot be unloaded.
    NoThunk,
    /// A referenced fixed state is not in the fixed table.
    NoSuchFixed,
    /// A dump is malformed, or breaks an import rule of spec/store-dump.md.
    Dump,
}

impl From<pparse_cbor::Error> for Error {
    fn from(e: pparse_cbor::Error) -> Self {
        Error::Cbor(e)
    }
}

pub type Result<T> = core::result::Result<T, Error>;
