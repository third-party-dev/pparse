//! The streaming writer: dump records in, XML out. Layout: no whitespace inside a row; one row per line;
//! an element without content is written self-closing (`<list/>`, `<text/>`).

use crate::{Error, Fidelity, Result, b64};
use pparse_cbor::{Decoder, Limits, Value};
use pparse_core::Store;
use pparse_core::identity::Uuid;
use std::io::Write;

const SECTIONS: [(&str, &str); 7] = [
    ("sources", "source"),
    ("nodes", "node"),
    ("fixed", "fixed-state"),
    ("thunks", "thunk"),
    ("overlays", "overlay"),
    ("errors", "error"),
    ("requests", "request"),
];
const TABLES: [&str; 7] = ["source", "node", "fixed", "thunk", "overlay", "error", "request"];
/// A `state` or `value` this small is written even at `index` fidelity.
const CHEAP_BYTES: usize = 64;

/// Writes `store` as a pparse-2 document of the given fidelity.
pub fn write_store(store: &Store, fidelity: Fidelity, w: &mut dyn Write) -> Result<()> {
    let mut x = Xml::new(w, fidelity);
    let mut err: Option<Error> = None;
    store.for_each_record(&mut |rec| {
        if err.is_none() {
            if let Err(e) = x.record(&rec) {
                err = Some(e);
            }
        }
    });
    match err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Writes the dump `bytes` (a CBOR sequence of dump records) as a pparse-2 document.
pub fn write_dump_bytes(dump: &[u8], fidelity: Fidelity, w: &mut dyn Write) -> Result<()> {
    let mut x = Xml::new(w, fidelity);
    let mut pos = 0;
    while pos < dump.len() {
        let mut d = Decoder::new(&dump[pos..], Limits::DEFAULT).map_err(Error::Cbor)?;
        let rec = d.value().map_err(Error::Cbor)?;
        pos += d.position();
        x.record(&rec)?;
    }
    if !x.done {
        return Err(Error::Dump("the dump has no end record"));
    }
    Ok(())
}

struct Xml<'w> {
    w: &'w mut dyn Write,
    fid: Fidelity,
    open: Option<usize>,
    next: usize,
    started: bool,
    done: bool,
}

fn items<'a, 'b>(v: &'b Value<'a>) -> Result<&'b [Value<'a>]> {
    match v {
        Value::List(l) => Ok(l),
        _ => Err(Error::Dump("a list was expected")),
    }
}

fn row<'a, 'b>(v: &'b Value<'a>, n: usize) -> Result<&'b [Value<'a>]> {
    let l = items(v)?;
    if l.len() != n {
        return Err(Error::Dump("a row has the wrong number of fields"));
    }
    Ok(l)
}

fn uint(v: &Value) -> Result<u64> {
    match v {
        Value::Int(n) if (0..=u64::MAX as i128).contains(n) => Ok(*n as u64),
        _ => Err(Error::Dump("an unsigned integer was expected")),
    }
}

fn text<'a>(v: &Value<'a>) -> Result<&'a str> {
    match v {
        Value::Text(s) => Ok(s),
        _ => Err(Error::Dump("text was expected")),
    }
}

fn boolean(v: &Value) -> Result<bool> {
    match v {
        Value::Bool(b) => Ok(*b),
        _ => Err(Error::Dump("a bool was expected")),
    }
}

/// XML 1.0 `Char`.
pub(crate) fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

fn cheap(v: &Value) -> bool {
    match v {
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float16(_) | Value::Float32(_) | Value::Float64(_) => true,
        Value::Text(s) => s.len() <= CHEAP_BYTES,
        Value::Bytes(b) => b.len() <= CHEAP_BYTES,
        _ => false,
    }
}

impl<'w> Xml<'w> {
    fn new(w: &'w mut dyn Write, fid: Fidelity) -> Self {
        Xml { w, fid, open: None, next: 0, started: false, done: false }
    }

    fn raw(&mut self, s: &str) -> Result<()> {
        self.w.write_all(s.as_bytes())?;
        Ok(())
    }

    fn esc(&mut self, s: &str) -> Result<()> {
        let mut start = 0;
        for (i, c) in s.char_indices() {
            let rep = match c {
                '<' => "&lt;",
                '>' => "&gt;",
                '&' => "&amp;",
                '"' => "&quot;",
                '\r' => "&#13;",
                '\t' => "&#9;",
                '\n' => "&#10;",
                _ => continue,
            };
            self.w.write_all(s[start..i].as_bytes())?;
            self.w.write_all(rep.as_bytes())?;
            start = i + c.len_utf8();
        }
        self.w.write_all(s[start..].as_bytes())?;
        Ok(())
    }

    /// Character data: the same escapes, except that tab and LF stay as they are.
    fn data(&mut self, s: &str) -> Result<()> {
        let mut start = 0;
        for (i, c) in s.char_indices() {
            let rep = match c {
                '<' => "&lt;",
                '>' => "&gt;",
                '&' => "&amp;",
                '"' => "&quot;",
                '\r' => "&#13;",
                _ => continue,
            };
            self.w.write_all(s[start..i].as_bytes())?;
            self.w.write_all(rep.as_bytes())?;
            start = i + c.len_utf8();
        }
        self.w.write_all(s[start..].as_bytes())?;
        Ok(())
    }

    /// ` name="value"` for a name or message the document can carry.
    fn attr(&mut self, name: &str, v: &str) -> Result<()> {
        if !v.chars().all(xml_char) {
            return Err(Error::Unrepresentable("a name holds a character XML 1.0 forbids"));
        }
        self.raw(" ")?;
        self.raw(name)?;
        self.raw("=\"")?;
        self.esc(v)?;
        self.raw("\"")
    }

    fn attr_u(&mut self, name: &str, n: u64) -> Result<()> {
        write!(self.w, " {name}=\"{n}\"")?;
        Ok(())
    }

    fn attr_b(&mut self, name: &str, b: bool) -> Result<()> {
        self.raw(if b { " " } else { " " })?;
        self.raw(name)?;
        self.raw(if b { "=\"true\"" } else { "=\"false\"" })
    }

    fn hex(&mut self, name: &str, b: &[u8]) -> Result<()> {
        let mut s = String::with_capacity(b.len() * 2);
        for x in b {
            s.push(char::from_digit((x >> 4) as u32, 16).unwrap_or('0'));
            s.push(char::from_digit((x & 15) as u32, 16).unwrap_or('0'));
        }
        self.raw(" ")?;
        self.raw(name)?;
        self.raw("=\"")?;
        self.raw(&s)?;
        self.raw("\"")
    }

    fn b64(&mut self, b: &[u8]) -> Result<()> {
        let mut out = Vec::with_capacity(b.len() / 3 * 4 + 4);
        b64::encode(b, &mut out);
        self.w.write_all(&out)?;
        Ok(())
    }

    // ---- Values ----

    fn value(&mut self, v: &Value) -> Result<()> {
        match v {
            Value::Null => self.raw("<null/>"),
            Value::Bool(b) => self.raw(if *b { "<bool value=\"true\"/>" } else { "<bool value=\"false\"/>" }),
            Value::Int(n) => {
                write!(self.w, "<int>{n}</int>")?;
                Ok(())
            }
            Value::BigInt { negative, magnitude } => {
                self.raw("<bigint>")?;
                let s = big_to_decimal(*negative, magnitude);
                self.raw(&s)?;
                self.raw("</bigint>")
            }
            Value::Float16(b) => {
                write!(self.w, "<float width=\"16\" bits=\"{b:04x}\"/>")?;
                Ok(())
            }
            Value::Float32(b) => {
                write!(self.w, "<float width=\"32\" bits=\"{b:08x}\"/>")?;
                Ok(())
            }
            Value::Float64(b) => {
                write!(self.w, "<float width=\"64\" bits=\"{b:016x}\"/>")?;
                Ok(())
            }
            Value::Text(s) => {
                if s.is_empty() {
                    self.raw("<text/>")
                } else if s.chars().all(xml_char) {
                    self.raw("<text>")?;
                    self.data(s)?;
                    self.raw("</text>")
                } else {
                    self.raw("<text form=\"base64\">")?;
                    self.b64(s.as_bytes())?;
                    self.raw("</text>")
                }
            }
            Value::EncodedText { encoding, raw } => {
                self.raw("<encoded-text")?;
                self.attr("encoding", encoding)?;
                if raw.is_empty() {
                    return self.raw("/>");
                }
                self.raw(">")?;
                self.b64(raw)?;
                self.raw("</encoded-text>")
            }
            Value::Bytes(b) => {
                if b.is_empty() {
                    return self.raw("<bytes/>");
                }
                self.raw("<bytes>")?;
                self.b64(b)?;
                self.raw("</bytes>")
            }
            Value::Span { source, offset, length } => {
                write!(self.w, "<span source=\"{source}\" offset=\"{offset}\" length=\"{length}\"/>")?;
                Ok(())
            }
            Value::List(l) => {
                if l.is_empty() {
                    return self.raw("<list/>");
                }
                self.raw("<list>")?;
                for i in l {
                    self.value(i)?;
                }
                self.raw("</list>")
            }
            Value::Map(m) => {
                if m.is_empty() {
                    return self.raw("<map/>");
                }
                self.raw("<map>")?;
                for (k, x) in m {
                    self.raw("<pair>")?;
                    self.value(k)?;
                    self.value(x)?;
                    self.raw("</pair>")?;
                }
                self.raw("</map>")
            }
            Value::NodeRef { id, generation } => {
                write!(self.w, "<noderef id=\"{id}\" generation=\"{generation}\"/>")?;
                Ok(())
            }
        }
    }

    /// `<name>VALUE</name>`.
    fn child(&mut self, name: &str, v: &Value) -> Result<()> {
        self.raw("<")?;
        self.raw(name)?;
        self.raw(">")?;
        self.value(v)?;
        self.raw("</")?;
        self.raw(name)?;
        self.raw(">")
    }

    /// A state or value child: omitted below the fidelity that carries it, unless it is cheap.
    fn child_omittable(&mut self, name: &str, v: &Value, full: bool) -> Result<()> {
        if full || cheap(v) {
            self.child(name, v)
        } else {
            self.raw("<")?;
            self.raw(name)?;
            self.raw(" omitted=\"true\"/>")
        }
    }

    fn error_elem(&mut self, e: &Value) -> Result<()> {
        let f = row(e, 2)?;
        let (code, msg) = (text(&f[0])?, text(&f[1])?);
        self.raw("<error")?;
        self.attr("code", code)?;
        if msg.is_empty() {
            return self.raw("/>");
        }
        if !msg.chars().all(xml_char) {
            return Err(Error::Unrepresentable("an error message holds a character XML 1.0 forbids"));
        }
        self.raw(">")?;
        self.data(msg)?;
        self.raw("</error>")
    }

    fn parser(&mut self, p: &Value) -> Result<()> {
        let f = row(p, 3)?;
        self.raw("<parser")?;
        self.attr("id", text(&f[0])?)?;
        self.attr("version", text(&f[1])?)?;
        match &f[2] {
            Value::Bytes(d) if d.len() == 32 => self.hex("fixed-digest", d)?,
            _ => return Err(Error::Dump("a digest of 32 bytes was expected")),
        }
        self.raw("/>")
    }

    // ---- structure ----

    fn enter(&mut self, idx: usize) -> Result<()> {
        if self.open == Some(idx) {
            return Ok(());
        }
        self.leave()?;
        if idx < self.next {
            return Err(Error::Dump("records are out of table order"));
        }
        while self.next < idx {
            self.empty_section()?;
        }
        self.raw("<")?;
        self.raw(SECTIONS[idx].0)?;
        self.raw(">\n")?;
        self.open = Some(idx);
        self.next = idx + 1;
        Ok(())
    }

    fn leave(&mut self) -> Result<()> {
        if let Some(j) = self.open.take() {
            self.raw("</")?;
            self.raw(SECTIONS[j].0)?;
            self.raw(">\n")?;
        }
        Ok(())
    }

    fn empty_section(&mut self) -> Result<()> {
        let name = SECTIONS[self.next].0;
        self.raw("<")?;
        self.raw(name)?;
        // Requests are carried at `resume` only; below it the section says so.
        if self.next == 6 && self.fid != Fidelity::Resume {
            self.raw(" omitted=\"true\"")?;
        }
        self.raw("/>\n")?;
        self.next += 1;
        Ok(())
    }

    fn record(&mut self, rec: &Value) -> Result<()> {
        let l = items(rec)?;
        let tag = text(l.first().ok_or(Error::Dump("an empty record"))?)?;
        match tag {
            "header" => {
                if self.started || !matches!(l.len(), 2 | 3) || uint(&l[1])? != 1 {
                    return Err(Error::Dump("a bad header record"));
                }
                self.started = true;
                self.raw("<pparse version=\"2\" fidelity=\"")?;
                self.raw(self.fid.name())?;
                self.raw("\"")?;
                if let Some(id) = l.get(2) {
                    let Value::Bytes(b) = id else { return Err(Error::Dump("a bad parse id")) };
                    let id = Uuid((*b).try_into().map_err(|_| Error::Dump("a bad parse id"))?);
                    self.attr("parse-id", &id.to_string())?;
                }
                self.raw(">\n")
            }
            "end" => {
                if !self.started || self.done || l.len() != 1 {
                    return Err(Error::Dump("a bad end record"));
                }
                self.leave()?;
                while self.next < 7 {
                    self.empty_section()?;
                }
                self.done = true;
                self.raw("</pparse>\n")
            }
            "stopped" => Err(Error::Dump("a parse that has stopped has no XML form: go on with its binary dump first")),
            t => {
                let Some(idx) = TABLES.iter().position(|n| *n == t) else { return Err(Error::Dump("an unknown record kind")) };
                if !self.started || self.done || l.len() != 2 {
                    return Err(Error::Dump("a record outside the header and the end"));
                }
                if idx == 6 && self.fid != Fidelity::Resume {
                    // The row is not carried; the section is written as omitted when the dump ends.
                    self.leave()?;
                    return Ok(());
                }
                self.enter(idx)?;
                let body = &l[1];
                match idx {
                    0 => self.source(body)?,
                    1 => self.node(body)?,
                    2 => self.fixed(body)?,
                    3 => self.thunk(body)?,
                    4 => self.overlay(body)?,
                    5 => self.error_row(body)?,
                    _ => self.request(body)?,
                }
                self.raw("\n")
            }
        }
    }

    fn source(&mut self, body: &Value) -> Result<()> {
        let f = row(body, 9)?;
        self.raw("<source")?;
        self.attr_u("id", uint(&f[0])?)?;
        self.attr_u("generation", uint(&f[1])?)?;
        self.attr("unipath", text(&f[2])?)?;
        self.attr("kind", text(&f[3])?)?;
        self.raw(">")?;
        // end
        let e = items(&f[4])?;
        self.raw("<end state=\"")?;
        self.raw(text(e.first().ok_or(Error::Dump("an empty end state"))?)?)?;
        self.raw("\"")?;
        match (text(&e[0])?, e.len()) {
            ("unknown", 1) => {}
            ("pending" | "final", 2) => self.attr_u("length", uint(&e[1])?)?,
            _ => return Err(Error::Dump("a bad end state")),
        }
        self.raw("/>")?;
        // verification
        match &f[5] {
            Value::Null => self.raw("<verification><null/></verification>")?,
            v => {
                let vf = row(v, 3)?;
                self.raw("<verification")?;
                self.attr_u("size", uint(&vf[0])?)?;
                self.attr("algorithm", text(&vf[1])?)?;
                let samples = items(&vf[2])?;
                if samples.is_empty() {
                    self.raw("/>")?;
                } else {
                    self.raw(">")?;
                    for s in samples {
                        let sf = row(s, 2)?;
                        let range = row(&sf[0], 2)?;
                        self.raw("<sample")?;
                        self.attr_u("offset", uint(&range[0])?)?;
                        self.attr_u("length", uint(&range[1])?)?;
                        match &sf[1] {
                            Value::Bytes(d) => self.hex("digest", d)?,
                            _ => return Err(Error::Dump("a digest was expected")),
                        }
                        self.raw("/>")?;
                    }
                    self.raw("</verification>")?;
                }
            }
        }
        // derivation
        match &f[6] {
            Value::Null => self.raw("<derivation><null/></derivation>")?,
            v => {
                let df = row(v, 3)?;
                self.raw("<derivation")?;
                self.attr("codec", text(&df[0])?)?;
                self.raw(">")?;
                self.child("params", &df[1])?;
                self.raw("<inputs>")?;
                for i in items(&df[2])? {
                    self.value(i)?;
                }
                self.raw("</inputs></derivation>")?;
            }
        }
        // holes
        let holes = items(&f[7])?;
        if holes.is_empty() {
            self.raw("<holes/>")?;
        } else {
            self.raw("<holes>")?;
            for h in holes {
                let hf = row(h, 3)?;
                self.raw("<hole")?;
                self.attr_u("offset", uint(&hf[0])?)?;
                self.attr_u("length", uint(&hf[1])?)?;
                self.raw(">")?;
                self.error_elem(&hf[2])?;
                self.raw("</hole>")?;
            }
            self.raw("</holes>")?;
        }
        // checkpoints
        let cps = items(&f[8])?;
        if self.fid != Fidelity::Resume {
            self.raw("<checkpoints omitted=\"true\"/>")?;
        } else if cps.is_empty() {
            self.raw("<checkpoints/>")?;
        } else {
            self.raw("<checkpoints>")?;
            for c in cps {
                let cf = row(c, 3)?;
                self.raw("<checkpoint")?;
                self.attr_u("input-offset", uint(&cf[0])?)?;
                self.attr_u("output-offset", uint(&cf[1])?)?;
                match &cf[2] {
                    Value::Bytes(b) if b.is_empty() => self.raw("/>")?,
                    Value::Bytes(b) => {
                        self.raw(">")?;
                        self.b64(b)?;
                        self.raw("</checkpoint>")?;
                    }
                    _ => return Err(Error::Dump("checkpoint state bytes were expected")),
                }
            }
            self.raw("</checkpoints>")?;
        }
        self.raw("</source>")
    }

    fn node(&mut self, body: &Value) -> Result<()> {
        let f = row(body, 13)?;
        self.raw("<node")?;
        self.attr_u("id", uint(&f[0])?)?;
        self.attr_u("generation", uint(&f[1])?)?;
        self.attr_u("ordinal", uint(&f[3])?)?;
        self.attr("kind", text(&f[4])?)?;
        self.attr_b("loaded", boolean(&f[9])?)?;
        self.attr_b("truncated", boolean(&f[10])?)?;
        self.attr_b("failed", boolean(&f[11])?)?;
        self.attr_b("required", boolean(&f[12])?)?;
        self.raw(">")?;
        self.child("parent", &f[2])?;
        self.child("span", &f[5])?;
        self.parser(&f[6])?;
        let resume = self.fid == Fidelity::Resume;
        self.child_omittable("state", &f[7], resume)?;
        self.child_omittable("value", &f[8], self.fid != Fidelity::Index)?;
        self.raw("</node>")
    }

    fn fixed(&mut self, body: &Value) -> Result<()> {
        let f = row(body, 2)?;
        self.raw("<fixed-state")?;
        match &f[0] {
            Value::Bytes(d) if d.len() == 32 => self.hex("digest", d)?,
            _ => return Err(Error::Dump("a digest of 32 bytes was expected")),
        }
        self.raw(">")?;
        let resume = self.fid == Fidelity::Resume;
        if resume {
            self.child("contents", &f[1])?;
        } else {
            self.raw("<contents omitted=\"true\"/>")?;
        }
        self.raw("</fixed-state>")
    }

    fn thunk(&mut self, body: &Value) -> Result<()> {
        let f = row(body, 5)?;
        self.raw("<thunk")?;
        self.attr_b("required", boolean(&f[4])?)?;
        self.raw(">")?;
        self.child("node", &f[0])?;
        self.parser(&f[1])?;
        let resume = self.fid == Fidelity::Resume;
        self.child_omittable("init-state", &f[2], resume)?;
        self.child("span", &f[3])?;
        self.raw("</thunk>")
    }

    fn overlay(&mut self, body: &Value) -> Result<()> {
        let f = row(body, 7)?;
        self.raw("<overlay")?;
        self.attr("kind", text(&f[0])?)?;
        self.attr_u("source", uint(&f[4])?)?;
        match &f[5] {
            Value::Null => {}
            v => self.attr_u("source-order", uint(v)?)?,
        }
        self.attr_u("emission-order", uint(&f[6])?)?;
        self.raw(">")?;
        self.child("target", &f[1])?;
        self.child("by", &f[2])?;
        self.child("detail", &f[3])?;
        self.raw("</overlay>")
    }

    fn error_row(&mut self, body: &Value) -> Result<()> {
        let f = row(body, 3)?;
        self.raw("<error")?;
        self.attr_u("ordinal", uint(&f[1])?)?;
        self.raw(">")?;
        self.child("node", &f[0])?;
        self.error_elem(&f[2])?;
        self.raw("</error>")
    }

    fn request(&mut self, body: &Value) -> Result<()> {
        let f = row(body, 2)?;
        self.raw("<request>")?;
        self.child("node", &f[0])?;
        self.child("request", &f[1])?;
        self.raw("</request>")
    }
}

/// Signed decimal of a CBOR bignum: positive is the magnitude, negative is `-1 - magnitude`.
pub(crate) fn big_to_decimal(negative: bool, magnitude: &[u8]) -> String {
    let mut m = magnitude.to_vec();
    if negative {
        // -1 - n has the absolute value n + 1.
        let mut i = m.len();
        loop {
            if i == 0 {
                m.insert(0, 1);
                break;
            }
            i -= 1;
            if m[i] == 0xff {
                m[i] = 0;
            } else {
                m[i] += 1;
                break;
            }
        }
    }
    // Repeated division by 10^9 on base-256 digits.
    let mut digits: Vec<u32> = Vec::new();
    while m.iter().any(|b| *b != 0) {
        let mut rem: u64 = 0;
        for b in m.iter_mut() {
            let cur = rem << 8 | *b as u64;
            *b = (cur / 1_000_000_000) as u8;
            rem = cur % 1_000_000_000;
        }
        digits.push(rem as u32);
        while m.first() == Some(&0) {
            m.remove(0);
        }
    }
    let mut s = String::new();
    if negative {
        s.push('-');
    }
    match digits.split_last() {
        None => s.push('0'),
        Some((top, rest)) => {
            s.push_str(&top.to_string());
            for d in rest.iter().rev() {
                s.push_str(&format!("{d:09}"));
            }
        }
    }
    s
}
