//! LZMA, LZMA2, the filters that go with them, and xz.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod filter;
mod lzma;
mod lzma2;
mod xz;

pub use filter::{Arch, Filter};
pub use lzma::{Lzma, Props};
pub use lzma2::{Lzma2, window};
pub use xz::{Xz, check_size};
