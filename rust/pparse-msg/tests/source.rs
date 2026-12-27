//! The shared messages of sources (spec/vectors/source.json), good, bad and damaged.

use pparse_digest::sha256;
use pparse_msg::source::{Ask, Credentials, Say};

/// Which damaged messages are still good. python/tests/test_source.py has the same number.
const DAMAGED: &str = "8a5f3de9d9ea006b6ce628e8af24194b4b3779bcba0009ca1b54b57b1f31a8ce";

/// (name, whether it is a request, the bytes, whether they are good). `source.json` has one member per line.
fn cases() -> Vec<(String, bool, Vec<u8>, bool)> {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/vectors/source.json")).unwrap();
    let text = text.split("\n \"sessions\": [").next().unwrap();
    let (mut out, mut name, mut ask, mut hex) = (Vec::new(), String::new(), false, String::new());
    for line in text.lines() {
        let Some((key, value)) = line.trim().trim_end_matches(',').split_once(": ") else { continue };
        let value = value.trim_matches('"');
        match key {
            "\"name\"" => name = value.into(),
            "\"rule\"" => ask = value == "source-request",
            "\"hex\"" => hex = value.into(),
            "\"valid\"" => {
                let data = (0..hex.len()).step_by(2).map(|n| u8::from_str_radix(&hex[n..n + 2], 16).unwrap()).collect();
                out.push((name.clone(), ask, data, value == "true"));
            }
            _ => {}
        }
    }
    out
}

/// If it is good, and then it is written the same again.
fn reads(ask: bool, data: &[u8]) -> bool {
    let again = if ask { Ask::decode(data).map(|(id, a)| a.encode(id)) } else { Say::decode(data).map(|(id, s, read)| s.encode(id, read)) };
    assert!(again.as_ref().is_ok_and(|a| a == data) || again.is_err(), "it is written in another way");
    again.is_ok()
}

#[test]
fn good_ones_are_read_and_written_and_others_refused() {
    let cases = cases();
    assert!(cases.len() >= 64, "{}", cases.len());
    for (name, ask, data, valid) in cases {
        assert_eq!(reads(ask, &data), valid, "{name}");
    }
}

#[test]
fn damaged_ones() {
    let mut good = Vec::new();
    for (name, ask, mut data, valid) in cases() {
        if !valid {
            continue;
        }
        for n in 0..data.len() {
            assert!(!reads(ask, &data[..n]), "{name} {n}");
            for change in [1, 0x20, 0xff] {
                data[n] ^= change;
                good.push(u8::from(reads(ask, &data)));
                data[n] ^= change;
            }
        }
    }
    assert_eq!(sha256(&good).iter().map(|b| format!("{b:02x}")).collect::<String>(), DAMAGED);
}

#[test]
fn a_list_can_not_claim_more_than_a_message_has() {
    // ["map", 1, [... 4,097 items], null]
    let mut data = b"\x84\x63map\x01\x99\x10\x01".to_vec();
    data.resize(20_000, 0);
    assert!(!reads(false, &data));
}

#[test]
fn credentials_are_not_in_a_log() {
    let c = Credentials(vec![("key".into(), b"secret".to_vec())]);
    assert_eq!(format!("{c:?}"), "[\"key\"]");
}
