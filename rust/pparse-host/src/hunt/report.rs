//! What a hunt found in one file, as it is printed: a tree for people, a list with a line for each finding, or JSON records
//! (spec/hunt-report.md). All three walk the same nodes and keep nothing of them, so a report takes no more memory than the store.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use pparse_cbor::Value;
use pparse_core::identity::quote;
use pparse_core::{Entry, Extent, NodeRef, NodeView, Scanner, Store};

use super::catalog::{Named, Names};
use super::relate::{Related, Who};
use pparse_msg::source::Mapped;
use crate::json;

/// Why a search ended before the end of a content.
const ENDED: &str = "a limit is reached (--decoded)";
/// Missing volumes that are named.
const GONE: usize = 3;
pub const LEVELS: [&str; 3] = ["sure", "likely", "weak"];
/// Containers with something behind a limit that are named, and findings of one place that the tree shows: there can be thousands.
/// A shorter range of the map says nothing about what it resembles: it is less than the hunt counts.
const RESEMBLES: u64 = 1 << 14;
const NAMED: u64 = 10;
const SHOWN: usize = 50;
/// Findings that a part of the map names.
const CLAIMS: usize = 16;

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Form {
    #[default]
    Tree,
    List,
    Json,
}

/// When a path says why something is a finding.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Reasons {
    /// If it is not plain: an end that is not exact, several formats, a name that says something else, a weak finding.
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, Default)]
pub struct Style {
    pub form: Form,
    pub reasons: Reasons,
    /// The place in `LEVELS` of the least that is shown.
    pub least: usize,
    pub map: bool,
    pub all: bool,
    pub paths: bool,
    /// Say nothing about a file in which nothing was found.
    pub quiet: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Counts {
    pub levels: [u64; 3],
    pub hidden: u64,
    pub places: u64,
    pub skipped: u64,
    /// Findings that were not kept, and contents that nobody looked at.
    pub left: u64,
    pub unseen: u64,
    /// What the catalog has a name for, and what is more than it keeps.
    pub named: u64,
    pub named_more: u64,
}

impl Counts {
    pub fn add(&mut self, o: &Counts) {
        for (a, b) in self.levels.iter_mut().zip(o.levels) {
            *a += b;
        }
        self.hidden += o.hidden;
        self.places += o.places;
        self.skipped += o.skipped;
        self.left += o.left;
        self.unseen += o.unseen;
        self.named += o.named;
        self.named_more += o.named_more;
    }
}

/// Fields of a value.
#[derive(Clone, Copy)]
pub struct Map<'a>(pub &'a Value<'a>);

impl<'a> Map<'a> {
    pub fn get(&self, name: &str) -> Option<&'a Value<'a>> {
        let Value::Map(pairs) = self.0 else { return None };
        pairs.iter().find(|(k, _)| *k == Value::Text(name)).map(|(_, v)| v).filter(|v| **v != Value::Null)
    }

    pub fn text(&self, name: &str) -> Option<&'a str> {
        if let Some(Value::Text(t)) = self.get(name) { Some(t) } else { None }
    }

    fn int(&self, name: &str) -> Option<u64> {
        if let Some(Value::Int(n)) = self.get(name) { u64::try_from(*n).ok() } else { None }
    }

    fn yes(&self, name: &str) -> bool {
        self.get(name) == Some(&Value::Bool(true))
    }

    fn list(&self, name: &str) -> &'a [Value<'a>] {
        if let Some(Value::List(l)) = self.get(name) { l } else { &[] }
    }

    fn words(&self, name: &str) -> Vec<&'a str> {
        self.list(name).iter().filter_map(|v| if let Value::Text(t) = v { Some(*t) } else { None }).collect()
    }

    fn ints(&self, name: &str) -> Vec<u64> {
        self.list(name).iter().filter_map(|v| if let Value::Int(n) = v { u64::try_from(*n).ok() } else { None }).collect()
    }

    pub fn name(&self) -> Option<&'a [u8]> {
        match self.get("name") {
            Some(Value::Text(t)) => Some(t.as_bytes()),
            Some(Value::Bytes(b)) => Some(b),
            _ => None,
        }
    }
}

/// A name from a file, which must not move the cursor or look like more than one field.
pub fn shown(name: &[u8]) -> String {
    let mut out = String::new();
    for c in name.utf8_chunks() {
        for c in c.valid().chars() {
            if c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}') { out.extend(c.escape_default()) } else { out.push(c) }
        }
        c.invalid().iter().for_each(|b| _ = write!(out, "\\x{b:02x}"));
    }
    out
}

/// What a content is called: its name, with a number if others have it, too, or what it is and where.
fn label(v: Map, own: Option<u64>, disk: bool) -> String {
    let Some(name) = v.name() else {
        if let (Some("gap"), Some(at)) = (v.text("kind"), own) {
            return format!("(gap @{at})");
        }
        let kind = v.text("kind").filter(|k| *k != "entry").unwrap_or("data");
        let at = v.ints("at");
        if let (true, "data", [n]) = (disk, kind, &at[..]) {
            return format!("(part {n})");
        }
        return if at.iter().all(|n| *n == 0) { format!("({kind})") } else { format!("({kind} {})", at.iter().map(|n| (n + 1).to_string()).collect::<Vec<_>>().join(".")) };
    };
    match v.int("occurrence") {
        Some(n) => format!("{} ({n})", shown(name)),
        None => shown(name),
    }
}

/// The file that a store is of.
pub struct File<'a> {
    pub id: String,
    pub parent: Option<String>,
    pub name: &'a [u8],
    /// How far the tree is indented.
    pub depth: usize,
    /// What the unipaths begin with.
    pub url: String,
    pub size: u64,
    /// The time was up before all of it was hunted.
    pub late: bool,
    /// If it is memory: where that is.
    pub region: Option<Region<'a>>,
    /// If it is a logical volume: the unipaths of the other disks, which its own needs.
    pub volumes: &'a [String],
}

/// A disk that says which group it is in, and what it holds: the names, with the unipath of each and whether something is wrong with it.
pub struct Disk {
    pub format: String,
    pub id: String,
    pub group: String,
    pub url: String,
    pub contents: Vec<(Vec<u8>, String, bool)>,
}

/// A piece of memory that a source gives.
pub struct Region<'a> {
    pub address: u64,
    /// What the unipaths begin with, without the slice.
    pub locator: &'a str,
    pub label: Option<&'a [u8]>,
    /// The ranges of the map that it is made of.
    pub parts: &'a [Mapped],
    pub state: u64,
    /// When it was read, in seconds since 1970, if the source is moving.
    pub read: Option<u64>,
}

/// The addresses of a region and its label, for people.
pub fn place(from: u64, to: u64, label: Option<&[u8]>) -> String {
    let name = label.map(|l| format!(" {}", shown(l))).unwrap_or_default();
    format!("{from:#x}-{to:#x}{name}")
}

/// The path of addresses that a source gives.
pub fn slice(locator: &str, from: u64, length: u64) -> String {
    format!("{locator}#dat+slice:/?offset={from}&length={length}")
}

pub struct Report<'a> {
    pub out: String,
    pub counts: Counts,
    store: &'a Store,
    scanner: &'a Scanner,
    version: &'a dyn Fn(&str) -> Option<String>,
    style: Style,
    file: File<'a>,
    /// The number of a record in the file.
    next: u64,
    /// The first of contents that are equal: its number if the walk was there, and where it is.
    first: BTreeMap<Place, First>,
    wanted: BTreeSet<Place>,
    /// One that is equal came before the first.
    missed: bool,
    behind: (u64, u64),
    /// The groups in containers, by their findings, and the numbers of the contents.
    pub related: BTreeMap<NodeRef, Related>,
    ids: BTreeMap<NodeRef, String>,
    /// The unipaths of the contents in containers that disks of one group are in, by their findings.
    pub urls: BTreeMap<NodeRef, Vec<(NodeRef, String)>>,
    /// What the catalog calls something, by the file or content that it is in.
    pub names: Names,
    /// Findings of the file itself: range, how sure, number, format.
    claims: Vec<(u64, u64, usize, u64, String)>,
}

type Place = (u64, u64, u64);

fn key(r: Extent) -> Place {
    (r.source, r.offset, r.length)
}

/// Where the walk is: a file or a content.
#[derive(Clone)]
struct Space {
    range: Extent,
    name: Vec<u8>,
    /// The unipath of its bytes.
    url: String,
    /// The way from the file, for the list.
    way: String,
    id: String,
    depth: usize,
}

/// The first of contents that are equal: its number, where it is, and if something was found in it.
#[derive(Clone)]
struct First {
    number: u64,
    way: String,
    found: bool,
}

struct Line {
    text: String,
    about: String,
}

impl<'a> Report<'a> {
    pub fn new(store: &'a Store, scanner: &'a Scanner, version: &'a dyn Fn(&str) -> Option<String>, style: Style, file: File<'a>) -> Self {
        let (out, first, wanted) = (String::new(), BTreeMap::new(), BTreeSet::new());
        Report { out, counts: Counts::default(), store, scanner, version, style, file, next: 0, first, wanted, missed: false, behind: (0, 0), related: BTreeMap::new(), ids: BTreeMap::new(), urls: BTreeMap::new(), names: Names::default(), claims: Vec::new() }
    }

    /// The whole report about the file whose hunt is `root`.
    pub fn file(&mut self, root: NodeRef) {
        self.once(root);
        if std::mem::take(&mut self.missed) {
            // Now the first of each is known.
            (self.next, self.behind, self.counts) = (0, (0, 0), Counts::default());
            self.urls.clear();
            self.out.clear();
            self.claims.clear();
            self.once(root);
        }
        self.counts.named = self.names.of.values().map(|n| n.len() as u64).sum();
        self.counts.named_more = self.names.more;
    }

    fn once(&mut self, root: NodeRef) {
        let store = self.store;
        let _ = store.walk(root, |n, _| {
            let Ok(v) = store.node(n) else { return false };
            if let [source, offset, length] = Map(&v.value).ints("same")[..] {
                self.wanted.insert((source, offset, length));
            }
            n == root || matches!(v.kind, "content" | "finding")
        });
        let Ok(v) = store.node(root) else { return };
        let value = Map(&v.value);
        let range = Extent { length: self.file.size, ..v.span.unwrap_or(Extent { source: 0, offset: 0, length: 0 }) };
        self.counts.places = value.int("hits").unwrap_or(0);
        self.counts.skipped = value.int("skipped").unwrap_or(0);
        let space = Space { range, name: self.file.name.to_vec(), url: self.file.url.clone(), way: String::new(), id: self.file.id.clone(), depth: self.file.depth };
        // What is behind the first finding that was not complete when the time was up was not reached.
        let searched = value.int("searched").unwrap_or(0);
        let begun = |f: &NodeRef| store.node(*f).ok().filter(|v| Map(&v.value).get("confidence").is_none()).and_then(|v| v.span);
        let reached = if self.file.late { self.all_below(root, "finding").iter().filter_map(begun).map(|s| s.offset.saturating_sub(range.offset)).fold(searched, u64::min) } else { searched };
        if let (Form::Json, Some(region)) = (self.style.form, &self.file.region) {
            let mut r = Record::new("region", &self.file.id);
            r.opt("parent", self.file.parent.as_deref());
            r.name("name", region.label);
            r.address("address", region.address);
            r.int("size", self.file.size);
            if region.parts.len() > 1 {
                let part = |p: &Mapped| {
                    let mut r = Record::part();
                    r.address("address", p.start);
                    r.int("size", p.length);
                    r.name("name", p.label.as_ref().map(|l| l.as_bytes()));
                    r.close()
                };
                r.raw("parts", &format!("[{}]", region.parts.iter().map(part).collect::<Vec<_>>().join(",")));
            }
            r.maybe("state", Some(region.state).filter(|n| *n > 0));
            r.maybe("read", region.read);
            r.text("path", &space.url);
            self.out += &r.end();
        } else if self.style.form == Form::Json {
            let mut r = Record::new(if self.file.volumes.is_empty() { "file" } else { "volume" }, &self.file.id);
            r.opt("parent", self.file.parent.as_deref());
            r.name("name", Some(self.file.name));
            r.text("path", &space.url);
            r.texts("volumes", self.file.volumes);
            r.int("size", self.file.size);
            self.out += &r.end();
        }
        // A folder can have thousands of files with nothing in them.
        let least = self.style.least;
        // But the map can have a hint: weights without a header are no finding.
        let hint = |r: NodeRef| self.store.node(r).is_ok_and(|v| v.span.is_some_and(|s| s.length >= RESEMBLES) && Map(&v.value).text("resembles").is_some());
        let hinted = self.style.map && self.below(root, "region").into_iter().any(hint);
        if self.style.quiet && !self.file.late && !hinted && !self.names.of.contains_key(&root) && !self.below(root, "finding").into_iter().any(|f| self.level(f) <= least || self.below(f, "content").into_iter().any(|c| self.speaks(c))) {
            self.counts_only(root);
            return;
        }
        let name = match &self.file.region {
            Some(r) => place(r.address, r.address.saturating_add(self.file.size), r.label),
            None => shown(self.file.name),
        };
        self.space(root, &space, Some(name));
        if self.style.form == Form::Json || self.style.map {
            self.map(root, reached, space.depth);
        }
        if self.file.late {
            self.late(reached, space.depth);
        }
    }

    /// The time was up here.
    fn late(&mut self, reached: u64, depth: usize) {
        match self.style.form {
            Form::Json => {
                let mut r = Record::new("skipped", "");
                r.text("parent", &self.file.id);
                match &self.file.region {
                    Some(region) => r.address("address", region.address.saturating_add(reached)),
                    None => r.int("offset", reached),
                }
                r.int("size", self.file.size.saturating_sub(reached));
                r.text("why", "time");
                self.out += &r.end();
            }
            Form::List => _ = writeln!(self.out, "# not reached: all from {} on: the time was up (--time)", self.at("", reached)),
            Form::Tree => self.line(depth + 1, Line { text: format!("(from @{} on)", self.at("", reached)), about: "not reached: the time was up".into() }),
        }
    }

    /// An offset as people see it: in memory the address, if it is in the region itself and not in a content.
    fn at(&self, way: &str, offset: u64) -> String {
        match self.file.region.as_ref().filter(|_| way.is_empty()) {
            Some(r) => format!("{:#x}", r.address.saturating_add(offset)),
            None => offset.to_string(),
        }
    }

    /// The findings or contents below a node. When the time was up, the parsers of some findings had not said yet what they are.
    fn below(&self, n: NodeRef, kind: &str) -> Vec<NodeRef> {
        let mut all = self.all_below(n, kind);
        if self.file.late && kind == "finding" {
            all.retain(|f| self.store.node(*f).is_ok_and(|v| Map(&v.value).get("confidence").is_some()));
        }
        all
    }

    fn all_below(&self, n: NodeRef, kind: &str) -> Vec<NodeRef> {
        self.store.children(n).map(|c| c.filter(|c| self.store.node(*c).is_ok_and(|v| v.kind == kind)).collect()).unwrap_or_default()
    }

    /// Whether the tree has something to say about a content.
    fn speaks(&self, c: NodeRef) -> bool {
        let Ok(v) = self.store.node(c) else { return false };
        let v = Map(&v.value);
        if self.style.all || self.names.of.contains_key(&c) || self.ended(c) || v.get("not_examined").is_some() || v.get("error").is_some() || v.get("not_kept").is_some() {
            return true;
        }
        if let [a, b, c] = v.ints("same")[..] {
            return self.first.get(&(a, b, c)).is_some_and(|f| f.found);
        }
        self.below(c, "finding").into_iter().any(|f| self.level(f) <= self.style.least || self.below(f, "content").into_iter().any(|c| self.speaks(c)))
    }

    /// Whether the search in a content ended at a limit before its end (hunting.md, "sweep", in a mapped source).
    fn ended(&self, c: NodeRef) -> bool {
        self.store.errors(c).is_ok_and(|all| all.iter().any(|(_, e)| e.code == "limit"))
    }

    /// The ranges of what this finding holds that the tree shows as something, if they are bytes of `source`.
    fn held(&self, f: NodeRef, source: u64, out: &mut BTreeSet<(u64, u64)>) {
        if self.level(f) > self.style.least {
            return;
        }
        for c in self.below(f, "content") {
            let Ok(v) = self.store.node(c) else { continue };
            let Some(r) = v.span.filter(|r| r.source == source) else { continue };
            // A copy has a line that names the first one.
            if Map(&v.value).get("same").is_some() || self.speaks(c) {
                out.insert((r.offset, r.length));
            }
            self.below(c, "finding").into_iter().for_each(|f| self.held(f, source, out));
        }
    }

    fn level(&self, f: NodeRef) -> usize {
        self.store.node(f).ok().and_then(|v| Map(&v.value).text("confidence").and_then(|t| LEVELS.iter().position(|l| *l == t))).unwrap_or(2)
    }

    fn line(&mut self, depth: usize, l: Line) {
        let pad = 2 * depth;
        if l.about.is_empty() {
            let _ = writeln!(self.out, "{:pad$}{}", "", l.text);
        } else {
            let width = 46usize.saturating_sub(pad).max(l.text.chars().count());
            let _ = writeln!(self.out, "{:pad$}{}{:fill$}  {}", "", l.text, "", l.about, fill = width - l.text.chars().count());
        }
    }

    /// The findings of a file or a content. `head`: the line of the tree for the space itself, which a finding for all of it joins.
    fn space(&mut self, n: NodeRef, space: &Space, head: Option<String>) {
        let store = self.store;
        let Ok(v) = store.node(n) else { return };
        let left = Map(&v.value).int("not_kept").unwrap_or(0);
        self.counts.left += left;
        let mut findings = self.below(n, "finding");
        let tree = self.style.form == Form::Tree;
        // One finding for all of it is on the line of the space.
        let whole = findings.iter().copied().find(|f| store.node(*f).is_ok_and(|v| v.span == Some(space.range)) && (self.level(*f) <= self.style.least || self.style.all));
        let mut names = self.names.of.get(&n).cloned().unwrap_or_default();
        if let (true, Some(head)) = (tree, head) {
            let about = match whole {
                Some(f) => self.about(f, space, true),
                // Something else can begin there without being all of it.
                None if names.first().is_some_and(|f| f.offset == 0 && (f.length == space.range.length || f.confidence.is_some())) => names.remove(0).about(Some(space.range.length)),
                None => String::new(),
            };
            self.line(space.depth, Line { text: head, about });
        }
        let mut held = BTreeSet::new();
        if tree {
            // By place, but what is on the line of the space comes first. The other forms have the order in which they were found.
            findings.sort_by_key(|f| (Some(*f) != whole, store.node(*f).ok().and_then(|v| v.span).map(|s| (s.offset, u64::MAX - s.length))));
            if !self.style.all {
                findings.iter().for_each(|f| self.held(*f, space.range.source, &mut held));
            }
        }
        let (mut said, mut more) = (0, 0u64);
        for f in findings {
            let Ok(v) = store.node(f) else { continue };
            let Some(span) = v.span else { continue };
            let value = Map(&v.value);
            let level = self.level(f);
            self.counts.levels[level] += 1;
            self.next += 1;
            let number = self.next;
            let id = format!("{}.{number}", self.file.id);
            let offset = span.offset.saturating_sub(space.range.offset);
            if space.way.is_empty() {
                self.claims.push((offset, span.length, level, number, value.text("format").unwrap_or("").into()));
            }
            let is_whole = Some(f) == whole;
            // What the finding is in: its own bytes.
            let inner = match &self.file.region {
                _ if span == space.range => space.url.clone(),
                Some(r) if space.way.is_empty() => slice(r.locator, r.address.saturating_add(offset), span.length),
                _ => slice(&space.url, offset, span.length),
            };
            let format = value.text("format").unwrap_or("");
            let opened = format!("{inner}#{}", self.opens(format));
            let named = if span == space.range { self.named(value, space) } else { Vec::new() };
            // A member that is not compressed can be found by its own mark, too, before the end of its archive is.
            let again = !is_whole && held.contains(&(span.offset, span.length)) && self.below(f, "content").is_empty();
            let shown_too = (level <= self.style.least && !again) || self.style.all;
            self.counts.hidden += !shown_too as u64;
            match self.style.form {
                Form::Json => {
                    let r = self.record(value, &id, space, (offset, span.length), &named, query(&opened, &self.reasons(value, level, &named)));
                    self.out += &r;
                }
                Form::List if shown_too => {
                    let on = value.text("on").map(|on| format!(" on {on}")).unwrap_or_default();
                    let sure = if value.yes("confirmed") { ", confirmed" } else { "" };
                    let get = |name| value.text(name).unwrap_or_default();
                    let at = self.at(&space.way, offset);
                    let _ = write!(self.out, "{at}\t{}\t{format}{on}\t{}\t{}{sure}\t{}", span.length, get("confidence"), get("end"), value.words("evidence").join(","));
                    let _ = if space.way.is_empty() { writeln!(self.out) } else { writeln!(self.out, "\t{}", space.way) };
                }
                Form::Tree if shown_too && !is_whole => {
                    said += 1;
                    if said <= SHOWN || self.style.all {
                        let about = self.about(f, space, false);
                        self.line(space.depth + 1, Line { text: format!("@{}", self.at(&space.way, offset)), about });
                    } else {
                        more += 1;
                    }
                }
                _ => {}
            }
            let quiet = tree && said > SHOWN && !self.style.all && !is_whole;
            if self.style.paths && tree && shown_too && !quiet {
                let path = query(&opened, &self.reasons(value, level, &named));
                self.line(space.depth + if is_whole { 1 } else { 2 }, Line { text: path, about: String::new() });
            }
            let depth = space.depth + if is_whole { 1 } else { 2 };
            self.contents(f, value, span, &Space { range: span, name: Vec::new(), url: inner, way: space.way.clone(), id, depth }, offset, quiet);
        }
        if more > 0 {
            self.line(space.depth + 1, Line { text: format!("({more} more here: --all shows them)"), about: String::new() });
        }
        self.catalogued(&names, space);
        if left > 0 && self.style.form == Form::Json {
            let mut r = Record::new("left", "");
            r.text("parent", &space.id);
            r.int("count", left);
            r.text("why", "memory");
            self.out += &r.end();
        }
    }

    /// What only the catalog knows, after all that a parser does.
    fn catalogued(&mut self, names: &[Named], space: &Space) {
        for f in names {
            let at = self.at(&space.way, f.offset);
            // The findings of the file that are inside of something with a frame. Nobody opened that.
            let inside = |c: &&(u64, u64, usize, u64, String)| f.confidence.is_some() && space.way.is_empty() && c.2 < 2 && f.offset <= c.0 && c.0.saturating_add(c.1) <= f.offset + f.length;
            let holds: Vec<u64> = self.claims.iter().filter(inside).map(|c| c.3).collect();
            match self.style.form {
                Form::Tree => {
                    let mut about = f.about(None);
                    if !holds.is_empty() {
                        about += &format!("; holds {} finding{}", holds.len(), if holds.len() == 1 { "" } else { "s" });
                    }
                    self.line(space.depth + 1, Line { text: format!("@{at}"), about });
                }
                Form::List => {
                    let _ = write!(self.out, "{at}\t{}\t{}\t{}\t{}\t{}", f.length, f.format, f.confidence.map_or("named".into(), |c| format!("framed {c}")), f.end, f.evidence.join(","));
                    let _ = if space.way.is_empty() { writeln!(self.out) } else { writeln!(self.out, "\t{}", space.way) };
                }
                Form::Json => {
                    let mut r = Record::new("named", "");
                    r.text("parent", &space.id);
                    r.int("offset", f.offset);
                    r.int("length", f.length);
                    r.text("format", &f.format);
                    r.text("title", &f.title);
                    r.opt("mime", f.mime.as_deref());
                    r.opt("confidence", f.confidence);
                    r.opt("end", f.confidence.map(|_| f.end));
                    r.words("evidence", &f.evidence);
                    r.words("also", &f.also.iter().map(String::as_str).collect::<Vec<_>>());
                    r.opt("by_name", f.by_name.as_deref());
                    r.words("holds", &holds.iter().take(CLAIMS).map(|n| format!("{}.{n}", self.file.id)).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
                    let region = self.file.region.as_ref().filter(|_| space.way.is_empty());
                    if let Some(region) = region {
                        r.address("address", region.address.saturating_add(f.offset));
                    }
                    let path = match region {
                        _ if (f.offset, f.length) == (0, space.range.length) => space.url.clone(),
                        Some(region) => slice(region.locator, region.address.saturating_add(f.offset), f.length),
                        None => slice(&space.url, f.offset, f.length),
                    };
                    r.text("path", &path);
                    self.out += &r.end();
                }
            }
        }
    }

    /// What a container holds.
    fn contents(&mut self, f: NodeRef, value: Map, span: Extent, inner: &Space, offset: u64, quiet: bool) {
        let store = self.store;
        // The nodes of equal contents are made before those that are searched. Gaps have no place and come last.
        let mut all = self.below(f, "content");
        all.sort_by_cached_key(|c| store.node(*c).map(|v| (Map(&v.value).text("kind") == Some("gap"), Map(&v.value).ints("at"), v.span.map(|r| r.offset))).ok());
        let listed = all.iter().filter(|c| store.node(**c).is_ok_and(|v| Map(&v.value).get("not_examined").is_some())).count() as u64;
        let missing = value.int("not_examined").unwrap_or(0).saturating_sub(listed);
        self.counts.unseen += missing + listed;
        let offset = self.at(&inner.way, offset);
        let before = if inner.way.is_empty() { String::new() } else { format!("{} > ", inner.way) };
        if missing > 0 {
            self.behind.0 += 1;
            match self.style.form {
                Form::Json => {
                    let mut r = Record::new("left", "");
                    r.text("parent", &inner.id);
                    r.int("count", missing);
                    r.text("why", "limit");
                    self.out += &r.end();
                }
                _ if self.behind.0 > NAMED => self.behind.1 += missing,
                Form::Tree => self.line(inner.depth, Line { text: format!("({missing} more not examined)"), about: "a limit is reached".into() }),
                Form::List => _ = writeln!(self.out, "# not examined: {missing} more in {before}{offset}: a limit is reached (--levels, --contents, --memory)"),
            }
        }
        let format = value.text("format").unwrap_or("");
        let single = all.len() == 1 && missing == 0;
        // What divides a disk: child number N is part N (spec/disks.md).
        let disk = self.driver("dev", format);
        // A disk of a group says which others are not here. Its own bytes can be cut, too, so nothing says that the rest is there.
        let top = self.top(f).filter(|_| disk.is_some());
        let gone = top.as_ref().map(|t| Map(&t.value).words("missing")).filter(|g| !g.is_empty()).map(|g| {
            let more = if g.len() > GONE { format!(" and {} more", g.len() - GONE) } else { String::new() };
            format!("the rest can be on {} not here: {}{more}", if g.len() == 1 { "a volume that is" } else { "volumes that are" }, g[..g.len().min(GONE)].join(", "))
        });
        let grouped = self.related.get(&f).is_some_and(|r| r.groups.iter().any(|g| g.group.is_some()));
        let (mut shown_ones, mut more) = (0, 0u64);
        for c in all {
            let Ok(v) = store.node(c) else { continue };
            let value = Map(&v.value);
            self.next += 1;
            let number = self.next;
            let id = format!("{}.{number}", self.file.id);
            if !self.related.is_empty() {
                self.ids.insert(c, id.clone());
            }
            let range = v.span;
            let own = range.filter(|r| r.source == span.source).map(|r| r.offset.saturating_sub(span.offset));
            let label = label(value, own, disk.is_some());
            let way = format!("{before}{offset}/{label}");
            let url = self.url(&inner.url, format, value, own, range, single, disk);
            if grouped {
                self.urls.entry(f).or_default().push((c, url.clone()));
            }
            let same = match value.ints("same")[..] {
                [a, b, c] => {
                    let first = self.first.get(&(a, b, c)).cloned();
                    self.missed |= first.is_none();
                    first
                }
                _ => None,
            };
            if let (Some(r), true) = (range, value.get("same").is_none()) {
                if self.wanted.contains(&key(r)) {
                    self.first.insert(key(r), First { number, way: way.clone(), found: !self.below(c, "finding").is_empty() });
                }
            }
            let error = value.text("error");
            let unseen = value.get("not_examined").is_some();
            let ended = !unseen && self.ended(c);
            self.counts.unseen += u64::from(ended);
            let why = |e: Option<&str>| match e {
                Some("limit") => ENDED.to_string(),
                Some(e) if unseen => e.to_string(),
                Some("truncated") if gone.is_some() => gone.clone().unwrap_or_default(),
                Some(e) => format!("the data is {e}"),
                None => "nothing can be read".into(),
            };
            let space = Space { range: range.unwrap_or(span), name: value.name().unwrap_or(&[]).to_vec(), url, way: way.clone(), id: id.clone(), depth: inner.depth };
            match self.style.form {
                Form::Json => {
                    let mut r = Record::new("content", &id);
                    r.text("parent", &inner.id);
                    r.name("name", value.name());
                    r.opt("kind", value.text("kind"));
                    r.ints("at", &value.ints("at"));
                    r.maybe("occurrence", value.int("occurrence"));
                    r.maybe("offset", own);
                    r.maybe("length", range.map(|r| r.length));
                    r.text("path", &space.url);
                    r.opt("error", error);
                    if let Some(f) = &same {
                        r.text("same", &format!("{}.{}", self.file.id, f.number));
                    }
                    if unseen {
                        r.yes("not_examined");
                    }
                    if ended {
                        r.text("stopped", "limit");
                    }
                    self.out += &r.end();
                }
                Form::List => {
                    if unseen {
                        let _ = writeln!(self.out, "# not examined: {way}: {}", why(error));
                    } else if let Some(first) = same.as_ref().filter(|f| f.found) {
                        let _ = writeln!(self.out, "# the same: {way} as {}", first.way);
                    } else if error.is_some() {
                        let _ = writeln!(self.out, "# only the first {} bytes: {way}: {}", range.map_or(0, |r| r.length), why(error));
                    }
                    if ended {
                        let _ = writeln!(self.out, "# searched only in part: {way}: {ENDED}");
                    }
                }
                Form::Tree if quiet => {}
                Form::Tree => {
                    if !self.speaks(c) {
                        self.counts_only(c);
                        continue;
                    }
                    shown_ones += 1;
                    if shown_ones > SHOWN && !self.style.all {
                        more += 1;
                        self.counts_only(c);
                        continue;
                    }
                    let mut about = if unseen {
                        format!("not examined: {}", why(error))
                    } else if let Some(first) = &same {
                        format!("the same as {}", first.way)
                    } else if error.is_some() {
                        format!("only the first {} bytes: {}", range.map_or(0, |r| r.length), why(error))
                    } else {
                        String::new()
                    };
                    if ended {
                        let _ = write!(about, "{}searched only in part: {ENDED}", if about.is_empty() { "" } else { "; " });
                    }
                    if !about.is_empty() {
                        self.line(inner.depth, Line { text: label, about });
                        if !unseen && same.is_none() {
                            self.space(c, &space, None);
                        }
                        continue;
                    }
                    if !unseen && same.is_none() {
                        self.space(c, &space, Some(label));
                    }
                    continue;
                }
            }
            if !unseen && value.get("same").is_none() {
                self.space(c, &space, None);
            }
        }
        if more > 0 {
            self.line(inner.depth, Line { text: format!("({more} more in here: --all shows them)"), about: String::new() });
        }
        if let Some(r) = self.related.get(&f).filter(|_| !quiet) {
            let id = |who: &Who| if let Who::Node(n) = who { self.ids.get(n).cloned().unwrap_or_default() } else { String::new() };
            self.out += &r.print(self.style.form, inner.depth, &inner.id, &id);
        }
    }

    /// The unipath of a content's bytes. `inner` is that of the finding.
    #[allow(clippy::too_many_arguments)]
    fn url(&self, inner: &str, format: &str, value: Map, own: Option<u64>, range: Option<Extent>, single: bool, disk: Option<&str>) -> String {
        let parser = self.scanner.entry(format);
        match (value.name(), &parser) {
            (Some(name), _) if self.driver("ns", format).is_some() => {
                let mut u = format!("{}#{}", inner, self.opens(format));
                quote(&mut u, name, b"/");
                if let Some(n) = value.int("occurrence") {
                    let _ = write!(u, "?id.occurrence={n}");
                }
                u
            }
            (_, _) if value.text("kind") != Some("entry") => format!("{}#dat+slice:/?offset={}&length={}", inner, own.unwrap_or(0), range.map_or(0, |r| r.length)),
            (_, Some(p)) => {
                let at = value.ints("at");
                match (self.scanner.driver("dat", format).is_some(), &at[..]) {
                    (_, [n]) if disk.is_some() => format!("{}#dev+{}:/?id.index={n}", inner, disk.unwrap_or(format)),
                    (true, [0]) if single => format!("{}#dat+{format}:/", inner),
                    (true, [n]) => format!("{}#dat+{format}:/?id.index={n}", inner),
                    _ => {
                        let steps = at.iter().map(u64::to_string).collect::<Vec<_>>().join("/");
                        format!("{}#{}", inner, self.by_place(p, &steps))
                    }
                }
            }
            _ => inner.into(),
        }
    }

    /// The disks of groups in a file or content, and in the parts of a disk in it. What is weak, and an equal content, is in no group.
    pub fn disks(&self, n: NodeRef, url: &str) -> Vec<Disk> {
        let (store, mut out) = (self.store, Vec::new());
        let Some(space) = store.node(n).ok().and_then(|v| v.span) else { return out };
        for f in self.below(n, "finding") {
            let Ok(v) = store.node(f) else { continue };
            let value = Map(&v.value);
            let (Some(span), Some("sure" | "likely")) = (v.span, value.text("confidence")) else { continue };
            let format = value.text("format").unwrap_or("");
            let inner = if span == space { url.to_string() } else { slice(url, span.offset.saturating_sub(space.offset), span.length) };
            let disk = self.driver("dev", format);
            let (mut contents, mut names) = (Vec::new(), BTreeSet::new());
            for c in if disk.is_some() { self.below(f, "content") } else { Vec::new() } {
                let Ok(w) = store.node(c) else { continue };
                let about = Map(&w.value);
                let own = w.span.filter(|r| r.source == span.source).map(|r| r.offset.saturating_sub(span.offset));
                let path = self.url(&inner, format, about, own, w.span, false, disk);
                if about.get("same").is_none() {
                    out.extend(self.disks(c, &path));
                }
                if let Some(name) = about.name().filter(|n| names.insert(n.to_vec())) {
                    contents.push((name.to_vec(), path, about.text("error").is_some()));
                }
            }
            let Some(e) = self.scanner.entry(format) else { continue };
            let Some(top) = self.top(f) else { continue };
            let about = Map(&top.value);
            if let Some((id, group)) = e.claims.iter().find_map(|c| c.by_id.as_ref()).and_then(|by| about.text(&by.id).zip(about.text(&by.group))) {
                out.push(Disk { format: e.name.clone(), id: id.into(), group: group.into(), url: inner, contents });
            }
        }
        out
    }

    /// What the parser of a finding says about all of it.
    fn top(&self, f: NodeRef) -> Option<NodeView<'a>> {
        self.store.node(self.store.children(f).ok()?.next()?).ok()
    }

    /// Findings that the tree leaves out are counted.
    fn counts_only(&mut self, c: NodeRef) {
        for f in self.below(c, "finding") {
            self.counts.levels[self.level(f)] += 1;
            self.counts.hidden += 1;
            self.below(f, "content").into_iter().for_each(|c| self.counts_only(c));
        }
    }

    /// A finding in the words of the tree.
    fn about(&self, f: NodeRef, space: &Space, whole: bool) -> String {
        let Ok(v) = self.store.node(f) else { return String::new() };
        let value = Map(&v.value);
        let get = |name| value.text(name).unwrap_or_default();
        let mut out = get("format").to_string();
        if let Some(on) = value.text("on") {
            let _ = write!(out, " on {on}");
        }
        if let Some(v) = value.text("variant") {
            let _ = write!(out, " ({v})");
        }
        let _ = write!(out, ", {}", get("confidence"));
        if !whole {
            let _ = write!(out, ", {} bytes", v.span.map_or(0, |s| s.length));
        }
        if get("end") != "exact" && !value.yes("confirmed") {
            let _ = write!(out, ", end {}", get("end"));
        }
        let names = value.words("evidence");
        if names.contains(&"cut") || names.contains(&"cut-contents") {
            out += ", cut";
        }
        if let [_, _, ..] = value.words("also")[..] {
            let _ = write!(out, "; could be {}", value.words("also").join(" or "));
        }
        if whole {
            let says = self.named(value, space);
            if !says.is_empty() {
                let _ = write!(out, "; the name says {}", says.join(" or "));
            }
        }
        out
    }

    /// The part of a path that opens a format: its driver, or without one, its parser.
    fn opens(&self, format: &str) -> String {
        if let Some(d) = self.driver("dev", format) {
            return format!("dev+{d}:/");
        }
        match (self.driver("ns", format), self.scanner.entry(format)) {
            (None, Some(e)) => self.by_place(e, ""),
            (d, _) => format!("ns+{}:/", d.unwrap_or(format)),
        }
    }

    /// The name that a format has in `ns+NAME` or `dev+NAME`, if there is one. That of a plugin can be spelled in another way than its id.
    fn driver<'f>(&self, kind: &str, format: &'f str) -> Option<&'f str>
    where
        'a: 'f,
    {
        if self.scanner.driver(kind, format).is_some() {
            return Some(format);
        }
        self.scanner.entry(format)?.drivers.iter().find_map(|d| d.strip_prefix(kind)?.strip_prefix('+'))
    }

    /// A node by its place. A profile always has a driver of its own, so what comes here is parsed as its plugin does it without one.
    fn by_place(&self, e: &Entry, steps: &str) -> String {
        format!("ns+pparse:/{steps}?id.parser={}&id.pversion={}", e.plugin, (self.version)(&e.plugin).unwrap_or_default())
    }

    /// The formats that the name of a file or content stands for, if what was found in all of it is none of them.
    fn named(&self, v: Map, space: &Space) -> Vec<&'a str> {
        let says = crate::hunt::formats(self.scanner, &space.name);
        let mut found = v.words("also");
        found.extend(["format", "on"].iter().filter_map(|k| v.text(k)));
        if found.iter().any(|f| says.contains(f)) { Vec::new() } else { says }
    }

    /// The query of a path that says why.
    fn reasons(&self, v: Map, level: usize, named: &[&str]) -> String {
        let when = self.style.reasons;
        let mut evidence = v.words("evidence");
        evidence.retain(|w| w.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.'));
        let end = v.text("end").filter(|e| *e != "exact" && !v.yes("confirmed"));
        let cut = evidence.iter().any(|w| w.starts_with("cut"));
        let several = v.words("also");
        let plain = end.is_none() && !cut && several.is_empty() && level < 2 && named.is_empty();
        if when == Reasons::Never || (when == Reasons::Auto && plain) {
            return String::new();
        }
        let mut keys = Vec::new();
        if let Some(v) = v.text("variant") {
            keys.push(format!("is.variant={v}"));
        }
        if !evidence.is_empty() {
            keys.push(format!("hint.by={}", evidence.join(",")));
        }
        if let Some(e) = if cut { Some("cut") } else { end } {
            keys.push(format!("hint.end={e}"));
        }
        if !several.is_empty() {
            keys.push(format!("hint.also={}", several.join(",")));
        }
        if !named.is_empty() {
            keys.push(format!("hint.name={}", named.join(",")));
        }
        if keys.is_empty() { String::new() } else { keys.join("&") }
    }

    fn record(&self, v: Map, id: &str, space: &Space, (offset, length): (u64, u64), named: &[&str], path: String) -> String {
        let mut r = Record::new("finding", id);
        r.text("parent", &space.id);
        r.int("offset", offset);
        r.int("length", length);
        for k in ["format", "on", "variant"] {
            r.opt(k, v.text(k));
        }
        r.words("also", &v.words("also"));
        if let Some(e) = v.text("format").and_then(|f| self.scanner.entry(f)) {
            r.raw("parser", &json::to_string(&Value::Map(vec![(Value::Text("id"), Value::Text(&e.plugin)), (Value::Text("version"), (self.version)(&e.plugin).as_deref().map_or(Value::Null, Value::Text))])));
        }
        r.opt("confidence", v.text("confidence"));
        r.opt("end", v.text("end"));
        if v.yes("confirmed") {
            r.yes("confirmed");
        }
        r.maybe("checked", v.int("checked"));
        r.words("evidence", &v.words("evidence"));
        r.words("named", named);
        for k in ["parts", "skipped", "contents"] {
            r.maybe(k, v.int(k));
        }
        r.opt("error", v.text("error"));
        if let Some(region) = self.file.region.as_ref().filter(|_| space.way.is_empty()) {
            r.address("address", region.address.saturating_add(offset));
        }
        r.text("path", &path);
        r.end()
    }

    /// Which bytes of the file are explained.
    fn map(&mut self, root: NodeRef, searched: u64, depth: usize) {
        let size = self.file.size;
        let mut edges: BTreeMap<u64, Vec<(bool, usize)>> = BTreeMap::new();
        for (n, (offset, length, ..)) in self.claims.iter().enumerate().filter(|(_, c)| c.1 > 0) {
            edges.entry(*offset).or_default().push((true, n));
            edges.entry(offset.saturating_add(*length).min(size)).or_default().push((false, n));
        }
        // What the hunt says about bytes that belong to no finding whose end is right.
        let regions: Vec<(u64, u64, String)> = self.below(root, "region").into_iter().filter_map(|r| {
            let v = self.store.node(r).ok()?;
            let span = v.span?;
            Some((span.offset, span.offset + span.length, Map(&v.value).text("resembles")?.to_string()))
        }).collect();
        for (from, to, _) in &regions {
            edges.entry((*from).min(size)).or_default();
            edges.entry((*to).min(size)).or_default();
        }
        edges.entry(searched.min(size)).or_default();
        edges.entry(size).or_default();
        let (mut at, mut open, mut parts) = (0u64, BTreeSet::new(), Vec::<(u64, u64, &str, Vec<usize>)>::new());
        for (to, changes) in edges {
            if to > at {
                let level = open.iter().map(|n: &usize| self.claims[*n].2).min();
                let kind = match level {
                    Some(0 | 1) => "explained",
                    Some(_) => "suspected",
                    None if at >= searched => "not-examined",
                    None => "unexplained",
                };
                parts.push((at, to - at, kind, open.iter().copied().take(CLAIMS).collect()));
                at = to;
            }
            for (begins, n) in changes {
                if begins { open.insert(n) } else { open.remove(&n) };
            }
        }
        if self.style.form != Form::Json {
            self.line(depth, Line { text: "map: offset, length".into(), about: "what is there".into() });
        }
        for (offset, length, kind, by) in parts {
            let before = regions.partition_point(|r| r.0 <= offset);
            let like = regions[..before].last().filter(|r| kind != "explained" && length >= RESEMBLES && offset + length <= r.1).map(|r| r.2.as_str());
            if self.style.form == Form::Json {
                let mut r = Record::new("range", "");
                r.text("parent", &self.file.id);
                r.text("kind", kind);
                r.int("offset", offset);
                if let Some(region) = &self.file.region {
                    r.address("address", region.address.saturating_add(offset));
                }
                r.int("length", length);
                let by: Vec<String> = by.iter().map(|n| format!("{}.{}", self.file.id, self.claims[*n].3)).collect();
                r.words("by", &by.iter().map(String::as_str).collect::<Vec<_>>());
                r.opt("resembles", like);
                self.out += &r.end();
            } else {
                let by = by.iter().map(|n| format!("{} @{}", self.claims[*n].4, self.at("", self.claims[*n].0))).collect::<Vec<_>>().join(", ");
                let mut about = if by.is_empty() { kind.to_string() } else { format!("{kind}: {by}") };
                if let Some(like) = like {
                    let _ = write!(about, ", resembles {like}");
                }
                self.line(depth + 1, Line { text: format!("{}, {length}", self.at("", offset)), about });
            }
        }
    }

    /// The text, what was counted, and where the bytes are, if they are memory.
    pub fn region(self) -> (String, Counts, Option<Region<'a>>) {
        (self.out, self.counts, self.file.region)
    }

    pub fn end(&mut self) {
        if self.behind.1 > 0 && self.style.form != Form::Json {
            let _ = writeln!(self.out, "# not examined: {} more in {} other containers: a limit is reached (--levels, --contents, --memory)", self.behind.1, self.behind.0 - NAMED);
        }
    }
}

/// A path with more keys in its last query.
fn query(path: &str, keys: &str) -> String {
    let last = path.rsplit('#').next().unwrap_or(path);
    match (keys.is_empty(), last.contains('?')) {
        (true, _) => path.into(),
        (_, false) => format!("{path}?{keys}"),
        (_, true) => format!("{path}&{keys}"),
    }
}

/// One line of JSON.
pub struct Record(String);

impl Record {
    pub fn new(kind: &str, id: &str) -> Record {
        let mut r = Record(format!("{{\"record\":\"{kind}\""));
        if !id.is_empty() {
            r.text("id", id);
        }
        r
    }

    /// An object in a record.
    fn part() -> Record {
        Record("{".into())
    }

    fn close(self) -> String {
        self.0 + "}"
    }

    /// Text, since not every reader of JSON has integers of 64 bits.
    pub fn address(&mut self, key: &str, v: u64) {
        self.raw(key, &format!("\"{v:#x}\""));
    }

    pub fn raw(&mut self, key: &str, v: &str) {
        let comma = if self.0.len() > 1 { "," } else { "" };
        let _ = write!(self.0, "{comma}\"{key}\":{v}");
    }

    pub fn text(&mut self, key: &str, v: &str) {
        self.raw(key, &json::to_string(&Value::Text(v)));
    }

    pub fn opt(&mut self, key: &str, v: Option<&str>) {
        if let Some(v) = v {
            self.text(key, v);
        }
    }

    pub fn int(&mut self, key: &str, v: u64) {
        self.raw(key, &v.to_string());
    }

    pub fn maybe(&mut self, key: &str, v: Option<u64>) {
        if let Some(v) = v {
            self.int(key, v);
        }
    }

    pub fn yes(&mut self, key: &str) {
        self.raw(key, "true");
    }

    pub fn words(&mut self, key: &str, v: &[&str]) {
        if !v.is_empty() {
            self.raw(key, &json::to_string(&Value::List(v.iter().map(|w| Value::Text(w)).collect())));
        }
    }

    pub fn texts(&mut self, key: &str, v: &[String]) {
        self.words(key, &v.iter().map(String::as_str).collect::<Vec<_>>());
    }

    pub fn ints(&mut self, key: &str, v: &[u64]) {
        if !v.is_empty() {
            self.raw(key, &json::to_string(&Value::List(v.iter().map(|n| Value::Int((*n).into())).collect())));
        }
    }

    /// A name that isn't UTF-8 is an object with its bytes.
    pub fn name(&mut self, key: &str, v: Option<&[u8]>) {
        match v.map(|b| (std::str::from_utf8(b), b)) {
            None => {}
            Some((Ok(t), _)) => self.text(key, t),
            Some((_, b)) => self.raw(key, &json::to_string(&Value::Map(vec![(Value::Text("base64url"), Value::Bytes(b))]))),
        }
    }

    pub fn end(mut self) -> String {
        self.0.push_str("}\n");
        self.0
    }
}
