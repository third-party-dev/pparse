//! The streaming reader: a `resume` document in, the dump out (and from it a `Store`). One row element at a
//! time is parsed into a small tree and encoded at once, so memory is bounded by the largest row.

use crate::write::xml_char;
use crate::{Error, Fidelity, Result, b64};
use pparse_cbor::{Value, encode_value};
use pparse_core::Store;
use pparse_core::identity::Uuid;
use std::io::Read;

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
/// Element nesting a row may have (Values nest at most 64 deep in the CBOR profile, two elements per level).
const MAX_DEPTH: usize = 400;

fn xml<T>(m: impl Into<String>) -> Result<T> {
    Err(Error::Xml(m.into()))
}

// ---------- an owned Value ----------

enum Ov {
    Null,
    Bool(bool),
    Int(i128),
    Big { negative: bool, magnitude: Vec<u8> },
    F16(u16),
    F32(u32),
    F64(u64),
    Text(String),
    Enc { encoding: String, raw: Vec<u8> },
    Bytes(Vec<u8>),
    Span(u64, u64, u64),
    List(Vec<Ov>),
    Map(Vec<(Ov, Ov)>),
    Ref(u64, u64),
}

impl Ov {
    fn view(&self) -> Value<'_> {
        match self {
            Ov::Null => Value::Null,
            Ov::Bool(b) => Value::Bool(*b),
            Ov::Int(n) => Value::Int(*n),
            Ov::Big { negative, magnitude } => Value::BigInt { negative: *negative, magnitude },
            Ov::F16(b) => Value::Float16(*b),
            Ov::F32(b) => Value::Float32(*b),
            Ov::F64(b) => Value::Float64(*b),
            Ov::Text(s) => Value::Text(s),
            Ov::Enc { encoding, raw } => Value::EncodedText { encoding, raw },
            Ov::Bytes(b) => Value::Bytes(b),
            Ov::Span(s, o, l) => Value::Span { source: *s, offset: *o, length: *l },
            Ov::List(l) => Value::List(l.iter().map(Ov::view).collect()),
            Ov::Map(m) => Value::Map(m.iter().map(|(k, v)| (k.view(), v.view())).collect()),
            Ov::Ref(i, g) => Value::NodeRef { id: *i, generation: *g },
        }
    }
}

fn u(n: u64) -> Ov {
    Ov::Int(n as i128)
}

// ---------- bytes in ----------

struct Src<R: Read> {
    r: R,
    buf: Vec<u8>,
    pos: usize,
    len: usize,
}

impl<R: Read> Src<R> {
    fn new(r: R) -> Self {
        Src { r, buf: vec![0; 1 << 16], pos: 0, len: 0 }
    }

    fn fill(&mut self) -> Result<bool> {
        if self.pos < self.len {
            return Ok(true);
        }
        self.len = self.r.read(&mut self.buf)?;
        self.pos = 0;
        Ok(self.len > 0)
    }

    fn peek(&mut self) -> Result<Option<u8>> {
        Ok(if self.fill()? { Some(self.buf[self.pos]) } else { None })
    }

    fn next(&mut self) -> Result<Option<u8>> {
        let b = self.peek()?;
        if b.is_some() {
            self.pos += 1;
        }
        Ok(b)
    }
}

// ---------- tokens ----------

enum Tok {
    Start { name: String, attrs: Vec<(String, String)>, empty: bool },
    End(String),
    Text(String),
    Eof,
}

struct Lexer<R: Read> {
    s: Src<R>,
}

fn name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b':'
}

fn name_char(b: u8) -> bool {
    name_start(b) || b.is_ascii_digit() || b == b'-' || b == b'.'
}

impl<R: Read> Lexer<R> {
    fn name(&mut self) -> Result<String> {
        let mut v = Vec::new();
        match self.s.peek()? {
            Some(b) if name_start(b) => {}
            _ => return xml("a name was expected"),
        }
        while let Some(b) = self.s.peek()? {
            if !name_char(b) {
                break;
            }
            v.push(b);
            self.s.pos += 1;
        }
        Ok(String::from_utf8(v).map_err(|_| Error::Xml("a name is not UTF-8".into()))?)
    }

    fn space(&mut self) -> Result<()> {
        while let Some(b) = self.s.peek()? {
            if !matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                break;
            }
            self.s.pos += 1;
        }
        Ok(())
    }

    fn expect(&mut self, lit: &str) -> Result<()> {
        for b in lit.bytes() {
            if self.s.next()? != Some(b) {
                return xml(format!("expected `{lit}`"));
            }
        }
        Ok(())
    }

    /// The text of a reference after `&`, up to and including `;`.
    fn entity(&mut self, out: &mut Vec<u8>) -> Result<()> {
        let mut e = Vec::new();
        loop {
            match self.s.next()? {
                Some(b';') => break,
                Some(b) if e.len() < 12 => e.push(b),
                _ => return xml("a bad character reference"),
            }
        }
        let c = match e.as_slice() {
            b"lt" => '<',
            b"gt" => '>',
            b"amp" => '&',
            b"quot" => '"',
            b"apos" => '\'',
            [b'#', b'x', rest @ ..] => char_ref(rest, 16)?,
            [b'#', rest @ ..] => char_ref(rest, 10)?,
            _ => return xml("an unknown entity"),
        };
        let mut b = [0u8; 4];
        out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
        Ok(())
    }

    fn attr_value(&mut self) -> Result<String> {
        let q = match self.s.next()? {
            Some(q @ (b'"' | b'\'')) => q,
            _ => return xml("an attribute value must be quoted"),
        };
        let mut v = Vec::new();
        loop {
            match self.s.next()? {
                Some(b) if b == q => break,
                Some(b'&') => self.entity(&mut v)?,
                Some(b'<') => return xml("`<` in an attribute value"),
                Some(b) => v.push(b),
                None => return xml("the document ends inside an attribute"),
            }
        }
        String::from_utf8(v).map_err(|_| Error::Xml("an attribute is not UTF-8".into()))
    }

    fn skip_until(&mut self, end: &str) -> Result<()> {
        let end = end.as_bytes();
        let mut win: Vec<u8> = Vec::new();
        loop {
            let Some(b) = self.s.next()? else { return xml("the document ends inside a comment or declaration") };
            win.push(b);
            if win.len() > end.len() {
                win.remove(0);
            }
            if win == end {
                return Ok(());
            }
        }
    }

    fn token(&mut self) -> Result<Tok> {
        let Some(b) = self.s.peek()? else { return Ok(Tok::Eof) };
        if b != b'<' {
            let mut v = Vec::new();
            while let Some(b) = self.s.peek()? {
                match b {
                    b'<' => break,
                    b'&' => {
                        self.s.pos += 1;
                        self.entity(&mut v)?;
                    }
                    _ => {
                        v.push(b);
                        self.s.pos += 1;
                    }
                }
            }
            let t = String::from_utf8(v).map_err(|_| Error::Xml("text is not UTF-8".into()))?;
            if !t.chars().all(xml_char) {
                return xml("a character XML 1.0 forbids");
            }
            return Ok(Tok::Text(t));
        }
        self.s.pos += 1;
        match self.s.peek()? {
            Some(b'/') => {
                self.s.pos += 1;
                let n = self.name()?;
                self.space()?;
                self.expect(">")?;
                Ok(Tok::End(n))
            }
            Some(b'?') => {
                self.skip_until("?>")?;
                self.token()
            }
            Some(b'!') => {
                self.s.pos += 1;
                match self.s.peek()? {
                    Some(b'-') => {
                        self.expect("--")?;
                        self.skip_until("-->")?;
                        self.token()
                    }
                    Some(b'[') => {
                        self.expect("[CDATA[")?;
                        let mut v = Vec::new();
                        loop {
                            let Some(b) = self.s.next()? else { return xml("the document ends inside CDATA") };
                            v.push(b);
                            if v.ends_with(b"]]>") {
                                v.truncate(v.len() - 3);
                                break;
                            }
                        }
                        Ok(Tok::Text(String::from_utf8(v).map_err(|_| Error::Xml("text is not UTF-8".into()))?))
                    }
                    _ => xml("a DOCTYPE or other declaration is not part of pparse-2"),
                }
            }
            _ => {
                let name = self.name()?;
                let mut attrs: Vec<(String, String)> = Vec::new();
                loop {
                    self.space()?;
                    match self.s.peek()? {
                        Some(b'/') => {
                            self.s.pos += 1;
                            self.expect(">")?;
                            return Ok(Tok::Start { name, attrs, empty: true });
                        }
                        Some(b'>') => {
                            self.s.pos += 1;
                            return Ok(Tok::Start { name, attrs, empty: false });
                        }
                        _ => {
                            let k = self.name()?;
                            self.space()?;
                            self.expect("=")?;
                            self.space()?;
                            let v = self.attr_value()?;
                            if attrs.iter().any(|(n, _)| *n == k) {
                                return xml(format!("attribute {k} twice"));
                            }
                            attrs.push((k, v));
                        }
                    }
                }
            }
        }
    }
}

fn char_ref(digits: &[u8], radix: u32) -> Result<char> {
    let s = std::str::from_utf8(digits).map_err(|_| Error::Xml("a bad character reference".into()))?;
    let n = u32::from_str_radix(s, radix).map_err(|_| Error::Xml("a bad character reference".into()))?;
    char::from_u32(n).filter(|c| xml_char(*c)).ok_or_else(|| Error::Xml("a character reference to a forbidden character".into()))
}

// ---------- a row as a tree ----------

struct Elem {
    name: String,
    attrs: Vec<(String, String)>,
    kids: Vec<Kid>,
}

enum Kid {
    E(Elem),
    T(String),
}

impl Elem {
    fn attr(&self, n: &str) -> Result<&str> {
        self.attrs.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str()).ok_or_else(|| Error::Xml(format!("<{}> needs the attribute {n}", self.name)))
    }

    fn opt_attr(&self, n: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str())
    }

    fn only_attrs(&self, names: &[&str]) -> Result<()> {
        if self.attrs.len() != names.len() || !self.attrs.iter().all(|(k, _)| names.contains(&k.as_str())) {
            return xml(format!("<{}> has unexpected attributes", self.name));
        }
        Ok(())
    }

    fn u64(&self, n: &str) -> Result<u64> {
        dec_u64(self.attr(n)?)
    }

    fn bool(&self, n: &str) -> Result<bool> {
        match self.attr(n)? {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => xml(format!("{n} must be true or false")),
        }
    }

    /// The element children (text that is only whitespace is ignored).
    fn elems(&self) -> Result<Vec<&Elem>> {
        let mut v = Vec::new();
        for k in &self.kids {
            match k {
                Kid::E(e) => v.push(e),
                Kid::T(t) if t.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r')) => {}
                Kid::T(_) => return xml(format!("text inside <{}>", self.name)),
            }
        }
        Ok(v)
    }

    /// The character data of a leaf element.
    fn data(&self) -> Result<String> {
        let mut s = String::new();
        for k in &self.kids {
            match k {
                Kid::T(t) => s.push_str(t),
                Kid::E(_) => return xml(format!("an element inside <{}>", self.name)),
            }
        }
        Ok(s)
    }

    /// The children in exactly this order.
    fn fields(&self, names: &[&str]) -> Result<Vec<&Elem>> {
        let e = self.elems()?;
        if e.len() != names.len() || !e.iter().zip(names).all(|(a, n)| a.name == *n) {
            return xml(format!("<{}> must hold {}", self.name, names.join(", ")));
        }
        Ok(e)
    }

    /// `<name><VALUE/></name>`.
    fn value_child(&self) -> Result<Ov> {
        if self.opt_attr("omitted").is_some() {
            return Err(Error::NotResumable);
        }
        let e = self.elems()?;
        match e.as_slice() {
            [v] if self.attrs.is_empty() => value(v),
            _ => xml(format!("<{}> must hold exactly one Value", self.name)),
        }
    }
}

fn dec_u64(s: &str) -> Result<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0')) {
        return xml(format!("`{s}` is not an unsigned decimal"));
    }
    s.parse().map_err(|_| Error::Xml(format!("`{s}` is too large")))
}

fn hex(s: &str, n: usize) -> Result<Vec<u8>> {
    if s.len() != n * 2 || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return xml("a digest must be lowercase hex");
    }
    Ok((0..n).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap_or(0)).collect())
}

fn hex_bits(s: &str, digits: usize) -> Result<u64> {
    if s.len() != digits || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return xml("float bits must be lowercase hex of the width");
    }
    u64::from_str_radix(s, 16).map_err(|_| Error::Xml("bad float bits".into()))
}

fn decimal_to_big(neg: bool, digits: &str) -> Result<Vec<u8>> {
    // Magnitude as big-endian bytes; for a negative number the CBOR magnitude is |n| - 1.
    let mut m: Vec<u8> = Vec::new();
    for d in digits.bytes() {
        let mut carry = (d - b'0') as u32;
        for b in m.iter_mut().rev() {
            let cur = *b as u32 * 10 + carry;
            *b = cur as u8;
            carry = cur >> 8;
        }
        while carry > 0 {
            m.insert(0, carry as u8);
            carry >>= 8;
        }
    }
    if neg {
        // subtract one
        let mut i = m.len();
        loop {
            if i == 0 {
                return xml("a negative bigint of zero");
            }
            i -= 1;
            if m[i] == 0 {
                m[i] = 0xff;
            } else {
                m[i] -= 1;
                break;
            }
        }
        while m.first() == Some(&0) {
            m.remove(0);
        }
    }
    Ok(m)
}

fn value(e: &Elem) -> Result<Ov> {
    match e.name.as_str() {
        "null" => {
            e.only_attrs(&[])?;
            e.fields(&[])?;
            Ok(Ov::Null)
        }
        "bool" => {
            e.only_attrs(&["value"])?;
            e.fields(&[])?;
            Ok(Ov::Bool(e.bool("value")?))
        }
        "int" => {
            e.only_attrs(&[])?;
            let s = e.data()?;
            let body = s.strip_prefix('-').unwrap_or(&s);
            if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) || (body.len() > 1 && body.starts_with('0')) || s == "-0" {
                return xml(format!("`{s}` is not a canonical integer"));
            }
            let n: i128 = s.parse().map_err(|_| Error::Xml("an integer is too large".into()))?;
            if !(-(1i128 << 64)..(1i128 << 64)).contains(&n) {
                return xml("an <int> outside the 64-bit CBOR range must be a <bigint>");
            }
            Ok(Ov::Int(n))
        }
        "bigint" => {
            e.only_attrs(&[])?;
            let s = e.data()?;
            let (neg, body) = match s.strip_prefix('-') {
                Some(b) => (true, b),
                None => (false, s.as_str()),
            };
            if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) || body.starts_with('0') {
                return xml(format!("`{s}` is not a canonical integer"));
            }
            Ok(Ov::Big { negative: neg, magnitude: decimal_to_big(neg, body)? })
        }
        "float" => {
            e.only_attrs(&["width", "bits"])?;
            e.fields(&[])?;
            let bits = e.attr("bits")?;
            Ok(match e.attr("width")? {
                "16" => Ov::F16(hex_bits(bits, 4)? as u16),
                "32" => Ov::F32(hex_bits(bits, 8)? as u32),
                "64" => Ov::F64(hex_bits(bits, 16)?),
                _ => return xml("a float width must be 16, 32 or 64"),
            })
        }
        "text" => {
            let s = e.data()?;
            match e.opt_attr("form") {
                None => {
                    e.only_attrs(&[])?;
                    Ok(Ov::Text(s))
                }
                Some("base64") => {
                    e.only_attrs(&["form"])?;
                    let raw = b64::decode(&s).ok_or_else(|| Error::Xml("bad base64".into()))?;
                    Ok(Ov::Text(String::from_utf8(raw).map_err(|_| Error::Xml("base64 text is not UTF-8".into()))?))
                }
                _ => xml("an unknown text form"),
            }
        }
        "encoded-text" => {
            e.only_attrs(&["encoding"])?;
            let raw = b64::decode(&e.data()?).ok_or_else(|| Error::Xml("bad base64".into()))?;
            Ok(Ov::Enc { encoding: e.attr("encoding")?.to_string(), raw })
        }
        "bytes" => {
            e.only_attrs(&[])?;
            Ok(Ov::Bytes(b64::decode(&e.data()?).ok_or_else(|| Error::Xml("bad base64".into()))?))
        }
        "span" => {
            e.only_attrs(&["source", "offset", "length"])?;
            e.fields(&[])?;
            Ok(Ov::Span(e.u64("source")?, e.u64("offset")?, e.u64("length")?))
        }
        "noderef" => {
            e.only_attrs(&["id", "generation"])?;
            e.fields(&[])?;
            Ok(Ov::Ref(e.u64("id")?, e.u64("generation")?))
        }
        "list" => {
            e.only_attrs(&[])?;
            Ok(Ov::List(e.elems()?.into_iter().map(value).collect::<Result<_>>()?))
        }
        "map" => {
            e.only_attrs(&[])?;
            let mut pairs = Vec::new();
            for p in e.elems()? {
                if p.name != "pair" {
                    return xml("a <map> holds <pair> elements");
                }
                p.only_attrs(&[])?;
                match p.elems()?.as_slice() {
                    [k, v] => pairs.push((value(k)?, value(v)?)),
                    _ => return xml("a <pair> holds exactly two Values"),
                }
            }
            Ok(Ov::Map(pairs))
        }
        other => xml(format!("<{other}> is not a Value element")),
    }
}

// ---------- rows ----------

fn parser(e: &Elem) -> Result<Ov> {
    if e.name != "parser" {
        return xml("<parser> was expected");
    }
    e.only_attrs(&["id", "version", "fixed-digest"])?;
    e.fields(&[])?;
    Ok(Ov::List(vec![Ov::Text(e.attr("id")?.into()), Ov::Text(e.attr("version")?.into()), Ov::Bytes(hex(e.attr("fixed-digest")?, 32)?)]))
}

fn error_of(e: &Elem) -> Result<Ov> {
    if e.name != "error" {
        return xml("<error> was expected");
    }
    e.only_attrs(&["code"])?;
    Ok(Ov::List(vec![Ov::Text(e.attr("code")?.into()), Ov::Text(e.data()?)]))
}

fn source(e: &Elem) -> Result<Ov> {
    e.only_attrs(&["id", "generation", "unipath", "kind"])?;
    let c = e.fields(&["end", "verification", "derivation", "holes", "checkpoints"])?;
    // end
    let end = c[0];
    let end = match end.attr("state")? {
        "unknown" => {
            end.only_attrs(&["state"])?;
            Ov::List(vec![Ov::Text("unknown".into())])
        }
        s @ ("pending" | "final") => {
            end.only_attrs(&["state", "length"])?;
            Ov::List(vec![Ov::Text(s.into()), u(end.u64("length")?)])
        }
        _ => return xml("a bad end state"),
    };
    // verification
    let v = c[1];
    let verification = if v.attrs.is_empty() {
        match v.elems()?.as_slice() {
            [n] if n.name == "null" => Ov::Null,
            _ => return xml("a verification needs size and algorithm, or <null/>"),
        }
    } else {
        v.only_attrs(&["size", "algorithm"])?;
        let mut samples = Vec::new();
        for s in v.elems()? {
            if s.name != "sample" {
                return xml("a <verification> holds <sample> elements");
            }
            s.only_attrs(&["offset", "length", "digest"])?;
            samples.push(Ov::List(vec![Ov::List(vec![u(s.u64("offset")?), u(s.u64("length")?)]), Ov::Bytes(decode_digest(s.attr("digest")?)?)]));
        }
        Ov::List(vec![u(v.u64("size")?), Ov::Text(v.attr("algorithm")?.into()), Ov::List(samples)])
    };
    // derivation
    let d = c[2];
    let derivation = if d.attrs.is_empty() {
        match d.elems()?.as_slice() {
            [n] if n.name == "null" => Ov::Null,
            _ => return xml("a derivation needs a codec, or <null/>"),
        }
    } else {
        d.only_attrs(&["codec"])?;
        let f = d.fields(&["params", "inputs"])?;
        let inputs = f[1].elems()?.into_iter().map(value).collect::<Result<Vec<_>>>()?;
        Ov::List(vec![Ov::Text(d.attr("codec")?.into()), f[0].value_child()?, Ov::List(inputs)])
    };
    // holes
    let mut holes = Vec::new();
    for h in c[3].elems()? {
        if h.name != "hole" {
            return xml("<holes> holds <hole> elements");
        }
        h.only_attrs(&["offset", "length"])?;
        let f = h.fields(&["error"])?;
        holes.push(Ov::List(vec![u(h.u64("offset")?), u(h.u64("length")?), error_of(f[0])?]));
    }
    // checkpoints
    if c[4].opt_attr("omitted").is_some() {
        return Err(Error::NotResumable);
    }
    let mut cps = Vec::new();
    for k in c[4].elems()? {
        if k.name != "checkpoint" {
            return xml("<checkpoints> holds <checkpoint> elements");
        }
        k.only_attrs(&["input-offset", "output-offset"])?;
        let state = b64::decode(&k.data()?).ok_or_else(|| Error::Xml("bad base64".into()))?;
        cps.push(Ov::List(vec![u(k.u64("input-offset")?), u(k.u64("output-offset")?), Ov::Bytes(state)]));
    }
    Ok(Ov::List(vec![
        u(e.u64("id")?),
        u(e.u64("generation")?),
        Ov::Text(e.attr("unipath")?.into()),
        Ov::Text(e.attr("kind")?.into()),
        end,
        verification,
        derivation,
        Ov::List(holes),
        Ov::List(cps),
    ]))
}

fn decode_digest(s: &str) -> Result<Vec<u8>> {
    if s.len() % 2 != 0 || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return xml("a digest must be lowercase hex");
    }
    hex(s, s.len() / 2)
}

fn node(e: &Elem) -> Result<Ov> {
    e.only_attrs(&["id", "generation", "ordinal", "kind", "loaded", "truncated", "failed", "required"])?;
    let c = e.fields(&["parent", "span", "parser", "state", "value"])?;
    Ok(Ov::List(vec![
        u(e.u64("id")?),
        u(e.u64("generation")?),
        c[0].value_child()?,
        u(e.u64("ordinal")?),
        Ov::Text(e.attr("kind")?.into()),
        c[1].value_child()?,
        parser(c[2])?,
        c[3].value_child()?,
        c[4].value_child()?,
        Ov::Bool(e.bool("loaded")?),
        Ov::Bool(e.bool("truncated")?),
        Ov::Bool(e.bool("failed")?),
        Ov::Bool(e.bool("required")?),
    ]))
}

fn fixed(e: &Elem) -> Result<Ov> {
    e.only_attrs(&["digest"])?;
    let c = e.fields(&["contents"])?;
    Ok(Ov::List(vec![Ov::Bytes(hex(e.attr("digest")?, 32)?), c[0].value_child()?]))
}

fn thunk(e: &Elem) -> Result<Ov> {
    e.only_attrs(&["required"])?;
    let c = e.fields(&["node", "parser", "init-state", "span"])?;
    Ok(Ov::List(vec![c[0].value_child()?, parser(c[1])?, c[2].value_child()?, c[3].value_child()?, Ov::Bool(e.bool("required")?)]))
}

fn overlay(e: &Elem) -> Result<Ov> {
    let has_order = e.opt_attr("source-order").is_some();
    e.only_attrs(if has_order { &["kind", "source", "source-order", "emission-order"][..] } else { &["kind", "source", "emission-order"][..] })?;
    let c = e.fields(&["target", "by", "detail"])?;
    Ok(Ov::List(vec![
        Ov::Text(e.attr("kind")?.into()),
        c[0].value_child()?,
        c[1].value_child()?,
        c[2].value_child()?,
        u(e.u64("source")?),
        if has_order { u(e.u64("source-order")?) } else { Ov::Null },
        u(e.u64("emission-order")?),
    ]))
}

fn error_row(e: &Elem) -> Result<Ov> {
    e.only_attrs(&["ordinal"])?;
    let c = e.fields(&["node", "error"])?;
    Ok(Ov::List(vec![c[0].value_child()?, u(e.u64("ordinal")?), error_of(c[1])?]))
}

fn request(e: &Elem) -> Result<Ov> {
    e.only_attrs(&[])?;
    let c = e.fields(&["node", "request"])?;
    Ok(Ov::List(vec![c[0].value_child()?, c[1].value_child()?]))
}

// ---------- the document ----------

struct Reader<R: Read> {
    lx: Lexer<R>,
}

impl<R: Read> Reader<R> {
    /// Tokens, skipping whitespace-only text between elements.
    fn tok(&mut self) -> Result<Tok> {
        loop {
            match self.lx.token()? {
                Tok::Text(t) if t.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r')) => continue,
                t => return Ok(t),
            }
        }
    }

    fn elem(&mut self, name: String, attrs: Vec<(String, String)>, empty: bool, depth: usize) -> Result<Elem> {
        if depth > MAX_DEPTH {
            return xml("elements nest too deeply");
        }
        let mut e = Elem { name, attrs, kids: Vec::new() };
        if empty {
            return Ok(e);
        }
        loop {
            match self.lx.token()? {
                Tok::Start { name, attrs, empty } => e.kids.push(Kid::E(self.elem(name, attrs, empty, depth + 1)?)),
                Tok::End(n) => {
                    if n != e.name {
                        return xml(format!("</{n}> closes <{}>", e.name));
                    }
                    return Ok(e);
                }
                Tok::Text(t) => match e.kids.last_mut() {
                    Some(Kid::T(prev)) => prev.push_str(&t),
                    _ => e.kids.push(Kid::T(t)),
                },
                Tok::Eof => return xml("the document ends inside an element"),
            }
        }
    }

    fn run(&mut self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let rec = |out: &mut Vec<u8>, tag: &str, body: Vec<Ov>| {
            let mut items = vec![Ov::Text(tag.into())];
            items.extend(body);
            encode_value(out, &Ov::List(items).view());
        };
        let Tok::Start { name, attrs, empty: false } = self.tok()? else { return xml("the root element must be <pparse>") };
        if name != "pparse" {
            return xml("the root element must be <pparse>");
        }
        let root = Elem { name, attrs, kids: vec![] };
        let has_id = root.attrs.iter().any(|a| a.0 == "parse-id");
        root.only_attrs(if has_id { &["version", "fidelity", "parse-id"] } else { &["version", "fidelity"] })?;
        if root.attr("version")? != "2" {
            return xml("only pparse version 2 is read");
        }
        match Fidelity::from_name(root.attr("fidelity")?) {
            Some(Fidelity::Resume) => {}
            Some(_) => return Err(Error::NotResumable),
            None => return xml("an unknown fidelity"),
        }
        let mut header = vec![u(1)];
        if has_id {
            let text = root.attr("parse-id")?;
            let id = Uuid::parse(text).filter(|i| i.to_string() == text);
            header.push(Ov::Bytes(id.ok_or_else(|| Error::Xml("a bad parse-id".into()))?.0.to_vec()));
        }
        rec(&mut out, "header", header);
        for (i, (section, row)) in SECTIONS.iter().enumerate() {
            let Tok::Start { name, attrs, empty } = self.tok()? else { return xml(format!("<{section}> was expected")) };
            if name != *section {
                return xml(format!("<{section}> was expected, found <{name}>"));
            }
            if !attrs.is_empty() {
                return if attrs.len() == 1 && attrs[0].0 == "omitted" { Err(Error::NotResumable) } else { xml("unexpected attributes on a section") };
            }
            if empty {
                continue;
            }
            loop {
                match self.tok()? {
                    Tok::End(n) if n == *section => break,
                    Tok::Start { name, attrs, empty } if name == *row => {
                        let e = self.elem(name, attrs, empty, 0)?;
                        let body = match i {
                            0 => source(&e)?,
                            1 => node(&e)?,
                            2 => fixed(&e)?,
                            3 => thunk(&e)?,
                            4 => overlay(&e)?,
                            5 => error_row(&e)?,
                            _ => request(&e)?,
                        };
                        rec(&mut out, TABLES[i], vec![body]);
                    }
                    _ => return xml(format!("<{section}> holds <{row}> elements")),
                }
            }
        }
        match self.tok()? {
            Tok::End(n) if n == "pparse" => {}
            _ => return xml("</pparse> was expected"),
        }
        if !matches!(self.tok()?, Tok::Eof) {
            return xml("content after the root element");
        }
        rec(&mut out, "end", vec![]);
        Ok(out)
    }
}

/// The dump a `resume` document stands for.
pub fn read_dump(input: impl Read) -> Result<Vec<u8>> {
    Reader { lx: Lexer { s: Src::new(input) } }.run()
}

/// The store a `resume` document stands for.
pub fn read_store(input: impl Read) -> Result<Store> {
    Store::import(&read_dump(input)?).map_err(Error::Store)
}
