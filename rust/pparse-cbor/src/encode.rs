use crate::Value;
use alloc::vec::Vec;

/// Write a head (major type + shortest argument).
pub fn write_head(out: &mut Vec<u8>, major: u8, arg: u64) {
    let m = major << 5;
    if arg < 24 {
        out.push(m | arg as u8);
    } else if arg <= 0xff {
        out.extend_from_slice(&[m | 24, arg as u8]);
    } else if arg <= 0xffff {
        out.push(m | 25);
        out.extend_from_slice(&(arg as u16).to_be_bytes());
    } else if arg <= 0xffff_ffff {
        out.push(m | 26);
        out.extend_from_slice(&(arg as u32).to_be_bytes());
    } else {
        out.push(m | 27);
        out.extend_from_slice(&arg.to_be_bytes());
    }
}

pub fn write_text(out: &mut Vec<u8>, s: &str) {
    write_head(out, 3, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

pub fn write_bytes(out: &mut Vec<u8>, b: &[u8]) {
    write_head(out, 2, b.len() as u64);
    out.extend_from_slice(b);
}

/// Append the canonical encoding of `v` to `out`.
///
/// Values that cannot come from the decoder (an `Int` outside the native
/// range, a bigint that fits a native integer, a non-canonical NaN) are
/// normalized: ints are widened to bigints, NaNs become the canonical NaN.
pub fn encode_value(out: &mut Vec<u8>, v: &Value) {
    match v {
        Value::Null => out.push(0xf6),
        Value::Bool(b) => out.push(0xf4 | *b as u8),
        Value::Int(i) => encode_int(out, *i),
        Value::BigInt { negative, magnitude } => {
            write_head(out, 6, if *negative { 3 } else { 2 });
            write_bytes(out, magnitude);
        }
        Value::Float16(b) => {
            let b = if b & 0x7c00 == 0x7c00 && b & 0x03ff != 0 { 0x7e00 } else { *b };
            out.push(0xf9);
            out.extend_from_slice(&b.to_be_bytes());
        }
        Value::Float32(b) => {
            let b = if b & 0x7f80_0000 == 0x7f80_0000 && b & 0x007f_ffff != 0 { 0x7fc0_0000 } else { *b };
            out.push(0xfa);
            out.extend_from_slice(&b.to_be_bytes());
        }
        Value::Float64(b) => {
            let b = if b & 0x7ff0_0000_0000_0000 == 0x7ff0_0000_0000_0000 && b & 0x000f_ffff_ffff_ffff != 0 {
                0x7ff8_0000_0000_0000
            } else {
                *b
            };
            out.push(0xfb);
            out.extend_from_slice(&b.to_be_bytes());
        }
        Value::Text(s) => write_text(out, s),
        Value::EncodedText { encoding, raw } => {
            write_head(out, 6, 40001);
            write_head(out, 4, 2);
            write_text(out, encoding);
            write_bytes(out, raw);
        }
        Value::Bytes(b) => write_bytes(out, b),
        Value::Span { source, offset, length } => {
            write_head(out, 6, 40002);
            write_head(out, 4, 3);
            for n in [source, offset, length] {
                write_head(out, 0, *n);
            }
        }
        Value::List(items) => {
            write_head(out, 4, items.len() as u64);
            for i in items {
                encode_value(out, i);
            }
        }
        Value::Map(pairs) => {
            write_head(out, 6, 40003);
            write_head(out, 4, pairs.len() as u64);
            for (k, x) in pairs {
                write_head(out, 4, 2);
                encode_value(out, k);
                encode_value(out, x);
            }
        }
        Value::NodeRef { id, generation } => {
            write_head(out, 6, 40004);
            write_head(out, 4, 2);
            write_head(out, 0, *id);
            write_head(out, 0, *generation);
        }
    }
}

fn encode_int(out: &mut Vec<u8>, i: i128) {
    if i >= 0 {
        if i <= u64::MAX as i128 {
            return write_head(out, 0, i as u64);
        }
        write_big(out, 2, i as u128);
    } else {
        let n = (-1 - i) as u128;
        if n <= u64::MAX as u128 {
            return write_head(out, 1, n as u64);
        }
        write_big(out, 3, n);
    }
}

fn write_big(out: &mut Vec<u8>, tag: u64, n: u128) {
    let be = n.to_be_bytes();
    let skip = be.iter().take_while(|&&b| b == 0).count();
    write_head(out, 6, tag);
    write_bytes(out, &be[skip..]);
}
