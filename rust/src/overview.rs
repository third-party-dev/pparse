//! Where the rows of the tree are in a layer, as blocks in lanes, and the bytes that none of them explains.

use crate::rows::{self, Tree};
use pparse_core::{EndState, NodeRef};
use std::collections::BTreeMap;

/// Lanes that are kept. What nests deeper is counted and not drawn.
const MOST_LANES: usize = 200;
/// How far to look for the frame around the input of a decoder.
const FAR: usize = 1000;

pub struct Block {
    pub start: u64,
    pub end: u64,
    /// The row. For what a decoder reads: the row that has the decoded bytes, if one does.
    pub node: Option<NodeRef>,
    /// The layer that is made from these bytes.
    pub into: Option<u64>,
}

#[derive(Default)]
pub struct Layer {
    /// In each lane the blocks are sorted and apart.
    pub lanes: Vec<Vec<Block>>,
    /// Start and end of what no row has for its own, or only as the frame around others.
    pub gaps: Vec<(u64, u64)>,
    /// Where the last block ends.
    pub reach: u64,
    /// Nodes that are not opened, so that what is in them is not known.
    pub closed: usize,
    /// Blocks that nest too deep.
    pub deeper: usize,
}

pub struct Overview {
    layers: BTreeMap<u64, Layer>,
    /// How many layers had a known end.
    ended: usize,
}

fn ended(store: &pparse_core::Store) -> usize {
    store.sources().filter(|s| matches!(s.end, EndState::Final(_))).count()
}

struct Item {
    block: Block,
    parent: Option<usize>,
    /// Others are in it, so that alone it says nothing about a byte.
    frame: bool,
    /// Nobody understood these bytes: a parser failed, or it was the one that takes anything.
    blank: bool,
    lane: usize,
}

impl Overview {
    pub fn new(store: Tree<'_>) -> Overview {
        let store = Tree { all: false, ..store };
        let mut items: BTreeMap<u64, Vec<Item>> = BTreeMap::new();
        let mut closed: BTreeMap<u64, usize> = BTreeMap::new();
        // The rows around the one that is looked at, for each layer: how deep, and which item.
        let mut around: BTreeMap<u64, Vec<(usize, usize)>> = BTreeMap::new();
        for root in store.roots() {
            let _ = store.walk(root, |n, deep| {
                if store.parent(n).ok().flatten().is_some_and(|p| rows::folds_into(store, p) == Some(n)) {
                    return true;
                }
                let chain = rows::chain(store, n);
                let views: Vec<_> = chain.iter().filter_map(|n| store.node(*n).ok()).collect();
                let blank = views.iter().any(|v| v.failed) || views.last().is_some_and(|v| v.parser.id == "bytes");
                let mut seen: Vec<u64> = Vec::new();
                for s in views.iter().filter_map(|v| v.span).filter(|s| s.length > 0) {
                    if seen.contains(&s.source) {
                        continue;
                    }
                    seen.push(s.source);
                    let all = items.entry(s.source).or_default();
                    let stack = around.entry(s.source).or_default();
                    while stack.last().is_some_and(|(d, _)| *d >= deep) {
                        stack.pop();
                    }
                    let parent = stack.last().map(|(_, i)| *i);
                    if let Some(p) = parent {
                        all[p].frame = true;
                    }
                    stack.push((deep, all.len()));
                    all.push(Item { block: Block { start: s.offset, end: s.offset.saturating_add(s.length), node: Some(n), into: None }, parent, frame: false, blank, lane: 0 });
                }
                if let Some(v) = views.last().filter(|v| !v.loaded && !v.failed) {
                    if let Some(s) = v.span.or(views.iter().rev().find_map(|v| v.span)) {
                        *closed.entry(s.source).or_default() += 1;
                    }
                }
                true
            });
        }
        // What decoders read. The row to go to is the first one in the layer that they make.
        let first: BTreeMap<u64, NodeRef> = items.iter().filter_map(|(l, all)| Some((*l, all.first()?.block.node?))).collect();
        for s in store.sources() {
            for i in s.derivation.iter().flat_map(|d| &d.inputs).filter(|i| i.length > 0) {
                let block = Block { start: i.offset, end: i.offset.saturating_add(i.length), node: first.get(&s.id).copied(), into: Some(s.id) };
                items.entry(i.source).or_default().push(Item { block, parent: None, frame: false, blank: false, lane: 0 });
            }
        }
        let mut layers: BTreeMap<u64, Layer> = items.into_iter().map(|(l, all)| (l, laid(all))).collect();
        for s in store.sources() {
            let layer = layers.entry(s.id).or_default();
            layer.closed = closed.get(&s.id).copied().unwrap_or(0);
            let end = if let EndState::Final(n) = s.end { n } else { layer.reach };
            // What lies behind the end is none of it.
            layer.gaps.iter_mut().for_each(|g| g.1 = g.1.min(end));
            if layer.lanes.is_empty() && layer.deeper == 0 {
                layer.gaps = vec![(0, end)];
            }
            layer.gaps.retain(|g| g.0 < g.1);
        }
        Overview { layers, ended: ended(store.store) }
    }

    /// Whether the end of a layer was found since.
    pub fn old(&self, store: &pparse_core::Store) -> bool {
        self.ended != ended(store)
    }

    pub fn layer(&self, id: u64) -> Option<&Layer> {
        self.layers.get(&id)
    }
}

/// Lanes for the items of one layer, and the gaps. The last gap has no end yet.
fn laid(mut all: Vec<Item>) -> Layer {
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_key(|i| (all[*i].block.start, std::cmp::Reverse(all[*i].block.end), *i));
    let mut layer = Layer::default();
    let mut ends: Vec<u64> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for i in &order {
        let (start, end) = (all[*i].block.start, all[*i].block.end);
        while open.last().is_some_and(|o| all[*o].block.end <= start) {
            open.pop();
        }
        if all[*i].block.into.is_some() {
            let around = open.iter().rev().take(FAR).copied().filter(|o| all[*o].block.end >= end && all[*o].block.into.is_none()).min_by_key(|o| all[*o].block.end - all[*o].block.start);
            all[*i].parent = around;
            if let Some(p) = around {
                all[p].frame = true;
            }
        }
        open.push(*i);
        // Under the row it is in, where there is room.
        let from = all[*i].parent.map_or(0, |p| all[p].lane + 1);
        let lane = (from..ends.len()).find(|l| ends[*l] <= start).unwrap_or(ends.len().max(from));
        all[*i].lane = lane;
        if lane < MOST_LANES {
            ends.resize(ends.len().max(lane + 1), 0);
            ends[lane] = end;
        }
        layer.reach = layer.reach.max(end);
    }
    let mut at = 0;
    for i in &order {
        let x = &all[*i];
        if x.frame || x.blank {
            continue;
        }
        if x.block.start > at {
            layer.gaps.push((at, x.block.start));
        }
        at = at.max(x.block.end);
    }
    layer.gaps.push((at, u64::MAX));
    // Where a frame begins or ends, another one is around the bytes: that is another gap.
    let mut edges: Vec<u64> = all.iter().filter(|x| x.frame).flat_map(|x| [x.block.start, x.block.end]).collect();
    edges.sort_unstable();
    edges.dedup();
    let mut next = edges.into_iter().peekable();
    let mut gaps = Vec::with_capacity(layer.gaps.len());
    for (mut start, end) in std::mem::take(&mut layer.gaps) {
        while let Some(e) = next.next_if(|e| *e < end) {
            if e > start {
                gaps.push((start, e));
                start = e;
            }
        }
        gaps.push((start, end));
    }
    layer.gaps = gaps;
    layer.lanes.resize_with(ends.len(), Vec::new);
    let mut all: Vec<Option<Item>> = all.into_iter().map(Some).collect();
    for i in order {
        if let Some(x) = all[i].take() {
            match layer.lanes.get_mut(x.lane) {
                Some(l) => l.push(x.block),
                None => layer.deeper += 1,
            }
        }
    }
    layer
}

/// What is drawn in one lane between `from` and `to`: blocks, and in place of several that are narrower than `least`, their number.
pub fn drawn(lane: &[Block], from: u64, to: u64, least: u64) -> Vec<(u64, u64, Result<&Block, usize>)> {
    let mut out: Vec<(u64, u64, Result<&Block, usize>)> = Vec::new();
    for b in &lane[lane.partition_point(|b| b.end <= from)..] {
        if b.start >= to {
            break;
        }
        let narrow = |a: u64, z: u64| z - a < least;
        if let Some((start, end, what)) = out.last_mut() {
            let few = if what.is_err() { true } else { narrow(*start, *end) };
            if few && narrow(b.start, b.end) && b.start - *end < least {
                *end = b.end;
                *what = Err(match what { Err(n) => *n + 1, Ok(_) => 2 });
                continue;
            }
        }
        out.push((b.start, b.end, Ok(b)));
    }
    out
}

/// The gaps between `from` and `to`, those together that are too near to be told apart.
pub fn joined(gaps: &[(u64, u64)], from: u64, to: u64, least: u64) -> Vec<(u64, u64)> {
    let mut out: Vec<(u64, u64)> = Vec::new();
    for g in &gaps[gaps.partition_point(|g| g.1 <= from)..] {
        if g.0 >= to {
            break;
        }
        match out.last_mut() {
            Some(l) if g.0 - l.1 < least => l.1 = g.1,
            _ => out.push(*g),
        }
    }
    out
}
