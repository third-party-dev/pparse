//! The parser for the objects of OCDBT, the key-value store of TensorStore that Orbax writes checkpoints in.
//! Format notes: `docs/formats/FORMAT-tensorstore-ocdbt.md`.
//!
//! `manifest.ocdbt` has the versions of the store. The keys of each are a B+tree whose nodes are ranges of other files, and
//! this parser reads one object at a time: the manifest, a node of the version tree or one of a B+tree. The claim in the
//! plugin's manifest tells a host how a name leads from one to the next (spec/unipath.md, "Names in a tree of files"), so that
//! `manifest.ocdbt#ns+ocdbt:/KEY` is the value of a key.
//!
//! The root's value is `{object: "manifest", uuid, numbered, max_inline_bytes, max_node_bytes, arity_log2, zstd_level}`,
//! `{object: "versions", arity_log2, height}` or `{object: "keys", height}`. (If the manifest is `numbered`, the versions are in files
//! `manifest.` and 16 hexadecimal digits beside it.) The children, in order:
//!
//! * `history` `{name: "", generation, generations, height, commit_time, file, base, offset, length}`: older versions, in another object.
//! * `tree` `{name, prefix, height, keys, tree_bytes, value_bytes, file, base, offset, length}`: more keys. For those in the root of a version the
//!   name is empty, and it has `generation` and `commit_time` (in nanoseconds since 1970). An empty version has no `file`.
//! * `entry` `{name}` with the value as its span, or `{name, file, base, offset, length}`. The name lacks what the trees above took off.
//!
//! `file` is from the folder of the manifest; its first `base` bytes are a folder for what is further down.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod table;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::{Plugin, Probe, export_plugin};
use table::{Head, Place, Row};

const MAGIC: [[u8; 4]; 3] = [*b"\x0c\xdb\x3a\x2a", *b"\x0c\xdb\x12\x34", *b"\x0c\xdb\x20\xde"];
/// The magic, the length and two varints fit into this.
const MAX_HEAD: u64 = 32;
const CRC: u64 = 4;
const MAX_BODY: u64 = 64 << 20;
const OPS: usize = 1024;

const R_BYTES: u64 = 1;
const R_DIGEST: u64 = 2;
const R_DERIVE: u64 = 3;
const R_BODY: u64 = 4;
const R_LENGTH: u64 = 5;

#[derive(Default)]
struct St {
    /// Which of the objects, and its length, once the checksum was found to be right.
    kind: u8,
    size: u64,
    /// The body: source, offset, and the length if it is known.
    body: Option<(u64, u64, Option<u64>)>,
    /// Rows that were reported.
    done: u64,
    reads: Reads,
    /// What the body says. It is not saved but read again.
    rows: Option<Vec<Row>>,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "o")?;
        let (kind, size, set) = (r.u64()? as u8, r.u64()?, r.u64()? == 1);
        let body = (r.u64()?, r.u64()?, r.u64()?.checked_sub(1));
        Some(St { kind, size, body: set.then_some(body), done: r.u64()?, reads: Reads::read(&mut r)?, rows: None })
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        let (source, offset, length) = self.body.unwrap_or_default();
        let numbers = [self.kind.into(), self.size, self.body.is_some().into(), source, offset, length.map_or(0, |n| n + 1), self.done];
        let mut out = vec![PV::Str("o")];
        out.extend(numbers.map(PV::int));
        out.push(self.reads.encode(pool));
        PV::List(out)
    }
}

const fn bad(message: &'static str) -> Flow {
    Flow::Fail(ErrorCode::Malformed, message)
}

fn somewhere(cx: &mut Cx, v: &mut Vec<(&'static str, PV)>, p: &Option<Place>) {
    if let Some(p) = p {
        v.extend([("file", cx.pool.text(&p.file)), ("base", PV::int(p.base)), ("offset", PV::int(p.offset)), ("length", PV::int(p.length))]);
    }
}

fn report(cx: &mut Cx, row: &Row, source: u64, at: u64) {
    let (kind, mut v, place, span) = match row {
        Row::Tree { key, prefix, place, generation, height, statistics: [keys, tree, values] } => {
            let mut v = vec![("name", cx.pool.text(key)), ("prefix", PV::int(*prefix)), ("height", PV::int(u64::from(*height)))];
            v.extend([("keys", PV::int(*keys)), ("tree_bytes", PV::int(*tree)), ("value_bytes", PV::int(*values))]);
            if let Some((generation, time)) = generation {
                v.extend([("generation", PV::int(*generation)), ("commit_time", PV::int(*time))]);
            }
            ("tree", v, place, None)
        }
        Row::History { generation, generations, height, time, place } => {
            let v = vec![("name", PV::Str("")), ("generation", PV::int(*generation)), ("generations", PV::int(*generations)), ("height", PV::int(u64::from(*height))), ("commit_time", PV::int(*time))];
            ("history", v, place, None)
        }
        Row::Here { key, offset, length } => ("entry", vec![("name", cx.pool.text(key))], &None, Some(Span { source, offset: at + offset, length: *length })),
        Row::There { key, place } => {
            let mut v = vec![("name", cx.pool.text(key))];
            v.extend([("file", cx.pool.text(&place.file)), ("base", PV::int(place.base)), ("offset", PV::int(place.offset)), ("length", PV::int(place.length))]);
            ("entry", v, &None, None)
        }
    };
    somewhere(cx, &mut v, place);
    let local = cx.ops.len() as u64;
    cx.ops.push(POp::Add { local, parent: NodeTarget::SelfNode, kind, span, value: PV::map(v) });
}

fn root(cx: &mut Cx, head: &Head) {
    let v = match head {
        Head::Manifest(c) => vec![
            ("object", PV::Str("manifest")),
            ("uuid", cx.pool.bytes(&c.uuid)),
            ("numbered", PV::Bool(c.numbered)),
            ("max_inline_bytes", PV::int(c.max_inline)),
            ("max_node_bytes", PV::int(c.max_node)),
            ("arity_log2", PV::int(u64::from(c.arity))),
            ("zstd_level", c.zstd.map_or(PV::Null, |l| PV::Int(l.into()))),
        ],
        Head::Version { arity, height } => vec![("object", PV::Str("versions")), ("arity_log2", PV::int(u64::from(*arity))), ("height", PV::int(u64::from(*height)))],
        Head::Btree { height } => vec![("object", PV::Str("keys")), ("height", PV::int(u64::from(*height)))],
    };
    cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: Vec::new(), value: PV::map(v) });
}

/// The numbers after the magic: the length of the object, and its version, compression and header length.
fn header(b: &[u8]) -> Option<(u64, u64, u64, u64)> {
    let size = b.get(4..12)?.iter().rev().fold(0, |n, c| n << 8 | u64::from(*c));
    let mut at = 12;
    let mut varint = || {
        let mut n = 0u64;
        for shift in (0..63).step_by(7) {
            let c = *b.get(at)?;
            at += 1;
            n |= u64::from(c & 127) << shift;
            if c < 128 {
                return Some(n);
            }
        }
        None
    };
    let (version, codec) = (varint()?, varint()?);
    Some((size, version, codec, at as u64))
}

impl St {
    /// Check the envelope, and find the body in it.
    fn open(&mut self, input: &Input) -> Flow {
        let span = input.span;
        self.reads.take(input, R_BYTES, span.offset + span.length);
        let cut = || Flow::Fail(ErrorCode::Truncated, "the object is cut");
        let head = match self.reads.up_to(span.offset, MAX_HEAD.min(span.length)) {
            Ok(b) => b,
            Err(Miss::Need) => return self.reads.ask(input, R_BYTES),
            Err(Miss::Cut) => return cut(),
        };
        let Some(kind) = MAGIC.iter().position(|m| head.starts_with(m)) else {
            return if MAGIC.iter().any(|m| m.starts_with(head)) { cut() } else { bad("this is no object of OCDBT") };
        };
        let Some((size, version, codec, at)) = header(head) else {
            return if (head.len() as u64) < MAX_HEAD { cut() } else { bad("the header is damaged") };
        };
        if size < at + CRC {
            return bad("the header is damaged");
        }
        if size > span.length {
            return cut();
        }
        let stored = match self.reads.get(span.offset + size - CRC, CRC) {
            Ok(b) => [b[3], b[2], b[1], b[0]],
            Err(Miss::Need) => return self.reads.ask(input, R_BYTES),
            Err(Miss::Cut) => return cut(),
        };
        match input.replies.iter().find(|r| r.id == R_DIGEST).map(|r| &r.result) {
            None => return Flow::Wait(vec![PReq::Digest { id: R_DIGEST, algorithm: Algorithm::Crc32c, range: Range { source: span.source, offset: span.offset, length: size - CRC } }]),
            Some(ReplyResult::Digest(d)) if **d == stored => {}
            Some(ReplyResult::Digest(_)) => return bad("the object does not have the checksum that is stored with it"),
            Some(_) => return cut(),
        }
        if version != 0 || codec > 1 {
            return Flow::Fail(ErrorCode::Unsupported, "the object has a version or a compression that is not known");
        }
        let (offset, length) = (span.offset + at, size - at - CRC);
        (self.kind, self.size) = (kind as u8, size);
        self.body = Some((span.source, offset, Some(length)));
        if codec == 1 {
            // Asked for by the next step: what is asked for here comes with the digest again.
            self.body = None;
            self.done = at;
        }
        self.reads = Reads::default();
        Flow::Again
    }

    fn advance(&mut self, cx: &mut Cx, input: &Input) -> Flow {
        let span = input.span;
        let Some((source, offset, length)) = self.body else {
            if self.size == 0 {
                return self.open(input);
            }
            let whole = Span { source: span.source, offset: span.offset + self.done, length: self.size - self.done - CRC };
            return match input.replies.iter().find(|r| r.id == R_DERIVE).map(|r| &r.result) {
                None => Flow::Wait(vec![PReq::Derive { id: R_DERIVE, codec: "zstd", params: PV::Null, inputs: vec![whole] }]),
                Some(ReplyResult::Source(s)) => {
                    (self.body, self.done) = (Some((*s, 0, None)), 0);
                    Flow::Again
                }
                Some(_) => Flow::Fail(ErrorCode::Unsupported, "the zstd codec is not available"),
            };
        };
        let Some(length) = length else {
            return match input.replies.iter().find(|r| r.id == R_LENGTH).map(|r| &r.result) {
                None => Flow::Wait(vec![PReq::Derived { id: R_LENGTH, source }]),
                Some(ReplyResult::Derived { length, error: None, .. }) => {
                    self.body = Some((source, offset, Some(*length)));
                    Flow::Again
                }
                Some(_) => bad("the compressed object is damaged"),
            };
        };
        if self.rows.is_none() {
            if length > MAX_BODY {
                return Flow::Fail(ErrorCode::Limit, "the object is longer than 64 MiB");
            }
            self.reads.take_from(input, R_BODY, offset + length, source);
            let read = match self.reads.up_to(offset, length) {
                Ok(b) => b,
                Err(_) => return Flow::Wait(vec![self.reads.request_from(input, R_BODY, source)]),
            };
            let (head, rows) = match table::parse(self.kind, read) {
                Ok(x) => x,
                Err(message) => return bad(message),
            };
            if self.done == 0 {
                root(cx, &head);
            }
            self.rows = Some(rows);
        }
        let rows = self.rows.as_deref().unwrap_or_default();
        for row in rows.iter().skip(self.done as usize).take(OPS) {
            report(cx, row, source, offset);
            self.done += 1;
        }
        if (self.done as usize) < rows.len() { Flow::Again } else { Flow::Done(self.size) }
    }
}

#[derive(Default)]
pub struct Ocdbt {
    live: Live<St>,
}

impl Plugin for Ocdbt {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "ocdbt",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".ocdbt"],
                magic: MAGIC.iter().map(|m| (0, &m[..])).collect(),
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![Claim { anchor: "*.ocdbt", members: vec![("file", "*")], required: vec![], parts: None, tree: Some("tree"), by_name: false, by_id: None }],
                container: None,
                judge: Some(pparse_sdk::msg::hunt::Judge::Probe),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+ocdbt"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Ocdbt::default()
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        let span = input.span;
        let length = MAX_HEAD.min(span.length);
        match input.windows.first() {
            None => Probe::Read(vec![(1, Range { source: span.source, offset: span.offset, length })]),
            Some(w) => Probe::Is(MAGIC.iter().any(|m| w.data.starts_with(m)) && header(w.data).is_some_and(|(size, _, _, at)| size >= at + CRC)),
        }
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.live.step(input, |cx, st| st.advance(cx, input))
    }
}

export_plugin!(pparse_plugin_v1_ocdbt, Ocdbt);
