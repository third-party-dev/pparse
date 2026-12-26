//! Strict, canonical, zero-copy CBOR Value decoder (see spec/cbor-profile.md).
//!
//! `no_std` + `alloc`, no `core::fmt`: errors are plain codes.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

#[cfg(feature = "diag")]
extern crate std;

mod decode;
#[cfg(feature = "diag")]
pub mod diag;
mod encode;
mod value;

pub use decode::{Decoder, Head, Limits, decode_value};
pub use encode::{encode_value, write_bytes, write_head, write_text};
pub use value::Value;

/// Why a decode failed. Stable codes, formatted by the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Error {
    /// Input ended before the item did.
    Truncated = 1,
    /// Bytes remain after the item.
    TrailingBytes = 2,
    /// Integer, length or tag argument not in shortest form.
    NonMinimal = 3,
    /// Indefinite length or break code.
    Indefinite = 4,
    /// Reserved additional information (28..=30).
    Reserved = 5,
    /// Text is not valid UTF-8.
    InvalidUtf8 = 6,
    /// NaN other than the canonical quiet NaN for its width.
    NonCanonicalNan = 7,
    /// Bigint magnitude has a leading zero, or fits a native integer.
    NonCanonicalBigint = 8,
    /// A tag outside the profile.
    UnknownTag = 9,
    /// Simple value other than null, true, false.
    UnsupportedSimple = 10,
    /// A native map where a Value is required.
    NativeMap = 11,
    /// Wrong content under a profile tag, or an unexpected type.
    BadContent = 12,
    /// Nesting depth limit exceeded.
    DepthLimit = 13,
    /// Item count limit exceeded.
    ItemLimit = 14,
    /// String length limit exceeded.
    StringLimit = 15,
    /// Total size limit exceeded.
    TotalLimit = 16,
}
