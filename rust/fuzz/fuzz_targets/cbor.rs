//! The strict Value decoder on arbitrary bytes: never panics, and what it accepts is canonical
//! (re-encoding gives the same bytes).
#![no_main]
use libfuzzer_sys::fuzz_target;
use pparse_cbor::{Limits, decode_value, encode_value};

const LIMITS: Limits = Limits { depth: 32, items: 10_000, string_bytes: 1 << 16, total_bytes: 1 << 20 };

fuzz_target!(|data: &[u8]| {
    if let Ok(v) = decode_value(data, &LIMITS) {
        let mut out = Vec::new();
        encode_value(&mut out, &v);
        assert_eq!(out, data, "accepted input is not canonical");
        assert_eq!(decode_value(&out, &LIMITS).as_ref(), Ok(&v));
    }
});
