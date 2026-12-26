//! The json plugin's tokenizer (stage 1 of M3). It is private to this plugin: other parsers read json
//! trees through `deref`, never through this code.
//!
//! * [`Lexer`]: a resumable tokenizer. All of its state is plain data (see [`Lexer`]'s public
//!   fields), so a plugin can carry it in its step state and continue in the next window, in the
//!   middle of a string, a number or a literal. Whitespace is skipped.
//! * [`number_value`]: lossless numbers (`int`, `bigint`, or a float as the bits of the nearest f64;
//!   the original text stays recoverable through the token's span).
//!
//! No `core::fmt`, no serde, no unsafe code.
use alloc::vec::Vec;

/// Longest decoded string kept in the lexer buffer; longer strings are only measured (the plugin
/// then records the raw span instead of the text).
pub const STR_LIMIT: usize = 1 << 16;
/// Longest number or literal token.
pub const NUM_LIMIT: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Idle = 0,
    Num = 1,
    Lit = 2,
    Str = 3,
}

impl Mode {
    pub fn from_u64(n: u64) -> Option<Mode> {
        Some(match n {
            0 => Mode::Idle,
            1 => Mode::Num,
            2 => Mode::Lit,
            3 => Mode::Str,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tok {
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Colon,
    Comma,
    True,
    False,
    Null,
    /// A number; `float` when it has a fraction or an exponent. Text is in [`Lexer::buf`].
    Num { float: bool },
    /// A string. Decoded bytes are in [`Lexer::buf`] unless `overflow` (longer than [`STR_LIMIT`]).
    Str { overflow: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: Tok,
    /// Absolute offset of the first byte and one past the last.
    pub start: u64,
    pub end: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrKind {
    Malformed,
    Limit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lexed {
    Token(Token),
    /// All bytes were consumed (carried in the lexer); give it more.
    More,
    Error(ErrKind, &'static str),
}

/// The tokenizer. Fields are public so that a plugin can store and restore the state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lexer {
    /// Absolute offset of the next byte to feed.
    pub pos: u64,
    pub mode: Mode,
    /// Absolute offset where the current token began.
    pub tok_start: u64,
    /// Number/literal text, or decoded string bytes (valid UTF-8 is not guaranteed).
    pub buf: Vec<u8>,
    /// String escape state: 0 none, 1 after a backslash, 2..=5 inside `\uXXXX` (digits so far + 2).
    pub esc: u8,
    pub hex: u32,
    /// A pending high surrogate (0 if none).
    pub hi: u32,
    pub overflow: bool,
    pub float: bool,
}

fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

impl Lexer {
    pub fn new(pos: u64) -> Self {
        Lexer { pos, mode: Mode::Idle, tok_start: pos, buf: Vec::new(), esc: 0, hex: 0, hi: 0, overflow: false, float: false }
    }

    /// Feed bytes that start at `self.pos`. Returns how many were consumed and the outcome. After a
    /// token the lexer is idle and the unconsumed bytes can be fed again. `eof` means the source
    /// ends after `data`, so a pending number or literal is complete.
    pub fn feed(&mut self, data: &[u8], eof: bool) -> (usize, Lexed) {
        let mut i = 0;
        loop {
            match self.mode {
                Mode::Idle => {
                    while i < data.len() && is_ws(data[i]) {
                        i += 1;
                        self.pos += 1;
                    }
                    let Some(&b) = data.get(i) else { return (i, Lexed::More) };
                    self.tok_start = self.pos;
                    let single = match b {
                        b'{' => Some(Tok::LBrace),
                        b'}' => Some(Tok::RBrace),
                        b'[' => Some(Tok::LBracket),
                        b']' => Some(Tok::RBracket),
                        b':' => Some(Tok::Colon),
                        b',' => Some(Tok::Comma),
                        _ => None,
                    };
                    if let Some(kind) = single {
                        i += 1;
                        self.pos += 1;
                        return (i, Lexed::Token(Token { kind, start: self.tok_start, end: self.pos }));
                    }
                    self.buf.clear();
                    match b {
                        b'"' => {
                            self.mode = Mode::Str;
                            self.esc = 0;
                            self.hi = 0;
                            self.overflow = false;
                            i += 1;
                            self.pos += 1;
                        }
                        b'-' | b'0'..=b'9' => self.mode = Mode::Num,
                        b't' | b'f' | b'n' => self.mode = Mode::Lit,
                        _ => return (i, Lexed::Error(ErrKind::Malformed, "unexpected byte")),
                    }
                }
                Mode::Num => {
                    while let Some(&b) = data.get(i) {
                        if !matches!(b, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
                            return (i, self.finish_number());
                        }
                        if self.buf.len() >= NUM_LIMIT {
                            return (i, Lexed::Error(ErrKind::Limit, "number token too long"));
                        }
                        self.buf.push(b);
                        i += 1;
                        self.pos += 1;
                    }
                    return if eof { (i, self.finish_number()) } else { (i, Lexed::More) };
                }
                Mode::Lit => {
                    while let Some(&b) = data.get(i) {
                        if !b.is_ascii_lowercase() {
                            return (i, self.finish_literal());
                        }
                        self.buf.push(b);
                        i += 1;
                        self.pos += 1;
                        if !(b"true".starts_with(&self.buf) || b"false".starts_with(&self.buf) || b"null".starts_with(&self.buf)) {
                            return (i, Lexed::Error(ErrKind::Malformed, "bad literal"));
                        }
                    }
                    return if eof { (i, self.finish_literal()) } else { (i, Lexed::More) };
                }
                Mode::Str => {
                    while let Some(&b) = data.get(i) {
                        i += 1;
                        self.pos += 1;
                        match self.string_byte(b) {
                            StrStep::Continue => {}
                            StrStep::Closed => {
                                self.mode = Mode::Idle;
                                let kind = Tok::Str { overflow: self.overflow };
                                return (i, Lexed::Token(Token { kind, start: self.tok_start, end: self.pos }));
                            }
                            StrStep::Bad(m) => return (i, Lexed::Error(ErrKind::Malformed, m)),
                        }
                    }
                    return (i, Lexed::More);
                }
            }
        }
    }

    fn finish_number(&mut self) -> Lexed {
        self.mode = Mode::Idle;
        match check_number(&self.buf) {
            Some(float) => Lexed::Token(Token { kind: Tok::Num { float }, start: self.tok_start, end: self.pos }),
            None => Lexed::Error(ErrKind::Malformed, "bad number"),
        }
    }

    fn finish_literal(&mut self) -> Lexed {
        self.mode = Mode::Idle;
        let kind = match self.buf.as_slice() {
            b"true" => Tok::True,
            b"false" => Tok::False,
            b"null" => Tok::Null,
            _ => return Lexed::Error(ErrKind::Malformed, "bad literal"),
        };
        Lexed::Token(Token { kind, start: self.tok_start, end: self.pos })
    }

    /// Push a decoded byte (or drop it once the string is over the limit).
    fn emit(&mut self, b: u8) {
        if self.overflow {
            return;
        }
        if self.buf.len() >= STR_LIMIT {
            self.overflow = true;
            self.buf.clear();
            return;
        }
        self.buf.push(b);
    }

    fn emit_scalar(&mut self, c: u32) {
        // Generalized UTF-8: a lone surrogate is encoded as three bytes (the text is then not valid UTF-8).
        let mut tmp = [0u8; 4];
        let n = if c < 0x80 {
            tmp[0] = c as u8;
            1
        } else if c < 0x800 {
            tmp[0] = 0xc0 | (c >> 6) as u8;
            tmp[1] = 0x80 | (c & 0x3f) as u8;
            2
        } else if c < 0x10000 {
            tmp[0] = 0xe0 | (c >> 12) as u8;
            tmp[1] = 0x80 | ((c >> 6) & 0x3f) as u8;
            tmp[2] = 0x80 | (c & 0x3f) as u8;
            3
        } else {
            tmp[0] = 0xf0 | (c >> 18) as u8;
            tmp[1] = 0x80 | ((c >> 12) & 0x3f) as u8;
            tmp[2] = 0x80 | ((c >> 6) & 0x3f) as u8;
            tmp[3] = 0x80 | (c & 0x3f) as u8;
            4
        };
        for b in &tmp[..n] {
            self.emit(*b);
        }
    }

    fn flush_hi(&mut self) {
        if self.hi != 0 {
            let h = self.hi;
            self.hi = 0;
            self.emit_scalar(h);
        }
    }

    fn string_byte(&mut self, b: u8) -> StrStep {
        match self.esc {
            0 => match b {
                b'"' => {
                    self.flush_hi();
                    StrStep::Closed
                }
                b'\\' => {
                    self.esc = 1;
                    StrStep::Continue
                }
                0..=0x1f => StrStep::Bad("control character in string"),
                _ => {
                    self.flush_hi();
                    self.emit(b);
                    StrStep::Continue
                }
            },
            1 => {
                self.esc = 0;
                let c = match b {
                    b'"' => b'"',
                    b'\\' => b'\\',
                    b'/' => b'/',
                    b'b' => 8,
                    b'f' => 12,
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'u' => {
                        self.esc = 2;
                        self.hex = 0;
                        return StrStep::Continue;
                    }
                    _ => return StrStep::Bad("bad escape"),
                };
                self.flush_hi();
                self.emit(c);
                StrStep::Continue
            }
            n => {
                let d = match b {
                    b'0'..=b'9' => b - b'0',
                    b'a'..=b'f' => b - b'a' + 10,
                    b'A'..=b'F' => b - b'A' + 10,
                    _ => return StrStep::Bad("bad \\u escape"),
                } as u32;
                self.hex = self.hex << 4 | d;
                if n < 5 {
                    self.esc = n + 1;
                    return StrStep::Continue;
                }
                self.esc = 0;
                let u = self.hex;
                match u {
                    0xd800..=0xdbff => {
                        self.flush_hi();
                        self.hi = u;
                    }
                    0xdc00..=0xdfff if self.hi != 0 => {
                        let c = 0x10000 + ((self.hi - 0xd800) << 10) + (u - 0xdc00);
                        self.hi = 0;
                        self.emit_scalar(c);
                    }
                    _ => {
                        self.flush_hi();
                        self.emit_scalar(u);
                    }
                }
                StrStep::Continue
            }
        }
    }

    /// The bytes of the finished token (number text or decoded string), replacing the buffer.
    pub fn take_buf(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.buf)
    }
}

enum StrStep {
    Continue,
    Closed,
    Bad(&'static str),
}

/// Strict JSON number grammar. `Some(is_float)` when valid.
pub fn check_number(t: &[u8]) -> Option<bool> {
    let mut i = 0;
    if t.get(i) == Some(&b'-') {
        i += 1;
    }
    match t.get(i) {
        Some(b'0') => i += 1,
        Some(b'1'..=b'9') => {
            while matches!(t.get(i), Some(b'0'..=b'9')) {
                i += 1;
            }
        }
        _ => return None,
    }
    let mut float = false;
    if t.get(i) == Some(&b'.') {
        float = true;
        i += 1;
        let s = i;
        while matches!(t.get(i), Some(b'0'..=b'9')) {
            i += 1;
        }
        if i == s {
            return None;
        }
    }
    if matches!(t.get(i), Some(b'e' | b'E')) {
        float = true;
        i += 1;
        if matches!(t.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let s = i;
        while matches!(t.get(i), Some(b'0'..=b'9')) {
            i += 1;
        }
        if i == s {
            return None;
        }
    }
    (i == t.len()).then_some(float)
}

/// A number as the data model stores it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Num {
    Int(i128),
    /// Outside the CBOR integer range: sign and big-endian magnitude (`-1 - n` for negatives).
    Big { negative: bool, magnitude: Vec<u8> },
    /// The bits of the correctly rounded f64.
    F64(u64),
}

/// Convert a valid number token (see [`check_number`]).
pub fn number_value(text: &[u8], float: bool) -> Num {
    if float {
        let v = core::str::from_utf8(text).ok().and_then(|s| s.parse::<f64>().ok()).unwrap_or(f64::NAN);
        return Num::F64(v.to_bits());
    }
    let (negative, digits) = match text.split_first() {
        Some((b'-', rest)) => (true, rest),
        _ => (false, text),
    };
    let mut v: u128 = 0;
    let mut small = true;
    for d in digits {
        match v.checked_mul(10).and_then(|x| x.checked_add((d - b'0') as u128)) {
            Some(x) => v = x,
            None => {
                small = false;
                break;
            }
        }
    }
    if small {
        if !negative && v <= u64::MAX as u128 {
            return Num::Int(v as i128);
        }
        if negative && v <= 1u128 << 64 {
            return Num::Int(-(v as i128));
        }
    }
    // Big: decimal to big-endian bytes, 32 bits at a time.
    let mut limbs: Vec<u32> = Vec::new();
    for d in digits {
        let mut carry = (d - b'0') as u64;
        for l in limbs.iter_mut() {
            let x = *l as u64 * 10 + carry;
            *l = x as u32;
            carry = x >> 32;
        }
        if carry != 0 {
            limbs.push(carry as u32);
        }
    }
    let mut mag: Vec<u8> = Vec::new();
    for l in limbs.iter().rev() {
        mag.extend_from_slice(&l.to_be_bytes());
    }
    let lead = mag.iter().take_while(|b| **b == 0).count();
    mag.drain(..lead);
    if negative {
        // magnitude' = |v| - 1
        for b in mag.iter_mut().rev() {
            if *b == 0 {
                *b = 0xff;
            } else {
                *b -= 1;
                break;
            }
        }
        let lead = mag.iter().take_while(|b| **b == 0).count();
        mag.drain(..lead);
    }
    Num::Big { negative, magnitude: mag }
}
