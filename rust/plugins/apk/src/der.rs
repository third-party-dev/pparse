//! As much of DER, X.509 and PKCS #7 as it takes to say who signed something. Nothing is verified.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

/// The tag of an element, its contents, and what follows it.
pub type Element<'a> = (u8, &'a [u8], &'a [u8]);

pub fn element(b: &[u8]) -> Option<Element<'_>> {
    let (&tag, rest) = b.split_first()?;
    let (&first, mut rest) = rest.split_first()?;
    let mut length = usize::from(first);
    if first >= 0x80 {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 4 {
            return None;
        }
        length = rest.get(..n)?.iter().fold(0, |l, b| l << 8 | usize::from(*b));
        rest = &rest[n..];
    }
    Some((tag, rest.get(..length)?, &rest[length..]))
}

/// The elements of a sequence. It ends at one that is damaged.
pub fn elements(mut b: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    core::iter::from_fn(move || {
        let (tag, inner, rest) = element(b)?;
        b = rest;
        Some((tag, inner))
    })
}

const SEQUENCE: u8 = 0x30;

fn sequence(b: &[u8]) -> Option<&[u8]> {
    element(b).filter(|e| e.0 == SEQUENCE).map(|e| e.1)
}

/// The certificates of a signature block of a JAR, whole.
pub fn certificates(b: &[u8]) -> Option<Vec<&[u8]>> {
    let (_, explicit) = elements(sequence(b)?).nth(1).filter(|e| e.0 == 0xa0)?;
    let (_, list) = elements(sequence(explicit)?).find(|e| e.0 == 0xa0)?;
    let mut out = Vec::new();
    let mut rest = list;
    while let Some((SEQUENCE, _, next)) = element(rest) {
        out.push(&rest[..rest.len() - next.len()]);
        rest = next;
    }
    Some(out)
}

#[derive(Debug, Default)]
pub struct Certificate {
    pub subject: String,
    pub issuer: String,
    pub serial: String,
    pub not_before: String,
    pub not_after: String,
    pub key: &'static str,
    pub bits: Option<u64>,
}

fn oid(b: &[u8]) -> String {
    let mut out = String::new();
    let mut n = 0u64;
    let mut first = true;
    for c in b {
        n = n.wrapping_shl(7) | u64::from(c & 0x7f);
        if c & 0x80 == 0 {
            let _ = if first { write!(out, "{}.{}", (n / 40).min(2), n - 40 * (n / 40).min(2)) } else { write!(out, ".{n}") };
            (n, first) = (0, false);
        }
    }
    out
}

fn text(tag: u8, b: &[u8]) -> String {
    match tag {
        0x0c | 0x13 | 0x16 | 0x12 | 0x1a => String::from_utf8_lossy(b).into_owned(),
        0x14 => b.iter().map(|c| char::from(*c)).collect(),
        0x1e => char::decode_utf16(b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]]))).map(|c| c.unwrap_or('\u{fffd}')).collect(),
        _ => b.iter().fold(String::from("#"), |mut s, c| {
            let _ = write!(s, "{c:02x}");
            s
        }),
    }
}

/// As `CN=Somebody, O=Something`, in the order of the certificate from its end, which is the usual one.
fn name(b: &[u8]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (_, set) in elements(b) {
        for (_, pair) in elements(set) {
            let mut it = elements(pair);
            let (Some((6, id)), Some((tag, value))) = (it.next(), it.next()) else { continue };
            let id = oid(id);
            let short = match id.as_str() {
                "2.5.4.3" => "CN",
                "2.5.4.5" => "SERIALNUMBER",
                "2.5.4.6" => "C",
                "2.5.4.7" => "L",
                "2.5.4.8" => "ST",
                "2.5.4.10" => "O",
                "2.5.4.11" => "OU",
                "1.2.840.113549.1.9.1" => "EMAILADDRESS",
                "0.9.2342.19200300.100.1.25" => "DC",
                "0.9.2342.19200300.100.1.1" => "UID",
                other => other,
            };
            let mut part = String::from(short);
            part.push('=');
            part.push_str(&text(tag, value));
            parts.push(part);
        }
    }
    parts.reverse();
    parts.join(", ")
}

/// `2024-05-01T12:00:00Z`; what is no time as it is.
fn time(tag: u8, b: &[u8]) -> String {
    let digits = b.strip_suffix(b"Z").filter(|d| d.iter().all(u8::is_ascii_digit));
    let (century, d) = match (tag, digits) {
        // Two digits of the year: from 1950 to 2049.
        (0x17, Some(d)) if d.len() == 12 => (if d[0] >= b'5' { "19" } else { "20" }, d),
        (0x18, Some(d)) if d.len() == 14 => ("", d),
        _ => return text(0x0c, b),
    };
    let d = core::str::from_utf8(d).unwrap_or("");
    let (year, rest) = d.split_at(d.len() - 10);
    let mut out = String::from(century);
    let _ = write!(out, "{year}-{}-{}T{}:{}:{}Z", &rest[..2], &rest[2..4], &rest[4..6], &rest[6..8], &rest[8..]);
    out
}

pub fn certificate(b: &[u8]) -> Option<Certificate> {
    let mut fields = elements(sequence(sequence(b)?)?).skip_while(|e| e.0 == 0xa0);
    let mut next = |tag| fields.next().filter(|e| e.0 == tag).map(|e| e.1);
    let serial = next(2)?;
    next(SEQUENCE)?;
    let issuer = name(next(SEQUENCE)?);
    let mut times = elements(next(SEQUENCE)?).map(|(tag, b)| time(tag, b));
    let subject = name(next(SEQUENCE)?);
    let key = next(SEQUENCE)?;
    let mut key = elements(key);
    let (algorithm, public) = (key.next()?.1, key.next().map_or(&[][..], |e| e.1));
    let mut ids = elements(algorithm).map(|(_, b)| oid(b));
    let (kind, parameter) = (ids.next()?, ids.next().unwrap_or_default());
    let (key, bits) = match kind.as_str() {
        "1.2.840.113549.1.1.1" => {
            // Behind the number of unused bits there is a sequence of the modulus and the exponent.
            let modulus = public.get(1..).and_then(sequence).and_then(element).map(|e| e.1).unwrap_or(&[]);
            let zeros = modulus.iter().take_while(|b| **b == 0).count();
            let top = modulus.get(zeros).map_or(0, |b| u64::from(b.leading_zeros()));
            ("RSA", Some((modulus.len() - zeros) as u64 * 8 - top))
        }
        "1.2.840.10045.2.1" => {
            let bits = match parameter.as_str() {
                "1.2.840.10045.3.1.7" | "1.3.132.0.10" => Some(256),
                "1.3.132.0.34" => Some(384),
                "1.3.132.0.35" => Some(521),
                _ => None,
            };
            ("EC", bits)
        }
        "1.2.840.10040.4.1" => ("DSA", None),
        _ => ("other", None),
    };
    let serial = serial.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    });
    Some(Certificate { subject, issuer, serial, not_before: times.next()?, not_after: times.next()?, key, bits })
}
