//! The parser for graphs of Graphviz (DOT).
//! Format notes: `docs/formats/FORMAT-dot.md`.
//!
//! The root is `{strict, directed, name}`, and its children are the statements as they are written:
//!
//! * `node` `{name, port, attributes}`; a node that is only named at an edge has no statement of its own;
//! * `edges`: a chain of ends, `node` `{name, port}` or `subgraph`, and then `attributes` if it has any. If its value is `{from: "subgraph"}`, its first end is the subgraph just before it;
//! * `subgraph` `{name}`, with its statements;
//! * `defaults` `{of, attributes}`: what `node`, `edge` or `graph` have from here on;
//! * `attribute` `{name, value}` of the graph or subgraph.
//!
//! Text is as it is written, but for `\"`, joined strings and lines that go on. HTML has its angle brackets. What comes after the first graph is not read, and is not in the span of the root.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::State;
use pparse_sdk::msg::*;
use pparse_sdk::msg::hunt::{Number, Tag, Test};
use pparse_sdk::nest::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::*;
use pparse_sdk::{Plugin, Probe, export_plugin};
const MAX_DEPTH: usize = 256;
/// The longest statement, or part of a chain of edges.
const LONGEST: u64 = 1 << 20;
const FIRST_LOOK: u64 = 1024;

/// Where the next token is part of.
#[derive(Clone, Copy, PartialEq)]
enum In {
    Body,
    /// A subgraph has just ended, and can be the first end of a chain.
    AfterSubgraph,
    /// The next is an end of a chain, or something after one.
    End,
    AfterEnd,
}

const INS: [In; 4] = [In::Body, In::AfterSubgraph, In::End, In::AfterEnd];

#[derive(Default)]
struct St {
    at: u64,
    directed: bool,
    nest: Nest,
    open: Vec<In>,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "d")?;
        let mut st = St { at: r.u64()?, directed: r.u64()? == 1, nest: Nest::read(&mut r)?, open: Vec::new() };
        for _ in 0..r.u64()? {
            st.open.push(*INS.get(r.u64()? as usize)?);
        }
        Some(st)
    }
    fn encode(&self, _: &mut Pool) -> PV {
        let mut out = vec![PV::Str("d"), PV::int(self.at), PV::int(self.directed.into()), self.nest.encode(), PV::int(self.open.len() as u64)];
        out.extend(self.open.iter().map(|x| PV::int(INS.iter().position(|y| x == y).unwrap_or(0) as u64)));
        PV::List(out)
    }
}

/// Why there is no token.
enum No {
    /// The text ends before it does.
    More,
    Bad(&'static str),
}

#[derive(Clone, PartialEq)]
enum Token {
    /// `->` is `>`, and `--` is `-`.
    Mark(u8),
    Name(Vec<u8>),
    Quoted(Vec<u8>),
}

type Attributes = Vec<(Vec<u8>, Vec<u8>)>;

struct Tokens<'a> {
    b: &'a [u8],
    at: usize,
    next: Option<(Token, usize)>,
}

impl Tokens<'_> {
    fn space(&self) -> Result<usize, No> {
        let (b, mut at) = (self.b, self.at);
        loop {
            let rest = &b[at..];
            let long = match rest {
                [] | [b'/'] => return Err(No::More),
                [b' ' | b'\t'..=b'\r', ..] => 1,
                [b'#', ..] | [b'/', b'/', ..] => rest.iter().position(|c| *c == b'\n').ok_or(No::More)? + 1,
                [b'/', b'*', ..] => rest[2..].windows(2).position(|w| w == b"*/").ok_or(No::More)? + 4,
                _ => return Ok(at),
            };
            at += long;
        }
    }

    fn scan(&self) -> Result<(Token, usize), No> {
        let at = self.space()?;
        let rest = &self.b[at..];
        let letter = |c: &u8| c.is_ascii_alphanumeric() || *c == b'_' || *c >= 0x80;
        Ok(match rest[0] {
            b'"' => {
                let (mut out, mut i) = (Vec::new(), 1);
                loop {
                    match &rest[i..] {
                        [] | [b'\\'] | [b'\\', b'\r'] => return Err(No::More),
                        [b'"', ..] => break,
                        [b'\\', b'"', ..] => {
                            out.push(b'"');
                            i += 2;
                        }
                        [b'\\', b'\n', ..] => i += 2,
                        [b'\\', b'\r', b'\n', ..] => i += 3,
                        [b'\\', c, ..] => {
                            out.extend([b'\\', *c]);
                            i += 2;
                        }
                        [c, ..] => {
                            out.push(*c);
                            i += 1;
                        }
                    }
                }
                (Token::Quoted(out), at + i + 1)
            }
            b'<' => {
                let mut depth = 0;
                let end = rest.iter().position(|c| {
                    depth += i32::from(*c == b'<') - i32::from(*c == b'>');
                    depth == 0
                });
                let n = end.ok_or(No::More)? + 1;
                (Token::Name(rest[..n].to_vec()), at + n)
            }
            c @ (b'{' | b'}' | b'[' | b']' | b';' | b',' | b'=' | b':' | b'+') => (Token::Mark(c), at + 1),
            b'-' | b'.' | b'0'..=b'9' => {
                match rest {
                    [b'-'] => return Err(No::More),
                    [b'-', c @ (b'>' | b'-'), ..] => return Ok((Token::Mark(*c), at + 2)),
                    _ => {}
                }
                let mut dots = 0;
                let from = usize::from(rest[0] == b'-');
                let n = from + rest[from..].iter().position(|c| {
                    dots += usize::from(*c == b'.');
                    !c.is_ascii_digit() && *c != b'.' || dots > 1
                }).ok_or(No::More)?;
                if !rest[..n].iter().any(u8::is_ascii_digit) {
                    return Err(No::Bad("there is a sign that DOT does not have"));
                }
                (Token::Name(rest[..n].to_vec()), at + n)
            }
            c if letter(&c) => {
                let n = rest.iter().position(|c| !letter(c)).ok_or(No::More)?;
                (Token::Name(rest[..n].to_vec()), at + n)
            }
            _ => return Err(No::Bad("there is a sign that DOT does not have")),
        })
    }

    fn peek(&mut self) -> Result<&Token, No> {
        if self.next.is_none() {
            self.next = Some(self.scan()?);
        }
        self.next.as_ref().map(|t| &t.0).ok_or(No::More)
    }

    fn take(&mut self) -> Result<Token, No> {
        self.peek()?;
        let (token, end) = self.next.take().ok_or(No::More)?;
        self.at = end;
        Ok(token)
    }

    /// Whether the next token is this mark, which is passed then.
    fn mark(&mut self, m: u8) -> Result<bool, No> {
        let is = *self.peek()? == Token::Mark(m);
        if is {
            self.take()?;
        }
        Ok(is)
    }

    fn word(&mut self, words: &[&'static str]) -> Result<Option<&'static str>, No> {
        let Token::Name(n) = self.peek()? else { return Ok(None) };
        let found = words.iter().copied().find(|w| n.eq_ignore_ascii_case(w.as_bytes()));
        if found.is_some() {
            self.take()?;
        }
        Ok(found)
    }

    /// Quoted strings can be joined with `+`.
    fn id(&mut self) -> Result<Vec<u8>, No> {
        match self.take()? {
            Token::Mark(_) => Err(No::Bad("there is a mark where a name should be")),
            Token::Name(n) => Ok(n),
            Token::Quoted(mut s) => {
                while self.mark(b'+')? {
                    let Token::Quoted(more) = self.take()? else { return Err(No::Bad("only quoted text can be joined")) };
                    s.extend(more);
                }
                Ok(s)
            }
        }
    }

    fn port(&mut self) -> Result<Vec<u8>, No> {
        let mut out = Vec::new();
        for i in 0..2 {
            if !self.mark(b':')? {
                break;
            }
            if i > 0 {
                out.push(b':');
            }
            out.extend(self.id()?);
        }
        Ok(out)
    }

    fn attributes(&mut self) -> Result<Attributes, No> {
        let mut out: Attributes = Vec::new();
        while self.mark(b'[')? {
            while !self.mark(b']')? {
                let name = self.id()?;
                let value = if self.mark(b'=')? { self.id()? } else { Vec::new() };
                match out.iter_mut().find(|a| a.0 == name) {
                    Some(a) => a.1 = value,
                    None => out.push((name, value)),
                }
                let _ = self.mark(b',')? || self.mark(b';')?;
            }
        }
        Ok(out)
    }

    /// A subgraph that begins here, and its name.
    fn subgraph(&mut self) -> Result<Option<Option<Vec<u8>>>, No> {
        if self.mark(b'{')? {
            return Ok(Some(None));
        }
        if self.word(&["subgraph"])?.is_none() {
            return Ok(None);
        }
        let name = if *self.peek()? == Token::Mark(b'{') { None } else { Some(self.id()?) };
        self.begin()?;
        Ok(Some(name))
    }

    fn begin(&mut self) -> Result<(), No> {
        if self.mark(b'{')? { Ok(()) } else { Err(No::Bad("there is no { where a graph should begin")) }
    }

    fn header(&mut self) -> Result<(bool, bool, Option<Vec<u8>>), No> {
        let strict = self.word(&["strict"])?.is_some();
        let Some(kind) = self.word(&["graph", "digraph"])? else { return Err(No::Bad("the file does not begin as a graph of DOT")) };
        let name = if *self.peek()? == Token::Mark(b'{') { None } else { Some(self.id()?) };
        self.begin()?;
        Ok((strict, kind == "digraph", name))
    }

    fn part(&mut self, place: In) -> Result<Part, No> {
        if place != In::Body {
            if place != In::End {
                for m in [b'>', b'-'] {
                    if self.mark(m)? {
                        return Ok(Part::Edge(m == b'>'));
                    }
                }
                return Ok(Part::Rest(self.attributes()?));
            }
            return Ok(match self.subgraph()? {
                Some(name) => Part::Subgraph(name),
                None => Part::End(self.id()?, self.port()?),
            });
        }
        if self.mark(b';')? || self.mark(b',')? {
            return Ok(Part::Nothing);
        }
        if self.mark(b'}')? {
            return Ok(Part::Close);
        }
        if let Some(name) = self.subgraph()? {
            return Ok(Part::Subgraph(name));
        }
        if let Some(of) = self.word(&["graph", "node", "edge"])? {
            return Ok(Part::Defaults(of, self.attributes()?));
        }
        let name = self.id()?;
        if self.mark(b'=')? {
            return Ok(Part::Attribute(name, self.id()?));
        }
        let port = self.port()?;
        Ok(match self.peek()? {
            Token::Mark(b'>' | b'-') => Part::First(name, port),
            _ => Part::Node(name, port, self.attributes()?),
        })
    }
}

enum Part {
    Nothing,
    Close,
    Subgraph(Option<Vec<u8>>),
    Defaults(&'static str, Attributes),
    Attribute(Vec<u8>, Vec<u8>),
    Node(Vec<u8>, Vec<u8>, Attributes),
    /// The first end of a chain, and another one.
    First(Vec<u8>, Vec<u8>),
    End(Vec<u8>, Vec<u8>),
    /// `->` or `--`.
    Edge(bool),
    /// The end of a chain, or no edge after a subgraph.
    Rest(Attributes),
}

/// What `get` finds from `at` on, where that begins, and where it ends.
fn read<T>(f: &File, at: u64, mut get: impl FnMut(&mut Tokens) -> Result<T, No>) -> Result<(T, u64, u64), Stop> {
    let (left, mut n) = (f.end().saturating_sub(at), FIRST_LOOK);
    loop {
        let b = f.around(at, n.min(left))?;
        let mut t = Tokens { b, at: 0, next: None };
        let found = t.space().and_then(|n| {
            t.at = n;
            Ok((get(&mut t)?, n))
        });
        match found {
            Ok((x, n)) => return Ok((x, at + n as u64, at + t.at as u64)),
            Err(No::Bad(m)) => return bad(m),
            Err(No::More) if n >= left => return Err(Miss::Cut.into()),
            Err(No::More) if n >= LONGEST => return Err(Stop::Bad(ErrorCode::Limit, "a statement is longer than 1 MiB")),
            Err(No::More) => n *= 4,
        }
    }
}

fn map(out: &mut Out, a: Attributes) -> PV {
    PV::Map(a.into_iter().map(|(k, v)| (out.text(&k), out.text(&v))).collect())
}

fn end(out: &mut Out, name: &[u8], port: &[u8]) -> Vec<(&'static str, PV)> {
    let mut v = vec![("name", out.text(name))];
    if !port.is_empty() {
        v.push(("port", out.text(port)));
    }
    v
}

impl St {
    fn enter(&mut self, out: &mut Out, kind: &'static str, value: PV, place: In) -> Result<(), Stop> {
        if self.open.len() >= MAX_DEPTH {
            return Err(Stop::Bad(ErrorCode::Limit, "the subgraphs are more than 256 deep"));
        }
        self.nest.enter(out, kind, None, value);
        self.open.push(place);
        Ok(())
    }

    fn set(&mut self, place: In) {
        if let Some(l) = self.open.last_mut() {
            *l = place;
        }
    }
}

impl Walk for St {
    const CUT: &'static str = "the file ends inside the graph";

    fn begin(&mut self) {
        self.nest.begin();
    }

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        let Some(place) = self.open.last().copied() else {
            if self.at > 0 {
                return Ok(true);
            }
            let start = if f.end() >= 3 && f.get(0, 3)? == b"\xef\xbb\xbf" { 3 } else { 0 };
            let ((strict, directed, name), _, at) = read(f, start, |t| t.header())?;
            let name = name.map_or(PV::Null, |n| out.text(&n));
            out.root(PV::map(vec![("strict", PV::Bool(strict)), ("directed", PV::Bool(directed)), ("name", name)]));
            (self.at, self.directed) = (at, directed);
            self.open.push(In::Body);
            return Ok(false);
        };
        let (part, start, at) = read(f, self.at, |t| t.part(place))?;
        let span = Some((start, at - start));
        match part {
            Part::Nothing => {}
            Part::Close => {
                self.open.pop();
                if let Some(around) = self.open.last().copied() {
                    self.nest.close();
                    self.set(if around == In::Body { In::AfterSubgraph } else { In::AfterEnd });
                }
            }
            Part::Subgraph(name) => {
                let name = name.map_or(PV::Null, |n| out.text(&n));
                self.enter(out, "subgraph", PV::map(vec![("name", name)]), In::Body)?;
            }
            Part::Defaults(of, a) => {
                let a = map(out, a);
                self.nest.leaf(out, "defaults", span, PV::map(vec![("of", PV::Str(of)), ("attributes", a)]));
            }
            Part::Attribute(name, value) => {
                let v = vec![("name", out.text(&name)), ("value", out.text(&value))];
                self.nest.leaf(out, "attribute", span, PV::map(v));
            }
            Part::Node(name, port, a) => {
                let mut v = end(out, &name, &port);
                v.push(("attributes", map(out, a)));
                self.nest.leaf(out, "node", span, PV::map(v));
            }
            Part::First(name, port) => {
                self.enter(out, "edges", PV::Null, In::AfterEnd)?;
                let v = end(out, &name, &port);
                self.nest.leaf(out, "node", span, PV::map(v));
            }
            Part::End(name, port) => {
                let v = end(out, &name, &port);
                self.nest.leaf(out, "node", span, PV::map(v));
                self.set(In::AfterEnd);
            }
            Part::Edge(arrow) => {
                if arrow != self.directed {
                    return bad(if arrow { "there is an arrow in a graph without directions" } else { "there is an edge without a direction in a graph with them" });
                }
                if place == In::AfterSubgraph {
                    self.set(In::Body);
                    self.enter(out, "edges", PV::map(vec![("from", PV::Str("subgraph"))]), In::End)?;
                } else {
                    self.set(In::End);
                }
            }
            Part::Rest(a) => {
                if !a.is_empty() {
                    let v = map(out, a);
                    self.nest.leaf(out, "attributes", span, v);
                }
                if place == In::AfterSubgraph {
                    self.set(In::Body);
                } else {
                    self.open.pop();
                    self.nest.close();
                }
            }
        }
        self.at = at;
        Ok(false)
    }

    fn length(&self, _: u64) -> u64 {
        self.at
    }
}

fn look(b: &[u8], size: u64) -> Probe {
    let start = if b.starts_with(b"\xef\xbb\xbf") { 3 } else { 0 };
    match (Tokens { b, at: start, next: None }).header() {
        Ok(_) => Probe::Is(true),
        Err(No::More) if (b.len() as u64) < size => Probe::Unknown,
        Err(_) => Probe::Is(false),
    }
}

#[derive(Default)]
pub struct Dot(Walker<St>);

impl Plugin for Dot {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "dot",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".dot", ".gv"],
                magic: vec![(0, b"digraph"), (0, b"strict"), (0, b"graph")],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                tags: Some(vec![
                    // Not "graph" alone, which is a common word: such a file is found by its name.
                    Tag::at("digraph", 0, b"digraph").required(7, Number::U8, Test::In(vec![9, 10, 13, 32, 34, 123])),
                    Tag::at("strict", 0, b"strict digraph"),
                    Tag::at("strict-graph", 0, b"strict graph"),
                ]),
                // IANA has registered it.
                mime: Some("text/vnd.graphviz"),
                judge: Some(pparse_sdk::msg::hunt::Judge::Probe),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+dot"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Dot::default()
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, 4096, |b| look(b, input.span.length))
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_dot, Dot);
