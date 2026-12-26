use pparse_cbor::*;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
}

#[test]
fn shared_vectors() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/vectors/cases.json");
    let text = std::fs::read_to_string(path).unwrap();
    let cases = mini_json(&text);
    assert!(cases.len() > 100);
    for c in &cases {
        let bytes = unhex(&c.hex);
        let mut l = Limits::DEFAULT;
        for (k, v) in &c.limits {
            match k.as_str() {
                "depth" => l.depth = *v,
                "items" => l.items = *v,
                "string_bytes" => l.string_bytes = *v,
                "total_bytes" => l.total_bytes = *v,
                _ => panic!("limit {k}"),
            }
        }
        let r = decode_value(&bytes, &l);
        assert_eq!(r.is_ok(), c.valid, "{}: {:?}", c.name, r);
        if let Ok(v) = r {
            let mut out = Vec::new();
            encode_value(&mut out, &v);
            assert_eq!(out, bytes, "re-encode {}", c.name);
            assert_eq!(decode_value(&out, &l).as_ref(), Ok(&v), "decode(encode(v)) {}", c.name);
        }
    }
}

// Test-only reader for the flat, generated cases.json (std is fine in tests).
struct Case {
    name: String,
    hex: String,
    valid: bool,
    limits: Vec<(String, usize)>,
}

fn mini_json(s: &str) -> Vec<Case> {
    let mut out = Vec::new();
    let mut cur: Option<Case> = None;
    let mut in_limits = false;
    for line in s.lines() {
        let t = line.trim().trim_end_matches(',');
        if t == "{" {
            cur = Some(Case { name: String::new(), hex: String::new(), valid: false, limits: vec![] });
        } else if t == "}" {
            if in_limits {
                in_limits = false;
            } else {
                out.push(cur.take().unwrap());
            }
        } else if let Some(c) = cur.as_mut() {
            if let Some((k, v)) = t.split_once(": ") {
                let k = k.trim_matches('"');
                if in_limits {
                    c.limits.push((k.to_string(), v.parse().unwrap()));
                } else {
                    match k {
                        "name" => c.name = v.trim_matches('"').to_string(),
                        "hex" => c.hex = v.trim_matches('"').to_string(),
                        "valid" => c.valid = v == "true",
                        "limits" if v == "{" => in_limits = true,
                        _ => {}
                    }
                }
            }
        }
    }
    out
}

#[test]
fn values_decode_to_expected() {
    let l = Limits::DEFAULT;
    assert_eq!(decode_value(&[0x20], &l), Ok(Value::Int(-1)));
    assert_eq!(decode_value(&unhex("3bffffffffffffffff"), &l), Ok(Value::Int(-(1i128 << 64))));
    assert_eq!(decode_value(&unhex("f93e00"), &l), Ok(Value::Float16(0x3e00)));
    assert_eq!(decode_value(&unhex("d99c4283010408"), &l), Ok(Value::Span { source: 1, offset: 4, length: 8 }));
    assert_eq!(
        decode_value(&unhex("d99c43828261610182616102"), &l),
        Ok(Value::Map(vec![
            (Value::Text("a"), Value::Int(1)),
            (Value::Text("a"), Value::Int(2))
        ]))
    );
}

#[test]
fn no_panic_on_random_input() {
    // xorshift; 1M inputs, mixed with mutations of valid-looking prefixes.
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let l = Limits { depth: 16, items: 1000, string_bytes: 1 << 16, total_bytes: 1 << 20 };
    let seeds: Vec<u8> = vec![0x82, 0x83, 0xd9, 0x9c, 0x41, 0x42, 0x43, 0x44, 0xc2, 0xc3, 0x61, 0x62, 0x40, 0x80, 0xf9, 0xfa, 0xfb];
    let mut ok = 0u32;
    for _ in 0..1_000_000 {
        let n = (next() % 24) as usize;
        let mut buf = Vec::with_capacity(n);
        for _ in 0..n {
            let r = next();
            buf.push(if r & 3 == 0 { r as u8 >> 2 } else { seeds[(r >> 8) as usize % seeds.len()] });
        }
        if decode_value(&buf, &l).is_ok() {
            ok += 1;
        }
    }
    assert!(ok > 0);
}

#[test]
fn encoder_widens_big_ints_and_canonicalizes_nan() {
    let mut out = Vec::new();
    encode_value(&mut out, &Value::Int(1i128 << 64));
    assert_eq!(out, unhex("c249010000000000000000"));
    out.clear();
    encode_value(&mut out, &Value::Int(-(1i128 << 64) - 1));
    assert_eq!(out, unhex("c349010000000000000000"));
    out.clear();
    encode_value(&mut out, &Value::Float32(0x7fc0_0001));
    assert_eq!(out, unhex("fa7fc00000"));
}
