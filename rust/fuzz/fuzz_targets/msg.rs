//! Step messages and manifests on arbitrary bytes: never panic; accepted messages re-encode
//! to the same bytes.
#![no_main]
use libfuzzer_sys::fuzz_target;
use pparse_cbor::Limits;
use pparse_msg::{Input, Manifest, Output};

const LIMITS: Limits = Limits { depth: 32, items: 10_000, string_bytes: 1 << 16, total_bytes: 1 << 20 };

fuzz_target!(|data: &[u8]| {
    let mut out = Vec::new();
    if let Ok(m) = Input::decode(data, &LIMITS) {
        m.encode(&mut out);
        assert_eq!(out, data, "Input");
    }
    out.clear();
    if let Ok(m) = Output::decode(data, &LIMITS) {
        m.encode(&mut out);
        assert_eq!(out, data, "Output");
    }
    out.clear();
    if let Ok(m) = Manifest::decode(data, &LIMITS) {
        m.encode(&mut out);
        assert_eq!(out, data, "Manifest");
    }
});
