//! Values as people read them.

use pparse_cbor::Value;
use pparse_cbor::diag::f16_to_f64;
use serde_json::{Value as Json, json};

/// A whole number as JSON: as text beyond 2^53, which JavaScript would round.
pub fn num(n: u64) -> Json {
    if n <= 1 << 53 { json!(n) } else { json!(n.to_string()) }
}

/// Cut a text to at most `max` characters, and say so.
pub fn cut(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s.to_string(),
    }
}

/// One line for a value, about `max` characters at most. Never does more work than that takes.
pub fn line(v: &Value, max: usize) -> String {
    let mut out = String::new();
    write(&mut out, v, max, 0);
    cut(&out, max)
}

fn quoted(out: &mut String, s: &str, max: usize) {
    out.push('"');
    for c in s.chars().take(max + 1) {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Also what turns the direction of text around, so that a name cannot look like another.
            c if c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}') => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn hex(out: &mut String, b: &[u8], max: usize) {
    out.push_str("h'");
    b.iter().take(max / 2 + 1).for_each(|b| out.push_str(&format!("{b:02x}")));
    out.push('\'');
}

fn write(out: &mut String, v: &Value, max: usize, depth: usize) {
    if out.len() > max * 4 {
        return;
    }
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::BigInt { negative, magnitude } => {
            out.push_str(if *negative { "-1 - 0x" } else { "0x" });
            magnitude.iter().take(max / 2 + 1).for_each(|b| out.push_str(&format!("{b:02x}")));
        }
        Value::Float16(b) => out.push_str(&f16_to_f64(*b).to_string()),
        Value::Float32(b) => out.push_str(&f32::from_bits(*b).to_string()),
        Value::Float64(b) => out.push_str(&f64::from_bits(*b).to_string()),
        Value::Text(s) => quoted(out, s, max),
        Value::EncodedText { encoding, raw } => {
            out.push_str(encoding);
            out.push(' ');
            hex(out, raw, max);
        }
        Value::Bytes(b) => hex(out, b, max),
        Value::Span { source, offset, length } => out.push_str(&format!("{length} bytes at {offset} of layer {source}")),
        Value::NodeRef { id, .. } => out.push_str(&format!("node {id}")),
        Value::List(l) if depth > 8 => out.push_str(&format!("[{} items]", l.len())),
        Value::Map(m) if depth > 8 => out.push_str(&format!("{{{} items}}", m.len())),
        Value::List(l) => {
            out.push('[');
            for (i, x) in l.iter().enumerate().take(max + 1) {
                if i > 0 {
                    out.push_str(", ");
                }
                write(out, x, max, depth + 1);
            }
            out.push(']');
        }
        Value::Map(m) => {
            out.push('{');
            for (i, (k, x)) in m.iter().enumerate().take(max + 1) {
                if i > 0 {
                    out.push_str(", ");
                }
                write(out, k, max, depth + 1);
                out.push_str(": ");
                write(out, x, max, depth + 1);
            }
            out.push('}');
        }
    }
}

/// A name out of a value: text as it is, but without what would change how the line looks.
pub fn name(v: &Value, max: usize) -> String {
    let s = line(v, max);
    match v {
        Value::Text(_) => s.strip_prefix('"').map(|s| s.strip_suffix('"').unwrap_or(s).replace("\\\"", "\"")).unwrap_or(s),
        _ => s,
    }
}

/// The member of a map with this key.
pub fn get<'a, 'v>(v: &'v Value<'a>, key: &str) -> Option<&'v Value<'a>> {
    let Value::Map(m) = v else { return None };
    m.iter().find(|(k, _)| *k == Value::Text(key)).map(|(_, x)| x)
}

/// Whether a text (in small letters) is somewhere in a value: in its texts, numbers and bytes, but not in the keys of its maps, which are
/// the same for all nodes of a kind.
pub fn contains(v: &Value, text: &str) -> bool {
    match v {
        Value::Null | Value::Span { .. } | Value::NodeRef { .. } => false,
        Value::Text(s) if s.is_ascii() && text.is_ascii() => {
            // Most are short and most do not match: no copy of each is made.
            let (s, t) = (s.as_bytes(), text.as_bytes());
            s.len() >= t.len() && s.windows(t.len()).any(|w| w.eq_ignore_ascii_case(t))
        }
        Value::Text(s) => s.to_lowercase().contains(text),
        Value::EncodedText { raw, .. } => String::from_utf8_lossy(raw).to_lowercase().contains(text),
        Value::List(l) => l.iter().any(|x| contains(x, text)),
        Value::Map(m) => m.iter().any(|(_, x)| contains(x, text)),
        Value::Bytes(b) if b.len() > 64 => false,
        x => line(x, 200).to_lowercase().contains(text),
    }
}
