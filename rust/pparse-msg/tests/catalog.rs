//! The shared catalogs (spec/vectors/catalog.json), good, bad and damaged, and the one that comes with pparse.

use pparse_digest::sha256;
use pparse_msg::catalog::Catalog;

/// Which damaged files are still good. python/tests/test_hunt_catalog.py has the same number.
const DAMAGED: &str = "dd28cb671991e43e93bb3db64134185cde3c8f80d7f3b42ddbd2426fdffcf231";

/// (name, the bytes, whether they are good). `catalog.json` has one member per line.
fn cases() -> Vec<(String, Vec<u8>, bool)> {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/vectors/catalog.json")).unwrap();
    let (mut out, mut name, mut data) = (Vec::new(), String::new(), Vec::new());
    for line in text.lines() {
        let Some((key, value)) = line.trim().trim_end_matches(',').split_once(": ") else { continue };
        let value = value.trim_matches('"');
        match key {
            "\"name\"" => name = value.into(),
            "\"hex\"" => data = (0..value.len()).step_by(2).map(|n| u8::from_str_radix(&value[n..n + 2], 16).unwrap()).collect(),
            "\"valid\"" => out.push((name.clone(), data.clone(), value == "true")),
            _ => {}
        }
    }
    out
}

#[test]
fn good_ones_are_read_and_others_refused() {
    let cases = cases();
    assert!(cases.len() >= 50, "{}", cases.len());
    for (name, data, valid) in cases {
        assert_eq!(Catalog::decode(&data).is_ok(), valid, "{name}");
    }
}

#[test]
fn damaged_ones() {
    let mut good = Vec::new();
    for (name, mut data, valid) in cases() {
        if !valid {
            continue;
        }
        for n in 0..data.len() {
            assert!(Catalog::decode(&data[..n]).is_err(), "{name} {n}");
            for change in [1, 0x20, 0xff] {
                data[n] ^= change;
                good.push(u8::from(Catalog::decode(&data).is_ok()));
                data[n] ^= change;
            }
        }
    }
    assert_eq!(sha256(&good).iter().map(|b| format!("{b:02x}")).collect::<String>(), DAMAGED);
}

#[test]
fn the_one_that_comes_with_pparse() {
    let data = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../python/thirdparty/pparse/formats.pparse-catalog")).unwrap();
    let c = Catalog::decode(&data).unwrap();
    assert_eq!(c.id, "formats");
    assert!(c.rows.len() > 2000 && c.rows.iter().any(|r| r.name == "png" && r.sweep && r.mime == Some("image/png")));
}
