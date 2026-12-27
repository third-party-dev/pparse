//! The shared cases of hunting (spec/vectors/hunt.json): messages and identifications, good, bad and damaged.

use pparse_cbor::Limits;
use pparse_digest::sha256;
use pparse_msg::{Identification, Input, Output};

/// Which damaged messages and identifications are still good. python/tests/test_hunt.py has the same number.
const DAMAGED: &str = "d94276d02cb7e8d3c7ae134f0183aae9c705d32b8aa057a1c3bbaaff72d2cd8a";

/// `hunt.json` has one member per line, as Python's `json` indents it, and no text in it has an escape that matters here.
fn cases() -> Vec<(String, String, Vec<u8>, bool)> {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/vectors/hunt.json")).unwrap();
    let text = text.split("\n \"sweeps\": [").next().unwrap();
    let (mut out, mut name, mut kind, mut hex) = (Vec::new(), String::new(), String::new(), String::new());
    for line in text.lines() {
        let Some((key, value)) = line.trim().trim_end_matches(',').split_once(": ") else { continue };
        let value = value.trim_matches('"');
        match key {
            "\"name\"" => (name, kind) = (value.into(), "identification".into()),
            "\"kind\"" => kind = value.into(),
            "\"hex\"" => hex = value.into(),
            "\"valid\"" => {
                let data = (0..hex.len()).step_by(2).map(|n| u8::from_str_radix(&hex[n..n + 2], 16).unwrap()).collect();
                out.push((name.clone(), kind.clone(), data, value == "true"));
            }
            _ => {}
        }
    }
    out
}

/// If it is good, and then it is written the same again.
fn reads(kind: &str, data: &[u8]) -> bool {
    let (l, mut out) = (Limits::DEFAULT, Vec::new());
    let good = match kind {
        "output" => Output::decode(data, &l).map(|v| v.encode(&mut out)).is_ok(),
        "input" => Input::decode(data, &l).map(|v| v.encode(&mut out)).is_ok(),
        _ => Identification::decode(data, &l).map(|v| v.encode(&mut out)).is_ok(),
    };
    assert!(!good || out == data, "{kind} is written in another way");
    good
}

#[test]
fn good_ones_are_read_and_written_and_others_refused() {
    let cases = cases();
    assert!(cases.len() >= 68, "{}", cases.len());
    for (name, kind, data, valid) in cases {
        assert_eq!(reads(&kind, &data), valid, "{kind} {name}");
    }
}

#[test]
fn damaged_ones() {
    let mut good = Vec::new();
    for (name, kind, mut data, valid) in cases() {
        if !valid || data.len() > 600 {
            continue;
        }
        for n in 0..data.len() {
            assert!(!reads(&kind, &data[..n]), "{name} {n}");
            for change in [1, 0x20, 0xff] {
                data[n] ^= change;
                good.push(u8::from(reads(&kind, &data)));
                data[n] ^= change;
            }
        }
    }
    assert_eq!(sha256(&good).iter().map(|b| format!("{b:02x}")).collect::<String>(), DAMAGED);
}
