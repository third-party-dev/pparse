//! Diagnostic notation (RFC 8949 section 8, extended per spec/cbor-profile.md).
//! Floats carry a width suffix: `1.5_1` (f16), `_2` (f32), `_3` (f64).
//! `parse` also accepts native maps `{k: v}` (message maps), sorting members
//! into canonical key order. Only built with the `diag` feature.

use crate::{Value, write_bytes, write_head, write_text};
use std::string::String;
use std::vec::Vec;

// ---------- printing ----------

pub fn print(v: &Value) -> String {
    let mut s = String::new();
    print_into(&mut s, v);
    s
}

fn hex(s: &mut String, b: &[u8]) {
    s.push_str("h'");
    for x in b {
        s.push(char::from_digit((x >> 4) as u32, 16).unwrap());
        s.push(char::from_digit((x & 15) as u32, 16).unwrap());
    }
    s.push('\'');
}

fn quote(s: &mut String, t: &str) {
    s.push('"');
    for c in t.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                s.push_str(&std::format!("\\u{:04x}", c as u32))
            }
            c => s.push(c),
        }
    }
    s.push('"');
}

fn seq<T>(s: &mut String, items: &[T], mut f: impl FnMut(&mut String, &T)) {
    for (i, x) in items.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        f(s, x);
    }
}

fn print_into(s: &mut String, v: &Value) {
    match v {
        Value::Null => s.push_str("null"),
        Value::Bool(b) => s.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => s.push_str(&std::format!("{i}")),
        Value::BigInt { negative, magnitude } => {
            s.push_str(if *negative { "3(" } else { "2(" });
            hex(s, magnitude);
            s.push(')');
        }
        Value::Float16(b) => float(s, f16_to_f64(*b), 1),
        Value::Float32(b) => float(s, f32::from_bits(*b) as f64, 2),
        Value::Float64(b) => float(s, f64::from_bits(*b), 3),
        Value::Text(t) => quote(s, t),
        Value::EncodedText { encoding, raw } => {
            s.push_str("40001([");
            quote(s, encoding);
            s.push_str(", ");
            hex(s, raw);
            s.push_str("])");
        }
        Value::Bytes(b) => hex(s, b),
        Value::Span { source, offset, length } => {
            s.push_str(&std::format!("40002([{source}, {offset}, {length}])"))
        }
        Value::List(items) => {
            s.push('[');
            seq(s, items, |s, x| print_into(s, x));
            s.push(']');
        }
        Value::Map(pairs) => {
            s.push_str("40003([");
            seq(s, pairs, |s, (k, x)| {
                s.push('[');
                print_into(s, k);
                s.push_str(", ");
                print_into(s, x);
                s.push(']');
            });
            s.push_str("])");
        }
        Value::NodeRef { id, generation } => s.push_str(&std::format!("40004([{id}, {generation}])")),
    }
}

fn float(s: &mut String, f: f64, width: u8) {
    if f.is_nan() {
        s.push_str("NaN");
    } else if f.is_infinite() {
        s.push_str(if f < 0.0 { "-Infinity" } else { "Infinity" });
    } else {
        s.push_str(&shortest(f));
    }
    s.push_str(&std::format!("_{width}"));
}

/// Shortest round-trip digits, laid out like Python's repr (`1e-05`, `1e+16`, `1.5`).
fn shortest(f: f64) -> String {
    let e = std::format!("{f:e}"); // e.g. "-5.960464477539063e-8"
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let (neg, mant) = match mant.strip_prefix('-') {
        Some(m) => (true, m),
        None => (false, mant),
    };
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if (-4..16).contains(&exp) && f != 0.0 {
        if exp < 0 {
            out.push_str("0.");
            for _ in 0..(-exp - 1) {
                out.push('0');
            }
            out.push_str(&digits);
        } else {
            let int_len = exp as usize + 1;
            if digits.len() <= int_len {
                out.push_str(&digits);
                for _ in 0..int_len - digits.len() {
                    out.push('0');
                }
                out.push_str(".0");
            } else {
                out.push_str(&digits[..int_len]);
                out.push('.');
                out.push_str(&digits[int_len..]);
            }
        }
    } else if f == 0.0 {
        out.push_str("0.0");
    } else {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push_str(&std::format!("e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs()));
    }
    out
}

pub fn f16_to_f64(b: u16) -> f64 {
    let sign = if b & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = ((b >> 10) & 0x1f) as i32;
    let man = (b & 0x3ff) as f64;
    sign * match exp {
        0 => man * 2f64.powi(-24),
        31 if man == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        _ => (1.0 + man / 1024.0) * 2f64.powi(exp - 15),
    }
}

fn f64_to_f16(f: f64) -> Option<u16> {
    if f.is_nan() {
        return Some(0x7e00);
    }
    let sign: u16 = if f.is_sign_negative() { 0x8000 } else { 0 };
    if f.is_infinite() {
        return Some(sign | 0x7c00);
    }
    let a = f.abs();
    let bits = (0u16..0x7c00).find(|&b| f16_to_f64(b) == a)?;
    Some(sign | bits)
}

// ---------- parsing ----------

#[derive(Debug, PartialEq, Eq)]
pub struct ParseError(pub &'static str, pub usize);

/// Parse one diagnostic-notation item into canonical CBOR bytes.
pub fn parse(src: &str) -> Result<Vec<u8>, ParseError> {
    let mut p = P { s: src.as_bytes(), i: 0 };
    let mut out = Vec::new();
    p.item(&mut out)?;
    p.ws();
    if p.i != p.s.len() {
        return Err(ParseError("trailing input", p.i));
    }
    Ok(out)
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    fn err<T>(&self, m: &'static str) -> Result<T, ParseError> {
        Err(ParseError(m, self.i))
    }

    fn eat(&mut self, lit: &str) -> bool {
        if self.s[self.i..].starts_with(lit.as_bytes()) {
            self.i += lit.len();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, lit: &str, m: &'static str) -> Result<(), ParseError> {
        self.ws();
        if self.eat(lit) { Ok(()) } else { self.err(m) }
    }

    fn item(&mut self, out: &mut Vec<u8>) -> Result<(), ParseError> {
        self.ws();
        match self.s.get(self.i) {
            None => self.err("unexpected end"),
            Some(b'"') => {
                let t = self.string()?;
                write_text(out, &t);
                Ok(())
            }
            Some(b'[') => {
                self.i += 1;
                let mut body = Vec::new();
                let mut n = 0u64;
                self.ws();
                if !self.eat("]") {
                    loop {
                        self.item(&mut body)?;
                        n += 1;
                        self.ws();
                        if self.eat("]") {
                            break;
                        }
                        self.expect(",", "expected , or ]")?;
                    }
                }
                write_head(out, 4, n);
                out.extend_from_slice(&body);
                Ok(())
            }
            Some(b'{') => {
                // Native map (messages only): members are written in canonical key order.
                self.i += 1;
                let mut members: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
                self.ws();
                if !self.eat("}") {
                    loop {
                        let (mut k, mut v) = (Vec::new(), Vec::new());
                        self.item(&mut k)?;
                        self.expect(":", "expected :")?;
                        self.item(&mut v)?;
                        members.push((k, v));
                        self.ws();
                        if self.eat("}") {
                            break;
                        }
                        self.expect(",", "expected , or }")?;
                    }
                }
                members.sort();
                if members.windows(2).any(|w| w[0].0 == w[1].0) {
                    return self.err("duplicate map key");
                }
                write_head(out, 5, members.len() as u64);
                for (k, v) in members {
                    out.extend_from_slice(&k);
                    out.extend_from_slice(&v);
                }
                Ok(())
            }
            Some(b'h') if self.s.get(self.i + 1) == Some(&b'\'') => {
                self.i += 2;
                let start = self.i;
                while self.s.get(self.i).is_some_and(|c| *c != b'\'') {
                    self.i += 1;
                }
                let h = &self.s[start..self.i];
                if !self.eat("'") || h.len() % 2 != 0 {
                    return self.err("bad hex string");
                }
                let mut b = Vec::new();
                for p in h.chunks(2) {
                    let d = |c: u8| (c as char).to_digit(16);
                    match (d(p[0]), d(p[1])) {
                        (Some(a), Some(c)) => b.push((a * 16 + c) as u8),
                        _ => return self.err("bad hex digit"),
                    }
                }
                write_bytes(out, &b);
                Ok(())
            }
            Some(_) => {
                if self.eat("null") {
                    out.push(0xf6);
                } else if self.eat("true") {
                    out.push(0xf5);
                } else if self.eat("false") {
                    out.push(0xf4);
                } else {
                    return self.number(out);
                }
                Ok(())
            }
        }
    }

    fn string(&mut self) -> Result<String, ParseError> {
        self.i += 1;
        let mut t = String::new();
        loop {
            let rest = std::str::from_utf8(&self.s[self.i..]).map_err(|_| ParseError("bad utf-8", self.i))?;
            let Some(c) = rest.chars().next() else { return self.err("unterminated string") };
            self.i += c.len_utf8();
            match c {
                '"' => return Ok(t),
                '\\' => {
                    let Some(&e) = self.s.get(self.i) else { return self.err("bad escape") };
                    self.i += 1;
                    match e {
                        b'"' => t.push('"'),
                        b'\\' => t.push('\\'),
                        b'n' => t.push('\n'),
                        b'r' => t.push('\r'),
                        b't' => t.push('\t'),
                        b'u' => {
                            let h = self.s.get(self.i..self.i + 4).and_then(|h| std::str::from_utf8(h).ok());
                            let Some(c) = h.and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32)
                            else {
                                return self.err("bad \\u escape");
                            };
                            self.i += 4;
                            t.push(c);
                        }
                        _ => return self.err("bad escape"),
                    }
                }
                c => t.push(c),
            }
        }
    }

    fn number(&mut self, out: &mut Vec<u8>) -> Result<(), ParseError> {
        let start = self.i;
        while self
            .s
            .get(self.i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'+' | b'.' | b'_'))
        {
            self.i += 1;
        }
        let tok = std::str::from_utf8(&self.s[start..self.i]).unwrap();
        if tok.is_empty() {
            return self.err("unexpected character");
        }
        // Float: has a width suffix.
        if let Some((body, w)) = tok.rsplit_once('_') {
            let f: f64 = match body {
                "NaN" => f64::NAN,
                "Infinity" => f64::INFINITY,
                "-Infinity" => f64::NEG_INFINITY,
                b => b.parse().map_err(|_| ParseError("bad float", start))?,
            };
            match w {
                "1" => {
                    let b = f64_to_f16(f).ok_or(ParseError("not exact in f16", start))?;
                    out.push(0xf9);
                    out.extend_from_slice(&b.to_be_bytes());
                }
                "2" => {
                    let g = f as f32;
                    if !f.is_nan() && g as f64 != f {
                        return Err(ParseError("not exact in f32", start));
                    }
                    let bits = if f.is_nan() { 0x7fc0_0000 } else { g.to_bits() };
                    out.push(0xfa);
                    out.extend_from_slice(&bits.to_be_bytes());
                }
                "3" => {
                    let bits = if f.is_nan() { 0x7ff8_0000_0000_0000 } else { f.to_bits() };
                    out.push(0xfb);
                    out.extend_from_slice(&bits.to_be_bytes());
                }
                _ => return Err(ParseError("bad float width", start)),
            }
            return Ok(());
        }
        let n: i128 = tok.parse().map_err(|_| ParseError("bad number", start))?;
        self.ws();
        if self.s.get(self.i) == Some(&b'(') {
            // Tag: N(item)
            let tag: u64 = u64::try_from(n).map_err(|_| ParseError("bad tag", start))?;
            self.i += 1;
            write_head(out, 6, tag);
            self.item(out)?;
            return self.expect(")", "expected )");
        }
        if n >= 0 {
            write_head(out, 0, u64::try_from(n).map_err(|_| ParseError("integer out of range", start))?);
        } else {
            write_head(out, 1, u64::try_from(-1 - n).map_err(|_| ParseError("integer out of range", start))?);
        }
        Ok(())
    }
}
