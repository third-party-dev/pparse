//! `contents` requests: what a container in a hunt holds, and the limits for all of a hunt's containers together (spec/hunting.md, "Inside of
//! findings").

use super::hunt::CONTENT;
use super::*;
use msg::hunt::{ContentItem, ContentKind, ItemName};

/// The kinds of nodes that have a node of the kind `data` below them, or, for an entry, a span that is its data.
const HOLDERS: [&str; 4] = ["entry", "stream", "block", "section"];
/// A gap that is shorter is not looked at.
const GAP: u64 = 256;
/// Marks of its own that a container may have in a gap: the header of the next entry, and one more for what describes it.
const OWN: usize = 2;
const MAX_FORMATS: usize = 16;
/// Contents of up to this size are compared, and how many of them are remembered.
const SMALL: u64 = 16 << 20;
const REMEMBERED: usize = 1 << 16;
/// Decoded output that all sources of a hunt keep together.
const KEPT: usize = 64 << 20;
const KEEPERS: usize = 256;

#[derive(Clone, Debug)]
struct Item {
    kind: ContentKind,
    range: Option<Extent>,
    name: Option<Vec<u8>>,
    formats: Vec<String>,
    error: Option<String>,
    same: Option<Extent>,
    at: Vec<u64>,
    occurrence: Option<u64>,
    to: Option<u64>,
}

impl Item {
    /// Bytes that belong to no entry.
    fn between(kind: ContentKind, range: Extent) -> Item {
        Item { kind, range: Some(range), name: None, formats: Vec::new(), error: None, same: None, at: Vec::new(), occurrence: None, to: None }
    }
}

/// The names of a container's children: how many have it, and how many of them came already.
type Names = BTreeMap<Vec<u8>, (u64, u64)>;

type Digests = Vec<(Extent, Option<[u8; 32]>)>;

/// What a hunt knows of contents.
#[derive(Default)]
pub(super) struct Inside {
    /// Of containers whose contents are being asked for: what is listed, and how many are left out.
    lists: BTreeMap<u64, (Rc<Vec<Item>>, u64)>,
    listed: u64,
    /// Contents that are remembered, by what is cheap to compare. A digest is only made for a second one.
    seen: BTreeMap<(u64, Vec<String>), Digests>,
    remembered: usize,
    /// Bytes that were decoded for the first time.
    pub decoded: u64,
    /// A sweep ended since too much of a mapped source was read.
    pub cut: bool,
    /// The same, with what was decoded again.
    pub work: u64,
    may_decode: Option<u64>,
    /// Digests that were asked for. A directory can name one member again and again.
    digests: BTreeMap<(u8, u64, u64, u64), Vec<u8>>,
    /// Derived sources that keep output, the one used last at the end.
    kept: Vec<u64>,
    /// Another place in a derived source (derive.rs, `derived_other`).
    pub(super) other: Option<(u64, super::derive::DerivedRun)>,
}

impl<P: Plugins, S: Sources, L: Policy> Driver<P, S, L> {
    pub(super) fn contents(&mut self, asker: NodeRef, node: NodeRef, after: u64, max: u64) -> OwnedReply {
        if asker == node || !self.in_subtree(node, asker) {
            return OwnedReply::Error(ErrorCode::Scope, String::from("contents of a node that is not below the one that asks"));
        }
        let (items, left) = match self.inside.lists.get(&node.id) {
            Some(l) => l.clone(),
            None => {
                let (items, left) = self.list(asker, node);
                let l = (Rc::new(items), left);
                self.inside.lists.insert(node.id, l.clone());
                l
            }
        };
        let from = (after as usize).min(items.len());
        let to = (from + max as usize).min(items.len());
        let next = (to < items.len()).then_some(to as u64);
        if next.is_none() {
            self.inside.lists.remove(&node.id);
        }
        let shown = items[from..to].iter().map(|i| ContentItem {
            kind: i.kind,
            range: i.range,
            name: i.name.as_deref().map(|n| core::str::from_utf8(n).map_or(ItemName::Bytes(n), ItemName::Text)),
            formats: i.formats.iter().map(String::as_str).collect(),
            error: i.error.as_deref(),
            same: i.same,
            at: i.at.clone(),
            occurrence: i.occurrence,
            to: i.to,
        });
        let mut out = Vec::new();
        msg::Reply { id: 0, result: msg::ReplyResult::Contents { items: shown.collect(), next, left } }.encode(&mut out);
        OwnedReply::Hunt(out)
    }

    fn list(&mut self, asker: NodeRef, node: NodeRef) -> (Vec<Item>, u64) {
        let (mut items, mut taken) = (Vec::new(), Vec::new());
        let below: Vec<NodeRef> = self.store.children(node).map(|c| c.collect()).unwrap_or_default();
        let whole = self.store.node(node).ok().and_then(|n| n.span);
        for c in &below {
            let rest = self.store.node(*c).ok().filter(|n| n.kind == "trailing").and_then(|n| n.span).filter(|r| r.length > 0);
            if let Some(r) = rest {
                items.push(Item::between(ContentKind::Rest, r));
                taken.push(r);
            }
        }
        let mut names = Names::new();
        for c in &below {
            if let Some(n) = self.name(*c) {
                names.entry(n).or_default().0 += 1;
            }
        }
        for (at, c) in below.into_iter().enumerate() {
            let name = self.name(c);
            let occurrence = name.as_ref().and_then(|n| names.get_mut(n)).and_then(|(all, before)| {
                *before += 1;
                (*all > 1).then_some(*before)
            });
            self.holder(c, whole, &[at as u64], (name, occurrence), &mut items, &mut taken);
        }
        if items.is_empty() && taken.is_empty() {
            return (items, 0);
        }
        if let Some(whole) = whole {
            let own = self.own_formats(node, whole);
            for mut range in gaps(whole, taken) {
                if range.offset == whole.offset {
                    // The container begins there: it would be found in itself, and again in that.
                    (range.offset, range.length) = (range.offset + 1, range.length - 1);
                }
                if self.more_than_own(&own, range) {
                    items.push(Item::between(ContentKind::Gap, range));
                }
            }
        }
        // How many contents this one is in.
        let (mut level, mut at) = (0, Some(asker));
        while let Some(n) = at {
            level += self.store.node(n).is_ok_and(|v| v.kind == CONTENT) as usize;
            at = self.store.parent(n).ok().flatten();
        }
        let room = if level >= self.config.hunt_levels { 0 } else { self.config.hunt_contents.saturating_sub(self.inside.listed) };
        // A rest says where the format ends. Without it, a finding would take all that is behind it.
        let rests = items.iter().take_while(|i| i.kind == ContentKind::Rest).count() as u64;
        let room = room.saturating_add(rests);
        let left = (items.len() as u64).saturating_sub(room);
        items.truncate(room.min(items.len() as u64) as usize);
        self.inside.listed += items.len() as u64 - rests;
        for i in &mut items {
            i.same = i.range.filter(|_| i.kind == ContentKind::Entry).and_then(|r| self.same(r, &i.formats));
        }
        (items, left)
    }

    fn name(&self, n: NodeRef) -> Option<Vec<u8>> {
        let v = self.store.node(n).ok()?;
        let Value::Map(m) = &v.value else { return None };
        match m.iter().find(|(k, _)| *k == Value::Text("name"))?.1 {
            Value::Text(t) => Some(t.as_bytes().to_vec()),
            Value::Bytes(b) => Some(b.to_vec()),
            Value::EncodedText { raw, .. } => Some(raw.to_vec()),
            _ => None,
        }
    }

    /// One entry of a container, and which part of the container it takes.
    fn holder(&mut self, n: NodeRef, whole: Option<Extent>, at: &[u64], (name, occurrence): (Option<Vec<u8>>, Option<u64>), items: &mut Vec<Item>, taken: &mut Vec<Extent>) {
        let Ok(v) = self.store.node(n) else { return };
        if !HOLDERS.contains(&v.kind) {
            return;
        }
        let (entry, span) = (v.kind == "entry", v.span);
        let field = |name: &str| if let Value::Map(m) = &v.value { m.iter().find(|(k, _)| *k == Value::Text(name)).map(|(_, v)| v) } else { None };
        let number = |name| if let Some(Value::Int(n)) = field(name) { u64::try_from(*n).ok() } else { None };
        let packed = number("data_offset").zip(number("compressed_size"));
        let below: Vec<NodeRef> = self.store.children(n).map(|c| c.collect()).unwrap_or_default();
        let data = below.iter().copied().find(|c| self.store.node(*c).is_ok_and(|v| v.kind == "data"));
        let blocks: Vec<(usize, NodeRef)> = below.into_iter().enumerate().filter(|(_, c)| self.store.node(*c).is_ok_and(|v| v.kind == "block")).collect();
        let error = [data, Some(n)].into_iter().flatten().find_map(|n| self.store.errors(n).ok()?.first().map(|(_, e)| e.code.clone()));
        let range = data.and_then(|d| self.store.node(d).ok()?.span).or(span.filter(|_| entry)).and_then(|r| self.there(r));
        // Bytes that nobody can read say nothing.
        let range = range.filter(|_| error.as_deref() != Some("unsupported"));
        let before = taken.len();
        match (range, whole) {
            (Some(r), Some(w)) if r.source == w.source => taken.push(r),
            (Some(r), Some(w)) => {
                let used = self.derived_end(r.source).and_then(|e| e.consumed);
                let inputs = self.store.source(r.source).ok().and_then(|s| s.derivation.as_ref()).map(|d| d.inputs.clone()).unwrap_or_default();
                let alone = inputs.len() == 1;
                taken.extend(inputs.into_iter().filter(|i| i.source == w.source).map(|i| Extent { length: used.filter(|_| alone).unwrap_or(i.length).min(i.length), ..i }));
            }
            // What could not be read is no gap.
            (None, Some(w)) => taken.extend(packed.map(|(at, length)| Extent { source: w.source, offset: w.offset.saturating_add(at), length })),
            _ => {}
        }
        if range.is_some_and(|r| r.length > 0) || error.is_some() {
            let range = range.filter(|r| r.length > 0);
            let own = whole.map(|w| w.source);
            let known = error.is_none() || range.is_some_and(|r| Some(r.source) == own);
            // What was read of it, and its node, which may have something behind the data.
            let ends = taken[before..].iter().chain(span.iter().filter(|_| error.is_none())).filter(|r| known && Some(r.source) == own);
            let to = ends.map(|r| r.offset.saturating_add(r.length)).max();
            items.push(Item { kind: ContentKind::Entry, range, formats: self.formats(name.as_deref()), name, error, same: None, at: at.to_vec(), occurrence, to });
        }
        for (place, b) in blocks.into_iter().filter(|_| data.is_none()) {
            let name = self.name(b);
            self.holder(b, whole, &[at, &[place as u64]].concat(), (name, None), items, taken);
        }
    }

    /// The part of a range that its source has, if that is known.
    fn there(&self, r: Extent) -> Option<Extent> {
        let end = match self.store.source(r.source).ok()?.end {
            EndState::Final(n) => n,
            _ => u64::MAX,
        };
        Some(Extent { length: r.length.min(end.saturating_sub(r.offset)), ..r })
    }

    fn formats(&mut self, name: Option<&[u8]>) -> Vec<String> {
        let (Some(name), Some(table)) = (name, self.table()) else { return Vec::new() };
        table.named(name).take(MAX_FORMATS).map(|e| e.name.clone()).collect()
    }

    /// The format of a container, and those that it is built on: its parser names them in `supersedes`, and the container begins with their magic. A pickle in a gap
    /// of a PyTorch file that is a ZIP is not one of these.
    fn own_formats(&mut self, node: NodeRef, whole: Extent) -> Vec<String> {
        let Ok(id) = self.store.node(node).map(|n| String::from(n.parser.id)) else { return Vec::new() };
        let Some(table) = self.table() else { return Vec::from([id]) };
        let names: Vec<&String> = table.entries().iter().filter(|e| e.plugin == id).flat_map(|e| &e.supersedes).collect();
        let mut own = Vec::from([id.clone()]);
        for e in table.entries().iter().filter(|e| names.contains(&&e.name)) {
            let begins = e.magic.iter().any(|(at, b)| {
                let length = b.len() as u64;
                at + length <= whole.length && self.read_range(Extent { offset: whole.offset + at, length, ..whole }) == *b
            });
            if begins {
                own.push(e.name.clone());
            }
        }
        own
    }

    /// If a gap has tags that are not only the marks of the container itself, whose formats are `own`.
    fn more_than_own(&mut self, own: &[String], gap: Extent) -> bool {
        let (mut count, mut from) = (0, Some(gap.offset));
        while let Some(at) = from {
            let found = self.sweep_range(gap, Extent { offset: at, length: gap.offset + gap.length - at, ..gap }, None, 1, 64);
            for h in &found.hits {
                count += 1;
                if !own.iter().any(|o| o == found.matcher.tag(h.tag).0) || count > OWN {
                    return true;
                }
            }
            from = found.next;
        }
        false
    }

    /// The range of an earlier content with equal bytes and formats. This one is remembered if there is none.
    fn same(&mut self, range: Extent, formats: &[String]) -> Option<Extent> {
        if range.length > SMALL {
            return None;
        }
        let key = (range.length, formats.to_vec());
        let mut others = self.inside.seen.remove(&key).unwrap_or_default();
        let mut mine = None;
        let found = if let Some((e, _)) = others.iter().find(|(e, _)| *e == range) {
            Some(*e)
        } else if others.is_empty() {
            None
        } else {
            mine = self.sha256_of(range);
            others.iter_mut().find_map(|(e, d)| {
                if d.is_none() {
                    *d = self.sha256_of(*e);
                }
                (d.is_some() && *d == mine).then_some(*e)
            })
        };
        if found.is_none() && self.inside.remembered < REMEMBERED {
            others.push((range, mine));
            self.inside.remembered += 1;
        }
        if !others.is_empty() {
            self.inside.seen.insert(key, others);
        }
        found
    }

    /// [`Driver::digest`], once for each range.
    pub(super) fn digest_once(&mut self, algorithm: msg::Algorithm, r: Extent) -> Option<Vec<u8>> {
        let key = (algorithm as u8, r.source, r.offset, r.length);
        if let Some(d) = self.inside.digests.get(&key) {
            return Some(d.clone());
        }
        let d = self.digest(algorithm, r)?;
        if self.inside.digests.len() < REMEMBERED {
            self.inside.digests.insert(key, d.clone());
        }
        Some(d)
    }

    fn sha256_of(&mut self, range: Extent) -> Option<[u8; 32]> {
        self.digest(msg::Algorithm::Sha256, range)?.try_into().ok()
    }

    /// How many bytes a hunt may decode.
    pub(super) fn may_decode(&mut self) -> u64 {
        if let Some(n) = self.config.hunt_decoded.or(self.inside.may_decode) {
            return n;
        }
        let files = self.store.sources().filter(|s| s.kind != SourceKind::Derived).map(|s| if let EndState::Final(n) | EndState::Pending(n) = s.end { n } else { 0 });
        *self.inside.may_decode.insert((256u64 << 20).saturating_add(files.sum::<u64>().saturating_mul(20)))
    }

    /// A derived source was read: of all that are, those read the longest ago let go of their output if it is too much. It is decoded again if it
    /// is needed again.
    pub(super) fn keep_less(&mut self, source: u64) {
        let kept = &mut self.inside.kept;
        if kept.last() == Some(&source) {
            return;
        }
        kept.retain(|s| *s != source);
        kept.push(source);
        let mut sum = 0;
        let mut gone = Vec::new();
        for (n, s) in kept.iter().rev().enumerate() {
            let size = self.derived.get(s).map_or(0, |r| r.held());
            sum += size;
            if size == 0 || sum > KEPT || n >= KEEPERS {
                gone.push(*s);
            }
        }
        kept.retain(|s| *s == source || !gone.contains(s));
        for s in gone.iter().filter(|s| **s != source) {
            if let Some(r) = self.derived.get_mut(s) {
                r.let_go();
            }
        }
    }
}

/// What of `whole` is in none of `taken`, if it is long enough.
fn gaps(whole: Extent, mut taken: Vec<Extent>) -> Vec<Extent> {
    taken.sort_by_key(|t| t.offset);
    let end = whole.offset.saturating_add(whole.length);
    let mut out = Vec::new();
    let mut at = whole.offset;
    let last = Extent { offset: end, length: 0, ..whole };
    for t in taken.into_iter().chain([last]) {
        let to = t.offset.min(end);
        if to >= at.saturating_add(GAP) {
            out.push(Extent { offset: at, length: to - at, ..whole });
        }
        at = at.max(t.offset.saturating_add(t.length));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn what_is_between_entries() {
        let e = |offset, length| Extent { source: 1, offset, length };
        assert_eq!(gaps(e(100, 1000), vec![e(400, 100), e(130, 50), e(150, 20), e(700, 144)]), [e(844, 256)]);
        assert_eq!(gaps(e(0, 1000), vec![e(300, 5000)]), [e(0, 300)]);
        assert_eq!(gaps(e(0, 1000), vec![]), [e(0, 1000)]);
        // A range that a header made up.
        assert_eq!(gaps(e(0, 1000), vec![e(u64::MAX, 9), e(0, u64::MAX)]), []);
    }
}
