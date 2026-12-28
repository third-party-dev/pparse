//! Names for what no plugin reads (spec/hunting.md, "The catalog"). This comes when the hunt of a file is over, and changes nothing that it found.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use pparse_core::matcher::{Matcher, OwnTag, tags_of};
use pparse_core::{Driver, Extent, NodeRef, Plugins, Policy, Scanner, Sources};
use pparse_msg::Identification;
use pparse_msg::frame::Frame;

use super::frames::{Budget, look};
use super::report::Map;

/// Pparse's own, if the build has it.
#[cfg(feature = "catalog")]
const FORMATS: Option<&[u8]> = Some(include_bytes!("../../../../python/thirdparty/pparse/formats.pparse-catalog"));
#[cfg(not(feature = "catalog"))]
const FORMATS: Option<&[u8]> = None;

/// The furthest mark, its bytes, and what a check can read behind it.
const HEAD: u64 = 65_536 + 64 + 4096 + 8;
/// Of one format in a file. The others are counted.
const MANY: usize = 100;
/// Other formats that fit, too.
const ALSO: usize = 8;

struct Format {
    name: String,
    title: String,
    mime: Option<String>,
    extensions: Vec<String>,
    tags: Vec<OwnTag>,
    frame: Option<Frame>,
}

pub struct Catalog {
    /// By name.
    formats: Vec<Format>,
    matcher: Matcher,
    /// (id, version) of each file.
    pub about: Vec<(String, String)>,
}

/// What the catalog calls something.
#[derive(Clone)]
pub struct Named {
    pub offset: u64,
    pub length: u64,
    pub format: String,
    pub title: String,
    pub mime: Option<String>,
    pub evidence: Vec<&'static str>,
    pub also: Vec<String>,
    pub by_name: Option<String>,
    pub end: &'static str,
    /// If there is a frame.
    pub confidence: Option<&'static str>,
}

/// What has a name in a file: by the node of the file or content.
#[derive(Default)]
pub struct Names {
    pub of: BTreeMap<NodeRef, Vec<Named>>,
    /// More than are kept of a format.
    pub more: u64,
}

impl Catalog {
    /// `None` without any.
    ///
    /// `folders`: those of the plugins, whose catalogs count as pparse's own.
    pub fn load(files: &[String], own: bool, folders: &[PathBuf], scanner: &Scanner) -> Result<Option<Catalog>, String> {
        let mut data: Vec<(String, Vec<u8>)> = Vec::new();
        let mut paths = Vec::new();
        if own {
            data.extend(FORMATS.map(|f| ("formats".into(), f.to_vec())));
            // Those of other packages that were built in (PPARSE_EMBED). A file of the same name takes the place of one, as with plugins.
            let inside = crate::embedded::EMBEDDED.iter().filter(|(n, _)| n.ends_with(".pparse-catalog"));
            data.extend(inside.filter(|(n, _)| !folders.iter().any(|f| f.join(n).is_file())).map(|(n, b)| (format!("embedded:{n}"), b.to_vec())));
            for folder in folders {
                let mut found: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.as_os_str().as_encoded_bytes().ends_with(b".pparse-catalog")).collect();
                found.sort();
                paths.extend(found);
            }
        }
        paths.extend(files.iter().map(PathBuf::from));
        for path in paths {
            let name = path.display().to_string();
            let read = std::fs::read(&path).map_err(|e| format!("{name}: {}", super::os_error(e)))?;
            data.push((name, read));
        }
        if data.is_empty() {
            return Ok(None);
        }
        // What the plugins know has nothing to gain here.
        let known: Vec<OwnTag> = scanner.entries().iter().flat_map(|e| e.tags.iter().cloned()).collect();
        let is_known = |t: &OwnTag| {
            known.iter().any(|k| {
                let n = k.bytes.len().min(t.bytes.len());
                n > 0 && k.at == t.at && k.mask.is_empty() && t.mask.is_empty() && k.bytes[..n] == t.bytes[..n]
            })
        };
        let mut formats: BTreeMap<String, Format> = BTreeMap::new();
        let mut sweep = Vec::new();
        let mut about = Vec::new();
        for (name, data) in &data {
            let c = pparse_msg::catalog::Catalog::decode(data).map_err(|_| format!("{name}: this is not a catalog"))?;
            about.push((c.id.to_string(), c.version.to_string()));
            for r in c.rows {
                if scanner.entry(r.name).is_some() {
                    continue;
                }
                let some = !r.tags.is_empty();
                let mut tags = tags_of(&Identification { tags: Some(r.tags), ..Default::default() });
                tags.retain(|t| !is_known(t));
                if some && tags.is_empty() {
                    continue;
                }
                if r.sweep {
                    sweep.extend(tags.iter().map(|t| (r.name.to_string(), t.clone())));
                }
                let f = formats.entry(r.name.into()).or_insert_with(|| Format { name: r.name.into(), title: r.title.into(), mime: None, extensions: Vec::new(), tags: Vec::new(), frame: None });
                f.frame = f.frame.take().or(r.frame);
                f.mime = f.mime.take().or(r.mime.map(Into::into));
                f.extensions.extend(r.extensions.iter().map(|x| format!(".{}", x.to_ascii_lowercase())));
                f.tags.extend(tags);
            }
        }
        Ok(Some(Catalog { formats: formats.into_values().collect(), matcher: Matcher::new(sweep), about }))
    }

    fn format(&self, name: &str) -> Option<&Format> {
        self.formats.binary_search_by(|f| f.name.as_str().cmp(name)).ok().map(|n| &self.formats[n])
    }

    /// What begins with `head` and has this name and length.
    fn whole(&self, head: &[u8], length: u64, name: &[u8]) -> Option<Named> {
        let name = String::from_utf8_lossy(name.rsplit(|b| *b == b'/').next().unwrap_or(name)).to_ascii_lowercase();
        // (by its bytes, by its extension, how long the mark is, which one)
        let mut fit = Vec::new();
        for f in &self.formats {
            let mark = f.tags.iter().filter(|t| t.begins(head, length)).map(|t| t.bytes.len()).max();
            let named = f.extensions.iter().any(|x| name.len() > x.len() && name.ends_with(x.as_str()));
            if mark.is_some() || named {
                fit.push((mark.is_none(), !named, std::cmp::Reverse(mark), f));
            }
        }
        // The names are in order already.
        fit.sort_by_key(|f| (f.0, f.1, f.2));
        // An extension alone says nothing about a format whose marks are known and are not there.
        if fit.first().is_some_and(|f| f.0) {
            fit.retain(|f| f.3.tags.is_empty());
        }
        let &(no_mark, no_name, _, f) = fit.first()?;
        let by_name = fit.iter().find(|o| !o.1).filter(|_| !no_mark && no_name).map(|o| o.3.name.clone());
        let mut evidence = Vec::new();
        for (word, there) in [("bytes", !no_mark), ("extension", !no_name), ("name-disagrees", by_name.is_some())] {
            if there {
                evidence.push(word);
            }
        }
        let also = fit[1..].iter().filter(|o| o.0 == no_mark).take(ALSO).map(|o| o.3.name.clone()).collect();
        Some(Named { offset: 0, length, format: f.name.clone(), title: f.title.clone(), mime: f.mime.clone(), evidence, also, by_name, end: "open", confidence: None })
    }

    /// Names for a file whose hunt is `root`. `name`: of the file; memory has none, and does not begin anywhere.
    pub fn names<P: Plugins, S: Sources, L: Policy>(&self, driver: &mut Driver<P, S, L>, root: NodeRef, name: Option<&[u8]>) -> Names {
        let mut out = self.begin(driver, root, name);
        let mut budget = Budget::default();
        let mut order: Vec<NodeRef> = out.of.keys().copied().collect();
        order.sort_by_key(|n| (*n != root, n.id));
        for n in order {
            let Some(space) = driver.store.node(n).ok().and_then(|v| v.span) else { continue };
            for f in out.of.get_mut(&n).into_iter().flatten() {
                let Some(frame) = self.format(&f.format).and_then(|f| f.frame.as_ref()) else { continue };
                let start = space.offset + f.offset;
                let get = |at, length| driver.read_range(Extent { offset: start + at, length, ..space });
                let Some(said) = look(frame, get, space.length - f.offset, &mut budget) else { continue };
                f.length = said.length.unwrap_or(f.length);
                (f.end, f.confidence) = (said.end, Some(said.confidence));
                f.evidence.extend(said.evidence);
            }
        }
        out
    }

    fn begin<P: Plugins, S: Sources, L: Policy>(&self, driver: &mut Driver<P, S, L>, root: NodeRef, name: Option<&[u8]>) -> Names {
        let mut out = Names::default();
        // What nobody could say anything about: a node, its range, and its name.
        let mut open: Vec<(NodeRef, Extent, Vec<u8>)> = Vec::new();
        let mut explained = Vec::new();
        let store = &driver.store;
        let mut spaces = vec![(root, name.map(<[u8]>::to_vec))];
        let below = |n: NodeRef, kind: &str| -> Vec<NodeRef> { store.children(n).map(|c| c.filter(|c| store.node(*c).is_ok_and(|v| v.kind == kind)).collect()).unwrap_or_default() };
        while let Some((n, name)) = spaces.pop() {
            let Ok(v) = store.node(n) else { continue };
            let mut begins = false;
            for f in below(n, "finding") {
                let Ok(found) = store.node(f) else { continue };
                if let (Some(space), Some(s)) = (v.span, found.span) {
                    begins |= s.offset == space.offset;
                    if n == root && matches!(Map(&found.value).text("confidence"), Some("sure" | "likely")) {
                        explained.push((s.offset, s.offset.saturating_add(s.length)));
                    }
                }
                for c in below(f, "content") {
                    let Ok(v) = store.node(c) else { continue };
                    let v = Map(&v.value);
                    if v.get("same").is_none() && v.get("not_examined").is_none() {
                        let entry = v.text("kind") == Some("entry");
                        spaces.push((c, entry.then(|| v.name().unwrap_or(&[]).to_vec())));
                    }
                }
            }
            if let (false, Some(span), Some(name)) = (begins, v.span.filter(|s| s.length > 0), name) {
                open.push((n, span, name));
            }
        }
        let span = store.node(root).ok().and_then(|v| v.span);
        for (n, span, name) in open {
            let head = driver.read_range(Extent { length: span.length.min(HEAD), ..span });
            if let Some(f) = self.whole(&head, span.length, &name) {
                out.of.insert(n, vec![f]);
            }
        }
        let Some(span) = span.filter(|_| !self.matcher.is_empty()) else { return out };
        let end = span.offset.saturating_add(span.length);
        explained.push((end, end));
        explained.sort_unstable();
        let first = out.of.get(&root).map(|f| f[0].format.clone());
        let (mut at, mut found, mut places) = (span.offset, Vec::new(), HashMap::<String, BTreeSet<u64>>::new());
        // The place that was counted last.
        let mut last = HashMap::<String, u64>::new();
        for (from, to) in explained {
            let gap = Extent { offset: at, length: from.saturating_sub(at), ..span };
            let mut next = (gap.length > 0).then_some(at);
            while let Some(offset) = next {
                let (hits, more) = driver.sweep_with(&self.matcher, gap, Extent { offset, length: from - offset, ..span }, 1, 65_536);
                next = more;
                for h in hits {
                    let (name, _) = self.matcher.tag(h.tag);
                    let (Some(f), Some(place)) = (self.format(name), h.offset.checked_sub(self.matcher.place(h.tag))) else { continue };
                    if place == span.offset && first.as_deref() == Some(name) {
                        continue;
                    }
                    let kept = places.entry(f.name.clone()).or_default();
                    if kept.contains(&place) {
                        continue;
                    }
                    if kept.len() == MANY {
                        // The tags of a format can be at one place.
                        out.more += u64::from(last.insert(f.name.clone(), place) != Some(place));
                        continue;
                    }
                    kept.insert(place);
                    found.push(Named { offset: place - span.offset, length: from - place, format: f.name.clone(), title: f.title.clone(), mime: f.mime.clone(), evidence: vec!["bytes"], also: Vec::new(), by_name: None, end: "open", confidence: None });
                }
            }
            at = at.max(to);
        }
        found.sort_by(|a, b| (a.offset, &a.format).cmp(&(b.offset, &b.format)));
        if !found.is_empty() {
            out.of.entry(root).or_default().extend(found);
        }
        out
    }
}

impl Named {
    /// In the words of the tree. `whole`: the length of what it is in, if the line is about that.
    pub fn about(&self, whole: Option<u64>) -> String {
        let mut out = format!("{}, {}", self.format, if self.confidence.is_some() { "framed" } else { "named" });
        if let Some(c) = self.confidence {
            out += &format!(", {c}");
            if whole != Some(self.length) {
                out += &format!(", {} bytes", self.length);
            }
            for (word, says) in [("cut", ", cut"), ("sum-wrong", ", a sum is wrong")] {
                if self.evidence.contains(&word) {
                    out += says;
                }
            }
        }
        out += &format!(" ({})", self.title);
        if !self.also.is_empty() {
            out += &format!("; could be {}", self.also.join(" or "));
        }
        if let Some(n) = &self.by_name {
            out += &format!("; the name says {n}");
        }
        if self.evidence == ["extension"] {
            out += "; only by its extension";
        }
        out
    }
}
