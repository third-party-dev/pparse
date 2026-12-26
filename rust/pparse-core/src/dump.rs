//! The deterministic binary dump and its import (spec/store-dump.md, cddl/store.cddl).
//!
//! A dump is a CBOR sequence of independently encoded records: one header, the tables in the
//! order source, node, fixed, thunk, overlay, error, request (each sorted by its key), one end.
//! Values are written inline, so the arena layout, interning and allocation order never show.

use crate::store::*;
use crate::{Error, Result};
use alloc::vec::Vec;
use pparse_cbor::{Decoder, Limits, Value, encode_value};
use pparse_digest::{Uuid, sha256};

fn t(s: &str) -> Value<'_> {
    Value::Text(s)
}
fn u(n: u64) -> Value<'static> {
    Value::Int(n as i128)
}
fn span_v(e: Extent) -> Value<'static> {
    Value::Span { source: e.source, offset: e.offset, length: e.length }
}
fn ref_v(r: NodeRef) -> Value<'static> {
    Value::NodeRef { id: r.id, generation: r.generation }
}
fn list<'a>(items: Vec<Value<'a>>) -> Value<'a> {
    Value::List(items)
}
fn err_v(e: &StoredError) -> Value<'_> {
    list(alloc::vec![t(&e.code), t(&e.message)])
}
fn end_v(e: EndState) -> Value<'static> {
    match e {
        EndState::Unknown => list(alloc::vec![t("unknown")]),
        EndState::Pending(n) => list(alloc::vec![t("pending"), u(n)]),
        EndState::Final(n) => list(alloc::vec![t("final"), u(n)]),
    }
}

impl Store {
    /// The deterministic dump: the same store always gives the same bytes.
    pub fn dump(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.for_each_record(&mut |v| encode_value(&mut out, &v));
        out
    }

    /// The dump's records one at a time, in dump order (header, tables, end), as `["tag", row]` values. A
    /// record is built, handed over and dropped, so a writer (the XML projection) never holds the whole
    /// store's rows at once.
    pub fn for_each_record(&self, emit: &mut dyn FnMut(Value<'_>)) {
        let mut header = alloc::vec![t("header"), u(1)];
        let id = self.parse_id();
        header.extend(id.as_ref().map(|i| Value::Bytes(&i.0)));
        emit(list(header));
        let mut rec = |tag: &str, body: Option<Value>| {
            let mut items = alloc::vec![t(tag)];
            items.extend(body);
            emit(list(items));
        };
        for s in self.sources.values() {
            rec("source", Some(self.source_value(s)));
        }
        for id in self.alive_ids() {
            let Ok(r) = self.node_ref(id) else { continue };
            let Ok(n) = self.node(r) else { continue };
            let flag = |b| Value::Bool(b);
            let row = list(alloc::vec![
                u(r.id),
                u(r.generation),
                n.parent.map_or(Value::Null, ref_v),
                u(n.ordinal),
                t(n.kind),
                n.span.map_or(Value::Null, span_v),
                {
                    let (i, v, d) = self.parser_parts(self.node_parser(r.id));
                    parser_v(i, v, d)
                },
                n.state,
                n.value,
                flag(n.loaded),
                flag(n.truncated),
                flag(n.failed),
                flag(n.required),
            ]);
            rec("node", Some(row));
        }
        for (d, v) in self.fixed_states() {
            rec("fixed", Some(list(alloc::vec![Value::Bytes(d), v])));
        }
        for (&id, _) in self.thunks.iter() {
            let Ok(r) = self.node_ref(id) else { continue };
            let Ok(Some(th)) = self.thunk(r) else { continue };
            let (i, v, d) = self.parser_parts(self.thunks[&id].parser);
            let row = list(alloc::vec![ref_v(r), parser_v(i, v, d), th.init_state, span_v(th.span), Value::Bool(th.required)]);
            rec("thunk", Some(row));
        }
        for o in self.overlays.values() {
            let row = list(alloc::vec![
                t(o.kind.name()),
                ref_v(o.target),
                ref_v(o.by),
                self.values.get(o.detail),
                u(o.source),
                o.source_order.map_or(Value::Null, u),
                u(o.emission_order)
            ]);
            rec("overlay", Some(row));
        }
        for (&(id, ord), e) in self.errors.iter() {
            let Ok(r) = self.node_ref(id) else { continue };
            rec("error", Some(list(alloc::vec![ref_v(r), u(ord), err_v(e)])));
        }
        for (&(id, _), enc) in self.requests.iter() {
            let Ok(r) = self.node_ref(id) else { continue };
            let Ok(req) = pparse_cbor::decode_value(enc, &Limits::DEFAULT) else { continue };
            rec("request", Some(list(alloc::vec![ref_v(r), req])));
        }
        if let Some(Ok(v)) = self.stopped.as_deref().map(|e| pparse_cbor::decode_value(e, &Limits::DEFAULT)) {
            rec("stopped", Some(v));
        }
        rec("end", None);
    }

    fn source_value<'a>(&'a self, s: &'a SourceRow) -> Value<'a> {
        let verification = s.verification.as_ref().map_or(Value::Null, |v| {
            let samples = v
                .samples
                .iter()
                .map(|(o, l, d)| list(alloc::vec![list(alloc::vec![u(*o), u(*l)]), Value::Bytes(d)]))
                .collect();
            list(alloc::vec![u(v.size), t(v.algorithm.name()), list(samples)])
        });
        let derivation = s.derivation.as_ref().map_or(Value::Null, |d| {
            list(alloc::vec![
                t(&d.codec),
                self.values.get(d.params),
                list(d.inputs.iter().map(|e| span_v(*e)).collect())
            ])
        });
        let holes = s.holes.iter().map(|h| list(alloc::vec![u(h.offset), u(h.length), err_v(&h.error)])).collect();
        let checkpoints = s
            .checkpoints
            .iter()
            .map(|c| list(alloc::vec![u(c.input_offset), u(c.output_offset), Value::Bytes(&c.state)]))
            .collect();
        list(alloc::vec![
            u(s.id),
            u(s.generation),
            t(&s.unipath),
            t(s.kind.name()),
            end_v(s.end),
            verification,
            derivation,
            list(holes),
            list(checkpoints)
        ])
    }

    /// Rebuild a store from a dump. The dump must be in canonical order with unique keys, and
    /// every reference must resolve (spec/store-dump.md, "On import").
    pub fn import(buf: &[u8]) -> Result<Store> {
        let mut recs = Vec::new();
        let mut pos = 0;
        while pos < buf.len() {
            let mut d = Decoder::new(&buf[pos..], Limits::DEFAULT)?;
            recs.push(d.value()?);
            pos += d.position();
        }
        const TABLES: [&str; 10] = ["header", "source", "node", "fixed", "thunk", "overlay", "error", "request", "stopped", "end"];
        let mut tables: [Vec<&Value>; 10] = Default::default();
        let mut last_table = 0;
        for (i, r) in recs.iter().enumerate() {
            let items = items(r)?;
            let tag = text(items.first().ok_or(Error::Dump)?)?;
            let ti = TABLES.iter().position(|n| *n == tag).ok_or(Error::Dump)?;
            let len_ok = match ti {
                0 => matches!(items.len(), 2 | 3),
                9 => items.len() == 1,
                _ => items.len() == 2,
            };
            if !len_ok || ti < last_table || (i == 0) != (ti == 0) {
                return Err(Error::Dump);
            }
            last_table = ti;
            tables[ti].push(r);
        }
        if tables[0].len() != 1 || tables[8].len() > 1 || tables[9].len() != 1 || recs.len() < 2 {
            return Err(Error::Dump);
        }
        if recs.last().map(|r| items(r).ok().and_then(|i| i.first().and_then(|t| text(t).ok()))) != Some(Some("end")) {
            return Err(Error::Dump);
        }
        if uint(&items(tables[0][0])?[1])? != 1 {
            return Err(Error::Dump);
        }
        let body = |ti: usize| -> Result<Vec<&Value>> { tables[ti].iter().map(|r| Ok(&items(r)?[1])).collect() };

        let mut s = Store::new();
        if let Some(id) = items(tables[0][0])?.get(2) {
            s.set_parse_id(Some(Uuid(bytes(id)?.try_into().map_err(|_| Error::Dump)?)));
        }

        // sources
        let mut prev = None;
        for row in body(1)? {
            let f = fixed_list(row, 9)?;
            let id = uint(&f[0])?;
            strictly_after(&mut prev, id)?;
            let s_row = SourceRow {
                id,
                generation: uint(&f[1])?,
                unipath: text(&f[2])?.into(),
                kind: SourceKind::from_name(text(&f[3])?).ok_or(Error::Dump)?,
                end: end_of(&f[4])?,
                verification: match &f[5] {
                    Value::Null => None,
                    v => Some(verification_of(v)?),
                },
                derivation: match &f[6] {
                    Value::Null => None,
                    v => {
                        let d = fixed_list(v, 3)?;
                        let inputs = items(&d[2])?.iter().map(extent).collect::<Result<Vec<_>>>()?;
                        Some(Derivation { codec: text(&d[0])?.into(), params: s.values.intern(&d[1])?, inputs })
                    }
                },
                holes: items(&f[7])?
                    .iter()
                    .map(|h| {
                        let h = fixed_list(h, 3)?;
                        Ok(Hole { offset: uint(&h[0])?, length: uint(&h[1])?, error: stored_error(&h[2])? })
                    })
                    .collect::<Result<_>>()?,
                checkpoints: items(&f[8])?
                    .iter()
                    .map(|c| {
                        let c = fixed_list(c, 3)?;
                        Ok(Checkpoint { input_offset: uint(&c[0])?, output_offset: uint(&c[1])?, state: bytes(&c[2])?.into() })
                    })
                    .collect::<Result<_>>()?,
            };
            s.sources.insert(id, s_row);
        }

        // fixed (before nodes: parser identities need their digests)
        let mut prev: Option<[u8; 32]> = None;
        for row in body(3)? {
            let f = fixed_list(row, 2)?;
            let d: [u8; 32] = bytes(&f[0])?.try_into().map_err(|_| Error::Dump)?;
            if prev.is_some_and(|p| p >= d) || sha256_of(&f[1]) != d {
                return Err(Error::Dump);
            }
            prev = Some(d);
            if d != null_digest() {
                let id = s.values.intern(&f[1])?;
                s.fixed.insert(d, id);
            }
        }

        // nodes
        let rows = body(2)?;
        let mut max = 0;
        let mut prev = None;
        for row in &rows {
            let id = uint(&fixed_list(row, 13)?[0])?;
            strictly_after(&mut prev, id)?;
            max = id;
        }
        s.alloc_dead_nodes(usize::try_from(max).map_err(|_| Error::Dump)?)?;
        let mut parents = Vec::new();
        for row in &rows {
            let f = fixed_list(row, 13)?;
            let id = uint(&f[0])?;
            let parent = match &f[2] {
                Value::Null => 0,
                v => {
                    let r = noderef(v)?;
                    parents.push((id, r));
                    r.id
                }
            };
            let flag = |v: &Value, bit: u8| -> Result<u8> { Ok(if boolean(v)? { bit } else { 0 }) };
            let flags = flag(&f[9], FLAG_LOADED)?
                | flag(&f[10], FLAG_TRUNCATED)?
                | flag(&f[11], FLAG_FAILED)?
                | flag(&f[12], FLAG_REQUIRED)?;
            let span = match &f[5] {
                Value::Null => None,
                v => Some(extent(v)?),
            };
            s.fill_node(
                id,
                uint(&f[1])?,
                parent,
                uint(&f[3])?,
                text(&f[4])?,
                span,
                &parser_of(&f[6])?,
                &f[7],
                &f[8],
                flags,
            )
            .map_err(|e| if e == Error::NoSuchFixed { Error::Dump } else { e })?;
        }
        for (_, p) in parents {
            if s.node_ref(p.id).map(|r| r.generation) != Ok(p.generation) {
                return Err(Error::Dump);
            }
        }
        s.link_children();
        let check = |s: &Store, v: &Value| -> Result<NodeRef> {
            let r = noderef(v)?;
            s.is_current(r).then_some(r).ok_or(Error::Dump)
        };

        // thunks
        let mut prev = None;
        for row in body(4)? {
            let f = fixed_list(row, 5)?;
            let r = check(&s, &f[0])?;
            strictly_after(&mut prev, r.id)?;
            let parser = s.parser_for_thunk(&parser_of(&f[1])?).map_err(|_| Error::Dump)?;
            let init = s.values.intern(&f[2])?;
            s.thunks.insert(r.id, Thunk { parser, init, span: extent(&f[3])?, required: boolean(&f[4])? });
        }

        // overlays
        let mut prev: Option<(u64, u64)> = None;
        for row in body(5)? {
            let f = fixed_list(row, 7)?;
            let (source, emission_order) = (uint(&f[4])?, uint(&f[6])?);
            if prev.is_some_and(|p| p >= (source, emission_order)) || !s.sources.contains_key(&source) {
                return Err(Error::Dump);
            }
            prev = Some((source, emission_order));
            let o = OverlayRow {
                kind: OverlayKind::from_name(text(&f[0])?).ok_or(Error::Dump)?,
                target: check(&s, &f[1])?,
                by: check(&s, &f[2])?,
                detail: s.values.intern(&f[3])?,
                source,
                source_order: match &f[5] {
                    Value::Null => None,
                    v => Some(uint(v)?),
                },
                emission_order,
            };
            s.overlays.insert((source, emission_order), o);
        }

        // errors
        let mut prev: Option<(u64, u64)> = None;
        for row in body(6)? {
            let f = fixed_list(row, 3)?;
            let r = check(&s, &f[0])?;
            let key = (r.id, uint(&f[1])?);
            if prev.is_some_and(|p| p >= key) {
                return Err(Error::Dump);
            }
            prev = Some(key);
            s.errors.insert(key, stored_error(&f[2])?);
        }

        // requests
        let mut prev: Option<(u64, u64)> = None;
        for row in body(7)? {
            let f = fixed_list(row, 2)?;
            let r = check(&s, &f[0])?;
            let key = (r.id, request_id(&f[1])?);
            if prev.is_some_and(|p| p >= key) {
                return Err(Error::Dump);
            }
            prev = Some(key);
            let mut enc = Vec::new();
            encode_value(&mut enc, &f[1]);
            s.requests.insert(key, enc);
        }
        for row in body(8)? {
            let mut enc = Vec::new();
            encode_value(&mut enc, row);
            s.stopped = Some(enc);
        }
        Ok(s)
    }
}

fn parser_v<'a>(id: &'a str, version: &'a str, fixed: &'a [u8]) -> Value<'a> {
    list(alloc::vec![t(id), t(version), Value::Bytes(fixed)])
}

fn strictly_after(prev: &mut Option<u64>, id: u64) -> Result<()> {
    if id == 0 || prev.is_some_and(|p| p >= id) {
        return Err(Error::Dump);
    }
    *prev = Some(id);
    Ok(())
}

fn sha256_of(v: &Value) -> [u8; 32] {
    let mut enc = Vec::new();
    encode_value(&mut enc, v);
    sha256(&enc)
}

fn items<'v, 'a>(v: &'v Value<'a>) -> Result<&'v [Value<'a>]> {
    match v {
        Value::List(l) => Ok(l),
        _ => Err(Error::Dump),
    }
}
fn fixed_list<'v, 'a>(v: &'v Value<'a>, n: usize) -> Result<&'v [Value<'a>]> {
    let l = items(v)?;
    if l.len() == n { Ok(l) } else { Err(Error::Dump) }
}
fn uint(v: &Value) -> Result<u64> {
    match v {
        Value::Int(i) if (0..=u64::MAX as i128).contains(i) => Ok(*i as u64),
        _ => Err(Error::Dump),
    }
}
fn text<'a>(v: &Value<'a>) -> Result<&'a str> {
    match v {
        Value::Text(s) => Ok(s),
        _ => Err(Error::Dump),
    }
}
fn bytes<'a>(v: &Value<'a>) -> Result<&'a [u8]> {
    match v {
        Value::Bytes(b) => Ok(b),
        _ => Err(Error::Dump),
    }
}
fn boolean(v: &Value) -> Result<bool> {
    match v {
        Value::Bool(b) => Ok(*b),
        _ => Err(Error::Dump),
    }
}
fn noderef(v: &Value) -> Result<NodeRef> {
    match v {
        Value::NodeRef { id, generation } => Ok(NodeRef { id: *id, generation: *generation }),
        _ => Err(Error::Dump),
    }
}
fn extent(v: &Value) -> Result<Extent> {
    match v {
        Value::Span { source, offset, length } => Ok(Extent { source: *source, offset: *offset, length: *length }),
        _ => Err(Error::Dump),
    }
}
fn end_of(v: &Value) -> Result<EndState> {
    let l = items(v)?;
    match (l.first().map(text), l.len()) {
        (Some(Ok("unknown")), 1) => Ok(EndState::Unknown),
        (Some(Ok("pending")), 2) => Ok(EndState::Pending(uint(&l[1])?)),
        (Some(Ok("final")), 2) => Ok(EndState::Final(uint(&l[1])?)),
        _ => Err(Error::Dump),
    }
}
fn stored_error(v: &Value) -> Result<StoredError> {
    let f = fixed_list(v, 2)?;
    Ok(StoredError { code: text(&f[0])?.into(), message: text(&f[1])?.into() })
}
fn verification_of(v: &Value) -> Result<Verification> {
    let f = fixed_list(v, 3)?;
    let samples = items(&f[2])?
        .iter()
        .map(|s| {
            let s = fixed_list(s, 2)?;
            let r = fixed_list(&s[0], 2)?;
            Ok((uint(&r[0])?, uint(&r[1])?, bytes(&s[1])?.into()))
        })
        .collect::<Result<_>>()?;
    Ok(Verification { size: uint(&f[0])?, algorithm: Algorithm::from_name(text(&f[1])?).ok_or(Error::Dump)?, samples })
}
fn parser_of<'a>(v: &Value<'a>) -> Result<ParserIdentity<'a>> {
    let f = fixed_list(v, 3)?;
    Ok(ParserIdentity { id: text(&f[0])?, version: text(&f[1])?, fixed: bytes(&f[2])?.try_into().map_err(|_| Error::Dump)? })
}
