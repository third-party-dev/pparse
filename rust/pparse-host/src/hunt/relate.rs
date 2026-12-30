//! Which files belong together (spec/hunting.md, "Relating findings"). The host makes the list of what is in a folder or a container and reads
//! the fields that name files; the plugin `hunt` does the rest.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use pparse_core::{Driver, Extent, NodeRef, OwnById, ScanPolicy, Scanner, Store};
use pparse_platform::{PluginSet, Registry, SourceSet};

use super::report::{Form, Record, shown};
use super::*;

const MAX_FILES: usize = 65_536;
const MAX_LIST: usize = 16 << 20;
/// What is read to get the names in a file.
const MAX_FILE: u64 = 64 << 20;
const MAX_NODES: usize = 100_000;
const MAX_NAMES: usize = 10_000;

pub type Parse = Driver<PluginSet, SourceSet, ScanPolicy>;

/// Who a row is about: a record that was written, or a content that gets its number later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Who {
    Id(u64),
    Node(NodeRef),
}

/// A file in a list.
#[derive(Clone, Debug)]
pub struct Row {
    pub who: Who,
    pub path: Vec<u8>,
    pub formats: Vec<String>,
    pub names: Option<Vec<(String, String)>>,
    /// What is in it that says itself which group it belongs to.
    pub ids: Vec<Id>,
}

/// What a finding says of itself and of the group that it is in.
#[derive(Clone, Debug, PartialEq)]
pub struct Id {
    format: String,
    id: String,
    group: String,
    age: u64,
    needs: Vec<String>,
    /// It is in a part of the file.
    inside: bool,
}

/// Files that belong together, by their rows.
#[derive(Clone, Debug, Default)]
pub struct Group {
    pub format: String,
    pub anchor: usize,
    pub by: Vec<String>,
    pub members: Vec<usize>,
    pub missing: Vec<String>,
    pub outside: Vec<String>,
    pub left: [u64; 4],
    /// What all of them have in common, if they say so themselves.
    pub group: Option<String>,
    /// Files with an id that another has, too.
    pub copies: Vec<usize>,
}

/// The groups of a folder or a container, and how many files did not fit into its list.
#[derive(Clone, Debug, Default)]
pub struct Related {
    pub rows: Vec<Row>,
    pub groups: Vec<Group>,
    pub left: u64,
}

fn field<'v, 'a>(v: &'v Value<'a>, name: &str) -> Option<&'v Value<'a>> {
    let Value::Map(pairs) = v else { return None };
    pairs.iter().find(|(k, _)| *k == Value::Text(name)).map(|(_, v)| v)
}

fn text(v: Option<&Value>) -> Option<String> {
    if let Some(Value::Text(t)) = v { Some(t.to_string()) } else { None }
}

fn below(store: &Store, n: NodeRef, kind: &str) -> Vec<NodeRef> {
    store.children(n).map(|c| c.filter(|c| store.node(*c).is_ok_and(|v| v.kind == kind)).collect()).unwrap_or_default()
}

/// What can be behind a format in its own file: GGUF fills its last tensor up, and says nowhere that it does.
const PADDING: u64 = 4096;

/// Is `part` all of `space`, but for some zeros at the end?
fn covers(driver: &mut Parse, part: Extent, space: Extent) -> bool {
    let left = space.length.saturating_sub(part.length);
    (part.source, part.offset) == (space.source, space.offset)
        && part.length <= space.length
        && left < PADDING
        && (left == 0 || driver.read_range(Extent { offset: part.offset + part.length, length: left, ..part }).iter().all(|b| *b == 0))
}

/// The formats of a finding for all of `space`, and the names in it.
fn row(driver: &mut Parse, scanner: &Scanner, who: Who, path: &[u8], space: NodeRef, range: Option<Extent>) -> Row {
    let mut out = Row { who, path: path.to_vec(), formats: Vec::new(), names: Some(Vec::new()), ids: Vec::new() };
    for f in below(&driver.store, space, "finding") {
        let Some((part, whole)) = driver.store.node(f).ok().and_then(|v| v.span).zip(range) else { continue };
        if !covers(driver, part, whole) {
            continue;
        }
        let Ok(v) = driver.store.node(f) else { continue };
        if text(field(&v.value, "confidence")).is_none_or(|c| c == "weak") {
            continue;
        }
        let formats: Vec<String> = ["format", "on"].iter().filter_map(|k| text(field(&v.value, k))).collect();
        let roles: BTreeSet<&str> = formats
            .iter()
            .filter_map(|f| scanner.entry(f))
            .flat_map(|e| e.claims.iter().filter(|c| !c.by_name))
            .flat_map(|c| c.members.iter().map(|(role, _)| role.as_str()))
            .collect();
        let length = v.span.map_or(0, |s| s.length);
        out.formats.extend(formats);
        if !roles.is_empty() {
            let more = if length <= MAX_FILE { names(driver, f, &roles) } else { None };
            out.names = out.names.zip(more).map(|(a, b)| [a, b].concat());
        }
    }
    out
}

/// The distinct texts in these fields, from all nodes that the parser of a finding made.
fn names(driver: &mut Parse, finding: NodeRef, roles: &BTreeSet<&str>) -> Option<Vec<(String, String)>> {
    let top = driver.store.children(finding).ok()?.next()?;
    driver.policy_mut().depth = None;
    // What can be read of a damaged file says something, too.
    let _ = driver.load_all(top);
    let (store, mut seen, mut nodes) = (&driver.store, BTreeSet::new(), 0);
    let _ = store.walk(top, |n, _| {
        nodes += 1;
        if let Ok(v) = store.node(n) {
            for role in roles {
                if let Some(name) = text(field(&v.value, role)).filter(|_| seen.len() <= MAX_NAMES) {
                    seen.insert((role.to_string(), name));
                }
            }
        }
        nodes <= MAX_NODES && seen.len() <= MAX_NAMES
    });
    (nodes <= MAX_NODES && seen.len() <= MAX_NAMES).then(|| seen.into_iter().collect())
}

type Firsts = BTreeMap<(u64, u64, u64), NodeRef>;

/// The content that was looked at for this one, and its range.
fn like(store: &Store, firsts: &Firsts, c: NodeRef) -> (NodeRef, Option<Extent>) {
    let Ok(v) = store.node(c) else { return (c, None) };
    let same = field(&v.value, "same").and_then(place);
    match same.and_then(|r| firsts.get(&(r.source, r.offset, r.length))) {
        Some(n) => (*n, same),
        None => (c, v.span),
    }
}

/// What the findings in a space say of themselves and of the group that they are in, and also those in the parts of a disk.
fn ids(store: &Store, scanner: &Scanner, firsts: &Firsts, space: NodeRef, inside: bool) -> Vec<Id> {
    let mut out = Vec::new();
    for f in below(store, space, "finding") {
        let Ok(v) = store.node(f) else { continue };
        if text(field(&v.value, "confidence")).is_none_or(|c| c == "weak") {
            continue;
        }
        let Some(format) = text(field(&v.value, "format")) else { continue };
        if let Some(e) = scanner.entry(&format) {
            out.extend(e.claims.iter().find_map(|c| c.by_id.as_ref()).and_then(|by| id(store, f, &e.name, by, inside)));
        }
        if scanner.driver("dev", &format).is_some() {
            for c in below(store, f, "content") {
                out.extend(ids(store, scanner, firsts, like(store, firsts, c).0, true));
            }
        }
    }
    out
}

fn id(store: &Store, finding: NodeRef, format: &str, by: &OwnById, inside: bool) -> Option<Id> {
    let top = store.children(finding).ok()?.next()?;
    let v = store.node(top).ok()?.value;
    let age = match by.age.as_deref().and_then(|a| field(&v, a)) {
        Some(Value::Int(n)) => u64::try_from(*n).unwrap_or(0),
        _ => 0,
    };
    let needs = if let Some(Value::List(l)) = field(&v, &by.needs) { l.iter().filter_map(|n| text(Some(n))).collect() } else { Vec::new() };
    Some(Id { format: format.into(), id: text(field(&v, &by.id))?, group: text(field(&v, &by.group))?, age, needs, inside })
}

/// The range that `same` names.
fn place(v: &Value) -> Option<Extent> {
    let Value::List(l) = v else { return None };
    let mut n = l.iter().map(|n| if let Value::Int(n) = n { u64::try_from(*n).ok() } else { None });
    Some(Extent { source: n.next()??, offset: n.next()??, length: n.next()?? })
}

/// What a container holds. `left`: how much of that is behind a limit.
pub struct List {
    pub of: NodeRef,
    pub rows: Vec<Row>,
    pub left: u64,
}

/// The row of a file, and for each container in it the rows of what it holds.
pub fn gather(driver: &mut Parse, scanner: &Scanner, root: NodeRef, id: u64, path: &[u8]) -> (Row, Vec<List>) {
    let span = driver.store.node(root).ok().and_then(|v| v.span);
    let mut own = row(driver, scanner, Who::Id(id), path, root, span);
    let mut lists = Vec::new();
    // What an equal content is was found at the first one.
    let mut firsts = BTreeMap::new();
    let _ = driver.store.walk(root, |n, _| {
        let Ok(v) = driver.store.node(n) else { return false };
        if let ("content", Some(r), None) = (v.kind, v.span, field(&v.value, "same")) {
            firsts.insert((r.source, r.offset, r.length), n);
        }
        n == root || matches!(v.kind, "content" | "finding")
    });
    own.ids = ids(&driver.store, scanner, &firsts, root, false);
    let mut spaces = vec![root];
    while let Some(space) = spaces.pop() {
        for f in below(&driver.store, space, "finding") {
            let contents = below(&driver.store, f, "content");
            let mut rows: Vec<Row> = Vec::new();
            let disk = driver.store.node(f).ok().and_then(|v| text(field(&v.value, "format"))).is_some_and(|f| scanner.driver("dev", &f).is_some());
            for c in &contents {
                let Ok(v) = driver.store.node(*c) else { continue };
                let (like, range) = like(&driver.store, &firsts, *c);
                let own = ids(&driver.store, scanner, &firsts, like, false);
                let name = match (field(&v.value, "name"), field(&v.value, "at")) {
                    (Some(Value::Text(t)), _) => t.as_bytes().to_vec(),
                    (Some(Value::Bytes(b)), _) => b.to_vec(),
                    (_, Some(Value::List(at))) if disk && !own.is_empty() => {
                        let at: Vec<String> = at.iter().map(|n| if let Value::Int(n) = n { n.to_string() } else { String::new() }).collect();
                        format!("(part {})", at.join(".")).into_bytes()
                    }
                    _ => continue,
                };
                rows.push(Row { ids: own, ..row(driver, scanner, Who::Node(*c), &name, like, range) });
            }
            if rows.len() > 1 || rows.iter().any(|r| !r.ids.is_empty()) {
                let number = |k| if let Ok(Some(Value::Int(n))) = driver.store.node(f).as_ref().map(|v| field(&v.value, k)) { *n as u64 } else { 0 };
                let unread = contents.iter().filter(|c| driver.store.node(**c).is_ok_and(|v| field(&v.value, "not_examined").is_some())).count() as u64;
                lists.push(List { of: f, left: number("not_examined").saturating_sub(unread), rows });
            }
            spaces.extend(contents);
        }
    }
    (own, lists)
}

fn said(i: &Id) -> Value<'_> {
    let needs = i.needs.iter().map(|n| Value::Text(n)).collect();
    Value::List(vec![Value::Text(&i.format), Value::Text(&i.id), Value::Text(&i.group), Value::Int(i.age.into()), Value::List(needs), Value::Bool(i.inside)])
}

/// The list as the plugin reads it, and how many files are in it.
fn encode(rows: &[Row], scanner: &Scanner) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    fn some(t: &[String]) -> Value<'_> {
        Value::List(t.iter().map(|t| Value::Text(t)).collect())
    }
    fn pairs(p: &[(String, String)]) -> Value<'_> {
        Value::List(p.iter().map(|(a, b)| Value::List(vec![Value::Text(a), Value::Text(b)])).collect())
    }
    let formats: BTreeSet<&String> = rows.iter().flat_map(|r| &r.formats).collect();
    for e in formats.into_iter().filter_map(|f| scanner.entry(f)).filter(|e| !e.claims.is_empty()) {
        let claims = e.claims.iter().map(|c| Value::List(vec![Value::Text(&c.anchor), pairs(&c.members), some(&c.required), Value::Bool(c.by_name), c.parts.as_deref().map_or(Value::Null, Value::Text)]));
        encode_value(&mut out, &Value::List(vec![Value::Text("claims"), Value::Text(&e.name), Value::List(claims.collect())]));
    }
    if out.is_empty() && rows.iter().all(|r| r.ids.is_empty()) {
        return (out, 0);
    }
    for (n, r) in rows.iter().enumerate() {
        let before = out.len();
        let path = std::str::from_utf8(&r.path).map_or(Value::Bytes(&r.path), Value::Text);
        let mut one = vec![Value::Text("file"), path, some(&r.formats), r.names.as_deref().map_or(Value::Null, pairs)];
        if !r.ids.is_empty() {
            one.push(Value::List(r.ids.iter().map(said).collect()));
        }
        encode_value(&mut out, &Value::List(one));
        if n == MAX_FILES || out.len() > MAX_LIST {
            out.truncate(before);
            return (out, n);
        }
    }
    (out, rows.len())
}

/// Relate the files of one folder or container.
pub fn relate(reg: &Registry, scanner: &Scanner, set: PluginSet, mut rows: Vec<Row>, more: u64) -> (Related, PluginSet) {
    for r in &mut rows {
        while r.path.starts_with(b"./") {
            r.path.drain(..2);
        }
    }
    rows.retain(|r| !r.path.is_empty() && !r.path.ends_with(b"/"));
    rows.sort_by(|a, b| a.path.cmp(&b.path));
    rows.dedup_by(|b, a| a.path == b.path);
    let (list, files) = encode(&rows, scanner);
    if list.is_empty() {
        return (Related::default(), set);
    }
    let left = more + (rows.len() - files) as u64;
    let Some(chosen) = scanner.match_for("relate") else { return (Related::default(), set) };
    let (mut store, mut sources) = (Store::new(), SourceSet::new());
    let length = list.len() as u64;
    let Ok(source) = sources.add_bytes(&mut store, "", list) else { return (Related::default(), set) };
    let mut driver = Driver::new(store, set, sources, ScanPolicy::default(), Default::default());
    let data = reg.profile(&chosen.name).and_then(|p| p.data());
    let root = scanner.open(&mut driver, &chosen, Extent { source, offset: 0, length }, &mut |_: &str| data.clone()).map(|(n, _)| n);
    let mut groups = Vec::new();
    if let Ok(root) = root {
        let _ = driver.load_all(root);
        for n in below(&driver.store, root, "group") {
            let Ok(v) = driver.store.node(n) else { continue };
            let items = |k| if let Some(Value::List(l)) = field(&v.value, k) { &l[..] } else { &[] };
            let number = |v: &Value| if let Value::Int(n) = v { usize::try_from(*n).ok() } else { None };
            let names = |k| items(k).iter().filter_map(|p| if let Value::List(p) = p { text(p.get(1)) } else { None }).collect();
            let left = field(&v.value, "left");
            groups.push(Group {
                format: text(field(&v.value, "format")).unwrap_or_default(),
                anchor: field(&v.value, "anchor").and_then(number).unwrap_or(0),
                by: items("by").iter().filter_map(|b| text(Some(b))).collect(),
                members: items("members").iter().filter_map(number).collect(),
                missing: names("missing"),
                outside: names("outside"),
                group: text(field(&v.value, "group")),
                copies: items("copies").iter().filter_map(number).collect(),
                left: ["members", "missing", "outside", "copies"].map(|k| left.and_then(|l| field(l, k)).and_then(number).unwrap_or(0) as u64),
            });
        }
    }
    let (_, set, _) = driver.into_parts();
    (Related { rows, groups, left }, set)
}

impl Related {
    /// The groups as they are printed. `id`: the number of the record that a row is about.
    pub fn print(&self, form: Form, depth: usize, parent: &str, id: &dyn Fn(&Who) -> String) -> String {
        let mut out = String::new();
        for g in &self.groups {
            let row = |i: usize| self.rows.get(i).map_or(String::new(), |r| id(&r.who));
            if form == Form::Json {
                let mut r = Record::new("group", "");
                r.text("parent", parent);
                r.text("format", &g.format);
                r.text("anchor", &row(g.anchor));
                r.words("by", &g.by.iter().map(String::as_str).collect::<Vec<_>>());
                let members: Vec<String> = g.members.iter().map(|i| row(*i)).collect();
                r.words("members", &members.iter().map(String::as_str).collect::<Vec<_>>());
                r.words("missing", &g.missing.iter().map(String::as_str).collect::<Vec<_>>());
                r.words("outside", &g.outside.iter().map(String::as_str).collect::<Vec<_>>());
                if let Some(group) = &g.group {
                    r.text("group", group);
                }
                let copies: Vec<String> = g.copies.iter().map(|i| row(*i)).collect();
                r.words("copies", &copies.iter().map(String::as_str).collect::<Vec<_>>());
                for (k, n) in ["members_left", "missing_left", "outside_left", "copies_left"].into_iter().zip(g.left) {
                    r.maybe(k, Some(n).filter(|n| *n > 0));
                }
                out += &r.end();
                continue;
            }
            // The first part is one of them.
            let parts = g.by.iter().any(|b| b == "parts");
            let there = g.members.len() as u64 + g.left[0] + parts as u64;
            let missing = g.missing.len() as u64 + g.left[1];
            let word = if parts { "parts" } else if there + missing == 1 { "file" } else { "files" };
            let how = if parts { "" } else { "with " };
            let count = if missing > 0 { format!("{how}{there} of {} {word}", there + missing) } else { format!("{how}{there} {word}") };
            let anchor = self.rows.get(g.anchor).map_or(String::new(), |r| shown(&r.path));
            let bytes = |n: &[String]| -> Vec<Vec<u8>> { n.iter().map(|n| n.as_bytes().to_vec()).collect() };
            let copies: Vec<Vec<u8>> = g.copies.iter().filter_map(|i| self.rows.get(*i)).map(|r| r.path.clone()).collect();
            if form == Form::List {
                let _ = write!(out, "# group: {anchor}: {}, {count}", g.format);
                for (word, names) in [("missing", bytes(&g.missing)), ("not followed", bytes(&g.outside)), ("copies", copies)] {
                    if !names.is_empty() {
                        let _ = write!(out, "; {word}: {}", names.iter().map(|n| shown(n)).collect::<Vec<_>>().join(", "));
                    }
                }
                out.push('\n');
                continue;
            }
            let pad = 2 * depth;
            let _ = writeln!(out, "{:pad$}group: {anchor}: {}, {count}", "", g.format);
            for (word, names, left) in [
                ("missing", bytes(&g.missing), g.left[1]),
                ("leads out of here, and is not followed", bytes(&g.outside), g.left[2]),
                ("has the same id as another, so neither is used", copies, g.left[3]),
            ] {
                for n in names.iter().take(SHOWN) {
                    let _ = writeln!(out, "{:pad$}  {}: {word}", "", shown(n));
                }
                let more = names.len().saturating_sub(SHOWN) as u64 + left;
                if more > 0 {
                    let _ = writeln!(out, "{:pad$}  {more} more: {word}", "");
                }
            }
        }
        if self.left > 0 {
            if form == Form::Json {
                let mut r = Record::new("left", "");
                r.text("parent", parent);
                r.int("count", self.left);
                r.text("why", "list");
                out += &r.end();
            } else {
                let _ = writeln!(out, "# {} more files were not related: the list of files is full", self.left);
            }
        }
        out
    }
}

/// Names of a group that people get to see.
const SHOWN: usize = 10;
