//! The parser for MLIR bytecode (`.mlirbc`): the binary form of MLIR, which is also what is in a portable artifact of StableHLO and in an export of JAX.
//! Format notes: `docs/formats/FORMAT-mlir.md`.
//!
//! * The root's value is `{version, producer}`. Each `section` is a child `{name}` with the span of what is in it. The names of everything are in
//!   the `string` section, which comes late, so of a file that is cut there are only the sections that are whole.
//! * In the sections: `string`; `dialect` `{name, version?}` and `operation_name` `{name, registered?}`; `attribute` `{number, dialect, value}` and
//!   `type` `{number, dialect, type}`; `resource` `{key, group, kind, alignment?, value?}`, whose span is its data; `properties` `{number}`.
//! * `tensor` children of the root `{name, source, attribute, type, dtype?, element, shape, nbytes, splat?, bits?}`, whose span is their data, are what
//!   constants have. The name is the key of a resource, or `attr` and the number of the attribute. A `splat` has one element for all, and `bits`
//!   says that eight elements are in a byte. One whose source is `external` is a parameter of IREE in another file.
//! * The `ir` section has the `operation` nodes `{name, operands, results: [{value, type}], attributes, location?, successors?, properties?}`. Their
//!   children are `region` `{isolated}`, those of a region `block` `{arguments}`, and those of a block operations. `operands` are the numbers of
//!   values. A number is one value in all of an isolated region, such as a function.
//!
//! Attributes and types that a dialect writes in its own form are read for `builtin` and `vhlo`; others are `{number, dialect, form: "own"}`.
//! `properties` are the attributes of an operation in a form that only its dialect knows, unless it is one of `properties.txt`.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod entries;
mod ir;
mod judge;
mod tables;

use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use entries::{No, Show, span as place_of};
use ir::Walk;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::{Judged, Plugin, export_plugin};
use tables::{ENTRIES, IR, PROPERTIES, R, RESOURCE, SECTIONS, STRING, Section, Stop, Tables, header};

const MAGIC: &[u8] = b"ML\xEFR";
const NEWEST: u64 = 6;
const MOST_PRODUCER: u64 = 1024;
const WINDOW: u64 = 4096;
const OPS_PER_STEP: usize = 4096;
const R_BYTES: u64 = 1;

#[derive(Default)]
struct St {
    /// The header is read: the version.
    version: Option<u64>,
    /// The next section, from the start of the node.
    at: u64,
    sections: Vec<Section>,
    /// What is sent after the sections: which list, and how much of it.
    part: u64,
    next: u64,
    visits: u64,
    walk: Walk,
    reads: Reads,
    /// Made again from the file if it is not there.
    tables: Option<Rc<Tables>>,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "m")?;
        let (version, at, part, next, visits) = (r.u64()?.checked_sub(1), r.u64()?, r.u64()?, r.u64()?, r.u64()?);
        let int = |v: &Value| if let Value::Int(n) = v { u64::try_from(*n).ok() } else { None };
        let numbers = |l: &[Value]| l.iter().map(int).collect::<Option<Vec<u64>>>();
        let sections = numbers(r.list()?)?;
        let sections = sections.chunks_exact(3).map(|s| Some(Section { id: u8::try_from(s[0]).ok()?, offset: s[1], length: s[2] })).collect::<Option<_>>()?;
        let walk = Walk::decode(&numbers(r.list()?)?)?;
        Some(St { version, at, sections, part, next, visits, walk, reads: Reads::read(&mut r)?, tables: None })
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        let list = |n: Vec<u64>| PV::List(n.into_iter().map(PV::int).collect());
        let mut out = vec![PV::Str("m")];
        out.extend([self.version.map_or(0, |v| v + 1), self.at, self.part, self.next, self.visits].map(PV::int));
        out.push(list(self.sections.iter().flat_map(|s| [s.id.into(), s.offset, s.length]).collect()));
        out.push(list(self.walk.encode()));
        out.push(self.reads.encode(pool));
        PV::List(out)
    }
}

const PARTS: u64 = 9;

impl St {
    fn step(&mut self, cx: &mut Cx, span: Span) -> Result<Flow, Stop> {
        let Some(version) = self.version else { return self.start(cx, span) };
        if self.part == 0 {
            return self.walk_sections(cx, span, version);
        }
        let t = match &self.tables {
            Some(t) => t.clone(),
            None => {
                let t = Rc::new(Tables::read(&self.reads, version, &self.sections, span.offset)?);
                self.reads.clear();
                self.tables = Some(t.clone());
                t
            }
        };
        let mut show = Show::new(&t, self.visits);
        let done = self.send(cx, &mut show, span);
        self.visits = show.visits;
        Ok(match done {
            Ok(true) => Flow::Done(span.length),
            Ok(false) => Flow::Again,
            Err(m) => Flow::Fail(ErrorCode::Malformed, m),
        })
    }

    fn start(&mut self, cx: &mut Cx, span: Span) -> Result<Flow, Stop> {
        let b = self.reads.near(span.offset, MOST_PRODUCER, WINDOW)?;
        if !b.starts_with(&MAGIC[..b.len().min(MAGIC.len())]) {
            return Ok(Flow::Fail(ErrorCode::Unsupported, "not MLIR bytecode; the text form of MLIR is not read"));
        }
        let mut r = R { b, at: MAGIC.len() };
        let Some(version) = r.varint() else { return Err(Miss::Cut.into()) };
        let Some(end) = b[r.at..].iter().position(|b| *b == 0) else {
            return if b.len() as u64 == MOST_PRODUCER { Err(Stop::Bad("the name of the producer does not end")) } else { Err(Miss::Cut.into()) };
        };
        let producer = cx.pool.text(&b[r.at..r.at + end]);
        let value = PV::map(vec![("version", PV::int(version)), ("producer", producer)]);
        cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: Vec::new(), value });
        if version > NEWEST {
            return Ok(Flow::Fail(ErrorCode::Unsupported, "the version of the bytecode is newer than 6"));
        }
        self.at = (r.at + end + 1) as u64;
        self.version = Some(version);
        Ok(Flow::Again)
    }

    fn walk_sections(&mut self, cx: &mut Cx, span: Span, version: u64) -> Result<Flow, Stop> {
        while self.at < span.length {
            let from = span.offset + self.at;
            let b = self.reads.near(from, 32, WINDOW)?;
            let h = match header(b, self.at).map_err(Stop::Bad)? {
                Some(h) => h,
                // The fill can be longer.
                None => header(self.reads.up_to(from, 32 + (1 << 16))?, self.at).map_err(Stop::Bad)?.ok_or(Miss::Cut)?,
            };
            let start = self.at + h.start as u64;
            if start + h.length > self.reads.end().saturating_sub(span.offset) {
                return Err(Miss::Cut.into());
            }
            if self.sections.iter().any(|s| s.id == h.id) {
                return Err(Stop::Bad("a section is there twice"));
            }
            let s = Section { id: h.id, offset: span.offset + start, length: h.length };
            let mut value = vec![("name", PV::Str(SECTIONS[h.id as usize]))];
            value.extend(h.align.map(|n| ("alignment", PV::int(n))));
            cx.ops.push(POp::Add { local: cx.ops.len() as u64, parent: NodeTarget::SelfNode, kind: "section", span: Some(place_of(span.source, (s.offset, s.length))), value: PV::map(value) });
            self.sections.push(s);
            self.at = start + h.length;
        }
        let last = if version >= 5 { PROPERTIES } else { IR };
        if (STRING..=IR).chain([last]).any(|id| !self.sections.iter().any(|s| s.id == id)) {
            return Err(Miss::Cut.into());
        }
        self.part = 1;
        Ok(Flow::Again)
    }

    /// The nodes of the tables, one list after the other, then the tensors and the IR.
    fn send(&mut self, cx: &mut Cx, show: &mut Show, span: Span) -> Result<bool, &'static str> {
        let t = show.t;
        let ordinal = |id: u8| self.sections.iter().position(|s| s.id == id).unwrap_or(0) as u64;
        let of = [STRING, 1, 1, ENTRIES, ENTRIES, RESOURCE, PROPERTIES];
        let most = OPS_PER_STEP;
        let place = |p: (u64, u64)| Some(place_of(span.source, p));
        while cx.ops.len() < most {
            if self.part > PARTS {
                return Ok(true);
            }
            if self.part == PARTS {
                let local = cx.ops.len() as u64;
                cx.ops.push(POp::At { local, parent: NodeTarget::SelfNode, ordinal: ordinal(IR) });
                let s = self.sections.iter().find(|s| s.id == IR).ok_or("there is no IR")?;
                if self.walk.go(cx, show, NodeTarget::Local(local), place_of(span.source, (s.offset, s.length)), most)? {
                    self.part += 1;
                }
                return Ok(false);
            }
            let parent = if self.part == 8 {
                NodeTarget::SelfNode
            } else {
                let local = cx.ops.len() as u64;
                cx.ops.push(POp::At { local, parent: NodeTarget::SelfNode, ordinal: ordinal(of[self.part as usize - 1]) });
                NodeTarget::Local(local)
            };
            let counts = [t.strings.len(), t.dialects.len(), t.names.len(), t.attrs.len(), t.types.len(), t.resources.len(), t.properties.len(), t.attrs.len()];
            let count = counts[self.part as usize - 1] as u64;
            while self.next < count && cx.ops.len() < most {
                let i = self.next as usize;
                self.next += 1;
                let mut error = None;
                let (kind, at, value) = match self.part {
                    1 => {
                        let (at, n) = t.strings[i];
                        ("string", place((t.strings_at + at as u64, n as u64)), cx.pool.text(t.string(i as u64).unwrap_or(b"")))
                    }
                    2 => {
                        let d = &t.dialects[i];
                        let mut value = vec![("name", cx.pool.text(t.dialect(i as u64)))];
                        if let Some(v) = &d.version {
                            let mut r = R::new(v);
                            let n = r.varint().filter(|_| r.left() == 0);
                            value.push(("version", n.map_or_else(|| cx.pool.bytes(v), PV::int)));
                        }
                        ("dialect", place(d.place), PV::map(value))
                    }
                    3 => {
                        let n = &t.names[i];
                        let name = t.op_name(i as u64).map_or(PV::Null, |(n, _)| cx.pool.text(&n));
                        let mut value = vec![("name", name)];
                        value.extend(n.registered.map(|r| ("registered", PV::Bool(r))));
                        ("operation_name", place(n.place), PV::map(value))
                    }
                    4 | 5 => {
                        let e = &if self.part == 4 { &t.attrs } else { &t.types }[i];
                        let mut value = vec![("number", PV::int(i as u64)), ("dialect", cx.pool.text(t.dialect(e.dialect)))];
                        let no = if self.part == 4 { t.attr(i as u64).err() } else { t.ty(i as u64).err() };
                        match no {
                            Some(No::Opaque) => value.push(("form", PV::Str("own"))),
                            Some(No::Damaged) => error = Some("the entry is not what its length and form say"),
                            None if self.part == 4 => value.push(("value", show.value(cx.pool, i as u64))),
                            None => {
                                let text = show.type_text(i as u64);
                                value.push(("type", cx.pool.text(&text)));
                            }
                        }
                        (if self.part == 4 { "attribute" } else { "type" }, place((e.offset, e.size)), PV::map(value))
                    }
                    6 => {
                        let x = &t.resources[i];
                        let key = t.string(x.key).map_or(PV::Null, |k| cx.pool.text(k));
                        let group = match x.group {
                            Ok(d) => cx.pool.text(t.dialect(d)),
                            Err(name) => t.string(name).map_or(PV::Null, |k| cx.pool.text(k)),
                        };
                        let kind = ["blob", "bool", "string"].get(x.kind as usize).copied().unwrap_or("unknown");
                        let mut value = vec![("key", key), ("group", group), ("kind", PV::Str(kind))];
                        match x.kind {
                            _ if x.place.1 == 0 => {}
                            0 if x.data.is_some() => value.push(("alignment", PV::int(x.value))),
                            1 => value.push(("value", PV::Bool(x.value != 0))),
                            2 => value.push(("value", t.string(x.value).map_or(PV::Null, |k| cx.pool.text(k)))),
                            _ => error = Some("the resource does not have the length that it says"),
                        }
                        ("resource", place(x.data.unwrap_or(x.place)), PV::map(value))
                    }
                    7 => {
                        let (at, n) = t.properties[i];
                        ("properties", place((t.properties_at + at as u64, n as u64)), PV::map(vec![("number", PV::int(i as u64))]))
                    }
                    _ => {
                        let Some(found) = show.tensor(cx.pool, i as u64) else { continue };
                        error = found.error;
                        ("tensor", found.place.and_then(place), PV::map(found.value))
                    }
                };
                let local = cx.ops.len() as u64;
                cx.ops.push(POp::Add { local, parent, kind, span: at, value });
                if let Some(message) = error {
                    cx.ops.push(POp::Error { node: NodeTarget::Local(local), code: ErrorCode::Malformed, message });
                }
            }
            if self.next >= count {
                (self.part, self.next) = (self.part + 1, 0);
            }
        }
        Ok(false)
    }
}

#[derive(Default)]
pub struct Mlir {
    live: Live<St>,
}

impl Plugin for Mlir {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "mlir",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".mlirbc", ".mlir"],
                magic: vec![(0, MAGIC)],
                rank: Rank::Magic,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: None,
                judge: Some(pparse_sdk::msg::hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+mlir"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Mlir::default()
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(offset, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.live.step(input, |cx, st| {
            let span = input.span;
            st.reads.take(input, R_BYTES, span.offset + span.length);
            match st.step(cx, span) {
                Ok(flow) => flow,
                Err(Stop::Miss(Miss::Need)) => st.reads.ask(input, R_BYTES),
                Err(Stop::Miss(Miss::Cut)) => Flow::Fail(ErrorCode::Truncated, "the file ends before all of its sections"),
                Err(Stop::Bad(m)) => Flow::Fail(ErrorCode::Malformed, m),
                Err(Stop::Limit(m)) => Flow::Fail(ErrorCode::Limit, m),
            }
        })
    }
}

export_plugin!(pparse_plugin_v1_mlir, Mlir);
