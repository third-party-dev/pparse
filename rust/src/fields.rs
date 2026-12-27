//! Where the values of a row were read (spec/fields.md in pparse). Asked for one row at a time and kept beside the parse, never in it.

use crate::rows::{self, Tree, node_id, range};
use crate::value::{self, num};
use pparse_core::{Extent, FieldOwned, NodeRef, PathOwned};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::rc::Rc;

/// The fields of the nodes in one row, each with the node that has it.
pub type Fields = Rc<Vec<(NodeRef, FieldOwned)>>;

/// How many rows are remembered.
const MOST: usize = 2000;

/// What was asked already, by row.
#[derive(Default)]
pub struct Known {
    rows: BTreeMap<(u64, u64), Fields>,
}

impl Known {
    pub fn get(&self, row: NodeRef) -> Option<Fields> {
        self.rows.get(&(row.id, row.generation)).cloned()
    }

    pub fn put(&mut self, row: NodeRef, f: Fields) {
        if self.rows.len() >= MOST {
            self.rows.clear();
        }
        self.rows.insert((row.id, row.generation), f);
    }
}

/// The place of a field as text: `pax.mtime`, `shape[0]`.
fn path(p: &[PathOwned]) -> String {
    let mut out = String::new();
    for s in p {
        match s {
            PathOwned::Key(k) if out.is_empty() => out = value::cut(k, 200),
            PathOwned::Key(k) => out = format!("{out}.{}", value::cut(k, 200)),
            PathOwned::Item(i) => out = format!("{out}[{i}]"),
        }
    }
    out
}

/// A field for the views. `i` is its number in the row, `key` the line of the value that it belongs to.
pub fn told(tree: Tree, i: usize, (node, f): &(NodeRef, FieldOwned)) -> Json {
    let v = tree.node(*node).ok();
    let at = f.path.as_ref().and_then(|p| {
        let mut v = &v.as_ref()?.value;
        for s in p {
            v = match (s, v) {
                (PathOwned::Key(k), pparse_cbor::Value::Map(m)) => &m.iter().find(|(x, _)| *x == pparse_cbor::Value::Text(k))?.1,
                (PathOwned::Item(i), pparse_cbor::Value::List(l)) => l.get(*i as usize)?,
                _ => return None,
            };
        }
        Some(value::line(v, 200))
    });
    let key = f.path.as_ref().and_then(|p| if let Some(PathOwned::Key(k)) = p.first() { Some(value::name(&pparse_cbor::Value::Text(k), 200)) } else { None });
    json!({"i": i, "node": node_id(*node), "name": value::cut(&f.name, 200), "path": f.path.as_ref().map(|p| path(p)), "key": key, "value": at, "layer": num(f.span.source), "range": range(f.span)})
}

pub fn has(f: &FieldOwned, layer: u64, offset: u64) -> bool {
    let Extent { source, offset: at, length } = f.span;
    source == layer && offset >= at && offset - at < length
}

/// The row and those above it up to `top`, the narrowest first; `top` itself is left out.
pub fn up_to(tree: Tree, node: NodeRef, top: NodeRef) -> Vec<NodeRef> {
    let mut out = Vec::new();
    let mut n = Some(node);
    while let Some(x) = n.filter(|x| *x != top && out.len() < 1000) {
        let row = rows::row_of(tree, x);
        if out.last() != Some(&row) {
            out.push(row);
        }
        n = tree.parent(x).ok().flatten();
    }
    out
}
