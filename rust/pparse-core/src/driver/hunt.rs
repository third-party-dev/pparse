//! `sweep` requests: where tags are in a range (spec/hunting.md).

use super::*;
use pparse_hunt::{Bounds, Hit, Matcher, WORK};

/// The hits of a sweep, and where to go on.
pub struct Swept {
    pub matcher: Rc<Matcher>,
    pub hits: Vec<Hit>,
    pub next: Option<u64>,
}

/// If a range is all inside a span.
pub(super) fn inside(span: Extent, range: Extent) -> bool {
    range.source == span.source && range.offset >= span.offset && range.offset.checked_add(range.length).is_some_and(|end| end <= span.offset.saturating_add(span.length))
}

impl<P: Plugins, S: Sources, L: Policy> Driver<P, S, L> {
    /// The tags to look for: all of the table, or the pairs of an entry and a tag that are there.
    fn matcher(&mut self, only: Option<&[(&str, &str)]>) -> Rc<Matcher> {
        if let (None, Some(m)) = (only, &self.matcher) {
            return m.clone();
        }
        let mut tags = Vec::new();
        if let Some(table) = self.table() {
            for e in table.entries() {
                let wanted = |name: &str| only.is_none_or(|o| o.contains(&(e.name.as_str(), name)));
                tags.extend(e.tags.iter().filter(|t| wanted(&t.name)).map(|t| (e.name.clone(), t.clone())));
            }
        }
        let m = Rc::new(Matcher::new(tags));
        if only.is_none() {
            self.matcher = Some(m.clone());
        }
        m
    }

    /// Tags in `range`, which is inside of `space`, without a node: what a `sweep` request gives a hunt plugin.
    pub fn sweep_range(&mut self, space: Extent, range: Extent, tags: Option<&[(&str, &str)]>, align: u64, max: u64) -> Swept {
        let matcher = self.matcher(tags);
        let bounds = |e: Extent| Bounds { from: e.offset, to: e.offset.saturating_add(e.length) };
        let there = match self.store.source(range.source).map(|s| s.end) {
            Ok(EndState::Final(n) | EndState::Pending(n)) => n,
            _ => u64::MAX,
        };
        let read = |offset, length: u64| self.read_range(Extent { source: range.source, offset, length: length.min(there.saturating_sub(offset)) });
        let (hits, next) = matcher.sweep(read, bounds(space), bounds(range), align.max(1), max as usize, WORK);
        Swept { matcher, hits, next }
    }

    pub(super) fn sweep(&mut self, node: NodeRef, range: Extent, tags: Option<&[(&str, &str)]>, align: u64, max: u64) -> OwnedReply {
        let span = self.store.node(node).ok().and_then(|n| n.span).unwrap_or(range);
        let Swept { matcher: m, hits, next } = self.sweep_range(span, range, tags, align, max);
        let hits = hits.iter().map(|h| {
            let (entry, tag) = m.tag(h.tag);
            msg::hunt::SweepHit { entry, tag, offset: h.offset, passed: h.passed, unknown: h.unknown }
        });
        let mut out = Vec::new();
        msg::Reply { id: 0, result: msg::ReplyResult::Sweep { hits: hits.collect(), next } }.encode(&mut out);
        OwnedReply::Hunt(out)
    }
}
