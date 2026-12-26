//! The tree as people see it. A parse has nodes that only hold another one (a `data` in a `stream`, the `object` of a JSON member). They
//! are folded into one row, so that all views and all shells show the same tree.

use crate::value::{cut, get, line, name, num};
use pparse_cbor::Value;
use pparse_core::{Digest, Extent, NodeRef, ParserIdentity, SourceKind, Store, fixed_digest};
use serde_json::{Value as Json, json};

/// The store, and whether every node is a row of its own.
#[derive(Clone, Copy)]
pub struct Tree<'a> {
    pub store: &'a Store,
    pub all: bool,
    pub formats: &'a Formats,
}

/// The names of the formats that a parser reads with something fixed, as ONNX is protobuf with its schema: by the parser and the digest of that.
#[derive(Default)]
pub struct Formats(std::collections::HashMap<(String, Digest), Option<String>>);

impl Formats {
    pub fn new(registry: &pparse_platform::Registry) -> Formats {
        let mut all = Formats::default();
        for p in registry.profiles() {
            let digest = match (p.data(), &p.fixed) {
                (Some(data), _) => fixed_digest(&Value::Bytes(&data)),
                (None, Some(fixed)) => match pparse_cbor::decode_value(fixed, &pparse_cbor::Limits::DEFAULT) {
                    Ok(v) => fixed_digest(&v),
                    Err(_) => continue,
                },
                (None, None) => continue,
            };
            // Two with the same: neither can be told from the other.
            all.0.entry((p.plugin.clone(), digest)).and_modify(|n| *n = None).or_insert_with(|| Some(p.name.clone()));
        }
        all
    }
    pub fn name(&self, p: &ParserIdentity) -> String {
        self.0.get(&(p.id.to_string(), p.fixed)).cloned().flatten().unwrap_or_else(|| p.id.to_string())
    }
}

impl std::ops::Deref for Tree<'_> {
    type Target = Store;
    fn deref(&self) -> &Store {
        self.store
    }
}

const SCALARS: [&str; 12] = ["string", "int", "float", "bool", "null", "number", "bytes", "bigint", "integer", "text", "true", "false"];

/// What a node is called by its parser, if it is.
pub fn own_name(store: Tree<'_>, n: NodeRef) -> Option<String> {
    let v = store.node(n).ok()?;
    if v.kind == "member" {
        return Some(match &v.value {
            Value::Map(_) => get(&v.value, "name").or_else(|| get(&v.value, "key")).map(|k| name(k, 300))?,
            key => name(key, 300),
        });
    }
    match get(&v.value, "name") {
        Some(t @ (Value::Text(_) | Value::EncodedText { .. })) => Some(name(t, 300)).filter(|n| !n.is_empty()),
        _ => None,
    }
}

fn layer(store: Tree<'_>, n: NodeRef) -> Option<u64> {
    store.node(n).ok()?.span.map(|s| s.source)
}

/// The node that is shown in one row with `n`, if there is one: its only child, which has no name of its own.
pub fn folds_into(store: Tree<'_>, n: NodeRef) -> Option<NodeRef> {
    if store.all || store.child_count(n).ok()? != 1 || store.kind_of(n).ok()? == "array" {
        return None;
    }
    let child = store.child_at(n, 0).ok()??;
    if own_name(store, child).is_some() {
        return None;
    }
    // The file itself is one row, and what a codec made of it another: the first two layers are seen at a glance.
    let changes = matches!((layer(store, n), layer(store, child)), (Some(a), Some(b)) if a != b);
    (!(changes && only_child(store, n))).then_some(child)
}

/// Whether nothing beside `n` and above it was seen in the tree.
fn only_child(store: Tree<'_>, mut n: NodeRef) -> bool {
    while let Ok(Some(p)) = store.parent(n) {
        if store.child_count(p) != Ok(1) {
            return false;
        }
        n = p;
    }
    true
}

/// The nodes of the row that begins with `first`.
pub fn chain(store: Tree<'_>, first: NodeRef) -> Vec<NodeRef> {
    let mut all = vec![first];
    while let Some(next) = all.last().and_then(|n| folds_into(store, *n)) {
        all.push(next);
    }
    all
}

/// The first node of the row that `n` is in.
pub fn row_of(store: Tree<'_>, mut n: NodeRef) -> NodeRef {
    while let Ok(Some(p)) = store.parent(n) {
        if folds_into(store, p) != Some(n) {
            break;
        }
        n = p;
    }
    n
}

/// The rows from the root to that of `n`.
pub fn path(store: Tree<'_>, n: NodeRef) -> Vec<NodeRef> {
    let mut all = vec![row_of(store, n)];
    while let Some(Some(p)) = all.last().and_then(|n| store.parent(*n).ok()) {
        all.push(row_of(store, p));
    }
    all.reverse();
    all
}

/// How many decoders are between the file and a layer.
pub fn depth(store: Tree<'_>, layer: u64) -> u64 {
    let (mut depth, mut at) = (0, layer);
    while let Some(input) = made_from(store, at) {
        (depth, at) = (depth + 1, input.source);
    }
    depth
}

/// Where the first input of a layer is.
pub fn made_from(store: Tree<'_>, layer: u64) -> Option<Extent> {
    let row = store.source(layer).ok()?;
    if row.kind == SourceKind::File {
        return None;
    }
    // An input is always an older layer (the store checks a dump for that when the decoders are made again).
    row.derivation.as_ref()?.inputs.first().copied().filter(|i| i.source < layer)
}

/// The bytes that a row stands for: of its nodes in the innermost layer, the first. So a member of a JSON object has its key, too.
pub fn place(store: Tree<'_>, chain: &[NodeRef]) -> Option<Extent> {
    let spans: Vec<Extent> = chain.iter().filter_map(|n| store.node(*n).ok()?.span).collect();
    let inner = spans.iter().map(|s| (depth(store, s.source), s.source)).max()?.1;
    spans.into_iter().find(|s| s.source == inner)
}

pub fn title(store: Tree<'_>, first: NodeRef, file: &str) -> String {
    if let Some(n) = own_name(store, first) {
        return n;
    }
    let Ok(Some(parent)) = store.parent(first) else { return file.to_string() };
    let v = store.node(first).ok();
    if store.kind_of(parent) == Ok("array") {
        return v.map(|v| v.ordinal.to_string()).unwrap_or_default();
    }
    // Any name further down the row, else what the parser calls such a node.
    let all = chain(store, first);
    if all.iter().skip(1).any(|n| layer(store, *n).is_some()) && layer(store, first) != layer(store, parent) {
        return "(content)".into();
    }
    match store.kind_of(first) {
        Ok("node") => store.node(first).map(|v| v.parser.id.to_string()).unwrap_or_default(),
        // A list with a title, as the tensors of a model.
        Ok("array") => heading(store, first).unwrap_or_else(|| "array".into()),
        Ok(kind) => kind.to_string(),
        Err(_) => String::new(),
    }
}

/// The formats that were opened in a row, from the outside to the inside.
fn formats(store: Tree<'_>, chain: &[NodeRef]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in chain {
        if let (Ok(Some(_)), Ok(v)) = (store.thunk(*n), store.node(*n)) {
            let name = store.formats.name(&v.parser);
            if out.last().is_none_or(|last| *last != name) {
                out.push(name);
            }
        }
    }
    out
}

fn children_line(store: Tree<'_>, n: NodeRef) -> Option<String> {
    let count = store.child_count(n).ok()?;
    if store.kind_of(n) != Ok("array") || count == 0 || count > 8 {
        return None;
    }
    let mut items = Vec::new();
    for c in store.children(n).ok()? {
        let v = store.node(c).ok()?;
        if store.child_count(c) != Ok(0) || !SCALARS.contains(&v.kind) {
            return None;
        }
        items.push(line(&v.value, 40));
    }
    Some(format!("[{}]", items.join(", ")))
}

/// The text of an array that is no member of anything: what it is a list of.
fn heading(store: Tree<'_>, n: NodeRef) -> Option<String> {
    match store.node(n).ok()?.value {
        t @ (Value::Text(_) | Value::EncodedText { .. }) => Some(name(&t, 300)).filter(|n| !n.is_empty()),
        _ => None,
    }
}

/// What an object that has only a number in a list says of itself: `MatMul mul` for an operator.
fn says(store: Tree<'_>, n: NodeRef) -> Option<String> {
    const MEMBERS: usize = 32;
    let mut found = [None, None, None];
    for m in store.children(n).ok()?.take(MEMBERS) {
        let Some(at) = own_name(store, m).and_then(|k| ["op_type", "name", "key"].iter().position(|w| *w == k)) else { continue };
        if let Ok(Some(c)) = store.child_at(m, 0) {
            let v = store.node(c).ok()?;
            if let (0, t @ (Value::Text(_) | Value::EncodedText { .. })) = (store.child_count(c).ok()?, &v.value) {
                found[at] = Some(name(t, 120)).filter(|s| !s.is_empty());
            }
        }
    }
    let [kind, name, key] = found;
    let parts: Vec<String> = kind.into_iter().chain(name.or(key)).collect();
    (!parts.is_empty()).then(|| parts.join("  "))
}

fn brief(store: Tree<'_>, chain: &[NodeRef]) -> String {
    if chain.len() == 1 && store.kind_of(chain[0]) == Ok("array") && heading(store, chain[0]).is_some() {
        return String::new();
    }
    if let Some(s) = chain.last().filter(|n| store.kind_of(**n) == Ok("object") && own_name(store, chain[0]).is_none()).and_then(|n| says(store, *n)) {
        return cut(&s, 120);
    }
    let Some(v) = chain.last().and_then(|n| store.node(*n).ok()) else { return String::new() };
    if SCALARS.contains(&v.kind) && chain.len() > 1 || store.kind_of(chain[0]) != Ok("member") && !matches!(v.value, Value::Map(_) | Value::Null) {
        return line(&v.value, 120);
    }
    if let Some(l) = children_line(store, v.node) {
        return cut(&l, 120);
    }
    for v in chain.iter().rev().filter_map(|n| store.node(*n).ok()) {
        if let (Some(dtype), Some(Value::List(shape))) = (get(&v.value, "dtype"), get(&v.value, "shape")) {
            let shape: Vec<String> = shape.iter().map(|d| line(d, 20)).collect();
            return cut(&format!("{} {}", name(dtype, 20), shape.join("×")), 120);
        }
        if let Some(x) = get(&v.value, "value") {
            return line(x, 120);
        }
    }
    String::new()
}

pub fn node_id(n: NodeRef) -> Json {
    json!([num(n.id), num(n.generation)])
}

pub fn range(e: Extent) -> Json {
    json!([num(e.offset), num(e.length)])
}

/// One row, as the views get it.
pub fn row(store: Tree<'_>, first: NodeRef, file: &str) -> Json {
    let chain = chain(store, first);
    let last = *chain.last().unwrap_or(&first);
    let place = place(store, &chain);
    let views: Vec<_> = chain.iter().filter_map(|n| store.node(*n).ok()).collect();
    let error = chain.iter().rev().find_map(|n| store.errors(*n).ok()?.first().map(|(_, e)| cut(&format!("{}: {}", e.code, e.message), 300)));
    let state = if views.iter().any(|v| v.failed) {
        "failed"
    } else if store.node(last).is_ok_and(|v| !v.loaded) {
        "closed"
    } else if views.iter().any(|v| v.truncated) {
        "cut"
    } else {
        "open"
    };
    json!({
        "node": node_id(first),
        "name": title(store, first, file),
        "kind": store.kind_of(first).unwrap_or(""),
        "formats": formats(store, &chain),
        "brief": brief(store, &chain),
        "children": store.child_count(last).unwrap_or(0),
        "state": state,
        "error": error,
        "layer": place.map(|p| num(p.source)),
        "depth": place.map(|p| depth(store, p.source)),
        "range": place.map(range),
    })
}
