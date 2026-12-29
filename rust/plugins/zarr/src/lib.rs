//! The parser for the metadata of Zarr, versions 2 and 3: `.zarray`, `.zgroup`, `.zmetadata` and `zarr.json`.
//! Format notes: `docs/formats/FORMAT-zarr.md`.
//!
//! An array's elements are in other files, one for each chunk, so what is parsed here says where they are:
//!
//! * The root's value is `{zarr_format, node_type: "array" | "group", consolidated}`; `consolidated` is there for a group, and
//!   true if the file has the metadata of all arrays below it.
//! * A `tensor` for each array, `{name, folder, dtype, type, shape, chunks, key, fill}`. `folder` is where its files are, from the
//!   folder of this file; an array in a file of its own has the folder `""` and the name `data`. `key` is the file name of a chunk
//!   with `{0}`, `{1}` for its number in each dimension. Every chunk is as large as `chunks` says, at the edge too. A chunk whose file
//!   is missing has the value `fill` everywhere, which is as in the metadata (null: it is not defined).
//! * If they are not the usual: `byte_order: "big"`, `order: "F"`, and `compression`, the names of the codecs of a chunk in the order in which they
//!   were applied. `inner` for a sharded array: `{chunks, compression, index: "start" | "end", index_length}`; the file then has
//!   an index of (offset, length) for each inner chunk, 64 bits each and little endian, all bits set for one that is missing.
//! * An `object`, the tree of the document, with the attributes.
//!
//! An array that uses something else has an error that says what. What the codecs do is up to the reader of the chunks.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod json;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use json::{Json, Wrong};
use pparse_sdk::cbor::Value;
use pparse_sdk::dtype;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::{Plugin, Probe, export_plugin};

const MAX_DOCUMENT: u64 = 64 << 20;
const MAX_RANK: usize = 64;
const PROBED: u64 = 64 << 10;
const R_BYTES: u64 = 1;

#[derive(Default)]
struct St {
    reads: Reads,
    /// Arrays of the document that were reported.
    done: u64,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "z")?;
        Some(St { done: r.u64()?, reads: Reads::read(&mut r)? })
    }
    fn encode(&self, pool: &mut Pool) -> PV {
        PV::List(vec![PV::Str("z"), PV::int(self.done), self.reads.encode(pool)])
    }
}

/// A scalar of the document; lists and maps have none.
fn scalar(pool: &mut Pool, v: Option<&Json>) -> PV {
    match v {
        Some(Json::Bool(b)) => PV::Bool(*b),
        Some(Json::Number(n)) => match n.parse::<i128>() {
            Ok(i) if i64::try_from(i).is_ok() || u64::try_from(i).is_ok() => PV::Int(i),
            _ => PV::Float64(n.parse::<f64>().unwrap_or(f64::NAN).to_bits()),
        },
        Some(Json::Text(s)) => pool.text(s.as_bytes()),
        Some(Json::List(l)) => PV::List(l.iter().map(|x| scalar(pool, Some(x))).collect()),
        _ => PV::Null,
    }
}

/// An extension: a name, or a map of it and its configuration.
fn named<'j, 'a>(v: &'j Json<'a>) -> Option<(&'j str, &'j Json<'a>)> {
    match v {
        Json::Text(s) => Some((s, &Json::Null)),
        _ => Some((v.get("name")?.text()?, v.get("configuration").unwrap_or(&Json::Null))),
    }
}

/// What is known of an array.
#[derive(Default)]
struct Array {
    shape: Vec<u64>,
    chunks: Vec<u64>,
    dtype: Option<&'static str>,
    big: bool,
    fortran: bool,
    compression: Vec<String>,
    inner: Option<Inner>,
    /// The first of the reasons why it cannot be read.
    wrong: Option<(ErrorCode, &'static str)>,
}

struct Inner {
    chunks: Vec<u64>,
    compression: Vec<String>,
    at_start: bool,
    index_length: u64,
}

impl Array {
    fn unsupported(&mut self, what: &'static str) {
        self.wrong.get_or_insert((ErrorCode::Unsupported, what));
    }

    fn malformed(&mut self, what: &'static str) {
        self.wrong.get_or_insert((ErrorCode::Malformed, what));
    }

    /// The codecs of version 3 after each other: from the array to bytes, then from bytes to bytes. Returns the names of the latter.
    fn codecs(&mut self, codecs: &[Json], chunks: &[u64]) -> Vec<String> {
        let mut out = Vec::new();
        let mut bytes = false;
        for c in codecs {
            let Some((name, conf)) = named(c) else {
                self.malformed("a codec has no name");
                continue;
            };
            match name {
                "transpose" if !bytes => {
                    let order = conf.get("order").and_then(Json::numbers).unwrap_or_default();
                    let n = chunks.len() as u64;
                    if order.iter().copied().eq((0..n).rev()) {
                        self.fortran = n > 1;
                    } else if !order.iter().copied().eq(0..n) {
                        self.unsupported("the codec transpose is only supported for the reversed order");
                    }
                }
                "bytes" | "endian" if !bytes => {
                    bytes = true;
                    self.big |= conf.get("endian").and_then(Json::text) == Some("big");
                }
                "sharding_indexed" if !bytes && codecs.len() == 1 && self.inner.is_none() => {
                    bytes = true;
                    self.sharding(conf, chunks);
                }
                _ if bytes => out.push(name.into()),
                _ => self.unsupported("the array has a codec that is not known"),
            }
        }
        if !bytes {
            self.unsupported("the array has no codec that makes bytes of it");
        }
        out
    }

    fn sharding(&mut self, conf: &Json, outer: &[u64]) {
        let chunks = conf.get("chunk_shape").and_then(Json::numbers).unwrap_or_default();
        if chunks.len() != outer.len() || outer.iter().zip(&chunks).any(|(o, i)| *i == 0 || o % i != 0) {
            return self.malformed("the inner chunks do not fill the shards");
        }
        let count = outer.iter().zip(&chunks).try_fold(16u64, |n, (o, i)| n.checked_mul(o / i));
        let mut index_length = count.unwrap_or(0);
        let index = conf.get("index_codecs").and_then(Json::list).unwrap_or(&[]);
        for c in index {
            match named(c) {
                Some(("bytes", conf)) if conf.get("endian").and_then(Json::text) != Some("big") => {}
                Some(("crc32c", _)) => index_length = index_length.saturating_add(4),
                _ => self.unsupported("the index of the shards has a codec that is not supported"),
            }
        }
        let at_start = conf.get("index_location").and_then(Json::text) == Some("start");
        // Marks that there is one, so that shards in shards are not supported.
        self.inner = Some(Inner { chunks: chunks.clone(), compression: Vec::new(), at_start, index_length });
        let compression = self.codecs(conf.get("codecs").and_then(Json::list).unwrap_or(&[]), &chunks);
        if let Some(i) = &mut self.inner {
            i.compression = compression;
        }
    }
}

/// The type of version 2: numpy's, or a name (`bfloat16`, of ml_dtypes).
fn type2(t: &str) -> Option<(&'static str, bool)> {
    let b = t.as_bytes();
    if let [order @ (b'<' | b'>' | b'|'), kind, width @ ..] = b
        && let Ok(width) = core::str::from_utf8(width).unwrap_or("").parse()
    {
        return Some((dtype::numpy(*kind, width)?, *order == b'>'));
    }
    Some((dtype::named(t.as_bytes())?.0, false))
}

/// The `tensor` of an array, given its metadata.
fn tensor(cx: &mut Cx, folder: &str, doc: &Json) {
    let mut a = Array { shape: doc.get("shape").and_then(Json::numbers).unwrap_or_default(), ..Array::default() };
    if doc.get("shape").and_then(Json::numbers).is_none() || a.shape.len() > MAX_RANK {
        a.malformed("the array has no shape");
    }
    let numbered = |first: &str, separator: &str| {
        let mut out = String::from(first);
        for i in 0..a.shape.len() {
            if !out.is_empty() {
                out.push_str(separator);
            }
            out.push('{');
            if i > 9 {
                out.push((b'0' + (i / 10) as u8) as char);
            }
            out.push((b'0' + (i % 10) as u8) as char);
            out.push('}');
        }
        if out.is_empty() { String::from("0") } else { out }
    };
    let (key, own);
    if doc.get("zarr_format").and_then(Json::u64) == Some(3) {
        let (encoding, conf) = doc.get("chunk_key_encoding").and_then(named).unwrap_or(("default", &Json::Null));
        let separator = conf.get("separator").and_then(Json::text);
        key = if encoding == "v2" { numbered("", separator.unwrap_or(".")) } else { numbered("c", separator.unwrap_or("/")) };
        let (grid, conf) = doc.get("chunk_grid").and_then(named).unwrap_or(("", &Json::Null));
        a.chunks = conf.get("chunk_shape").and_then(Json::numbers).unwrap_or_default();
        own = doc.get("data_type").and_then(named).map_or("", |t| t.0);
        a.dtype = dtype::named(own.as_bytes()).map(|t| t.0);
        if !matches!(encoding, "default" | "v2") {
            a.unsupported("the files of the chunks are named in a way that is not known");
        }
        if grid != "regular" {
            a.unsupported("the chunks are not all of one size");
        }
        if doc.get("storage_transformers").and_then(Json::list).is_some_and(|l| !l.is_empty()) {
            a.unsupported("the array has storage transformers");
        }
        let chunks = a.chunks.clone();
        a.compression = a.codecs(doc.get("codecs").and_then(Json::list).unwrap_or(&[]), &chunks);
    } else {
        key = numbered("", doc.get("dimension_separator").and_then(Json::text).unwrap_or("."));
        a.chunks = doc.get("chunks").and_then(Json::numbers).unwrap_or_default();
        own = doc.get("dtype").and_then(Json::text).unwrap_or("");
        (a.dtype, a.big) = type2(own).map_or((None, false), |(t, big)| (Some(t), big));
        a.fortran = doc.get("order").and_then(Json::text) == Some("F") && a.shape.len() > 1;
        if doc.get("filters").and_then(Json::list).is_some_and(|l| !l.is_empty()) {
            a.unsupported("the array has filters");
        }
        match doc.get("compressor") {
            None | Some(Json::Null) => {}
            Some(c) => match c.get("id").and_then(Json::text) {
                Some(id) => a.compression.push(id.into()),
                None => a.malformed("the compressor has no name"),
            },
        }
    }
    if a.chunks.len() != a.shape.len() || a.chunks.contains(&0) {
        a.malformed("the array has no size of its chunks that fits its shape");
    }
    if a.dtype.is_none() {
        a.unsupported("the type of the elements is not known");
    }
    let list = |v: &[u64]| PV::List(v.iter().map(|d| PV::int(*d)).collect());
    let mut v = vec![
        ("name", cx.pool.text(if folder.is_empty() { b"data" } else { folder.as_bytes() })),
        ("folder", cx.pool.text(folder.as_bytes())),
        ("dtype", a.dtype.map_or(PV::Null, PV::Str)),
        ("type", cx.pool.text(own.as_bytes())),
        ("shape", list(&a.shape)),
        ("chunks", list(&a.chunks)),
        ("key", cx.pool.text(key.as_bytes())),
        ("fill", scalar(cx.pool, doc.get("fill_value"))),
    ];
    let names = |cx: &mut Cx, l: &[String]| PV::List(l.iter().map(|s| cx.pool.text(s.as_bytes())).collect());
    if a.big {
        v.push(("byte_order", PV::Str("big")));
    }
    if a.fortran {
        v.push(("order", PV::Str("F")));
    }
    if !a.compression.is_empty() {
        v.push(("compression", names(cx, &a.compression)));
    }
    if let Some(i) = &a.inner {
        let inner = vec![
            ("chunks", list(&i.chunks)),
            ("compression", names(cx, &i.compression)),
            ("index", PV::Str(if i.at_start { "start" } else { "end" })),
            ("index_length", PV::int(i.index_length)),
        ];
        v.push(("inner", PV::map(inner)));
    }
    let local = cx.ops.len() as u64;
    cx.ops.push(POp::Add { local, parent: NodeTarget::SelfNode, kind: "tensor", span: None, value: PV::map(v) });
    if let Some((code, message)) = a.wrong {
        cx.ops.push(POp::Error { node: NodeTarget::Local(local), code, message });
    }
}

/// The arrays of a document with their folders, and whether it is the metadata of a whole group.
fn arrays<'j, 'a>(doc: &'j Json<'a>) -> (Vec<(&'j str, &'j Json<'a>)>, Option<bool>) {
    let is_array = |d: &Json| if d.get("zarr_format").and_then(Json::u64) == Some(3) { d.get("node_type").and_then(Json::text) == Some("array") } else { d.get("dtype").is_some() };
    if is_array(doc) {
        return (vec![("", doc)], None);
    }
    let two = doc.get("zarr_consolidated_format").is_some();
    let below = if two { doc.get("metadata") } else { doc.get("consolidated_metadata").and_then(|c| c.get("metadata")) };
    let Some(Json::Map(m)) = below else { return (Vec::new(), Some(false)) };
    let found = m.iter().filter_map(|(k, d)| {
        let folder = if two { k.strip_suffix(".zarray")?.trim_end_matches('/') } else { k };
        is_array(d).then_some((folder, d))
    });
    (found.collect(), Some(true))
}

fn advance(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
    let span = input.span;
    st.reads.take(input, R_BYTES, span.offset + span.length);
    if span.length > MAX_DOCUMENT {
        return Flow::Fail(ErrorCode::Limit, "the metadata is longer than 64 MiB");
    }
    let data = match st.reads.up_to(span.offset, span.length) {
        Ok(d) => d,
        Err(Miss::Need) => return st.reads.ask(input, R_BYTES),
        Err(Miss::Cut) => return Flow::Fail(ErrorCode::Truncated, "the metadata is cut"),
    };
    let text = match core::str::from_utf8(data) {
        Ok(t) => t,
        Err(e) if e.error_len().is_none() => core::str::from_utf8(&data[..e.valid_up_to()]).unwrap_or(""),
        Err(_) => return Flow::Fail(ErrorCode::Malformed, "the metadata is not a JSON object"),
    };
    let doc = match Json::parse(text) {
        Ok(d @ Json::Map(_)) => d,
        Err(Wrong::Cut) => return Flow::Fail(ErrorCode::Truncated, "the metadata is cut"),
        _ => return Flow::Fail(ErrorCode::Malformed, "the metadata is not a JSON object"),
    };
    let version = match doc.get("zarr_format").and_then(Json::u64) {
        _ if doc.get("zarr_consolidated_format").is_some() => 2,
        Some(n @ (2 | 3)) => n,
        Some(_) => return Flow::Fail(ErrorCode::Unsupported, "the version of Zarr is not 2 or 3"),
        None => return Flow::Fail(ErrorCode::Malformed, "the metadata does not say which version of Zarr it is"),
    };
    let (found, consolidated) = arrays(&doc);
    if st.done == 0 {
        let mut v = vec![("zarr_format", PV::int(version)), ("node_type", PV::Str(if consolidated.is_none() { "array" } else { "group" }))];
        if let Some(c) = consolidated {
            v.push(("consolidated", PV::Bool(c)));
        }
        cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: Vec::new(), value: PV::map(v) });
    }
    let most = input.budget.ops.clamp(1, 512) as usize;
    let from = st.done as usize;
    for (folder, doc) in found.iter().skip(from).take(most) {
        tensor(cx, folder, doc);
        st.done += 1;
    }
    if (st.done as usize) < found.len() {
        return Flow::Again;
    }
    let init = PV::List(vec![PV::Str("init"), PV::Str("object"), PV::Bool(false)]);
    let local = cx.ops.len() as u64;
    cx.ops.push(POp::Thunk { local, parent: NodeTarget::SelfNode, parser: "json".into(), fixed: PFixed::Empty, init, span, required: false, kind: Some("object") });
    Flow::Done(span.length)
}

#[derive(Default)]
pub struct Zarr {
    live: Live<St>,
}

impl Plugin for Zarr {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "zarr",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".zarray", ".zgroup", ".zmetadata", "zarr.json"],
                magic: vec![],
                rank: Rank::Structure,
                supersedes: vec!["json"],
                load_policy: LoadPolicy::Full,
                claims: vec![
                    Claim { anchor: "zarr.json", members: vec![("chunk", "c/**")], required: vec![], parts: None, tree: None, by_name: true, by_id: None },
                    Claim { anchor: ".zarray", members: vec![("attributes", ".zattrs"), ("chunk", "#**")], required: vec![], parts: None, tree: None, by_name: true, by_id: None },
                ],
                container: None,
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+zarr"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Zarr::default()
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        let span = input.span;
        let length = PROBED.min(span.length);
        let Some(w) = input.windows.first() else { return Probe::Read(vec![(1, Range { source: span.source, offset: span.offset, length })]) };
        let has = |key: &[u8]| w.data.windows(key.len()).any(|x| x == key);
        if w.data.iter().find(|b| !b" \t\r\n".contains(b)) != Some(&b'{') {
            Probe::Is(false)
        } else if has(b"\"zarr_format\"") || has(b"\"zarr_consolidated_format\"") {
            Probe::Is(true)
        } else if length == span.length {
            Probe::Is(false)
        } else {
            Probe::Unknown
        }
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.live.step(input, |cx, st| advance(cx, st, input))
    }
}

export_plugin!(pparse_plugin_v1_zarr, Zarr);
