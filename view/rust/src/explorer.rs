//! Namespace names grouped for display. Exact names remain on objects.
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Fold {
    Auto,
    Slash,
    Dot,
    Both,
    None,
}

impl Fold {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "auto" => Ok(Self::Auto),
            "/" => Ok(Self::Slash),
            "." => Ok(Self::Dot),
            "both" => Ok(Self::Both),
            "none" => Ok(Self::None),
            _ => Err("fold must be auto, /, ., both or none".into()),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto", Self::Slash => "/", Self::Dot => ".",
            Self::Both => "both", Self::None => "none",
        }
    }

    fn delimiter(self, c: char) -> bool {
        match self {
            Self::Slash => c == '/',
            Self::Dot => c == '.',
            Self::Both => c == '/' || c == '.',
            _ => false,
        }
    }
}

/// A folder may also contain objects with exactly the folder's prefix as their name.
#[derive(Default, Debug)]
pub struct Names {
    pub objects: Vec<usize>,
    pub children: BTreeMap<String, Names>,
}

impl Names {
    /// Names are split after delimiters, retaining every byte, including empty segments.
    /// Beyond 64 segments the rest is kept as one segment.
    pub fn build(names: &[String], requested: Fold) -> (Self, Fold) {
        let sample = &names[..names.len().min(256)];
        let folded = sample.iter().filter(|name| name.contains(['/', '.'])).count();
        let fold = if requested == Fold::Auto {
            if !sample.is_empty() && folded * 2 >= sample.len() { Fold::Both } else { Fold::None }
        } else { requested };
        let mut root = Self::default();
        for (index, name) in names.iter().enumerate() {
            let mut node = &mut root;
            let mut start = 0;
            let mut depth = 0;
            for (at, c) in name.char_indices() {
                if fold.delimiter(c) && depth < 63 {
                    let end = at + c.len_utf8();
                    node = node.children.entry(name[start..end].to_string()).or_default();
                    start = end;
                    depth += 1;
                }
            }
            if start < name.len() || name.is_empty() {
                node = node.children.entry(name[start..].to_string()).or_default();
            }
            node.objects.push(index);
        }
        fn attach_objects(node: &mut Names) {
            let prefixes: Vec<_> = node.children.keys().filter_map(|prefix| {
                let base = prefix.strip_suffix('/').or_else(|| prefix.strip_suffix('.'))?;
                node.children.get(base).filter(|child| child.children.is_empty())
                    .map(|_| (prefix.clone(), base.to_string()))
            }).collect();
            for (prefix, base) in prefixes {
                if let Some(object) = node.children.remove(&base) {
                    node.children.get_mut(&prefix).unwrap().objects.extend(object.objects);
                }
            }
            for child in node.children.values_mut() {
                child.objects.sort_unstable();
                attach_objects(child);
            }
        }
        attach_objects(&mut root);
        (root, fold)
    }

    pub fn page(&self, start: usize, count: usize) -> impl Iterator<Item = (&String, &Names)> {
        self.children.iter().skip(start).take(count.min(1000))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_names_and_duplicate_order_survive_folding() {
        let input: Vec<String> = ["a//b", "a/../b", "/a", "a/", "a", "a", "a.weight"]
            .iter().map(|s| s.to_string()).collect();
        let (tree, _) = Names::build(&input, Fold::Both);
        fn visit(node: &Names, prefix: String, out: &mut Vec<(usize, String)>) {
            out.extend(node.objects.iter().map(|i| (*i, prefix.clone())));
            for (part, child) in &node.children {
                visit(child, format!("{prefix}{part}"), out);
            }
        }
        let mut found = Vec::new();
        visit(&tree, String::new(), &mut found);
        found.sort_by_key(|v| v.0);
        assert_eq!(found.iter().map(|value| value.0).collect::<Vec<_>>(), (0..input.len()).collect::<Vec<_>>());
        for (index, prefix) in found {
            if index != 4 && index != 5 { assert_eq!(prefix, input[index]); }
        }
        assert_eq!(tree.children["a."].objects, [4, 5]);
        assert_eq!(tree.page(1, 2).count(), 2);
    }

    #[test]
    fn large_namespaces_page_without_losing_names() {
        let names: Vec<_> = (0..10_000).map(|i| format!("layer.{i}.weight")).collect();
        for fold in [Fold::None, Fold::Slash, Fold::Dot, Fold::Both] {
            let (tree, _) = Names::build(&names, fold);
            if fold == Fold::None || fold == Fold::Slash {
                assert_eq!(tree.page(9000, 5000).count(), 1000);
                assert_eq!(tree.page(10_000, 1).count(), 0);
            } else {
                assert_eq!(tree.children["layer."].children.len(), 10_000);
            }
        }
    }

    #[test]
    fn deep_names_are_bounded_and_auto_is_deterministic() {
        let name = "x/".repeat(10000);
        let (tree, fold) = Names::build(&[name.clone()], Fold::Auto);
        assert_eq!(fold, Fold::Both);
        let mut node = &tree;
        let mut depth = 0;
        let mut restored = String::new();
        while let Some((part, child)) = node.children.first_key_value() {
            restored.push_str(part);
            node = child;
            depth += 1;
        }
        assert!(depth <= 64);
        assert_eq!(restored, name);
        assert_eq!(Names::build(&["weight".into()], Fold::Auto).1, Fold::None);
    }
}

use crate::{engine::Engine, rows::{self, Tree}, value};
use pparse_cbor::Value;
use pparse_core::NodeRef;
use serde_json::{Value as Json, json};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind { Mount, Fold, Object, NodeTree, Field }

/// A session-local path, with separate identity for the parse-tree appearance.
pub struct Entry {
    pub node: NodeRef,
    pub kind: Kind,
    pub prefix: Vec<String>,
}

impl Entry {
    pub fn id(&self) -> Json {
        json!([rows::node_id(self.node), match self.kind {
            Kind::Mount => "mount", Kind::Fold => "fold", Kind::Object => "object",
            Kind::NodeTree => "node-tree", Kind::Field => "field",
        }, self.prefix])
    }

    pub fn parse(id: &Json) -> Result<Self, String> {
        let a = id.as_array().ok_or("invalid Explorer ID")?;
        if a.len() != 3 { return Err("invalid Explorer ID".into()); }
        let node = a[0].as_array().filter(|n| n.len() == 2).ok_or("invalid Explorer node")?;
        let number = |value: &Json| value.as_u64().or_else(|| value.as_str()?.parse().ok());
        let node = NodeRef { id: number(&node[0]).ok_or("invalid node ID")?, generation: number(&node[1]).ok_or("invalid generation")? };
        let kind = match a[1].as_str() {
            Some("mount") => Kind::Mount, Some("fold") => Kind::Fold,
            Some("object") => Kind::Object, Some("node-tree") => Kind::NodeTree,
            Some("field") => Kind::Field, _ => return Err("invalid Explorer kind".into()),
        };
        let prefix = a[2].as_array().ok_or("invalid Explorer prefix")?.iter()
            .map(|v| v.as_str().map(str::to_string).ok_or_else(|| "invalid prefix segment".to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        if prefix.len() > 64 { return Err("Explorer prefix is too deep".into()); }
        Ok(Self { node, kind, prefix })
    }
}

/// Projection over the existing store. It never resolves a path through a new parse.
#[derive(Default)]
pub struct Explorer {
    scopes: std::cell::RefCell<std::collections::HashMap<(NodeRef, Fold), Scope>>,
}

struct Scope {
    count: usize,
    names: Vec<(NodeRef, String)>,
    trie: Option<Names>,
    order: Vec<usize>,
    fold: Fold,
    occurrences: Vec<Option<Json>>,
    limited: bool,
}


pub(crate) fn exact(tree: Tree<'_>, node: NodeRef) -> Option<String> {
    let value = tree.node(node).ok()?.value;
    match value::get(&value, "name")? {
        Value::Text(name) => Some(name.to_string()),
        encoded @ Value::EncodedText { .. } => Some(value::name(encoded, usize::MAX / 8)),
        _ => None,
    }
}

impl Explorer {
    fn describe(engine: &Engine, tree: Tree<'_>, entry: &Entry, name: String, full: Option<String>) -> Json {
        let row = rows::row(tree, rows::row_of(tree, entry.node), "");
        let name = if entry.kind == Kind::Field { name } else { value::name(&Value::Text(&name), 300) };
        let address = if matches!(entry.kind, Kind::Fold | Kind::NodeTree) { None } else { engine.address(entry.node) };
        json!({
            "id": entry.id(), "kind": entry.id()[1], "name": name, "full": full,
            "unipath": address, "row": rows::node_id(entry.node),
            "children": if entry.kind == Kind::Fold { None } else { tree.child_count(entry.node).ok() },
            "state": row["state"], "occurrence": null, "mount": row["formats"],
            "fold": null, "size": row["range"][1],
        })
    }

    pub fn page(&self, engine: &Engine, tree: Tree<'_>, entry: Option<&Entry>, fold: Fold, start: usize, count: usize) -> Result<Json, String> {
        let root = Entry { node: engine.root, kind: Kind::Mount, prefix: Vec::new() };
        let Some(entry) = entry else {
            let name = engine.file.file_name().unwrap_or_default().to_string_lossy().to_string();
            let entries = if start == 0 && count > 0 { vec![Self::describe(engine, tree, &root, name, None)] } else { vec![] };
            return Ok(json!({"entries": entries, "total": 1}));
        };
        if !tree.is_current(entry.node) { return Err("this Explorer node is not there any more".into()); }
        let child_count = tree.child_count(entry.node).map_err(|e| format!("{e:?}"))?;
        let cached_count = if matches!(entry.kind, Kind::Mount | Kind::Fold | Kind::Object) {
            self.scopes.borrow().get(&(entry.node, fold)).filter(|scope| scope.count == child_count).map(|scope| scope.names.len())
        } else { None };
        let children: Vec<NodeRef> = if cached_count.is_some() { Vec::new() }
            else { tree.children(entry.node).map_err(|e| format!("{e:?}"))?.collect() };
        let names: Vec<(NodeRef, String)> = children.iter().filter_map(|node| exact(tree, *node).map(|name| (*node, name))).collect();
        let named_count = cached_count.unwrap_or(names.len());
        let namespace = named_count > 0
            && tree.node(entry.node).is_ok_and(|node| node.parser.id != "json" && node.parser.id != "pickle");
        let mut out = Vec::new();
        let mut used_fold = fold;
        let mut limited = false;
        let mut total = 0usize;
        let mut emit = |entry: &Entry, name: String, full: Option<String>, occurrence: Option<Json>| {
            if total >= start && out.len() < count.min(1000) {
                let mut described = Self::describe(engine, tree, entry, name, full);
                described["occurrence"] = occurrence.into();
                out.push(described);
            }
            total += 1;
        };
        if matches!(entry.kind, Kind::Mount | Kind::Object) && entry.prefix.is_empty() && namespace && named_count != child_count {
            let raw = Entry { node: entry.node, kind: Kind::NodeTree, prefix: Vec::new() };
            emit(&raw, "node-tree".into(), None, None);
            let ns = Entry { node: entry.node, kind: Kind::Mount, prefix: vec!["namespace".into()] };
            let address = engine.address(entry.node).unwrap_or_default();
            emit(&ns, address.rsplit('#').next().unwrap_or("namespace").into(), None, None);
        } else if namespace && matches!(entry.kind, Kind::Fold | Kind::Mount | Kind::Object) {
            let mut caches = self.scopes.borrow_mut();
            let key = (entry.node, fold);
            if caches.get(&key).is_none_or(|scope| scope.count != child_count) {
                if caches.len() >= 8 { caches.clear(); }
                let full: Vec<String> = names.iter().map(|(_, name)| name.clone()).collect();
                let bytes = full.iter().fold(0usize, |sum, name| sum.saturating_add(name.len()));
                let automatic = if fold == Fold::Auto && tree.node(entry.node).is_ok_and(|node| matches!(node.parser.id, "tar" | "zip")) {
                    let sample = &full[..full.len().min(256)];
                    if sample.iter().filter(|name| name.contains('/')).count() * 2 >= sample.len() { Fold::Slash } else { Fold::None }
                } else { fold };
                let segments = full.iter().fold(0usize, |sum, name| {
                    sum.saturating_add(name.chars().filter(|c| *c == '/' || *c == '.').count().min(63) + 1)
                });
                let limited = bytes.saturating_add(segments.saturating_mul(128)) > 32 * 1024 * 1024;
                let bounded = if limited { Fold::None } else { automatic };
                let (trie, used) = if bounded == Fold::None { (None, Fold::None) }
                    else { let (trie, used) = Names::build(&full, bounded); (Some(trie), used) };
                let mut order: Vec<_> = (0..names.len()).collect();
                order.sort_unstable_by(|a, b| names[*a].1.cmp(&names[*b].1).then(a.cmp(b)));
                let mut totals = std::collections::HashMap::new();
                for (_, name) in &names { *totals.entry(name.clone()).or_insert(0usize) += 1; }
                let mut indices = std::collections::HashMap::new();
                let occurrences = names.iter().map(|(_, name)| {
                    let index = indices.entry(name.clone()).or_insert(0usize);
                    *index += 1;
                    let total = totals[name];
                    (total > 1).then(|| json!({"index": *index, "total": total, "current": *index == total}))
                }).collect();
                caches.insert(key, Scope { count: child_count, names, trie, order, fold: used, occurrences, limited });
            }
            let cached = &caches[&key];
            let names = &cached.names;
            if cached.trie.is_none() {
                if entry.kind == Kind::Fold && !entry.prefix.is_empty() { return Err("fold prefix is no longer present".into()); }
                let entries: Vec<_> = cached.order.iter().skip(start).take(count.min(1000)).map(|index| {
                    let (node, name) = &cached.names[*index];
                    let entry = Entry { node: *node, kind: Kind::Object, prefix: Vec::new() };
                    let mut described = Self::describe(engine, tree, &entry, name.clone(), Some(name.clone()));
                    described["occurrence"] = cached.occurrences[*index].clone().into();
                    described["fold"] = json!(cached.fold.label());
                    described
                }).collect();
                return Ok(json!({"entries": entries, "total": cached.names.len(), "fold": cached.fold.label(), "partial": cached.limited}));
            }
            let mut scope = cached.trie.as_ref().unwrap();
            let prefix = if entry.kind == Kind::Mount { &[][..] } else { &entry.prefix[..] };
            for part in prefix { scope = scope.children.get(part).ok_or("fold prefix is no longer present")?; }
            used_fold = cached.fold;
            limited = cached.limited;
            for (part, child) in &scope.children {
                let mut prefix = prefix.to_vec();
                prefix.push(part.clone());
                if !child.children.is_empty() {
                    emit(&Entry { node: entry.node, kind: Kind::Fold, prefix }, part.clone(), None, None);
                } else {
                    for index in &child.objects {
                        let (node, name) = &names[*index];
                        emit(&Entry { node: *node, kind: Kind::Object, prefix: Vec::new() }, part.clone(), Some(name.clone()), cached.occurrences[*index].clone());
                    }
                }
            }
            // Objects whose exact name is also a prefix stay reachable alongside the child folds.
            for index in &scope.objects {
                let (node, name) = &names[*index];
                emit(&Entry { node: *node, kind: Kind::Object, prefix: Vec::new() }, name.clone(), Some(name.clone()), cached.occurrences[*index].clone());
            }
        } else {
            for child in children {
                let raw = entry.kind == Kind::NodeTree || entry.kind == Kind::Field && entry.prefix.first().is_some_and(|part| part == "raw");
                let begins = |node| tree.thunk(node).ok().flatten().is_some_and(|thunk| thunk.init_state == Value::Null);
                let node = if raw { child } else {
                    rows::chain(tree, child).into_iter().find(|node| begins(*node)).unwrap_or(child)
                };
                let changes_layer = tree.node(node).ok().and_then(|node| node.span).zip(tree.node(entry.node).ok().and_then(|node| node.span))
                    .is_some_and(|(child, parent)| child.source != parent.source);
                let kind = if !raw && (begins(node) || changes_layer) { Kind::Mount } else { Kind::Field };
                let row = rows::row(tree, child, "");
                let prefix = if raw { vec!["raw".into()] } else { Vec::new() };
                emit(&Entry { node, kind, prefix }, row["name"].as_str().unwrap_or("").into(), None, None);
            }
        }
        for entry in &mut out {
            entry["fold"] = json!(used_fold.label());
            if entry["kind"] == "fold" {
                let id = Entry::parse(&entry["id"])?;
                let caches = self.scopes.borrow();
                if let Some(cached) = caches.get(&(id.node, fold)) {
                    let Some(mut branch) = cached.trie.as_ref() else { continue };
                    for part in &id.prefix { branch = branch.children.get(part).ok_or("fold is no longer present")?; }
                    entry["objects"] = json!(branch.objects.len());
                    if let Some(index) = branch.objects.last() {
                        entry["row"] = rows::node_id(cached.names[*index].0);
                    }
                }
            }
        }
        Ok(json!({"total": total, "entries": out, "fold": used_fold.label(), "partial": limited}))
    }
}
