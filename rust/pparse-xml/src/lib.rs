//! The pparse-2 XML projection of the store dump (spec/xml-pparse-2.md): a streaming writer for all three
//! fidelity levels and a streaming reader that rebuilds the dump (and so the store) from a `resume` document.
//! No XML library: the subset needed is small and its escaping rules are part of the spec.
//!
//! The writer takes dump records one at a time (from a `Store`, or from dump bytes), so memory is bounded by
//! the largest row. The reader parses one row element at a time into a small tree and encodes it at once.
//!
//! Limits of the format: a name held in an attribute (a unipath, a kind, a codec) or an error message that
//! contains a character XML 1.0 forbids cannot be written (`Error::Unrepresentable`); Values can (base64).

#![forbid(unsafe_code)]

mod b64;
mod read;
mod write;

pub use read::{read_dump, read_store};
pub use write::{write_dump_bytes, write_store};

use std::fmt;

/// How much of the store a document holds (spec "Fidelity").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fidelity {
    Index,
    Values,
    Resume,
}

impl Fidelity {
    pub fn name(self) -> &'static str {
        match self {
            Fidelity::Index => "index",
            Fidelity::Values => "values",
            Fidelity::Resume => "resume",
        }
    }

    pub fn from_name(s: &str) -> Option<Fidelity> {
        match s {
            "index" => Some(Fidelity::Index),
            "values" => Some(Fidelity::Values),
            "resume" => Some(Fidelity::Resume),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// The dump (or a record of it) is not shaped like `store.cddl`.
    Dump(&'static str),
    /// The document is not well formed or not pparse-2.
    Xml(String),
    /// A name or message holds a character that XML 1.0 cannot carry.
    Unrepresentable(&'static str),
    /// The document's fidelity is below `resume`: omitted data cannot be rebuilt.
    NotResumable,
    Cbor(pparse_cbor::Error),
    Store(pparse_core::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "io: {e}"),
            Error::Dump(m) => write!(f, "dump: {m}"),
            Error::Xml(m) => write!(f, "xml: {m}"),
            Error::Unrepresentable(m) => write!(f, "cannot be written as XML: {m}"),
            Error::NotResumable => write!(f, "the document is not at resume fidelity"),
            Error::Cbor(e) => write!(f, "cbor: {e:?}"),
            Error::Store(e) => write!(f, "store: {e:?}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
