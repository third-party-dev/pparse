//! The JSON projection of a Value (spec/cbor-profile.md): RFC 8949 section 6.1 with the pparse
//! rules for spans, node references and pair maps. Lossy by design; for reading, not for round trips.

use pparse_cbor::Value;
use pparse_cbor::diag::f16_to_f64;

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url without padding (RFC 8949 section 6.1).
fn base64url(out: &mut String, bytes: &[u8]) {
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |a, (i, b)| a | (*b as u32) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
}

fn string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn float(out: &mut String, f: f64) {
    if f.is_finite() { out.push_str(&f.to_string()) } else { out.push_str("null") }
}

/// A big integer as decimal: the value is `magnitude`, or `-1 - magnitude` when negative.
fn bigint(out: &mut String, negative: bool, magnitude: &[u8]) {
    let mut n: Vec<u8> = magnitude.to_vec();
    if negative {
        // |value| = magnitude + 1
        let mut carry = true;
        for b in n.iter_mut().rev() {
            if !carry {
                break;
            }
            let (v, c) = b.overflowing_add(1);
            *b = v;
            carry = c;
        }
        if carry {
            n.insert(0, 1);
        }
        out.push('-');
    }
    let mut digits = Vec::new();
    while n.iter().any(|b| *b != 0) {
        let mut rem = 0u32;
        for b in n.iter_mut() {
            let cur = rem << 8 | *b as u32;
            *b = (cur / 10) as u8;
            rem = cur % 10;
        }
        digits.push(b'0' + rem as u8);
    }
    if digits.is_empty() {
        digits.push(b'0');
    }
    out.extend(digits.iter().rev().map(|d| *d as char));
}

pub fn write(out: &mut String, v: &Value) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::BigInt { negative, magnitude } => bigint(out, *negative, magnitude),
        Value::Float16(b) => float(out, f16_to_f64(*b)),
        Value::Float32(b) => float(out, f32::from_bits(*b) as f64),
        Value::Float64(b) => float(out, f64::from_bits(*b)),
        Value::Text(s) => string(out, s),
        Value::EncodedText { raw, .. } | Value::Bytes(raw) => {
            out.push('"');
            base64url(out, raw);
            out.push('"');
        }
        Value::Span { source, offset, length } => out.push_str(&format!("[{source},{offset},{length}]")),
        Value::NodeRef { id, generation } => out.push_str(&format!("[{id},{generation}]")),
        Value::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(out, item);
            }
            out.push(']');
        }
        Value::Map(pairs) => {
            // An object only when every key is distinct UTF-8 text.
            let mut keys: Vec<&str> = Vec::new();
            for (k, _) in pairs {
                if let Value::Text(s) = k {
                    keys.push(s);
                }
            }
            let distinct = keys.len() == pairs.len() && {
                let mut sorted = keys.clone();
                sorted.sort_unstable();
                sorted.windows(2).all(|w| w[0] != w[1])
            };
            if distinct {
                out.push('{');
                for (i, (k, val)) in pairs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write(out, k);
                    out.push(':');
                    write(out, val);
                }
                out.push('}');
            } else {
                out.push('[');
                for (i, (k, val)) in pairs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('[');
                    write(out, k);
                    out.push(',');
                    write(out, val);
                    out.push(']');
                }
                out.push(']');
            }
        }
    }
}

pub fn to_string(v: &Value) -> String {
    let mut s = String::new();
    write(&mut s, v);
    s
}
