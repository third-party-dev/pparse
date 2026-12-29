//! Typed step messages and plugin manifests (spec/step-contract.md, cddl/step.cddl,
//! cddl/manifest.cddl), hand-coded over `pparse-cbor`. No serde, no `core::fmt`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod catalog;
mod codec;
pub mod fields;
pub mod frame;
pub mod hunt;
pub mod map;
mod manifest;
pub mod source;
mod step;

pub use codec::{Extent, NodeRef, Range, Span};
pub use manifest::*;
pub use step::*;

/// Why a message was rejected. Stable codes, formatted by the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The CBOR layer rejected the bytes.
    Cbor(pparse_cbor::Error),
    /// A map key is missing, unknown or out of canonical order.
    Field,
    /// An item has the wrong CBOR type or the wrong number of elements.
    Type,
    /// An unknown variant name, enum string or tag.
    Variant,
    /// A well-typed item with an unacceptable value.
    Value,
}

impl From<pparse_cbor::Error> for Error {
    fn from(e: pparse_cbor::Error) -> Self {
        Error::Cbor(e)
    }
}

pub(crate) type Result<T> = core::result::Result<T, Error>;
