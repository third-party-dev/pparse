//! The numpy parser plugin (M5): `.npy`, format versions 1.0, 2.0 and 3.0.
//! Format notes: `docs/formats/FORMAT-numpy.md`.
//!
//! * Root node: value `{version: [major, minor], header_length, data_offset}`.
//! * One `tensor` child: its span is the bytes of the array (never read), its value
//!   `{name, dtype, descr, shape, fortran_order, itemsize, nbytes}`. `descr` is numpy's own description of the
//!   type, byte order included; a structured one is a list of `[name, descr]` or `[name, descr, shape]`. `dtype` is
//!   the plain name (`F32`), `STRUCT`, `OBJECT`, or `descr` again for the types that have none.
//! * The file does not name its array: the name is always `data`, so its unipath is `ns+numpy:/data`.
//! * An array of Python objects is a pickle. The tensor then has no span and `nbytes` is null, and an `objects`
//!   child follows with the pickle, which is parsed and never executed.
//!
//! An `.npz` file is the `npz` profile of the zip parser; its members are found by their own signature.
//!
//! What follows the array belongs to no node, and the root ends before it: several arrays can be saved to one file.
//! Not done: only the first of those is read.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod judge;
mod literal;

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use literal::{Lit, MAX, elements, shape};
use pparse_sdk::cbor::Value;
use pparse_sdk::dtype;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::{Judged, Plugin, export_plugin};

const MAGIC: &[u8] = b"\x93NUMPY";
/// The magic, the version and the longer of the two forms of the header's length.
const PREFIX: u64 = 12;
const MAX_HEADER: u64 = 1 << 20;
const R_BYTES: u64 = 1;
const R_OBJECTS: u64 = 2;
/// How much of an object array is kept: the plugin's memory is the real limit.
const PICKLE_LIMIT: u64 = 1 << 24;

#[derive(Default)]
pub struct Numpy {
    live: Live<St>,
}

struct St {
    phase: u64,
    major: u64,
    /// Where the header begins, from the start of the node, and its length.
    start: u64,
    length: u64,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St { phase: 0, major: 0, start: 0, length: 0 });
        }
        let mut r = StateReader::new(v, "npy")?;
        Some(St { phase: r.u64()?, major: r.u64()?, start: r.u64()?, length: r.u64()? })
    }

    fn encode(&self, _: &mut Pool) -> PV {
        PV::List(vec![PV::Str("npy"), PV::int(self.phase), PV::int(self.major), PV::int(self.start), PV::int(self.length)])
    }
}

/// A type: its name (`None` if only `descr` names it), the size of an element if known, and whether elements are
/// Python objects.
struct Layout {
    name: Option<&'static str>,
    size: Option<u64>,
    objects: bool,
}

/// `None` when it cannot be a type.
fn layout(descr: &Lit) -> Option<Layout> {
    match descr {
        Lit::Str(s) => Some(plain(s)),
        Lit::List(fields) => {
            let (mut size, mut objects) = (Some(0u64), false);
            for f in fields {
                let Lit::Tuple(f) = f else { return None };
                let (name, descr, dims) = match f.as_slice() {
                    [name, descr] => (name, descr, None),
                    [name, descr, dims] => (name, descr, Some(shape(dims)?)),
                    _ => return None,
                };
                // A field can have a title too.
                let named = matches!(name, Lit::Str(_)) || matches!(name, Lit::Tuple(t) if matches!(t[..], [_, Lit::Str(_)]));
                if !named {
                    return None;
                }
                let inner = layout(descr)?;
                objects |= inner.objects;
                let count = elements(dims.as_deref().unwrap_or(&[]))?;
                size = match (size, inner.size) {
                    (Some(a), Some(b)) => Some(count.checked_mul(b).and_then(|n| n.checked_add(a)).filter(|n| *n <= MAX)?),
                    _ => None,
                };
            }
            Some(Layout { name: Some("STRUCT"), size, objects })
        }
        _ => None,
    }
}

/// `<f4`: byte order, kind, width, and a unit for times.
fn plain(s: &str) -> Layout {
    let unknown = Layout { name: None, size: None, objects: false };
    let &[order, kind, ref rest @ ..] = s.as_bytes() else { return unknown };
    if !b"<>=|".contains(&order) {
        return unknown;
    }
    let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
    let (width, unit) = rest.split_at(digits);
    if kind == b'O' && unit.is_empty() {
        return Layout { name: Some("OBJECT"), size: None, objects: true };
    }
    let is_unit = unit.is_empty() || b"mM".contains(&kind) && matches!(unit, [b'[', name @ .., b']'] if name.iter().all(u8::is_ascii_alphanumeric));
    let Some(width) = core::str::from_utf8(width).ok().and_then(|w| w.parse::<u64>().ok()).filter(|_| is_unit && b"biufcmMSUV".contains(&kind)) else { return unknown };
    let size = width.checked_mul(if kind == b'U' { 4 } else { 1 }).filter(|n| *n <= MAX);
    Layout { name: if unit.is_empty() { dtype::numpy(kind, width) } else { None }, size, objects: false }
}

fn lit(pool: &mut Pool, v: &Lit) -> PV {
    match v {
        Lit::None => PV::Null,
        Lit::Bool(b) => PV::Bool(*b),
        Lit::Int(n) => PV::int(*n),
        Lit::Str(s) => pool.text(s.as_bytes()),
        Lit::Tuple(l) | Lit::List(l) => PV::List(l.iter().map(|v| lit(pool, v)).collect()),
    }
}

impl Numpy {
    fn advance(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        let span = input.span;
        let ask = |at: u64, length: u64| Flow::Wait(vec![PReq::Bytes { id: R_BYTES, ranges: vec![Range { source: span.source, offset: span.offset + at, length }] }]);
        let window = input.windows.first().map(|w| w.data);
        match st.phase {
            0 => {
                let want = PREFIX.min(span.length);
                let b = match window {
                    None if want > 0 => return ask(0, want),
                    w => w.unwrap_or(&[]),
                };
                if !b.starts_with(&MAGIC[..b.len().min(MAGIC.len())]) {
                    return Flow::Fail(ErrorCode::Unsupported, "not an npy file");
                }
                // The file is longer than this in every version.
                let &[_, _, _, _, _, _, major, minor, l0, l1, l2, l3] = b else {
                    return Flow::Fail(ErrorCode::Truncated, "the file ends inside the header");
                };
                (st.start, st.length) = match (major, minor) {
                    (1, 0) => (10, u16::from_le_bytes([l0, l1]) as u64),
                    (2 | 3, 0) => (12, u32::from_le_bytes([l0, l1, l2, l3]) as u64),
                    _ => return Flow::Fail(ErrorCode::Unsupported, "the format version is not 1.0, 2.0 or 3.0"),
                };
                if st.length < 2 {
                    return Flow::Fail(ErrorCode::Malformed, "the header is empty");
                }
                if st.length > MAX_HEADER {
                    return Flow::Fail(ErrorCode::Limit, "the header is longer than 1 MiB");
                }
                if st.start + st.length > span.length {
                    return Flow::Fail(ErrorCode::Truncated, "the file ends inside the header");
                }
                st.major = major as u64;
                st.phase = 1;
                ask(st.start, st.length)
            }
            1 => {
                let Some(b) = window else { return ask(st.start, st.length) };
                if (b.len() as u64) < st.length {
                    return Flow::Fail(ErrorCode::Truncated, "the file ends inside the header");
                }
                Self::array(cx, st, input, b)
            }
            2 => {
                let from = st.start + st.length;
                let Some(r) = input.replies.first() else {
                    if from >= span.length {
                        return Flow::Fail(ErrorCode::Truncated, "the file ends before the pickle of the objects");
                    }
                    let limit = || PV::int(PICKLE_LIMIT);
                    let options = PV::map(vec![("ops", PV::Bool(false)), ("max_items", limit()), ("max_children", limit()), ("max_nodes", limit())]);
                    return Flow::Wait(vec![PReq::Child {
                        id: R_OBJECTS,
                        parser: "pickle",
                        fixed: PFixed::Value(options),
                        init: PV::Null,
                        span: Span { source: span.source, offset: span.offset + from, length: span.length - from },
                        required: true,
                        want_value: true,
                        kind: Some("objects"),
                    }]);
                };
                match &r.result {
                    ReplyResult::Child { consumed, .. } => Flow::Done(from + consumed),
                    ReplyResult::Error(e) if e.code == ErrorCode::Truncated => Flow::Fail(ErrorCode::Truncated, "the file ends inside the pickle of the objects"),
                    _ => {
                        cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Unsupported, message: "the pickle of the objects could not be read" });
                        Flow::Done(span.length)
                    }
                }
            }
            _ => Flow::Fail(ErrorCode::Internal, "unknown state"),
        }
    }

    fn array(cx: &mut Cx, st: &mut St, input: &Input, header: &[u8]) -> Flow {
        let span = input.span;
        let from = st.start + st.length;
        // Latin-1 before version 3, then UTF-8.
        let text = if st.major < 3 { Some(Cow::Owned(header.iter().map(|b| *b as char).collect::<String>())) } else { core::str::from_utf8(header).ok().map(Cow::Borrowed) };
        let Some(h) = text.filter(|t| t.ends_with('\n')).and_then(|t| literal::header(&t, st.major < 3)) else {
            return Flow::Fail(ErrorCode::Malformed, "the header is not the dictionary numpy writes");
        };
        let Some(layout) = layout(&h.descr) else { return Flow::Fail(ErrorCode::Malformed, "the description of the type is not valid") };
        let nbytes = match layout.size.filter(|_| !layout.objects) {
            None => None,
            // The end of the array must be a position too.
            Some(size) => match elements(&h.shape).and_then(|n| n.checked_mul(size)).filter(|n| (span.offset + from).checked_add(*n).is_some_and(|e| e <= MAX)) {
                None => return Flow::Fail(ErrorCode::Malformed, "the array is too large"),
                n => n,
            },
        };
        let version = PV::List(vec![PV::int(st.major), PV::Int(0)]);
        let value = PV::map(vec![("version", version), ("header_length", PV::int(st.length)), ("data_offset", PV::int(from))]);
        cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: Vec::new(), value });
        let descr = lit(cx.pool, &h.descr);
        let v = vec![
            ("name", PV::Str("data")),
            ("dtype", layout.name.map_or_else(|| descr.clone(), PV::Str)),
            ("descr", descr),
            ("shape", PV::List(h.shape.iter().map(|d| PV::int(*d)).collect())),
            ("fortran_order", PV::Bool(h.fortran_order)),
            ("itemsize", layout.size.filter(|_| !layout.objects).map_or(PV::Null, PV::int)),
            ("nbytes", nbytes.map_or(PV::Null, PV::int)),
        ];
        let data = nbytes.map(|n| Span { source: span.source, offset: span.offset + from, length: n });
        let local = cx.ops.len() as u64;
        cx.ops.push(POp::Add { local, parent: NodeTarget::SelfNode, kind: "tensor", span: data, value: PV::map(v) });
        if layout.objects {
            st.phase = 2;
            return Flow::Again;
        }
        let Some(n) = nbytes else {
            cx.ops.push(POp::Error { node: NodeTarget::Local(local), code: ErrorCode::Unsupported, message: "the size of this type is not known" });
            return Flow::Done(span.length);
        };
        if from + n > span.length {
            cx.ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Truncated, message: "the file ends inside the array" });
        }
        Flow::Done((from + n).min(span.length))
    }
}

impl Plugin for Numpy {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "numpy",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".npy"],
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
            unipath_drivers: vec!["ns+numpy"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Numpy::default()
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(offset, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.live.step(input, |cx, st| Self::advance(cx, st, input))
    }
}

export_plugin!(pparse_plugin_v1_numpy, Numpy);
