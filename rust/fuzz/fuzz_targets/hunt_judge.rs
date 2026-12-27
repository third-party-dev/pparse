//! The judge step of ZIP on any bytes: no panic, no read outside of the space, not too many steps or bytes, and a verdict that is allowed.
//! To fuzz another plugin, change the type and the dependency in Cargo.toml.
#![no_main]
use libfuzzer_sys::fuzz_target;
use pparse_plugin_zip::Zip;

fuzz_target!(|data: &[u8]| pparse_sdk::trial::any::<Zip>(data));
