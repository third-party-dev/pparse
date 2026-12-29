//! Streaming Adler-32, CRC-32 (IEEE), CRC-32C (Castagnoli), SHA-256, SHA-1 (for UUIDv5), MD5, XXH32 and XXH64 for `no_std`.
#![no_std]
#![forbid(unsafe_code)]

mod adler;
mod crc;
mod md5;
mod sha1;
mod sha256;
mod uuid;
mod xxh;

pub use adler::Adler32;
pub use crc::{Crc32, Crc32c, crc32, crc32c, crc64};
pub use md5::md5;
pub use sha1::sha1;
pub use sha256::{Sha256, sha256};
pub use uuid::Uuid;
pub use xxh::{Xxh32, Xxh64, xxh32, xxh64};
