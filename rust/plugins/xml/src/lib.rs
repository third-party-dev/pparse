//! The parser for XML files.
//!
//! The root has what the document has at its top: a `declaration` if there is one, whose value is a map of its attributes, a `doctype`, the
//! root `element`, and `comment` and `instruction` nodes before and after it. Kinds:
//!
//! * `element`: `{name, attributes}`, its children in the order of the file. The span is all of it, tags too.
//! * `text`, `cdata`, `comment`: the text. In `text` and attributes, the references of XML itself (`&lt;`, `&#65;`) are read; the end of a line is
//!   one newline. White space that only lays out the elements around it is left out: it is before a child, or after one.
//! * `instruction`: `{target, data}`. `doctype`: `{name}`; what it declares is not read.
//!
//! Nothing outside the file is ever read, and the entities that a DOCTYPE declares are not expanded: a reference to one stays in the text as it is, with an
//! error. Files are UTF-8; another encoding is an error.
//!
//! A mistake in the structure ends the file there, and what was read is kept.
//!
//! A format that is written in XML is a profile of a schema bundle, in a file of the format `value`: `{"root": name}`, and `"attribute"`, the
//! name of one that the root element has.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::{Plugin, Probe, export_plugin, from_fixed};

const FIRST_WINDOW: u64 = 1 << 10;
const WINDOW: u64 = 64 << 10;
/// A tag, or the text of a node that has a value, is not longer.
const MAX_UNIT: u64 = 1 << 20;
const MAX_DEPTH: usize = 10_000;
const UNITS_PER_STEP: u64 = 2048;
const PROBED: u64 = 4096;
const R_BYTES: u64 = 1;
const BOM: &[u8] = b"\xef\xbb\xbf";

/// An element that is not closed.
struct Frame {
    name: Vec<u8>,
    start: u64,
    /// Its place in the one around it, or under the root.
    ordinal: u64,
    children: u64,
    /// In this output.
    node: Option<NodeTarget>,
}

/// What a long node is, while its end is looked for.
#[derive(Clone, Copy, PartialEq)]
enum Long {
    No,
    Text,
    Cdata,
    Comment,
}

struct St {
    pos: u64,
    win: u64,
    /// Children of the root.
    top: u64,
    /// The root element was there.
    seen: bool,
    long: Long,
    start: u64,
    frames: Vec<Frame>,
}

impl State for St {
    fn decode(v: &Value, span: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St { pos: span.offset, win: FIRST_WINDOW, top: 0, seen: false, long: Long::No, start: 0, frames: Vec::new() });
        }
        let mut r = StateReader::new(v, "x")?;
        let (pos, win, top, seen) = (r.u64()?, r.u64()?, r.u64()?, r.u64()? != 0);
        let long = *[Long::No, Long::Text, Long::Cdata, Long::Comment].get(r.u64()? as usize)?;
        let start = r.u64()?;
        let mut frames = Vec::new();
        for f in r.list()? {
            let mut r = StateReader::new(f, "e")?;
            frames.push(Frame { name: r.bytes()?.to_vec(), start: r.u64()?, ordinal: r.u64()?, children: r.u64()?, node: None });
        }
        Some(St { pos, win, top, seen, long, start, frames })
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        let frames = self.frames.iter().map(|f| PV::List(vec![PV::Str("e"), pool.bytes(&f.name), PV::int(f.start), PV::int(f.ordinal), PV::int(f.children)])).collect();
        let mut out = vec![PV::Str("x")];
        out.extend([self.pos, self.win, self.top, self.seen as u64, self.long as u64, self.start].map(PV::int));
        out.push(PV::List(frames));
        PV::List(out)
    }
}

enum Stop {
    /// It goes on after what can be seen.
    More,
    Bad(&'static str),
}

type Read<T> = Result<T, Stop>;

fn bad<T>(message: &'static str) -> Read<T> {
    Err(Stop::Bad(message))
}

fn blank(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\r' | b'\n')
}

fn find(b: &[u8], what: &[u8]) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = b[from..].iter().position(|c| *c == what[0]) {
        if b[from + i..].starts_with(what) {
            return Some(from + i);
        }
        from += i + 1;
    }
    None
}

/// Reads tags.
struct Cur<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Cur<'a> {
    fn peek(&self) -> Read<u8> {
        self.b.get(self.at).copied().ok_or(Stop::More)
    }
    fn blanks(&mut self) {
        self.at += self.b[self.at..].iter().take_while(|c| blank(**c)).count();
    }
    fn name(&mut self) -> Read<&'a [u8]> {
        let rest = &self.b[self.at..];
        let n = rest.iter().position(|c| blank(*c) || matches!(c, b'=' | b'/' | b'>' | b'<' | b'?' | b'"' | b'\'' | b'&')).ok_or(Stop::More)?;
        if n == 0 || matches!(rest[0], b'0'..=b'9' | b'-' | b'.') || rest[..n].iter().any(|c| *c < 32) {
            return bad("a name is missing or has a wrong character");
        }
        self.at += n;
        Ok(&rest[..n])
    }
    /// The attributes up to what ends the tag; `None`: an attribute twice.
    fn attributes(&mut self) -> Read<Vec<(&'a [u8], &'a [u8])>> {
        let mut out: Vec<(&[u8], &[u8])> = Vec::new();
        loop {
            self.blanks();
            if matches!(self.peek()?, b'/' | b'>' | b'?') {
                return Ok(out);
            }
            let name = self.name()?;
            self.blanks();
            if self.peek()? != b'=' {
                return bad("an attribute has no value");
            }
            self.at += 1;
            self.blanks();
            let quote = self.peek()?;
            if !matches!(quote, b'"' | b'\'') {
                return bad("the value of an attribute is not in quotes");
            }
            self.at += 1;
            let rest = &self.b[self.at..];
            let n = rest.iter().position(|c| *c == quote).ok_or(Stop::More)?;
            if out.iter().any(|(k, _)| *k == name) {
                return bad("an element has an attribute twice");
            }
            out.push((name, &rest[..n]));
            self.at += n + 1;
        }
    }
    fn expect(&mut self, what: &[u8], message: &'static str) -> Read<()> {
        let rest = &self.b[self.at..];
        if rest.starts_with(what) {
            self.at += what.len();
            return Ok(());
        }
        if what.starts_with(rest) { Err(Stop::More) } else { bad(message) }
    }
}

/// Text without references, and whether all of them are known.
fn plain(b: &[u8], attribute: bool) -> (Vec<u8>, bool) {
    let (mut out, mut good, mut i) = (Vec::with_capacity(b.len()), true, 0);
    while let Some(c) = b.get(i) {
        i += 1;
        match c {
            b'\r' => {
                if b.get(i) == Some(&b'\n') {
                    i += 1;
                }
                out.push(if attribute { b' ' } else { b'\n' });
            }
            b'\n' | b'\t' if attribute => out.push(b' '),
            b'&' => match b[i..].iter().take(64).position(|c| *c == b';').and_then(|n| Some((n, reference(&b[i..i + n])?))) {
                Some((n, ch)) => {
                    out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                    i += n + 1;
                }
                None => {
                    good = false;
                    out.push(b'&');
                }
            },
            _ => out.push(*c),
        }
    }
    (out, good)
}

fn reference(b: &[u8]) -> Option<char> {
    Some(match b {
        b"lt" => '<',
        b"gt" => '>',
        b"amp" => '&',
        b"quot" => '"',
        b"apos" => '\'',
        [b'#', digits @ ..] => {
            let (digits, base) = digits.strip_prefix(b"x").map_or((digits, 10), |d| (d, 16));
            if digits.first() == Some(&b'+') {
                return None;
            }
            char::from_u32(u32::from_str_radix(core::str::from_utf8(digits).ok()?, base).ok()?).filter(|c| *c != '\0')?
        }
        _ => return None,
    })
}

/// How long a DOCTYPE is, and its name.
fn doctype(b: &[u8]) -> Read<(&[u8], usize)> {
    let mut c = Cur { b, at: b"<!DOCTYPE".len() };
    c.blanks();
    let rest = &b[c.at..];
    let n = rest.iter().position(|c| blank(*c) || matches!(c, b'[' | b'>')).ok_or(Stop::More)?;
    let name = &rest[..n];
    c.at += n;
    let mut inside = false;
    loop {
        let rest = &b[c.at..];
        match c.peek()? {
            q @ (b'"' | b'\'') => c.at += 2 + rest[1..].iter().position(|c| *c == q).ok_or(Stop::More)?,
            b'<' if rest.starts_with(b"<!--") => c.at += 7 + find(&rest[4..], b"-->").ok_or(Stop::More)?,
            b'<' if rest.len() < 4 => return Err(Stop::More),
            b'<' if rest.starts_with(b"<?") => c.at += 4 + find(&rest[2..], b"?>").ok_or(Stop::More)?,
            b'[' => {
                inside = true;
                c.at += 1;
            }
            b']' => {
                inside = false;
                c.at += 1;
            }
            b'>' if !inside => return Ok((name, c.at + 1)),
            _ => c.at += 1,
        }
    }
}

/// The step: where a unit is, and what it is under.
struct Step<'c, 'p> {
    cx: &'c mut Cx<'p>,
    source: u64,
}

impl Step<'_, '_> {
    fn span(&self, offset: u64, length: u64) -> Span {
        Span { source: self.source, offset, length }
    }
    fn add(&mut self, parent: NodeTarget, kind: &'static str, span: Span, value: PV) -> NodeTarget {
        let local = self.cx.ops.len() as u64;
        self.cx.ops.push(POp::Add { local, parent, kind, span: Some(span), value });
        NodeTarget::Local(local)
    }
    fn unknown(&mut self, node: NodeTarget) {
        self.cx.ops.push(POp::Error { node, code: ErrorCode::Unsupported, message: "a reference to an entity that is not one of XML itself is left as it is" });
    }
    fn attributes(&mut self, list: &[(&[u8], &[u8])]) -> (PV, bool) {
        let mut all = true;
        let map = list.iter().map(|(k, v)| {
            let (v, good) = plain(v, true);
            all &= good;
            (self.cx.pool.text(k), self.cx.pool.text(&v))
        });
        (PV::Map(map.collect()), all)
    }
}

impl St {
    /// The element being read, or the root.
    fn node(&mut self, s: &mut Step) -> NodeTarget {
        let known = self.frames.iter().rposition(|f| f.node.is_some());
        let mut node = known.and_then(|i| self.frames[i].node).unwrap_or(NodeTarget::SelfNode);
        for f in self.frames.iter_mut().skip(known.map_or(0, |i| i + 1)) {
            let local = s.cx.ops.len() as u64;
            s.cx.ops.push(POp::At { local, parent: node, ordinal: f.ordinal });
            node = NodeTarget::Local(local);
            f.node = Some(node);
        }
        node
    }

    /// A new child of the element being read, and its position.
    fn child(&mut self, s: &mut Step, kind: &'static str, start: u64, length: u64, value: PV) -> (NodeTarget, u64) {
        let parent = self.node(s);
        let children = self.frames.last_mut().map_or(&mut self.top, |f| &mut f.children);
        *children += 1;
        let ordinal = *children - 1;
        let span = s.span(start, length);
        (s.add(parent, kind, span, value), ordinal)
    }

    /// One tag, text or the like. `b` is what can be seen from `self.pos` on, `all` if it ends with the file. True at the end.
    fn unit(&mut self, s: &mut Step, b: &[u8], all: bool, end: u64) -> Read<bool> {
        if self.long != Long::No {
            return self.go_on(s, b);
        }
        let start = self.pos;
        let c = &mut Cur { b, at: 0 };
        if self.frames.is_empty() {
            c.blanks();
            self.pos += c.at as u64;
            let rest = &b[c.at..];
            if rest.is_empty() {
                return if all && self.seen { Ok(true) } else { Err(Stop::More) };
            }
            if rest[0] != b'<' {
                return bad(if self.seen { "there is text after the root element" } else { "there is text before the root element" });
            }
            if c.at > 0 {
                return Ok(false);
            }
        }
        if b.first().ok_or(Stop::More)? != &b'<' {
            let Some(n) = b.iter().position(|c| *c == b'<') else { return Err(Stop::More) };
            // White space is content only if there is nothing else in the element.
            let last = b[n..].get(1).ok_or(Stop::More)? == &b'/' && self.frames.last().is_some_and(|f| f.children == 0);
            if last || !b[..n].iter().all(|c| blank(*c)) {
                let (text, good) = plain(&b[..n], false);
                let value = s.cx.pool.text(&text);
                let (node, _) = self.child(s, "text", start, n as u64, value);
                if !good {
                    s.unknown(node);
                }
            }
            self.pos += n as u64;
            return Ok(false);
        }
        let used = match b.get(1).ok_or(Stop::More)? {
            b'/' => {
                c.at = 2;
                let name = c.name()?;
                c.blanks();
                c.expect(b">", "an end tag has more than a name")?;
                if self.frames.last().is_none_or(|f| f.name != name) {
                    return bad("an end tag does not fit the element that is open");
                }
                let node = self.node(s);
                if let Some(f) = self.frames.pop() {
                    s.cx.ops.push(POp::Close { node, length: start + c.at as u64 - f.start });
                }
                c.at
            }
            b'?' => {
                c.at = 2;
                let target = c.name()?;
                if target == b"xml" {
                    if self.top > 0 {
                        return bad("the XML declaration is not at the beginning");
                    }
                    let list = c.attributes()?;
                    c.expect(b"?>", "the XML declaration has no end")?;
                    let known = list.iter().find(|(k, _)| *k == b"encoding").is_none_or(|(_, v)| [&b"utf-8"[..], b"utf8", b"us-ascii", b"ascii"].iter().any(|n| v.eq_ignore_ascii_case(n)));
                    let (value, _) = s.attributes(&list);
                    let (node, _) = self.child(s, "declaration", start, c.at as u64, value);
                    if !known {
                        s.cx.ops.push(POp::Error { node, code: ErrorCode::Unsupported, message: "the encoding is not UTF-8" });
                        self.pos += c.at as u64;
                        return bad("the encoding is not UTF-8");
                    }
                } else {
                    c.blanks();
                    let n = find(&b[c.at..], b"?>").ok_or(Stop::More)?;
                    let value = PV::map(vec![("target", s.cx.pool.text(target)), ("data", s.cx.pool.text(&b[c.at..c.at + n]))]);
                    c.at += n + 2;
                    self.child(s, "instruction", start, c.at as u64, value);
                }
                c.at
            }
            b'!' => {
                for (head, tail, kind) in [(&b"<!--"[..], &b"-->"[..], "comment"), (b"<![CDATA[", b"]]>", "cdata")] {
                    if b.starts_with(head) {
                        if kind == "cdata" && self.frames.is_empty() {
                            return bad("there is text outside of the root element");
                        }
                        let n = find(&b[head.len()..], tail).ok_or(Stop::More)?;
                        let value = s.cx.pool.text(&b[head.len()..head.len() + n]);
                        let used = head.len() + n + tail.len();
                        self.child(s, kind, start, used as u64, value);
                        self.pos += used as u64;
                        return Ok(false);
                    }
                }
                if b.starts_with(b"<!DOCTYPE") {
                    if self.seen || !self.frames.is_empty() {
                        return bad("a DOCTYPE is not before the root element");
                    }
                    let (name, n) = doctype(b)?;
                    let value = PV::map(vec![("name", s.cx.pool.text(name))]);
                    self.child(s, "doctype", start, n as u64, value);
                    n
                } else if [&b"<!--"[..], b"<![CDATA[", b"<!DOCTYPE"].iter().any(|h| h.starts_with(b)) {
                    return Err(Stop::More);
                } else {
                    return bad("a tag begins with a character that no name has");
                }
            }
            _ => {
                if self.frames.is_empty() && self.seen {
                    return bad("there is a second root element");
                }
                c.at = 1;
                let name = c.name()?;
                let list = c.attributes()?;
                let empty = c.peek()? == b'/';
                c.expect(if empty { b"/>" } else { b">" }, "a tag has no end")?;
                if self.frames.len() == MAX_DEPTH {
                    return bad("elements are nested more than 10000 deep");
                }
                let (attributes, good) = s.attributes(&list);
                let value = PV::map(vec![("name", s.cx.pool.text(name)), ("attributes", attributes)]);
                self.seen = true;
                let (node, ordinal) = self.child(s, "element", start, if empty { c.at as u64 } else { end - start }, value);
                if !good {
                    s.unknown(node);
                }
                if !empty {
                    if let NodeTarget::Local(local) = node {
                        s.cx.ops.push(POp::Open { local });
                    }
                    self.frames.push(Frame { name: name.to_vec(), start, ordinal, children: 0, node: Some(node) });
                }
                c.at
            }
        };
        self.pos += used as u64;
        Ok(false)
    }

    /// Looks for the end of a text that is too long to have a value.
    fn go_on(&mut self, s: &mut Step, b: &[u8]) -> Read<bool> {
        let (kind, tail) = match self.long {
            Long::Cdata => ("cdata", &b"]]>"[..]),
            Long::Comment => ("comment", &b"-->"[..]),
            _ => ("text", &b"<"[..]),
        };
        let Some(n) = find(b, tail) else {
            // The end can be cut in two.
            self.pos += b.len().saturating_sub(tail.len() - 1) as u64;
            return Err(Stop::More);
        };
        let used = if tail == b"<" { n } else { n + tail.len() };
        self.pos += used as u64;
        self.long = Long::No;
        self.child(s, kind, self.start, self.pos - self.start, PV::Null);
        Ok(false)
    }

    fn advance(&mut self, cx: &mut Cx, input: &Input) -> Flow {
        self.frames.iter_mut().for_each(|f| f.node = None);
        let end = input.span.offset + input.span.length;
        if input.span.length == 0 {
            return Flow::Fail(ErrorCode::Truncated, "the file is empty");
        }
        let ask = |st: &St| Flow::Wait(vec![PReq::Bytes { id: R_BYTES, ranges: vec![Range { source: input.span.source, offset: st.pos, length: st.win.min(end - st.pos) }] }]);
        let (data, base, there) = match input.windows.first() {
            Some(w) => (w.data, w.range.offset, if (w.data.len() as u64) < w.range.length { w.range.offset + w.data.len() as u64 } else { end }),
            None if self.pos < end => return ask(self),
            None => (&[][..], self.pos, end),
        };
        if self.pos == input.span.offset {
            if data.starts_with(BOM) {
                self.pos += BOM.len() as u64;
            } else if data.starts_with(b"\xff\xfe") || data.starts_with(b"\xfe\xff") || data.starts_with(b"\0") || data.get(1) == Some(&0) {
                return Flow::Fail(ErrorCode::Unsupported, "the encoding is not UTF-8");
            }
        }
        let s = &mut Step { cx, source: input.span.source };
        for _ in 0..input.budget.substeps.clamp(1, UNITS_PER_STEP) {
            let from = self.pos;
            let rest = data.get((from - base) as usize..).unwrap_or(&[]);
            let all = from + rest.len() as u64 >= there;
            let read = self.unit(s, rest, all, there);
            // What was read of a text that is long, too.
            let used = &rest[..((self.pos - from) as usize).min(rest.len())];
            if used.iter().any(|c| *c < 32 && !blank(*c)) {
                return Flow::Fail(ErrorCode::Malformed, "there is a character that no XML document can have");
            }
            match read {
                Ok(true) => return Flow::Done(self.pos - input.span.offset),
                Ok(false) => {}
                Err(Stop::Bad(message)) => {
                    if self.seen && self.frames.is_empty() {
                        // The document is whole, and this is behind it.
                        let rest = s.span(self.pos, end - self.pos);
                        s.add(NodeTarget::SelfNode, "trailing", rest, PV::Null);
                    }
                    let code = if message.starts_with("the encoding") {
                        ErrorCode::Unsupported
                    } else if message.starts_with("elements are nested") {
                        ErrorCode::Limit
                    } else {
                        ErrorCode::Malformed
                    };
                    return Flow::Fail(code, message);
                }
                Err(Stop::More) if all => return Flow::Fail(ErrorCode::Truncated, "the file ends inside the document"),
                Err(Stop::More) => {
                    if self.pos == base && self.pos == from && rest.len() as u64 >= MAX_UNIT {
                        self.long = if rest[0] != b'<' {
                            Long::Text
                        } else if rest.starts_with(b"<!--") {
                            Long::Comment
                        } else if rest.starts_with(b"<![CDATA[") {
                            Long::Cdata
                        } else {
                            return Flow::Fail(ErrorCode::Limit, "a tag is longer than 1 MiB");
                        };
                        self.start = self.pos;
                        self.pos += match self.long {
                            Long::Cdata => 9,
                            Long::Comment => 4,
                            _ => 0,
                        };
                        continue;
                    }
                    self.win = (self.win * 2).min(if from == base { MAX_UNIT } else { WINDOW }).max(FIRST_WINDOW);
                    return ask(self);
                }
            }
        }
        Flow::Again
    }
}

/// The name of the root element, and whether it has an attribute.
fn first<'a>(b: &'a [u8], attribute: Option<&str>) -> Read<(&'a [u8], bool)> {
    let mut c = Cur { b: b.strip_prefix(BOM).unwrap_or(b), at: 0 };
    loop {
        c.blanks();
        let rest = &c.b[c.at..];
        if c.peek()? != b'<' {
            return bad("");
        }
        c.at += match rest.get(1).ok_or(Stop::More)? {
            b'?' => 2 + find(rest, b"?>").ok_or(Stop::More)?,
            b'!' if rest.starts_with(b"<!--") => 3 + find(rest, b"-->").ok_or(Stop::More)?,
            b'!' if rest.starts_with(b"<!DOCTYPE") => doctype(rest)?.1,
            b'!' => return if rest.len() < 9 { Err(Stop::More) } else { bad("") },
            _ => {
                c.at += 1;
                let name = c.name()?;
                return Ok((name, c.attributes()?.iter().any(|(k, _)| Some(*k) == attribute.map(str::as_bytes))));
            }
        };
    }
}

/// `{"root": name}`, and `"attribute"`: name
fn root(v: &Value) -> Option<(String, Option<String>)> {
    let Value::Map(m) = v else { return None };
    match m.as_slice() {
        [(Value::Text("root"), Value::Text(r))] => Some((String::from(*r), None)),
        [(Value::Text("root"), Value::Text(r)), (Value::Text("attribute"), Value::Text(a))] => Some((String::from(*r), Some(String::from(*a)))),
        _ => None,
    }
}

#[derive(Default)]
pub struct Xml {
    live: Live<St>,
    /// For a format that is written in XML: the name of the root element, and an attribute that it has.
    root: Option<(String, Option<String>)>,
}

fn identification() -> Identification<'static> {
    Identification {
        extensions: vec![".xml"],
        magic: vec![(0, b"<?xml"), (0, b"\xef\xbb\xbf<?xml")],
        rank: Rank::Structure,
        supersedes: vec![],
        load_policy: LoadPolicy::Full,
        claims: vec![],
        container: None,
        // IANA has registered it.
        mime: Some("application/xml"),
        judge: Some(pparse_sdk::msg::hunt::Judge::Probe),
        ..Default::default()
    }
}

impl Plugin for Xml {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "xml",
            version: "0.3.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: identification(),
            profiles: vec![],
            unipath_drivers: vec!["ns+xml"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Xml::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.root = match value {
            Value::Null => None,
            _ => Some(from_fixed(value, |v| root(v)).ok_or(StepError { code: ErrorCode::Unsupported, message: "the fixed state is a map with root, the name of an element" })?),
        };
        Ok(())
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        let Some(w) = input.windows.first() else {
            if input.span.length == 0 {
                return Probe::Is(false);
            }
            return Probe::Read(vec![(R_BYTES, Range { source: input.span.source, offset: input.span.offset, length: PROBED.min(input.span.length) })]);
        };
        let attribute = self.root.as_ref().and_then(|(_, a)| a.as_deref());
        match (first(w.data, attribute), &self.root) {
            (Ok(_), None) => Probe::Is(true),
            (Ok((name, has)), Some((root, a))) => Probe::Is(name == root.as_bytes() && (has || a.is_none())),
            (Err(Stop::Bad(_)), _) => Probe::Is(false),
            (Err(Stop::More), None) => Probe::Is(true),
            (Err(Stop::More), Some(_)) => Probe::Is(false),
        }
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.live.step(input, |cx, st| st.advance(cx, input))
    }
}

export_plugin!(pparse_plugin_v1_xml, Xml);
