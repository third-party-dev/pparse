//! The header of an `.npy` file: a Python dictionary literal, read without evaluating anything. Only what numpy
//! writes is accepted: strings, integers, booleans, `None`, tuples, lists, and the one dictionary around them.

use alloc::string::String;
use alloc::vec::Vec;

const MAX_DEPTH: usize = 32;
/// Sizes and offsets are signed 64-bit numbers in numpy.
pub const MAX: u64 = i64::MAX as u64;

#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    None,
    Bool(bool),
    Int(u64),
    Str(String),
    Tuple(Vec<Lit>),
    List(Vec<Lit>),
}

pub struct Header {
    pub descr: Lit,
    pub fortran_order: bool,
    pub shape: Vec<u64>,
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
    /// Python 2 wrote large integers with an `L`.
    python2: bool,
}

impl Reader<'_> {
    fn peek(&mut self) -> Option<u8> {
        let b = self.text.as_bytes();
        while matches!(b.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
        b.get(self.at).copied()
    }

    fn take(&mut self, c: u8) -> bool {
        let found = self.peek() == Some(c);
        self.at += found as usize;
        found
    }

    fn word(&mut self) -> &str {
        self.peek();
        let from = self.at;
        while self.text.as_bytes().get(self.at).is_some_and(u8::is_ascii_alphanumeric) {
            self.at += 1;
        }
        &self.text[from..self.at]
    }

    fn string(&mut self) -> Option<String> {
        let mut quote = self.peek()?;
        if quote == b'u' {
            self.at += 1;
            quote = *self.text.as_bytes().get(self.at)?;
        }
        if quote != b'\'' && quote != b'"' {
            return None;
        }
        let mut out = String::new();
        let mut chars = self.text.get(self.at + 1..)?.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '\n' => return None,
                '\\' => {
                    let digits = match chars.next()?.1 {
                        'n' => { out.push('\n'); continue }
                        'r' => { out.push('\r'); continue }
                        't' => { out.push('\t'); continue }
                        c @ ('\\' | '\'' | '"') => { out.push(c); continue }
                        'x' => 2,
                        'u' => 4,
                        'U' => 8,
                        _ => return None,
                    };
                    let mut n = 0u32;
                    for _ in 0..digits {
                        n = n.checked_mul(16)? + chars.next()?.1.to_digit(16)?;
                    }
                    out.push(char::from_u32(n)?);
                }
                c if c == quote as char => {
                    self.at += 1 + i + 1;
                    return Some(out);
                }
                c => out.push(c),
            }
        }
        None
    }

    fn value(&mut self, depth: usize) -> Option<Lit> {
        if depth > MAX_DEPTH {
            return None;
        }
        match self.peek()? {
            b'\'' | b'"' | b'u' => self.string().map(Lit::Str),
            c @ (b'(' | b'[') => {
                self.at += 1;
                let close = if c == b'(' { b')' } else { b']' };
                let mut items = Vec::new();
                let mut comma = true;
                while !self.take(close) {
                    if !comma {
                        return None;
                    }
                    items.push(self.value(depth + 1)?);
                    comma = self.take(b',');
                }
                // `(1)` is a number in brackets, which numpy does not write.
                if c == b'(' && items.len() == 1 && !comma {
                    return None;
                }
                Some(if c == b'(' { Lit::Tuple(items) } else { Lit::List(items) })
            }
            b'0'..=b'9' => {
                let python2 = self.python2;
                let word = self.word();
                let digits = if python2 { word.strip_suffix('L').unwrap_or(word) } else { word };
                digits.parse().ok().filter(|n| *n <= MAX).map(Lit::Int)
            }
            _ => match self.word() {
                "None" => Some(Lit::None),
                "True" => Some(Lit::Bool(true)),
                "False" => Some(Lit::Bool(false)),
                _ => None,
            },
        }
    }
}

/// The dimensions a tuple of integers gives.
pub fn shape(v: &Lit) -> Option<Vec<u64>> {
    let Lit::Tuple(items) = v else { return None };
    if items.len() > 64 {
        return None;
    }
    items.iter().map(|i| if let Lit::Int(n) = i { Some(*n) } else { None }).collect()
}

/// Exactly the keys `descr`, `fortran_order` and `shape`, in any order.
pub fn header(text: &str, python2: bool) -> Option<Header> {
    let mut r = Reader { text, at: 0, python2 };
    let (mut descr, mut order, mut dims) = (None, None, None);
    if !r.take(b'{') {
        return None;
    }
    let mut comma = true;
    while !r.take(b'}') {
        if !comma {
            return None;
        }
        let key = r.string()?;
        if !r.take(b':') {
            return None;
        }
        let value = r.value(0)?;
        let again = match key.as_str() {
            "descr" => descr.replace(value).is_some(),
            "fortran_order" => order.replace(if let Lit::Bool(b) = value { b } else { return None }).is_some(),
            "shape" => dims.replace(shape(&value)?).is_some(),
            _ => return None,
        };
        if again {
            return None;
        }
        comma = r.take(b',');
    }
    if r.peek().is_some() {
        return None;
    }
    Some(Header { descr: descr?, fortran_order: order?, shape: dims? })
}

/// The number of elements; `None` when there are too many.
pub fn elements(shape: &[u64]) -> Option<u64> {
    if shape.contains(&0) {
        return Some(0);
    }
    shape.iter().try_fold(1u64, |n, d| n.checked_mul(*d)).filter(|n| *n <= MAX)
}
