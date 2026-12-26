//! The tensors of a TFLite model, by name. Beside the tree of its tables the root of a model has an `array` with
//! the value `"tensors"`, loaded on demand: a `tensor` node for each tensor, by subgraph and in file order.
//!
//! * Its value is `{name, subgraph, index, dtype, tflite_type, shape, buffer, nbytes}`, `sparse: true` for a sparse
//!   one (whose size does not follow from its shape), and `error` if the entry is wrong in itself.
//! * Its span is its data, inside the flatbuffer or after it. A tensor that is computed has none.
//! * Data in a file of its own has `location`, `offset` and `length`, for `pparse get --bytes` (spec/unipath.md).
//!
//! A Circle model (`circle.Model`) is a TFLite model with a few changes: `circle_type` can be below zero, `compression` says
//! that the data has a size of its own, and there is no data in other files.
//!
//! Subgraphs may use the same names: `ns+tflite:/<name>?id.subgraph=0` chooses.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::dtype;
use pparse_sdk::live::Flow;
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::tables::{Table, item, name, table};

use crate::Cx;

pub const MODEL: &str = "tflite.Model";
pub const CIRCLE: &str = "circle.Model";
const PAGE: u64 = 64;
const MAX_DIMS: u64 = 256;
const R_READS: u64 = 400;
/// What is read of a shape at first.
const SHAPE: u64 = 36;

struct Info {
    name: Vec<u8>,
    ty: u64,
    shape: Vec<i32>,
    buffer: u64,
    sparse: bool,
    /// Of a Circle tensor.
    compression: u64,
    data: Option<(u64, u64)>,
    /// The file, offset and length of data elsewhere.
    external: Option<(Vec<u8>, u64, u64)>,
    error: Option<&'static str>,
}

fn tensor(r: &Reads, base: u64, model: &Table, t: &Table, circle: bool) -> Result<Info, Miss> {
    // Ask for all that does not depend on each other.
    let name = name(r, t, 3);
    let shape = (|| {
        let Some(at) = t.follow(r, 0)? else { return Ok((Vec::new(), false)) };
        let head = r.up_to(at, SHAPE)?;
        let n = u32::from_le_bytes(head.get(..4).and_then(|b| b.try_into().ok()).ok_or(Miss::Cut)?) as u64;
        let b = r.get(at, 4 + 4 * n.min(MAX_DIMS))?;
        Ok((b[4..].chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect::<Vec<_>>(), n > MAX_DIMS))
    })();
    let (ty, buffer, external) = (t.uint(r, 1, 1)?, t.uint(r, 2, 4)?, t.uint(r, 10, if circle { 1 } else { 4 })?);
    let (compression, external) = if circle { (external, 0) } else { (0, external) };
    let mut error = None;
    let mut elsewhere = None;
    let data = (|| {
        if external != 0 {
            let list = model.list(r, 9)?;
            for i in 0..list.1 {
                let e = item(r, list, i)?;
                if e.uint(r, 0, 4)? == external {
                    let (groups, group) = (model.list(r, 8)?, e.uint(r, 1, 4)?);
                    if group < groups.1 {
                        elsewhere = Some((self::name(r, &item(r, groups, group)?, 0)?, e.uint(r, 2, 8)?, e.uint(r, 3, 8)?));
                        return Ok(None);
                    }
                }
            }
            error = Some("its external buffer is not there");
            return Ok(None);
        }
        let list = model.list(r, 4)?;
        if buffer >= list.1 {
            // Without data there need not be a buffer.
            error = (buffer != 0).then_some("its buffer is not there");
            return Ok(None);
        }
        let b = item(r, list, buffer)?;
        let offset = b.uint(r, 1, 8)?;
        if offset > 1 {
            return Ok(base.checked_add(offset).zip(Some(b.uint(r, 2, 8)?)));
        }
        Ok(Some(b.list(r, 0)?).filter(|(_, n)| *n > 0))
    })();
    let (shape, long) = shape?;
    let data = data?;
    if long {
        error = Some("it has more than 256 dimensions");
    }
    Ok(Info { name: name?, ty, shape, buffer, sparse: t.at(6).is_some(), compression, data, external: elsewhere, error })
}

impl Info {
    fn report(self, cx: &mut Cx, circle: bool, subgraph: u64, index: u64) {
        let ty = if circle { dtype::circle(self.ty as u8 as i8) } else { dtype::tflite(self.ty).map(|(name, bits)| (name, bits, 1)) };
        let mut error = self.error;
        let mut nbytes = None;
        match ty {
            None => error = error.or(Some("the size of this type is not known")),
            Some((_, 0, _)) => {}
            Some(_) if self.sparse || self.compression != 0 || self.shape.iter().any(|d| *d < 0) => {}
            Some((_, bits, block)) => {
                let count = self.shape.iter().try_fold(1u64, |n, d| n.checked_mul(*d as u64));
                if count.is_some_and(|n| n % block != 0) {
                    error = error.or(Some("it does not have whole blocks of elements"));
                }
                nbytes = count.and_then(|n| (n / block).checked_mul(bits)).map(|n| n.div_ceil(8));
                if nbytes.is_none() {
                    error = error.or(Some("the tensor is too large"));
                }
            }
        }
        let have = self.data.map(|d| d.1).or(self.external.as_ref().map(|e| e.2));
        if let (Some(have), Some(want)) = (have, nbytes) {
            if have != want {
                error = error.or(Some("the data does not have the size of the tensor"));
            }
        }
        let mut span = self.data.map(|(at, n)| cx.span(at, n));
        // The span is what the file declares, as in the other formats, also where the file is cut.
        let cut = span.is_some_and(|s| !cx.inside(s.offset, s.length));
        if span.is_some_and(|s| s.offset.checked_add(s.length).is_none()) {
            span = None;
        }
        let mut v = vec![("name", cx.pool.text(&self.name)), ("subgraph", PV::int(subgraph)), ("index", PV::int(index))];
        if let Some((name, ..)) = ty {
            v.push(("dtype", PV::Str(name)));
        }
        if circle {
            v.push(("circle_type", PV::Int(self.ty as u8 as i8 as i128)));
        } else {
            v.push(("tflite_type", PV::int(self.ty)));
        }
        v.push(("shape", PV::List(self.shape.iter().map(|d| PV::Int(*d as i128)).collect())));
        v.push(("buffer", PV::int(self.buffer)));
        v.push(("nbytes", nbytes.map_or(PV::Null, PV::int)));
        if self.sparse {
            v.push(("sparse", PV::Bool(true)));
        }
        match self.compression {
            0 => {}
            1 => v.push(("compression", PV::Str("HUFFMAN"))),
            n => v.push(("compression", PV::int(n))),
        }
        if let Some((file, offset, length)) = &self.external {
            v.push(("location", cx.pool.text(file)));
            v.push(("offset", PV::int(*offset)));
            v.push(("length", PV::int(*length)));
        }
        if let Some(e) = error {
            v.push(("error", PV::Str(e)));
        }
        let node = cx.add(NodeTarget::SelfNode, "tensor", span, PV::map(v));
        if cut {
            cx.error(NodeTarget::Local(node), ErrorCode::Truncated, "the data is not all inside the file");
        }
    }
}

/// The tensors from one on, a page of them. `subgraph` and `index` say which is next.
pub fn advance(cx: &mut Cx, r: &mut Reads, circle: bool, subgraph: &mut u64, index: &mut u64, input: &Input) -> Flow {
    // Data can lie after the flatbuffer, so only the file limits it.
    r.take(input, R_READS, u64::MAX);
    if *subgraph == 0 && *index == 0 && !r.waits() && input.windows.is_empty() {
        cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: Vec::new(), value: PV::Str("tensors") });
    }
    let cut = || Flow::Fail(ErrorCode::Truncated, "the file ends before a table it refers to");
    let mut page = || -> Result<Option<Flow>, Miss> {
        let model = table(r, cx.base + r.uint(cx.base, 4)?)?;
        let subgraphs = model.list(r, 2)?;
        if *subgraph >= subgraphs.1 {
            return Ok(Some(Flow::Done(input.span.length)));
        }
        let tensors = item(r, subgraphs, *subgraph)?.list(r, 0)?;
        let end = tensors.1.min(*index + PAGE);
        let mut found = Vec::new();
        for i in *index..end {
            match item(r, tensors, i).and_then(|t| tensor(r, cx.base, &model, &t, circle)) {
                Ok(t) => found.push(t),
                Err(Miss::Need) => {}
                // What is before it is reported first.
                Err(Miss::Cut) if r.waits() => {}
                Err(Miss::Cut) => {
                    for (k, t) in found.into_iter().enumerate() {
                        t.report(cx, circle, *subgraph, *index + k as u64);
                    }
                    return Err(Miss::Cut);
                }
            }
        }
        if r.waits() {
            return Err(Miss::Need);
        }
        for (k, t) in found.into_iter().enumerate() {
            t.report(cx, circle, *subgraph, *index + k as u64);
        }
        (*subgraph, *index) = if end == tensors.1 { (*subgraph + 1, 0) } else { (*subgraph, end) };
        Ok(None)
    };
    match page() {
        Ok(Some(flow)) => flow,
        Ok(None) => {
            r.clear();
            Flow::Again
        }
        Err(Miss::Need) => r.ask(input, R_READS),
        Err(Miss::Cut) if r.waits() => r.ask(input, R_READS),
        Err(Miss::Cut) => cut(),
    }
}
