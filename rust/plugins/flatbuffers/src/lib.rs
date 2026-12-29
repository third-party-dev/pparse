//! The generic flatbuffers parser plugin (M3 stage 3). The schema is the fixed state: a `.bfbs` reflection
//! schema delivered as a byte string (a schema bundle profile names the file; see `tools/bundles`).
//!
//! Tree (the convention of `deref`: `object` holds `member` children, `array` holds items):
//! * The root node reads the 8-byte header and adds one `object` thunk for the root table. A file
//!   identifier that differs from the schema's fails the parse (`malformed`).
//! * A table is an `object` node (a thunk whose state says where the table and its vtable are). Each present
//!   field is a `member` (value: the field name) with one child: a scalar leaf (`bool`, `int`, `float`),
//!   a `string`, a `vector` of scalars (leaf; the list is the value when it is at most 512 bytes, and the
//!   span is always the elements), a struct (an `object` with members, inline), a table (an `object`
//!   thunk), a union value (the table it names) or a vector of tables, strings or structs (an `array` thunk
//!   that pages 256 items per step). Members come in field id order; absent fields are not shown.
//! * Spans: a table node's span is its offset word (4 bytes at the table position; the table body and
//!   its vtable are elsewhere in the file); strings and vectors have the span of their bytes. A string
//!   has a value only up to 1 KiB. Large byte vectors (weights) are spans without a value.
//! * Each table costs three or four waits (vtable header, vtable and table body, field heads), batched.
//!
//! TFLite and Circle models have a second child under the root, their tensors by name: see `tflite.rs`. A buffer, or the
//! options of an operator, that lies after the flatbuffer (models over 2 GB) is a `data` child of its table.
//!
//! A vector of unions is an `array` of the tables; its types are the vector before it.
//!
//! A field of the schema with `offset64` has an offset of 8 bytes, and one with `vector64` a length of 8 bytes too.
//!
//! Not shown: unknown fields (vtable slots past the schema's last id), unions that are not tables, fixed arrays of
//! tables, 64-bit vectors of anything but scalars and nested flatbuffers (the profile code reads those through `child`).
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod judge;
mod tflite;

use alloc::vec;
use alloc::vec::Vec;
use pparse_bfbs::{BaseType, Object, Schema};
use pparse_sdk::cbor::Value;
use pparse_sdk::live::{Flow, Live, State};
use pparse_sdk::reads::Reads;
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

/// The schema of the `M001` metadata flatbuffer a TFLite model embeds. `tools/bundles` of pparse-models made it, and checks that it is the same there.
const TFLITE_METADATA_BFBS: &[u8] = include_bytes!("tflite-metadata.bfbs");

const ROOT: u64 = 0;
const TABLE: u64 = 1;
const VEC: u64 = 2;
const TENSORS: u64 = 3;

// Phases.
const P_START: u64 = 0;
const P_VTABLE: u64 = 1;
const P_EMIT: u64 = 2;
const P_PAGE: u64 = 3;
const P_HEADS: u64 = 4;
const P_ROOT_TABLE: u64 = 5;
const P_T0: u64 = 6;
const P_T1: u64 = 7;
const P_T2: u64 = 8;

// Request ids.
const R_HDR: u64 = 1;
const R_VT_HEAD: u64 = 2;
const R_VT: u64 = 3;
const R_TABLE: u64 = 4;
const R_HEAD: u64 = 5;
const R_PAGE: u64 = 6;
const R_ROOT: u64 = 7;
const R_TOSA: u64 = 8;
const R_TYPES: u64 = 9;
/// How much of a TOSA file is read for its version.
const TOSA_HEAD: u64 = 4096;

/// How many bytes of a string or vector are read with its head, and the most that become a value.
const STRING_WINDOW: u64 = 1024;
const VECTOR_WINDOW: u64 = 512;
const PAGE: u64 = 256;
const MAX_DEPTH: u64 = 200;
const MAX_STRUCT_DEPTH: u32 = 16;

/// The first number of the version of a TOSA file: the root's first field is a table, and the number the first field of that.
fn tosa_major(b: &[u8]) -> Option<i32> {
    // Where the first field of a table is, if it has it.
    let first = |table: usize| {
        let vt = table.checked_add_signed(-(i32_at(b, table)? as isize))?;
        let at = if u16_at(b, vt)? < 6 { 0 } else { u16_at(b, vt + 4)? };
        Some(if at == 0 { None } else { Some(table + at as usize) })
    };
    let at = first(u32_at(b, 0)? as usize)??;
    match first(at.checked_add(u32_at(b, at)? as usize)?)? {
        Some(at) => i32_at(b, at),
        None => Some(-1),
    }
}

#[derive(Default)]
pub struct Flatbuffers {
    live: Live<St>,
    bfbs: Vec<u8>,
}

struct St {
    mode: u64,
    phase: u64,
    /// The table's object index; for a vector, the element object index plus one (0: none).
    obj: u64,
    /// Table position; for a vector the position of its length word.
    pos: u64,
    /// The vtable; for a vector of unions the vector of their types.
    vt: u64,
    /// Next element and element count of a vector; element base type.
    idx: u64,
    count: u64,
    elem: u64,
    depth: u64,
    /// Where the file begins.
    base: u64,
    tbl: Vec<u8>,
    vtb: Vec<u8>,
    reads: Reads,
}

impl St {
    fn new(base: u64) -> St {
        St { mode: ROOT, phase: P_START, obj: 0, pos: 0, vt: 0, idx: 0, count: 0, elem: 0, depth: 0, base, tbl: Vec::new(), vtb: Vec::new(), reads: Reads::default() }
    }
}

impl State for St {

    fn decode(v: &Value, span: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::new(span.offset));
        }
        let mut r = StateReader::new(v, "f")?;
        Some(St {
            mode: r.u64()?,
            phase: r.u64()?,
            obj: r.u64()?,
            pos: r.u64()?,
            vt: r.u64()?,
            idx: r.u64()?,
            count: r.u64()?,
            elem: r.u64()?,
            depth: r.u64()?,
            base: r.u64()?,
            tbl: r.bytes()?.to_vec(),
            vtb: r.bytes()?.to_vec(),
            reads: Reads::read(&mut r)?,
        })
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        PV::List(vec![
            PV::Str("f"),
            PV::int(self.mode),
            PV::int(self.phase),
            PV::int(self.obj),
            PV::int(self.pos),
            PV::int(self.vt),
            PV::int(self.idx),
            PV::int(self.count),
            PV::int(self.elem),
            PV::int(self.depth),
            PV::int(self.base),
            pool.bytes(&self.tbl),
            pool.bytes(&self.vtb),
            self.reads.encode(pool),
        ])
    }
}

/// The init state of a table thunk.
fn table_init(cx: &mut Cx, obj: u64, pos: u64, vt: u64, depth: u64) -> PV {
    init(cx, TABLE, obj, pos, vt, 0, depth)
}

fn init(cx: &mut Cx, mode: u64, obj: u64, pos: u64, vt: u64, elem: u64, depth: u64) -> PV {
    PV::List(vec![
        PV::Str("f"),
        PV::int(mode),
        PV::int(P_START),
        PV::int(obj),
        PV::int(pos),
        PV::int(vt),
        PV::int(0),
        PV::int(0),
        PV::int(elem),
        PV::int(depth),
        PV::int(cx.base),
        cx.pool.bytes(&[]),
        cx.pool.bytes(&[]),
        PV::List(vec![]),
    ])
}

fn windows<'a, 'b>(input: &'b Input<'a>, id: u64) -> impl Iterator<Item = &'b Window<'a>> {
    input.windows.iter().filter(move |w| w.request == id)
}

fn window_at<'a, 'b>(input: &'b Input<'a>, id: u64, offset: u64) -> Option<&'b [u8]> {
    windows(input, id).find(|w| w.range.offset == offset).map(|w| w.data)
}

fn range(source: u64, offset: u64, length: u64) -> Range {
    Range { source, offset, length }
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// A scalar value from little-endian bytes (at least its size).
fn scalar(bt: BaseType, b: &[u8]) -> Option<(&'static str, PV)> {
    let n = bt.scalar_size()? as usize;
    let b = b.get(..n)?;
    Some(match bt {
        BaseType::Bool => ("bool", PV::Bool(b[0] != 0)),
        BaseType::UType | BaseType::UByte => ("int", PV::Int(b[0] as i128)),
        BaseType::Byte => ("int", PV::Int(b[0] as i8 as i128)),
        BaseType::Short => ("int", PV::Int(i16::from_le_bytes([b[0], b[1]]) as i128)),
        BaseType::UShort => ("int", PV::Int(u16::from_le_bytes([b[0], b[1]]) as i128)),
        BaseType::Int => ("int", PV::Int(i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i128)),
        BaseType::UInt => ("int", PV::Int(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i128)),
        BaseType::Long => ("int", PV::Int(i64::from_le_bytes(b.try_into().ok()?) as i128)),
        BaseType::ULong => ("int", PV::Int(u64::from_le_bytes(b.try_into().ok()?) as i128)),
        BaseType::Float => ("float", PV::Float32(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        BaseType::Double => ("float", PV::Float64(u64::from_le_bytes(b.try_into().ok()?))),
        _ => return None,
    })
}

/// What a present table field is, from the table bytes alone.
enum FKind {
    Scalar { bt: BaseType, rel: usize },
    Struct { obj: usize, rel: usize },
    Str { target: u64 },
    /// `head`: how many bytes its length has.
    VecScalar { elem: BaseType, target: u64, head: u64 },
    /// `types`: of unions, the vector of their types.
    VecThunk { elem: BaseType, obj: i32, target: u64, types: u64 },
    Table { obj: usize, target: u64 },
    Bad(&'static str),
}

struct Planned<'a> {
    name: &'a str,
    id: u16,
    kind: FKind,
}

/// The present fields of a table in id order. `tbl` is the table's bytes, `vtb` its vtable.
fn plan_fields<'a>(schema: &Schema<'a>, obj: &Object<'a>, pos: u64, tbl: &[u8], vtb: &[u8]) -> Result<Vec<Planned<'a>>, &'static str> {
    let mut out: Vec<Planned<'a>> = Vec::new();
    let count = obj.field_count().map_err(|_| "the schema is damaged")?;
    for i in 0..count {
        let f = obj.field(i).map_err(|_| "the schema is damaged")?;
        let name = f.name().map_err(|_| "the schema is damaged")?;
        let ty = f.type_().map_err(|_| "the schema is damaged")?;
        let voff = f.offset().map_err(|_| "the schema is damaged")? as usize;
        let id = f.id().map_err(|_| "the schema is damaged")?;
        let rel = match u16_at(vtb, voff) {
            Some(r) if voff >= 4 && r != 0 => r as usize,
            _ => continue,
        };
        let abs = pos + rel as u64;
        // The target of an offset stored in the table at `rel`.
        let wide = ty.base_type == BaseType::Vector64 || f.offset64().map_err(|_| "the schema is damaged")?;
        let target = |bad: &'static str| -> Result<u64, &'static str> {
            let offset = if wide { u64_at(tbl, rel) } else { u32_at(tbl, rel).map(u64::from) };
            offset.and_then(|o| abs.checked_add(o)).filter(|t| *t <= i64::MAX as u64).ok_or(bad)
        };
        let kind = match ty.base_type {
            bt if bt.scalar_size().is_some() => {
                if rel + bt.scalar_size().unwrap_or(0) as usize <= tbl.len() {
                    FKind::Scalar { bt, rel }
                } else {
                    FKind::Bad("a field lies outside its table")
                }
            }
            BaseType::String => match target("a field lies outside its table") {
                Ok(t) => FKind::Str { target: t },
                Err(m) => FKind::Bad(m),
            },
            BaseType::Vector64 => match target("a field lies outside its table") {
                Err(m) => FKind::Bad(m),
                Ok(t) if ty.element.scalar_size().is_some() => FKind::VecScalar { elem: ty.element, target: t, head: 8 },
                Ok(_) => FKind::Bad("a vector of this element type is not shown"),
            },
            BaseType::Vector => match target("a field lies outside its table") {
                Err(m) => FKind::Bad(m),
                Ok(t) => {
                    if ty.element.scalar_size().is_some() {
                        FKind::VecScalar { elem: ty.element, target: t, head: 4 }
                    } else if matches!(ty.element, BaseType::String | BaseType::Obj) {
                        FKind::VecThunk { elem: ty.element, obj: ty.index, target: t, types: 0 }
                    } else if ty.element == BaseType::Union {
                        // The vector of the types is the field just before.
                        let word = u16_at(vtb, voff.saturating_sub(2)).map_or(0, usize::from);
                        match u32_at(tbl, word).filter(|_| word != 0) {
                            Some(o) => FKind::VecThunk { elem: ty.element, obj: ty.index, target: t, types: pos + word as u64 + u64::from(o) },
                            None => FKind::Bad("the types of the unions are missing"),
                        }
                    } else {
                        FKind::Bad("a vector of this element type is not shown")
                    }
                }
            },
            BaseType::Obj => {
                let Some(o) = usize::try_from(ty.index).ok().and_then(|i| schema.object(i).ok().map(|o| (i, o))) else {
                    out.push(Planned { name, id, kind: FKind::Bad("the field names an object the schema does not have") });
                    continue;
                };
                if o.1.is_struct().unwrap_or(false) {
                    let size = o.1.bytesize().unwrap_or(0).max(0) as usize;
                    if rel + size <= tbl.len() { FKind::Struct { obj: o.0, rel } } else { FKind::Bad("a struct lies outside its table") }
                } else {
                    match target("a field lies outside its table") {
                        Ok(t) => FKind::Table { obj: o.0, target: t },
                        Err(m) => FKind::Bad(m),
                    }
                }
            }
            #[allow(unused_assignments)]
            BaseType::Union => {
                // The type byte is the field just before (its vtable slot is two bytes earlier).
                let mut resolved = FKind::Bad("the union's type field is missing");
                let tvoff = voff.saturating_sub(2);
                if let Some(trel) = u16_at(vtb, tvoff).filter(|r| *r != 0) {
                    let t = tbl.get(trel as usize).copied().unwrap_or(0) as i64;
                    resolved = FKind::Bad("the union member is not a table");
                    if t != 0 {
                        if let Some(en) = usize::try_from(ty.index).ok().and_then(|i| schema.enum_(i).ok()) {
                            for v in en.values() {
                                let Ok(v) = v else { break };
                                if v.value().ok() == Some(t) {
                                    if let Ok(Some(ut)) = v.union_type() {
                                        if ut.base_type == BaseType::Obj && ut.index >= 0 {
                                            resolved = match target("a field lies outside its table") {
                                                Ok(tg) => FKind::Table { obj: ut.index as usize, target: tg },
                                                Err(m) => FKind::Bad(m),
                                            };
                                        }
                                    }
                                    break;
                                }
                            }
                        }
                    } else {
                        continue;
                    }
                } else {
                    continue;
                }
                resolved
            }
            _ => FKind::Bad("a field of this type is not shown"),
        };
        out.push(Planned { name, id, kind });
    }
    out.sort_by_key(|p| p.id);
    Ok(out)
}

/// What a step builds ops and requests into.
struct Cx<'p> {
    pool: &'p mut Pool,
    ops: Vec<POp>,
    src: u64,
    base: u64,
    final_end: Option<u64>,
}

impl Cx<'_> {
    fn add(&mut self, parent: NodeTarget, kind: &'static str, span: Option<Span>, value: PV) -> u64 {
        let local = self.ops.len() as u64;
        self.ops.push(POp::Add { local, parent, kind, span, value });
        local
    }

    fn member(&mut self, parent: NodeTarget, name: &str) -> u64 {
        let v = self.pool.text(name.as_bytes());
        self.add(parent, "member", None, v)
    }

    fn error(&mut self, node: NodeTarget, code: ErrorCode, message: &'static str) {
        self.ops.push(POp::Error { node, code, message });
    }

    /// Whether `[offset, offset + length)` is known to lie inside the file (unknown: assume it does).
    fn inside(&self, offset: u64, length: u64) -> bool {
        match (self.final_end, offset.checked_add(length)) {
            (Some(end), Some(e)) => e <= end,
            (_, None) => false,
            _ => true,
        }
    }

    fn span(&self, offset: u64, length: u64) -> Span {
        Span { source: self.src, offset, length }
    }

    /// An inline struct as an `object` node with its fields as members.
    fn emit_struct(&mut self, parent: NodeTarget, schema: &Schema, obj: &Object, data: &[u8], depth: u32) {
        let node = self.add(parent, "object", None, PV::Null);
        let Ok(count) = obj.field_count() else { return };
        for i in 0..count {
            let Ok(f) = obj.field(i) else { return };
            let (Ok(name), Ok(ty), Ok(off)) = (f.name(), f.type_(), f.offset()) else { return };
            let m = self.member(NodeTarget::Local(node), name);
            let at = off as usize;
            match ty.base_type {
                bt if bt.scalar_size().is_some() => {
                    if let Some((kind, v)) = data.get(at..).and_then(|d| scalar(bt, d)) {
                        self.add(NodeTarget::Local(m), kind, None, v);
                    }
                }
                BaseType::Obj if depth < MAX_STRUCT_DEPTH => {
                    if let Some(inner) = usize::try_from(ty.index).ok().and_then(|i| schema.object(i).ok()) {
                        let size = inner.bytesize().unwrap_or(0).max(0) as usize;
                        if let Some(d) = data.get(at..at + size) {
                            self.emit_struct(NodeTarget::Local(m), schema, &inner, d, depth + 1);
                        }
                    }
                }
                BaseType::Array if ty.element.scalar_size().is_some() => {
                    let size = ty.element.scalar_size().unwrap_or(1) as usize;
                    let mut items = Vec::new();
                    for k in 0..ty.fixed_length as usize {
                        match data.get(at + k * size..).and_then(|d| scalar(ty.element, d)) {
                            Some((_, v)) => items.push(v),
                            None => break,
                        }
                    }
                    self.add(NodeTarget::Local(m), "vector", None, PV::List(items));
                }
                _ => {}
            }
        }
    }

    /// A string whose length word is at `target` (its head window already read).
    fn emit_string(&mut self, parent: NodeTarget, target: u64, head: &[u8], member: NodeTarget) {
        let Some(len) = u32_at(head, 0).map(u64::from) else {
            self.error(member, ErrorCode::Truncated, "the file ends inside a string");
            return;
        };
        // A flatbuffers string is followed by a NUL byte that is not part of it.
        if !self.inside(target + 4, len + 1) {
            self.error(member, ErrorCode::Truncated, "the file ends inside a string");
            return;
        }
        let have = (head.len() as u64).saturating_sub(4);
        let value = if len <= have && len <= STRING_WINDOW { self.pool.text(&head[4..4 + len as usize]) } else { PV::Null };
        let span = self.span(target + 4, len);
        self.add(parent, "string", Some(span), value);
    }
}

fn truncated(flow_node: &mut Cx, msg: &'static str) -> Flow {
    flow_node.error(NodeTarget::SelfNode, ErrorCode::Truncated, msg);
    Flow::Fail(ErrorCode::Truncated, msg)
}

impl Flatbuffers {
    fn schema(&self) -> Option<Schema<'_>> {
        Schema::parse(&self.bfbs).ok()
    }

    fn advance(cx: &mut Cx, schema: &Schema, st: &mut St, input: &Input) -> Flow {
        match st.mode {
            ROOT => Self::root(cx, schema, st, input),
            TABLE => Self::table(cx, schema, st, input),
            VEC => Self::vector(cx, schema, st, input),
            TENSORS => tflite::advance(cx, &mut st.reads, st.vt == 1, &mut st.obj, &mut st.idx, input),
            _ => Flow::Fail(ErrorCode::Internal, "unknown state"),
        }
    }

    fn root(cx: &mut Cx, schema: &Schema, st: &mut St, input: &Input) -> Flow {
        let span = input.span;
        match st.phase {
            P_START => {
                let Some(w) = window_at(input, R_HDR, span.offset) else {
                    return Flow::Wait(vec![PReq::Bytes { id: R_HDR, ranges: vec![range(span.source, span.offset, 8.min(span.length))] }]);
                };
                if w.len() < 4 || span.length < 4 {
                    return truncated(cx, "the file ends inside the root offset");
                }
                if let (Ok(Some(id)), true) = (schema.file_ident(), w.len() >= 8) {
                    if !id.is_empty() && id.as_bytes() != &w[4..8] {
                        cx.error(NodeTarget::SelfNode, ErrorCode::Malformed, "the file identifier does not match the schema");
                        return Flow::Fail(ErrorCode::Malformed, "the file identifier does not match the schema");
                    }
                }
                let off = u32_at(w, 0).unwrap_or(0) as u64;
                if off < 4 || off.checked_add(4).is_none_or(|e| e > span.length) {
                    if off >= 4 && cx.final_end.is_none_or(|e| span.offset + off + 4 > e) {
                        return truncated(cx, "the file ends before the root table");
                    }
                    cx.error(NodeTarget::SelfNode, ErrorCode::Malformed, "the root offset points outside the file");
                    return Flow::Fail(ErrorCode::Malformed, "the root offset points outside the file");
                }
                st.pos = span.offset + off;
                st.phase = P_ROOT_TABLE;
                Flow::Again
            }
            P_ROOT_TABLE => {
                let Some(w) = window_at(input, R_ROOT, st.pos) else {
                    return Flow::Wait(vec![PReq::Bytes { id: R_ROOT, ranges: vec![range(span.source, st.pos, 4)] }]);
                };
                let Some(so) = i32_at(w, 0) else { return truncated(cx, "the file ends inside the root table") };
                let Some(root) = schema.root_table().ok().flatten() else {
                    cx.error(NodeTarget::SelfNode, ErrorCode::Unsupported, "the schema has no root table");
                    return Flow::Fail(ErrorCode::Unsupported, "the schema has no root table");
                };
                let Some(vt) = (st.pos as i64).checked_sub(so as i64).filter(|v| *v >= 0) else {
                    cx.error(NodeTarget::SelfNode, ErrorCode::Malformed, "the root vtable lies outside the file");
                    return Flow::Fail(ErrorCode::Malformed, "the root vtable lies outside the file");
                };
                let idx = schema.object_by_name(root.name().unwrap_or("")).ok().flatten().map(|(i, _)| i as u64).unwrap_or(0);
                let init = table_init(cx, idx, st.pos, vt as u64, 0);
                let circle = root.name() == Ok(tflite::CIRCLE);
                let tensors = (circle || root.name() == Ok(tflite::MODEL)).then(|| self::init(cx, TENSORS, 0, 0, circle as u64, 0, 0));
                let local = cx.ops.len() as u64;
                let sp = cx.span(st.pos, 4);
                let mut thunk = |local, init, span, kind| {
                    cx.ops.push(POp::Thunk { local, parent: NodeTarget::SelfNode, parser: "flatbuffers".into(), fixed: PFixed::Inherit, init, span, required: false, kind: Some(kind) })
                };
                thunk(local, init, sp, "object");
                if let Some(tensors) = tensors {
                    thunk(local + 1, tensors, sp, "array");
                }
                Flow::Done(span.length)
            }
            _ => Flow::Fail(ErrorCode::Internal, "unknown state"),
        }
    }

    fn table(cx: &mut Cx, schema: &Schema, st: &mut St, input: &Input) -> Flow {
        let src = cx.src;
        if st.depth > MAX_DEPTH {
            cx.error(NodeTarget::SelfNode, ErrorCode::Malformed, "tables are nested too deeply");
            return Flow::Fail(ErrorCode::Malformed, "tables are nested too deeply");
        }
        let Ok(obj) = schema.object(st.obj as usize) else { return Flow::Fail(ErrorCode::Internal, "the schema has no such object") };
        match st.phase {
            P_START => {
                let Some(w) = window_at(input, R_VT_HEAD, st.vt) else {
                    return Flow::Wait(vec![PReq::Bytes { id: R_VT_HEAD, ranges: vec![range(src, st.vt, 4)] }]);
                };
                let (Some(vt_len), Some(t_len)) = (u16_at(w, 0), u16_at(w, 2)) else { return truncated(cx, "the file ends inside a vtable") };
                if vt_len < 4 || t_len < 4 || vt_len % 2 != 0 {
                    cx.error(NodeTarget::SelfNode, ErrorCode::Malformed, "the vtable is malformed");
                    return Flow::Fail(ErrorCode::Malformed, "the vtable is malformed");
                }
                st.idx = vt_len as u64;
                st.count = t_len as u64;
                st.phase = P_VTABLE;
                Flow::Again
            }
            P_VTABLE => {
                let (vt_len, t_len) = (st.idx, st.count);
                let (Some(v), Some(t)) = (window_at(input, R_VT, st.vt), window_at(input, R_TABLE, st.pos)) else {
                    return Flow::Wait(vec![PReq::Bytes { id: R_VT, ranges: vec![range(src, st.vt, vt_len)] }, PReq::Bytes { id: R_TABLE, ranges: vec![range(src, st.pos, t_len)] }]);
                };
                if (v.len() as u64) < vt_len || (t.len() as u64) < t_len {
                    return truncated(cx, "the file ends inside a table");
                }
                st.vtb = v.to_vec();
                st.tbl = t.to_vec();
                st.phase = P_EMIT;
                Flow::Again
            }
            P_EMIT => {
                let planned = match plan_fields(schema, &obj, st.pos, &st.tbl, &st.vtb) {
                    Ok(p) => p,
                    Err(m) => return Flow::Fail(ErrorCode::Internal, m),
                };
                // The heads to read: the length word and the first bytes of a string or vector, the
                // offset word of a table.
                let mut ranges = Vec::new();
                for p in &planned {
                    match p.kind {
                        FKind::Str { target } => ranges.push(range(src, target, STRING_WINDOW + 4)),
                        FKind::VecScalar { target, head, .. } => ranges.push(range(src, target, VECTOR_WINDOW + head)),
                        FKind::VecThunk { target, .. } => ranges.push(range(src, target, 4)),
                        FKind::Table { target, .. } => ranges.push(range(src, target, 4)),
                        _ => {}
                    }
                }
                if !ranges.is_empty() && windows(input, R_HEAD).count() == 0 {
                    return Flow::Wait(vec![PReq::Bytes { id: R_HEAD, ranges }]);
                }
                let tbl = st.tbl.clone();
                for p in &planned {
                    let m = cx.member(NodeTarget::SelfNode, p.name);
                    let mt = NodeTarget::Local(m);
                    match p.kind {
                        FKind::Bad(msg) => cx.error(mt, ErrorCode::Malformed, msg),
                        FKind::Scalar { bt, rel } => {
                            if let Some((kind, v)) = scalar(bt, &tbl[rel..]) {
                                cx.add(mt, kind, None, v);
                            }
                        }
                        FKind::Struct { obj: oi, rel } => {
                            if let Ok(so) = schema.object(oi) {
                                let size = so.bytesize().unwrap_or(0).max(0) as usize;
                                cx.emit_struct(mt, schema, &so, &tbl[rel..rel + size], 0);
                            }
                        }
                        FKind::Str { target } => {
                            let head = window_at(input, R_HEAD, target).unwrap_or(&[]);
                            cx.emit_string(mt, target, head, mt);
                        }
                        FKind::VecScalar { elem, target, head: size_of_length } => {
                            let head = window_at(input, R_HEAD, target).unwrap_or(&[]);
                            let Some(n) = (if size_of_length == 8 { u64_at(head, 0) } else { u32_at(head, 0).map(u64::from) }) else {
                                cx.error(mt, ErrorCode::Truncated, "the file ends inside a vector");
                                continue;
                            };
                            let size = elem.scalar_size().unwrap_or(1) as u64;
                            let bytes = n.saturating_mul(size);
                            if !cx.inside(target + size_of_length, bytes) {
                                cx.error(mt, ErrorCode::Truncated, "the file ends inside a vector");
                                continue;
                            }
                            let have = head.len() as u64 - size_of_length;
                            let sp = cx.span(target + size_of_length, bytes);
                            if matches!(elem, BaseType::UByte | BaseType::Byte) {
                                // Byte vectors (weights, embedded buffers) are spans: the value is the span itself.
                                cx.add(mt, "bytes", Some(sp), PV::Span(sp));
                            } else {
                                let value = if bytes <= have && bytes <= VECTOR_WINDOW {
                                    let items = (0..n as usize).filter_map(|k| scalar(elem, &head[size_of_length as usize + k * size as usize..]).map(|x| x.1)).collect();
                                    PV::List(items)
                                } else {
                                    PV::Null
                                };
                                cx.add(mt, "vector", Some(sp), value);
                            }
                        }
                        FKind::VecThunk { elem, obj: oi, target, types } => {
                            if window_at(input, R_HEAD, target).is_none_or(|h| h.len() < 4) {
                                cx.error(mt, ErrorCode::Truncated, "the file ends inside a vector");
                                continue;
                            }
                            let local = cx.ops.len() as u64;
                            let init = self::init(cx, VEC, (oi + 1).max(0) as u64, target, types, base_code(elem), st.depth + 1);
                            let sp = cx.span(target, 4);
                            cx.ops.push(POp::Thunk { local, parent: mt, parser: "flatbuffers".into(), fixed: PFixed::Inherit, init, span: sp, required: false, kind: Some("array") });
                        }
                        FKind::Table { obj: oi, target } => {
                            let Some(so) = window_at(input, R_HEAD, target).and_then(|h| i32_at(h, 0)) else {
                                cx.error(mt, ErrorCode::Truncated, "the file ends inside a table");
                                continue;
                            };
                            let Some(vt) = (target as i64).checked_sub(so as i64).filter(|v| *v >= 0) else {
                                cx.error(mt, ErrorCode::Malformed, "a vtable lies outside the file");
                                continue;
                            };
                            let local = cx.ops.len() as u64;
                            let init = table_init(cx, oi as u64, target, vt as u64, st.depth + 1);
                            let sp = cx.span(target, 4);
                            cx.ops.push(POp::Thunk { local, parent: mt, parser: "flatbuffers".into(), fixed: PFixed::Inherit, init, span: sp, required: false, kind: Some("object") });
                        }
                    }
                }
                // Data after the flatbuffer: a field with its offset from the start of the file, and one with its size.
                let outside = match obj.name() {
                    Ok("tflite.Buffer" | "circle.Buffer") => Some(("offset", "size")),
                    Ok("tflite.Operator" | "circle.Operator") => Some(("large_custom_options_offset", "large_custom_options_size")),
                    _ => None,
                };
                if let Some((offset, size)) = outside {
                    let number = |name: &str| {
                        let p = planned.iter().find(|p| p.name == name)?;
                        let FKind::Scalar { rel, .. } = p.kind else { return None };
                        tbl.get(rel..rel + 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes)
                    };
                    // The format's own rule: 0 and 1 say that there is none.
                    if let Some(offset) = number(offset).filter(|o| *o > 1) {
                        let (at, size) = (cx.base.saturating_add(offset), number(size).unwrap_or(0));
                        if cx.inside(at, size) {
                            let sp = cx.span(at, size);
                            cx.add(NodeTarget::SelfNode, "data", Some(sp), PV::Null);
                        } else {
                            cx.error(NodeTarget::SelfNode, ErrorCode::Truncated, "the file ends before the data of this table");
                        }
                    }
                }
                if obj.name() == Ok(tflite::MODEL) {
                    st.phase = P_T0;
                    return Flow::Again;
                }
                Flow::Done(input.span.length)
            }
            P_T0 | P_T1 | P_T2 => Self::tflite_metadata(cx, st, input),
            _ => Flow::Fail(ErrorCode::Internal, "unknown state"),
        }
    }

    /// A TFLite model names embedded buffers in `metadata` (`{name, buffer}`); the one called
    /// `TFLITE_METADATA` holds a second flatbuffer (identifier `M001`), parsed with the metadata schema as
    /// its own fixed state and attached under the buffer's node. The model's own tree is read with `deref`.
    fn tflite_metadata(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        let me = input.node;
        let key = |cx: &mut Cx, s: &str| PStep::Key(cx.pool.add_slice(s.as_bytes()));
        let reply = |id: u64| input.replies.iter().find(|r| r.id == id).map(|r| &r.result);
        match st.phase {
            P_T0 => {
                let Some(r) = reply(100) else {
                    let path = vec![key(cx, "metadata")];
                    return Flow::Wait(vec![PReq::Deref { id: 100, node: me, path, op: DerefOp::Len, load: true }]);
                };
                match r {
                    ReplyResult::Deref(DerefResult::Len { len, .. }) if *len > 0 => {
                        st.count = (*len).min(32);
                        st.phase = P_T1;
                        Flow::Again
                    }
                    _ => Flow::Done(input.span.length),
                }
            }
            P_T1 => {
                if reply(200).is_none() {
                    let mut reqs = Vec::new();
                    for i in 0..st.count {
                        let (a, b) = (key(cx, "metadata"), key(cx, "name"));
                        reqs.push(PReq::Deref { id: 200 + 2 * i, node: me, path: vec![a, PStep::Index(i), b], op: DerefOp::Value, load: true });
                        let (a, b) = (key(cx, "metadata"), key(cx, "buffer"));
                        reqs.push(PReq::Deref { id: 201 + 2 * i, node: me, path: vec![a, PStep::Index(i), b], op: DerefOp::Value, load: true });
                    }
                    return Flow::Wait(reqs);
                }
                for i in 0..st.count {
                    let name = reply(200 + 2 * i);
                    let buffer = reply(201 + 2 * i);
                    if let (Some(ReplyResult::Deref(DerefResult::Item(DerefItem::Scalar(Value::Text("TFLITE_METADATA"))))), Some(ReplyResult::Deref(DerefResult::Item(DerefItem::Scalar(Value::Int(b)))))) = (name, buffer) {
                        if *b >= 0 {
                            st.idx = *b as u64;
                            st.phase = P_T2;
                            return Flow::Again;
                        }
                    }
                }
                Flow::Done(input.span.length)
            }
            _ => {
                if reply(300).is_none() {
                    let (a, b) = (key(cx, "buffers"), key(cx, "buffers"));
                    let d = key(cx, "data");
                    return Flow::Wait(vec![
                        PReq::Deref { id: 300, node: me, path: vec![a, PStep::Index(st.idx)], op: DerefOp::Value, load: true },
                        PReq::Deref { id: 301, node: me, path: vec![b, PStep::Index(st.idx), d], op: DerefOp::Value, load: true },
                    ]);
                }
                let node = match reply(300) {
                    Some(ReplyResult::Deref(DerefResult::Item(DerefItem::Object { node, .. }))) => Some(*node),
                    _ => None,
                };
                let span = match reply(301) {
                    Some(ReplyResult::Deref(DerefResult::Item(DerefItem::Scalar(Value::Span { source, offset, length })))) => Some(Span { source: *source, offset: *offset, length: *length }),
                    _ => None,
                };
                if let (Some(node), Some(span)) = (node, span) {
                    let fixed = cx.pool.bytes(TFLITE_METADATA_BFBS);
                    let init = PV::Null;
                    let local = cx.ops.len() as u64;
                    cx.ops.push(POp::Thunk { local, parent: NodeTarget::Node(node), parser: "flatbuffers".into(), fixed: PFixed::Value(fixed), init, span, required: false, kind: None });
                }
                Flow::Done(input.span.length)
            }
        }
    }

    fn vector(cx: &mut Cx, schema: &Schema, st: &mut St, input: &Input) -> Flow {
        let src = cx.src;
        let elem = base_from_code(st.elem);
        let elem_obj = if st.obj > 0 && elem == BaseType::Obj { schema.object(st.obj as usize - 1).ok() } else { None };
        let is_struct = elem == BaseType::Obj && elem_obj.as_ref().is_some_and(|o| o.is_struct().unwrap_or(false));
        let size: u64 = if is_struct { elem_obj.as_ref().map(|o| o.bytesize().unwrap_or(0).max(0) as u64).unwrap_or(0) } else { 4 };
        if size == 0 {
            return Flow::Fail(ErrorCode::Malformed, "a vector of empty structs");
        }
        let first = st.pos + 4;
        match st.phase {
            P_START => {
                let Some(w) = window_at(input, R_HDR, st.pos) else {
                    return Flow::Wait(vec![PReq::Bytes { id: R_HDR, ranges: vec![range(src, st.pos, 4)] }]);
                };
                let Some(n) = u32_at(w, 0).map(u64::from) else { return truncated(cx, "the file ends inside a vector") };
                if !cx.inside(first, n.saturating_mul(size)) {
                    return truncated(cx, "the file ends inside a vector");
                }
                st.count = n;
                st.phase = P_PAGE;
                Flow::Again
            }
            P_PAGE => {
                if st.idx >= st.count {
                    return Flow::Done(input.span.length);
                }
                let page = (st.count - st.idx).min(PAGE);
                let at = first + st.idx * size;
                let Some(w) = window_at(input, R_PAGE, at) else {
                    return Flow::Wait(vec![PReq::Bytes { id: R_PAGE, ranges: vec![range(src, at, page * size)] }]);
                };
                if (w.len() as u64) < page * size {
                    return truncated(cx, "the file ends inside a vector");
                }
                if is_struct {
                    if let Some(o) = &elem_obj {
                        for k in 0..page as usize {
                            let s = k * size as usize;
                            cx.emit_struct(NodeTarget::SelfNode, schema, o, &w[s..s + size as usize], 0);
                        }
                    }
                    st.idx += page;
                    return Flow::Again;
                }
                st.tbl = w.to_vec();
                st.phase = P_HEADS;
                Flow::Again
            }
            P_HEADS => {
                let page = (st.count - st.idx).min(PAGE);
                let at = first + st.idx * size;
                let mut targets = Vec::new();
                for k in 0..page {
                    let word = at + k * 4;
                    let Some(o) = u32_at(&st.tbl, (k * 4) as usize) else { return Flow::Fail(ErrorCode::Internal, "a page was lost") };
                    targets.push(word + o as u64);
                }
                let want = if elem == BaseType::String { STRING_WINDOW + 4 } else { 4 };
                if windows(input, R_HEAD).count() == 0 {
                    let ranges = targets.iter().map(|t| range(src, *t, want)).collect();
                    let mut requests = vec![PReq::Bytes { id: R_HEAD, ranges }];
                    if elem == BaseType::Union {
                        requests.push(PReq::Bytes { id: R_TYPES, ranges: vec![range(src, st.vt + 4 + st.idx, page)] });
                    }
                    return Flow::Wait(requests);
                }
                let types = window_at(input, R_TYPES, st.vt + 4 + st.idx).unwrap_or(&[]);
                for (k, t) in targets.into_iter().enumerate() {
                    let head = window_at(input, R_HEAD, t).unwrap_or(&[]);
                    // An item that cannot be read has a node all the same: the place of an item is its name.
                    if elem == BaseType::String {
                        let before = cx.ops.len();
                        cx.emit_string(NodeTarget::SelfNode, t, head, NodeTarget::SelfNode);
                        if let Some(POp::Error { code, message, .. }) = cx.ops.get(before) {
                            let (code, message) = (*code, *message);
                            cx.ops.truncate(before);
                            let node = cx.add(NodeTarget::SelfNode, "string", None, PV::Null);
                            cx.error(NodeTarget::Local(node), code, message);
                        }
                    } else {
                        let sp = cx.span(t, 4);
                        let mut wrong = |code, message| {
                            let there = cx.inside(sp.offset, sp.length).then_some(sp);
                            let node = cx.add(NodeTarget::SelfNode, "object", there, PV::Null);
                            cx.error(NodeTarget::Local(node), code, message);
                        };
                        let mut object = st.obj.checked_sub(1);
                        if let (BaseType::Union, Some(en)) = (elem, object) {
                            let Some(kind) = types.get(k).copied() else {
                                wrong(ErrorCode::Truncated, "the file ends inside the types of the unions");
                                continue;
                            };
                            if kind == 0 {
                                cx.add(NodeTarget::SelfNode, "object", None, PV::Null);
                                continue;
                            }
                            object = union_table(schema, en as usize, kind);
                            if object.is_none() {
                                wrong(ErrorCode::Malformed, "the union member is not a table");
                                continue;
                            }
                        }
                        let (Some(so), Some(oi)) = (i32_at(head, 0), object) else {
                            wrong(ErrorCode::Truncated, "the file ends inside a table");
                            continue;
                        };
                        let Some(vt) = (t as i64).checked_sub(so as i64).filter(|v| *v >= 0) else {
                            wrong(ErrorCode::Malformed, "a vtable lies outside the file");
                            continue;
                        };
                        let local = cx.ops.len() as u64;
                        let init = table_init(cx, oi, t, vt as u64, st.depth + 1);
                        cx.ops.push(POp::Thunk { local, parent: NodeTarget::SelfNode, parser: "flatbuffers".into(), fixed: PFixed::Inherit, init, span: sp, required: false, kind: Some("object") });
                    }
                }
                st.idx += page;
                st.tbl.clear();
                st.phase = P_PAGE;
                Flow::Again
            }
            _ => Flow::Fail(ErrorCode::Internal, "unknown state"),
        }
    }
}

/// The object that this member of a union is, if it is a table.
fn union_table(schema: &Schema, en: usize, kind: u8) -> Option<u64> {
    let en = schema.enum_(en).ok()?;
    let member = en.values().map_while(Result::ok).find(|v| v.value().ok() == Some(kind.into()))?;
    let ty = member.union_type().ok()??;
    let object = u64::try_from(ty.index).ok().filter(|_| ty.base_type == BaseType::Obj)?;
    schema.object(object as usize).ok().filter(|o| !o.is_struct().unwrap_or(true)).map(|_| object)
}

fn base_code(b: BaseType) -> u64 {
    match b {
        BaseType::String => 13,
        BaseType::Union => 17,
        _ => 15,
    }
}

fn base_from_code(c: u64) -> BaseType {
    match c {
        13 => BaseType::String,
        17 => BaseType::Union,
        _ => BaseType::Obj,
    }
}

impl Plugin for Flatbuffers {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "flatbuffers",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            // The plugin is chosen by a schema bundle profile (tflite, ...): it has no format of its own.
            identification: Identification {
                extensions: vec![],
                magic: vec![],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                // The weights of a TFLite tensor, in a file beside the model.
                claims: vec![Claim { anchor: "*.tflite", members: vec![("location", "*")], required: vec![], parts: None, tree: None, by_name: false, by_id: None }],
                container: Some(Container { enumerates: true, random_access: true }),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+flatbuffers"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Flatbuffers::default()
    }

    /// The schema's file identifier, and a root table and vtable inside the file.
    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        let span = input.span;
        let end = span.offset + span.length;
        let Some(schema) = self.schema() else { return Probe::Unknown };
        // Offsets past the end mean a cut file, if it is one.
        let read = |id, offset: u64, length: u64| match offset.checked_add(length) {
            Some(e) if offset >= span.offset && e <= end => Probe::Read(vec![(id, range(span.source, offset, length))]),
            _ => Probe::Unknown,
        };
        let Some(w) = input.windows.first() else { return read(R_HDR, span.offset, 8) };
        match w.request {
            // Two versions have the same identifier, and numbers that differ.
            R_TOSA => {
                let old = !matches!(schema.object_by_name("tosa.ArgMaxAttribute"), Ok(Some(_)));
                match tosa_major(w.data) {
                    Some(major) => Probe::Is((major == 0) == old),
                    None if old => Probe::Is(false),
                    None => Probe::Unknown,
                }
            }
            R_HDR => match (u32_at(w.data, 0), schema.file_ident()) {
                (Some(_), Ok(Some(ident))) if w.data.get(4..8) != Some(ident.as_bytes()) => Probe::Is(false),
                (Some(_), Ok(Some("TOSA"))) => read(R_TOSA, span.offset, TOSA_HEAD.min(span.length)),
                (Some(root), _) if root >= 4 => read(R_TABLE, span.offset + root as u64, 4),
                _ => Probe::Is(false),
            },
            R_TABLE => {
                let vt = i32_at(w.data, 0).and_then(|back| w.range.offset.checked_add_signed(-(back as i64)));
                vt.map_or(Probe::Is(false), |vt| read(R_VT, vt, 4))
            }
            _ => {
                let (Some(size), Some(table)) = (u16_at(w.data, 0), u16_at(w.data, 2)) else { return Probe::Unknown };
                Probe::Is(size >= 4 && size % 2 == 0 && table >= 4 && w.range.offset + size as u64 <= end)
            }
        }
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        match value {
            Value::Bytes(b) if Schema::parse(b).is_ok() => {
                self.bfbs = b.to_vec();
                Ok(())
            }
            _ => Err(StepError { code: ErrorCode::Unsupported, message: "the fixed state must be a .bfbs reflection schema" }),
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        match self.schema() {
            // The mark is the identifier, or it is the shape, which is at the start.
            Some(schema) => {
                let named = schema.file_ident().ok().flatten().is_some_and(|i| !i.is_empty());
                judge::judge(&schema, offset - if named { 4 } else { 0 }, input)
            }
            None => pparse_sdk::look::undecided("no-schema"),
        }
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        let bfbs = &self.bfbs;
        self.live.step(input, |live, st| {
            let Ok(schema) = Schema::parse(bfbs) else { return Flow::Fail(ErrorCode::Internal, "the fixed state is not a schema") };
            let final_end = input.ends.iter().find(|e| e.source == input.span.source).and_then(|e| match e.end {
                EndState::Final(n) => Some(n),
                _ => None,
            });
            let mut cx = Cx { pool: &mut *live.pool, ops: Vec::new(), src: input.span.source, base: st.base, final_end };
            let flow = Self::advance(&mut cx, &schema, st, input);
            live.ops = cx.ops;
            flow
        })
    }
}

export_plugin!(pparse_plugin_v1_flatbuffers, Flatbuffers);
