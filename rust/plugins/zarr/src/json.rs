//! A small reader for a JSON document that is in memory. (The json plugin gives the tree of it; this is for deciding.)

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Debug, PartialEq)]
pub enum Json<'a> {
    Null,
    Bool(bool),
    /// As it is written; also `NaN` and `Infinity`, which Python writes.
    Number(&'a str),
    Text(String),
    List(Vec<Json<'a>>),
    Map(Vec<(String, Json<'a>)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// The text ends too early.
    Cut,
    Bad,
}

const MAX_DEPTH: usize = 64;

impl<'a> Json<'a> {
    pub fn parse(text: &'a str) -> Result<Json<'a>, Wrong> {
        let mut p = Parser { text, at: 0 };
        let v = p.value(0)?;
        p.space();
        if p.at < text.len() { Err(Wrong::Bad) } else { Ok(v) }
    }

    /// The last one counts, as in Python.
    pub fn get(&self, key: &str) -> Option<&Json<'a>> {
        let Json::Map(m) = self else { return None };
        m.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn text(&self) -> Option<&str> {
        if let Json::Text(s) = self { Some(s) } else { None }
    }
    pub fn list(&self) -> Option<&[Json<'a>]> {
        if let Json::List(l) = self { Some(l) } else { None }
    }
    pub fn u64(&self) -> Option<u64> {
        if let Json::Number(n) = self { n.parse().ok() } else { None }
    }
    pub fn numbers(&self) -> Option<Vec<u64>> {
        self.list()?.iter().map(Json::u64).collect()
    }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Parser<'a> {
    fn space(&mut self) {
        let rest = &self.text.as_bytes()[self.at..];
        self.at += rest.iter().take_while(|b| b" \t\r\n".contains(b)).count();
    }

    fn peek(&self) -> Result<u8, Wrong> {
        self.text.as_bytes().get(self.at).copied().ok_or(Wrong::Cut)
    }

    fn word(&mut self, word: &str, v: Json<'a>) -> Result<Json<'a>, Wrong> {
        let rest = &self.text[self.at..];
        if rest.starts_with(word) {
            self.at += word.len();
            Ok(v)
        } else {
            Err(if word.starts_with(rest) { Wrong::Cut } else { Wrong::Bad })
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json<'a>, Wrong> {
        if depth > MAX_DEPTH {
            return Err(Wrong::Bad);
        }
        self.space();
        match self.peek()? {
            b'n' => self.word("null", Json::Null),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'N' => self.word("NaN", Json::Number("NaN")),
            b'I' => self.word("Infinity", Json::Number("Infinity")),
            b'"' => self.string().map(Json::Text),
            b'[' => {
                let mut out = Vec::new();
                while self.next(b'[', b']', out.is_empty())? {
                    out.push(self.value(depth + 1)?);
                }
                Ok(Json::List(out))
            }
            b'{' => {
                let mut out = Vec::new();
                while self.next(b'{', b'}', out.is_empty())? {
                    self.space();
                    let key = self.string()?;
                    self.space();
                    if self.peek()? != b':' {
                        return Err(Wrong::Bad);
                    }
                    self.at += 1;
                    out.push((key, self.value(depth + 1)?));
                }
                Ok(Json::Map(out))
            }
            b'-' | b'0'..=b'9' => {
                if self.text[self.at..].starts_with("-I") {
                    return self.word("-Infinity", Json::Number("-Infinity"));
                }
                let from = self.at;
                let n = self.text.as_bytes()[from..].iter().take_while(|b| b.is_ascii_digit() || b"+-.eE".contains(b)).count();
                self.at += n;
                let s = &self.text[from..self.at];
                if s.parse::<f64>().is_ok() { Ok(Json::Number(s)) } else { Err(if self.at == self.text.len() { Wrong::Cut } else { Wrong::Bad }) }
            }
            _ => Err(Wrong::Bad),
        }
    }

    /// Whether another item follows in a list or map; passes over what is between them.
    fn next(&mut self, open: u8, close: u8, first: bool) -> Result<bool, Wrong> {
        self.space();
        let c = self.peek()?;
        if first && c == open {
            self.at += 1;
            self.space();
            if self.peek()? == close {
                self.at += 1;
                return Ok(false);
            }
            return Ok(true);
        }
        self.at += 1;
        match c {
            b',' if !first => Ok(true),
            c if c == close => Ok(false),
            _ => Err(Wrong::Bad),
        }
    }

    fn string(&mut self) -> Result<String, Wrong> {
        if self.peek()? != b'"' {
            return Err(Wrong::Bad);
        }
        self.at += 1;
        let mut out = String::new();
        loop {
            let rest = &self.text[self.at..];
            let n = rest.find(['"', '\\']).ok_or(Wrong::Cut)?;
            out.push_str(&rest[..n]);
            self.at += n + 1;
            if rest.as_bytes()[n] == b'"' {
                return Ok(out);
            }
            let c = self.peek()?;
            self.at += 1;
            out.push(match c {
                b'n' => '\n',
                b't' => '\t',
                b'r' => '\r',
                b'b' => '\u{8}',
                b'f' => '\u{c}',
                b'"' | b'\\' | b'/' => c as char,
                b'u' => {
                    let mut n = self.hex()?;
                    if (0xd800..0xdc00).contains(&n) && self.text[self.at..].starts_with("\\u") {
                        let back = self.at;
                        self.at += 2;
                        let low = self.hex()?;
                        if (0xdc00..0xe000).contains(&low) {
                            n = 0x10000 + ((n - 0xd800) << 10) + (low - 0xdc00);
                        } else {
                            self.at = back;
                        }
                    }
                    char::from_u32(n).unwrap_or('\u{fffd}')
                }
                _ => return Err(Wrong::Bad),
            });
        }
    }

    fn hex(&mut self) -> Result<u32, Wrong> {
        let s = self.text.as_bytes().get(self.at..self.at + 4).ok_or(Wrong::Cut)?;
        self.at += 4;
        s.iter().try_fold(0, |n, b| Some(n << 4 | char::from(*b).to_digit(16)?)).ok_or(Wrong::Bad)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents() {
        let text = r#" {"a": [1, -2.5e3, NaN, -Infinity], "b": {"c": "x\n\u00e9\ud83d\ude00\"", "d": []}, "b2": {}, "t": [true, false, null]} "#;
        let v = Json::parse(text).unwrap();
        assert_eq!(v.get("a").unwrap().list().unwrap()[1..], [Json::Number("-2.5e3"), Json::Number("NaN"), Json::Number("-Infinity")]);
        assert_eq!(v.get("b").unwrap().get("c").unwrap().text(), Some("x\n\u{e9}\u{1f600}\""));
        for end in (0..text.trim_end().len()).filter(|e| text.is_char_boundary(*e)) {
            assert_eq!(Json::parse(&text[..end]), Err(Wrong::Cut), "{end}");
        }
        for bad in ["{,}", "[1,]", "{\"a\" 1}", "[1 2]", "1 2", "\"\\x\"", "nul!", "{1:2}", "[1}", "--1 "] {
            assert_eq!(Json::parse(bad), Err(Wrong::Bad), "{bad}");
        }
        assert_eq!(Json::parse(&"[".repeat(100)), Err(Wrong::Bad));
    }
}
