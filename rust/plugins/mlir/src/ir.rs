//! The IR: operations with their regions, these with blocks, and blocks with operations. It is read front to back, some operations per step.

use crate::entries::{Attr, Show};
use crate::tables::{IR, R, Tables, header};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::live::Cx;
use pparse_sdk::msg::{NodeTarget, Span};
use pparse_sdk::pool::*;

const MOST_DEPTH: usize = 48;
/// The attributes that operations have as properties, by name: from version 5 on they are there without names. `?`: it can be missing.
const PROPERTIES: &str = include_str!("properties.txt");
/// Properties of other operations, if they are not longer, are in the value as bytes.
const SHOWN: usize = 256;
const BAD: &str = "the IR is damaged";

const ATTRS: u8 = 1;
const RESULTS: u8 = 2;
const OPERANDS: u8 = 4;
const SUCCESSORS: u8 = 8;
const REGIONS: u8 = 16;
const USE_LISTS: u8 = 32;
const HAS_PROPERTIES: u8 = 64;

/// An operation whose regions are being read. The first is the module itself, a block that has no region.
#[derive(Clone, Copy, Default)]
struct Frame {
    /// Which child of the block around it the operation is.
    ordinal: u64,
    regions: u64,
    region: u64,
    /// Blocks and operations that are still to come, and the numbers of the next.
    blocks: u64,
    block: u64,
    ops: u64,
    op: u64,
    /// A region is open, and has these values.
    open: u64,
    defined: u64,
    isolated: u64,
    /// Where its section ends, or 0.
    end: u64,
}

impl Frame {
    const SIZE: usize = 11;

    fn list(&self) -> [u64; Frame::SIZE] {
        [self.ordinal, self.regions, self.region, self.blocks, self.block, self.ops, self.op, self.open, self.defined, self.isolated, self.end]
    }

    fn of(n: &[u64]) -> Option<Frame> {
        let [ordinal, regions, region, blocks, block, ops, op, open, defined, isolated, end] = *n else { return None };
        Some(Frame { ordinal, regions, region, blocks, block, ops, op, open, defined, isolated, end })
    }
}

/// The values of a region: the numbers they have in the file begin at `first`, those they get here at `own`.
/// Regions beside each other use the same numbers in the file; here no two values of a function have the same.
#[derive(Clone, Copy)]
struct Values {
    first: u64,
    count: u64,
    own: u64,
}

#[derive(Default)]
pub struct Walk {
    at: u64,
    frames: Vec<Frame>,
    values: Vec<Values>,
    /// The next own number, for each isolated region that is open.
    next: Vec<u64>,
}

/// The nodes of a frame.
#[derive(Clone, Copy)]
struct Nodes {
    op: NodeTarget,
    region: NodeTarget,
    block: NodeTarget,
}

impl Walk {
    pub fn encode(&self) -> Vec<u64> {
        let mut out = vec![self.at, self.frames.len() as u64, self.values.len() as u64, self.next.len() as u64];
        out.extend(self.frames.iter().flat_map(Frame::list));
        out.extend(self.values.iter().flat_map(|v| [v.first, v.count, v.own]));
        out.extend(&self.next);
        out
    }

    pub fn decode(n: &[u64]) -> Option<Walk> {
        let (head, rest) = n.split_at_checked(4)?;
        let size = |n: u64, each: usize| usize::try_from(n).ok()?.checked_mul(each);
        let (frames, rest) = rest.split_at_checked(size(head[1], Frame::SIZE)?)?;
        let (values, next) = rest.split_at_checked(size(head[2], 3)?)?;
        Some(Walk {
            at: head[0],
            frames: frames.chunks_exact(Frame::SIZE).map(Frame::of).collect::<Option<_>>()?,
            values: values.chunks_exact(3).map(|v| Values { first: v[0], count: v[1], own: v[2] }).collect(),
            next: next.to_vec(),
        })
    }

    fn child(cx: &mut Cx, parent: NodeTarget, ordinal: u64) -> NodeTarget {
        let local = cx.ops.len() as u64;
        cx.ops.push(POp::At { local, parent, ordinal });
        NodeTarget::Local(local)
    }

    fn add(cx: &mut Cx, parent: NodeTarget, kind: &'static str, span: Option<Span>, value: PV) -> NodeTarget {
        let local = cx.ops.len() as u64;
        cx.ops.push(POp::Add { local, parent, kind, span, value });
        NodeTarget::Local(local)
    }

    /// The number here of a value that an operation of the innermost region uses.
    fn own(&self, n: u64) -> Option<u64> {
        let isolated = self.frames.iter().rposition(|f| f.isolated != 0).unwrap_or(0);
        let open = self.frames[isolated..].iter().filter(|f| f.open != 0).count();
        self.values[self.values.len().checked_sub(open)?..].iter().rev().find(|v| n >= v.first && n - v.first < v.count).map(|v| v.own + (n - v.first))
    }

    /// The next value of the innermost region. The top of the module has none.
    fn define(&mut self) -> Result<PV, &'static str> {
        let Some(f) = self.frames.last_mut() else { return Err(BAD) };
        if f.open == 0 {
            return Ok(PV::Null);
        }
        let v = self.values.last().ok_or(BAD)?;
        if f.defined >= v.count {
            return Err("a region has more values than it says");
        }
        f.defined += 1;
        Ok(PV::int(v.own + f.defined - 1))
    }

    /// Goes on until there are `most` ops in the output. `place`: the section in the source. `true` if this was all.
    pub fn go(&mut self, cx: &mut Cx, show: &mut Show, section: NodeTarget, place: Span, most: usize) -> Result<bool, &'static str> {
        let t = show.t;
        if self.frames.is_empty() {
            let mut r = R::new(&t.ir);
            let (ops, _) = self.block(t, &mut r, show, cx)?;
            self.at = r.at as u64;
            self.frames.push(Frame { ops, ..Frame::default() });
            self.next = vec![0];
        }
        let mut nodes: Vec<Nodes> = vec![Nodes { op: section, region: section, block: section }];
        for f in &self.frames[1..] {
            let around = nodes[nodes.len() - 1].block;
            let op = Self::child(cx, around, f.ordinal);
            let region = if f.open != 0 { Self::child(cx, op, f.region - 1) } else { op };
            let block = if f.open != 0 && f.block > 0 { Self::child(cx, region, f.block - 1) } else { region };
            nodes.push(Nodes { op, region, block });
        }
        while cx.ops.len() < most {
            let depth = self.frames.len() - 1;
            let f = self.frames[depth];
            let node = nodes[depth];
            let limit = self.frames.iter().rev().find(|f| f.end != 0).map_or(t.ir.len(), |f| f.end as usize);
            let b = t.ir.get(..limit).ok_or(BAD)?;
            let mut r = R { b, at: self.at as usize };
            if f.ops > 0 {
                self.frames[depth].ops -= 1;
                self.frames[depth].op += 1;
                let from = r.at;
                let (value, regions) = self.op(t, &mut r, show, cx)?;
                let span = Span { source: place.source, offset: place.offset + from as u64, length: (r.at - from) as u64 };
                let op = Self::add(cx, node.block, "operation", Some(span), value);
                if let Some((regions, isolated)) = regions.filter(|(n, _)| *n > 0) {
                    if self.frames.len() >= MOST_DEPTH {
                        return Err("operations are nested too deeply");
                    }
                    let mut end = 0;
                    if isolated && t.version >= 2 {
                        let h = header(&b[r.at..], place.offset + r.at as u64 - show_base(place, t))?.ok_or(BAD)?;
                        r.at += h.start;
                        end = (r.at as u64).checked_add(h.length).filter(|e| h.id == IR && *e <= b.len() as u64 && h.length > 0).ok_or(BAD)?;
                    }
                    self.frames.push(Frame { ordinal: f.op, regions, isolated: isolated.into(), end, ..Frame::default() });
                    if isolated {
                        self.next.push(0);
                    }
                    nodes.push(Nodes { op, region: op, block: op });
                }
            } else if f.blocks > 0 {
                let from = r.at;
                let (ops, arguments) = self.block(t, &mut r, show, cx)?;
                let g = &mut self.frames[depth];
                (g.ops, g.op, g.blocks, g.block) = (ops, 0, f.blocks - 1, f.block + 1);
                let span = Span { source: place.source, offset: place.offset + from as u64, length: (r.at - from) as u64 };
                let value = PV::map(vec![("arguments", PV::List(arguments))]);
                nodes[depth].block = Self::add(cx, node.region, "block", Some(span), value);
            } else {
                if f.open != 0 {
                    if self.values.pop().is_none_or(|v| v.count != f.defined) {
                        return Err("a region has fewer values than it says");
                    }
                    self.frames[depth].open = 0;
                }
                if f.regions > 0 {
                    let blocks = r.varint().ok_or(BAD)?;
                    let count = if blocks > 0 { r.varint().ok_or(BAD)? } else { 0 };
                    if blocks > r.left() as u64 || count > 1 << 32 {
                        return Err(BAD);
                    }
                    // After the values of the regions around it.
                    let inside = f.isolated == 0;
                    let first = self.values.last().filter(|_| inside).map_or(0, |v| v.first + v.count);
                    let next = self.next.last_mut().ok_or(BAD)?;
                    self.values.push(Values { first, count, own: *next });
                    *next += count;
                    let g = &mut self.frames[depth];
                    (g.regions, g.region, g.blocks, g.block, g.open, g.defined) = (f.regions - 1, f.region + 1, blocks, 0, 1, 0);
                    let region = Self::add(cx, node.op, "region", None, PV::map(vec![("isolated", PV::Bool(!inside))]));
                    (nodes[depth].region, nodes[depth].block) = (region, region);
                } else {
                    if f.end != 0 && f.end != r.at as u64 {
                        return Err(BAD);
                    }
                    if f.isolated != 0 {
                        self.next.pop();
                    }
                    self.frames.pop();
                    nodes.pop();
                    if self.frames.is_empty() {
                        return if r.at == t.ir.len() { Ok(true) } else { Err(BAD) };
                    }
                }
            }
            self.at = r.at as u64;
        }
        Ok(false)
    }

    /// The header of a block: how many operations it has, and its arguments.
    fn block(&mut self, t: &Tables, r: &mut R, show: &mut Show, cx: &mut Cx) -> Result<(u64, Vec<PV>), &'static str> {
        let (ops, has) = r.flagged().ok_or(BAD)?;
        let mut out = Vec::new();
        if ops > r.left() as u64 {
            return Err(BAD);
        }
        if has {
            let n = r.count(1).ok_or(BAD)?;
            for _ in 0..n {
                let (ty, place) = if t.version >= 4 {
                    let (ty, has) = r.flagged().ok_or(BAD)?;
                    (ty, if has { Some(r.varint().ok_or(BAD)?) } else { None })
                } else {
                    (r.varint().ok_or(BAD)?, Some(r.varint().ok_or(BAD)?))
                };
                let value = self.define()?;
                let ty = show.type_text(ty);
                let mut a = vec![("value", value), ("type", cx.pool.text(&ty))];
                a.extend(place.and_then(|l| show.location(cx.pool, l)).map(|l| ("location", l)));
                out.push(PV::map(a));
            }
            if t.version >= 3 && r.byte().ok_or(BAD)? != 0 {
                use_lists(r, n as u64).ok_or(BAD)?;
            }
        }
        Ok((ops, out))
    }

    /// The operation at the place without its regions: its value, how many regions it has, and whether they are isolated.
    #[allow(clippy::type_complexity)]
    fn op(&mut self, t: &Tables, r: &mut R, show: &mut Show, cx: &mut Cx) -> Result<(PV, Option<(u64, bool)>), &'static str> {
        let (name, registered) = r.varint().and_then(|n| t.op_name(n)).ok_or(BAD)?;
        let mask = r.byte().ok_or(BAD)?;
        let place = r.varint().ok_or(BAD)?;
        let mut attributes: Vec<(PV, PV)> = Vec::new();
        let mut names: Vec<Vec<u8>> = Vec::new();
        let mut raw = None;
        let mut dictionary = |cx: &mut Cx, show: &mut Show, n: u64| {
            let Ok(Attr::Map(items)) = t.attr(n) else { return };
            for (k, v) in items {
                let Ok(Attr::String(k)) = t.attr(k) else { continue };
                let Some(k) = t.string(k) else { continue };
                if !names.iter().any(|n| n == k) {
                    names.push(k.to_vec());
                    attributes.push((cx.pool.text(k), show.value(cx.pool, v)));
                }
            }
        };
        if mask & ATTRS != 0 {
            dictionary(cx, show, r.varint().ok_or(BAD)?);
        }
        if mask & HAS_PROPERTIES != 0 {
            let n = r.varint().ok_or(BAD)?;
            match registered {
                None => return Err(BAD),
                Some(false) => dictionary(cx, show, n),
                Some(true) => {
                    let b = t.property(n).ok_or(BAD)?;
                    match properties(t, &name, b) {
                        Some(found) => {
                            for (k, v) in found {
                                if !names.iter().any(|n| n == k.as_bytes()) {
                                    names.push(k.as_bytes().to_vec());
                                    attributes.push((PV::Str(k), show.value(cx.pool, v)));
                                }
                            }
                        }
                        None => raw = Some((n, b)),
                    }
                }
            }
        }
        let mut list = |has: u8| -> Result<Vec<u64>, &'static str> { if mask & has != 0 { r.numbers().ok_or(BAD) } else { Ok(Vec::new()) } };
        let types = list(RESULTS)?;
        let operands = list(OPERANDS)?;
        let successors = list(SUCCESSORS)?;
        if mask & USE_LISTS != 0 {
            use_lists(r, types.len() as u64).ok_or(BAD)?;
        }
        let regions = if mask & REGIONS != 0 { Some(r.flagged().ok_or(BAD)?) } else { None };
        // An operand can be made further on, by another block.
        let operands = operands.iter().map(|n| self.own(*n).map(PV::int).ok_or("an operand is not a value of the regions around it")).collect::<Result<Vec<_>, _>>()?;
        let mut results = Vec::new();
        for ty in types {
            let value = self.define()?;
            let ty = show.type_text(ty);
            results.push(PV::map(vec![("value", value), ("type", cx.pool.text(&ty))]));
        }
        let mut value = vec![("name", cx.pool.text(&name)), ("operands", PV::List(operands)), ("results", PV::List(results)), ("attributes", PV::Map(attributes))];
        if let Some((n, b)) = raw {
            value.push(("properties", if b.len() <= SHOWN { cx.pool.bytes(b) } else { PV::int(n) }));
        }
        if let Some((n, _)) = regions.filter(|(n, _)| *n > 0) {
            value.push(("regions", PV::int(n)));
        }
        if !successors.is_empty() {
            value.push(("successors", PV::List(successors.into_iter().map(PV::int).collect())));
        }
        value.extend(show.location(cx.pool, place).map(|l| ("location", l)));
        Ok((PV::map(value), regions))
    }
}

/// Where the module starts in the source: alignments are from there.
fn show_base(place: Span, t: &Tables) -> u64 {
    place.offset - t.ir_at
}

/// The order in which values are used, which says nothing about the model.
fn use_lists(r: &mut R, values: u64) -> Option<()> {
    let n = if values > 1 { r.count(1)? } else { 1 };
    for _ in 0..n {
        if values > 1 {
            r.varint()?;
        }
        let (count, _) = r.flagged()?;
        for _ in 0..count {
            r.varint()?;
        }
    }
    Some(())
}

/// The attributes in the properties of an operation that is known, or `None` if they do not look as they should.
fn properties(t: &Tables, name: &[u8], b: &[u8]) -> Option<Vec<(&'static str, u64)>> {
    let line = PROPERTIES.lines().find(|l| l.as_bytes().strip_prefix(name).is_some_and(|l| l.starts_with(b" ")))?;
    let mut r = R::new(b);
    let mut out = Vec::new();
    for word in line.split(' ').skip(1) {
        let optional = word.strip_suffix('?');
        if optional.is_some() && r.left() == 0 {
            break;
        }
        let mut n = r.varint()?;
        if optional.is_some() {
            if n & 1 == 0 {
                (n == 0).then_some(())?;
                continue;
            }
            n >>= 1;
        }
        let key = optional.unwrap_or(word);
        let fits = match t.attr(n) {
            Ok(Attr::Type(_)) => key != "sym_name",
            Ok(Attr::String(_)) => key != "function_type",
            Err(crate::entries::No::Damaged) => t.entry(&t.attrs, n).is_some(),
            _ => !matches!(key, "sym_name" | "function_type"),
        };
        fits.then_some(())?;
        out.push((key, n));
    }
    // What a later version has and this one does not know, if it is not there.
    r.b[r.at..].iter().all(|b| *b == 1).then_some(out)
}
