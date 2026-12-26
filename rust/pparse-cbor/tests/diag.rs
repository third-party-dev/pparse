#![cfg(feature = "diag")]
use pparse_cbor::diag::{parse, print};
use pparse_cbor::*;

#[test]
fn diagnostic_round_trip_for_valid_vectors() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/vectors/cases.json");
    let text = std::fs::read_to_string(path).unwrap();
    let (mut name, mut hex, mut diag, mut valid) = (String::new(), String::new(), String::new(), false);
    let mut n = 0;
    for line in text.lines() {
        let t = line.trim().trim_end_matches(',');
        let Some((k, v)) = t.split_once(": ") else { continue };
        match k {
            "\"name\"" => name = v.trim_matches('"').to_string(),
            "\"hex\"" => hex = v.trim_matches('"').to_string(),
            "\"diagnostic\"" => {
                diag = serde_free_unquote(v);
            }
            "\"valid\"" => valid = v == "true",
            "\"cddl\"" if valid => {
                let bytes: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
                let parsed = parse(&diag).unwrap_or_else(|e| panic!("{name}: parse {diag}: {e:?}"));
                assert_eq!(parsed, bytes, "{name}: parse bytes");
                let v = decode_value(&bytes, &Limits::DEFAULT).unwrap();
                assert_eq!(print(&v), diag, "{name}: print");
                n += 1;
            }
            _ => {}
        }
    }
    assert!(n > 70, "{n}");
}

// Unescape a JSON string literal (just \" \\ \uXXXX with surrogates not needed here).
fn serde_free_unquote(v: &str) -> String {
    let inner = &v[1..v.len() - 1];
    let mut out = String::new();
    let mut it = inner.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next().unwrap() {
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            'n' => out.push('\n'),
            'u' => {
                let h: String = it.by_ref().take(4).collect();
                out.push(char::from_u32(u32::from_str_radix(&h, 16).unwrap()).unwrap());
            }
            c => panic!("escape {c}"),
        }
    }
    out
}

#[test]
fn escapes_round_trip() {
    let b = parse(r#""a\"b\\c\n\u0001""#).unwrap();
    let v = decode_value(&b, &Limits::DEFAULT).unwrap();
    assert_eq!(print(&v), r#""a\"b\\c\n\u0001""#);
    assert!(parse("1.1_1").is_err());
    assert!(parse("[1,").is_err());
}
