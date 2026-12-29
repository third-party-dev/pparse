//! The zip parser plugin. The parser is in `pparse-zip`, since other formats are archives of this kind with more to say (`apk`).
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

pub use pparse_zip::Zip;

pparse_sdk::export_plugin!(pparse_plugin_v1_zip, Zip);
