//! From an offset to the nodes that have it. For each layer, the spans of its nodes, sorted by where they start.

use pparse_core::{NodeRef, Store};
use std::collections::BTreeMap;

struct Span {
    start: u64,
    end: u64,
    node: u64,
    /// The greatest end of this span and all before it: where a search to the left can stop.
    reach: u64,
}

#[derive(Default)]
pub struct Places {
    layers: BTreeMap<u64, Vec<Span>>,
}

impl Places {
    pub fn new(store: &Store) -> Self {
        let mut layers: BTreeMap<u64, Vec<Span>> = BTreeMap::new();
        for root in store.roots() {
            let _ = store.walk(root, |n, _| {
                if let Some(s) = store.node(n).ok().and_then(|v| v.span).filter(|s| s.length > 0) {
                    layers.entry(s.source).or_default().push(Span { start: s.offset, end: s.offset.saturating_add(s.length), node: n.id, reach: 0 });
                }
                true
            });
        }
        for spans in layers.values_mut() {
            spans.sort_by_key(|s| (s.start, std::cmp::Reverse(s.end), s.node));
            let mut reach = 0;
            for s in spans {
                reach = reach.max(s.end);
                s.reach = reach;
            }
        }
        Places { layers }
    }

    /// The nodes that have all of `offset..end`, the narrowest first. Of equal ones the later, which is the deeper, first.
    pub fn claims(&self, store: &Store, layer: u64, offset: u64, end: u64) -> Vec<NodeRef> {
        let Some(spans) = self.layers.get(&layer) else { return Vec::new() };
        let after = spans.partition_point(|s| s.start <= offset);
        let mut hits: Vec<&Span> = spans[..after].iter().rev().take_while(|s| s.reach > offset).filter(|s| s.end >= end && s.end > offset).collect();
        hits.sort_by_key(|s| (s.end - s.start, std::cmp::Reverse(s.node)));
        hits.iter().filter_map(|s| store.node_ref(s.node).ok()).collect()
    }

    /// The nodes nearest to an offset that is in none of them: the outermost one that starts next, and the last one that started before.
    pub fn beside(&self, store: &Store, layer: u64, offset: u64) -> Vec<NodeRef> {
        let Some(spans) = self.layers.get(&layer) else { return Vec::new() };
        let after = spans.partition_point(|s| s.start <= offset);
        let before = spans[..after].iter().rev().take(1000).find(|s| s.end <= offset);
        spans.get(after).into_iter().chain(before).filter_map(|s| store.node_ref(s.node).ok()).collect()
    }

    /// Where the next node after `offset` starts, if there is one.
    pub fn next(&self, layer: u64, offset: u64) -> Option<u64> {
        let spans = self.layers.get(&layer)?;
        spans.get(spans.partition_point(|s| s.start <= offset)).map(|s| s.start)
    }
}
