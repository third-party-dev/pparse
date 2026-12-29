//! `sweep` requests: where tags are in a range, and `judge` requests: what the plugins say to them (spec/hunting.md).

use super::*;
use crate::probe::{Ended, exchange, run};
use pparse_hunt::{Bounds, Hit, Matcher, WORK};
use pparse_msg::hunt::{Candidate, End, Judge, JudgeHit, Verdict};

/// The hits of a sweep, and where to go on.
pub struct Swept {
    pub matcher: Rc<Matcher>,
    pub hits: Vec<Hit>,
    pub next: Option<u64>,
}

/// The kind of the nodes that a hunt asks for, one for each thing it found.
pub(super) const FINDING: &str = "finding";
/// And for each thing that a container holds.
pub(super) const CONTENT: &str = "content";

/// Blocks in one reply to `stats`, and what is read at once for it.
const MAX_BLOCKS: u64 = 256;
const PIECE: u64 = 1 << 18;

/// The memory of a hunt.
#[derive(Default)]
pub(super) struct Room {
    /// Findings that have ended and may still have a tree below them.
    ended: Vec<NodeRef>,
    /// What is held when those trees are unloaded; 0 before the first finding.
    next: u64,
    /// Findings and nodes since that was looked at, since it takes a walk over the store.
    since: (u32, u64),
    /// The trees that went. A walk that loads what is not loaded yet (`load_all`) must not bring them back: only who names one does.
    pub gone: BTreeSet<u64>,
    /// Not even the findings alone fit.
    pub full: bool,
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
        let (hits, next) = self.sweep_with(&matcher, space, range, align, max);
        Swept { matcher, hits, next }
    }

    /// The same with tags of the caller, and where to go on.
    pub fn sweep_with(&mut self, matcher: &Matcher, space: Extent, range: Extent, align: u64, max: u64) -> (Vec<Hit>, Option<u64>) {
        if self.maps.of.contains_key(&range.source) {
            let (hits, next, all) = self.map_sweep(matcher, space, range, align.max(1), max as usize);
            self.inside.cut |= !all;
            return (hits, next);
        }
        let bounds = |e: Extent| Bounds { from: e.offset, to: e.offset.saturating_add(e.length) };
        let there = match self.store.source(range.source).map(|s| s.end) {
            Ok(EndState::Final(n) | EndState::Pending(n)) => n,
            _ => u64::MAX,
        };
        // The hits are judged next, and what they read of a source that is decoded should still be there.
        let work = if self.derived.contains_key(&range.source) { WORK.min(self.config.derived_keep as u64 / 2) } else { WORK };
        let read = |offset, length: u64| self.read_range(Extent { source: range.source, offset, length: length.min(there.saturating_sub(offset)) });
        matcher.sweep(read, bounds(space), bounds(range), align.max(1), max as usize, work)
    }

    pub(super) fn sweep(&mut self, node: NodeRef, range: Extent, tags: Option<&[(&str, &str)]>, align: u64, max: u64) -> OwnedReply {
        let span = self.store.node(node).ok().and_then(|n| n.span).unwrap_or(range);
        self.inside.cut = false;
        let Swept { matcher: m, hits, next } = self.sweep_range(span, range, tags, align, max);
        if self.inside.cut {
            let _ = self.store.error_add(node, ErrorCode::Limit.name(), "the hunt may not read more");
        }
        let hits = hits.iter().map(|h| {
            let (entry, tag) = m.tag(h.tag);
            msg::hunt::SweepHit { entry, tag, offset: h.offset, passed: h.passed, unknown: h.unknown }
        });
        let mut out = Vec::new();
        msg::Reply { id: 0, result: msg::ReplyResult::Sweep { hits: hits.collect(), next } }.encode(&mut out);
        OwnedReply::Hunt(out)
    }

    /// What the plugin of an entry says to one hit in `space`: an encoded verdict. It depends on nothing else, so hits can be judged in
    /// any order.
    pub fn judge_hit(&mut self, space: Extent, entry: &str, tag: &str, offset: u64) -> Vec<u8> {
        self.verdict(space, entry, tag, offset).unwrap_or_else(|why| encoded(&Verdict::Undecided(why)))
    }

    fn verdict(&mut self, space: Extent, entry: &str, tag: &str, offset: u64) -> core::result::Result<Vec<u8>, &'static str> {
        const NOBODY: &str = "unavailable";
        let end = space.offset.saturating_add(space.length);
        let table = self.table().ok_or(NOBODY)?;
        let e = table.entry(entry).ok_or(NOBODY)?;
        let (judge, t) = (e.judge.ok_or(NOBODY)?, e.tags.iter().find(|t| t.name == tag).ok_or(NOBODY)?);
        let start = offset.checked_sub(t.at.unwrap_or(0)).filter(|s| *s >= space.offset && offset < end).ok_or(NOBODY)?;
        let fixed = self.entry_fixed(e).ok_or(NOBODY)?;
        let ctx = if judge == Judge::Probe { self.plugins.probe_context(&e.plugin) } else { self.plugins.judge_context(&e.plugin) };
        let mut ctx = ctx.ok_or(NOBODY)?;
        let mut read = |r| self.read_range(r);
        if judge == Judge::Probe {
            t.at.ok_or(NOBODY)?;
            let range = Extent { offset: start, length: end - start, ..space };
            let evidence = alloc::vec!["probe"];
            let candidate = Candidate { start, length: range.length, end: End::Open, checked: 0, part: false, evidence, variant: None };
            return match run(&mut *ctx, &mut read, range, &dec(&fixed), "") {
                Some(true) => Ok(encoded(&Verdict::Candidate(candidate))),
                Some(false) => Ok(encoded(&Verdict::No)),
                None => Err("probe"),
            };
        }
        let state = Value::List(alloc::vec![Value::Text("judge"), Value::Text(tag), Value::Int(offset.into())]);
        let said = match exchange(&mut *ctx, &mut read, space, &dec(&fixed), &state) {
            Ended::Done(said) => said,
            Ended::Trap => return Err("trap"),
            Ended::Limit => return Err("limit"),
            Ended::Invalid => return Err("invalid"),
        };
        match Verdict::decode(&said, &Limits::DEFAULT) {
            Ok(Verdict::Candidate(c)) if c.length == 0 || c.start < space.offset || c.start.checked_add(c.length).is_none_or(|e| e > end) => Err("invalid"),
            Ok(_) => Ok(said),
            Err(_) => Err("invalid"),
        }
    }

    /// A node has ended. If the store of a hunt gets too large, the trees below the findings go: each can be loaded again.
    pub(super) fn make_room(&mut self, node: NodeRef) {
        if !self.config.hunt || self.store.node(node).ok().is_none_or(|n| n.kind != FINDING) {
            return;
        }
        let most = self.config.hunt_memory;
        self.room.ended.push(node);
        if self.room.next == 0 {
            self.room.next = most / 2;
        }
        let nodes = self.runs.len() as u64;
        self.room.since.0 += 1;
        if self.room.since.0 < 64 && nodes < self.room.since.1 + 4096 {
            return;
        }
        self.room.since = (0, nodes);
        if self.held() < self.room.next {
            return;
        }
        self.unload_ended();
        // The next time is when half of what is left is used, so this does not happen after each finding.
        let held = self.held();
        self.room.since.1 = self.runs.len() as u64;
        self.room.next = held + most.saturating_sub(held) / 2;
        // Making room takes a second copy of the store for a moment.
        self.room.full = held > most / 2;
    }

    /// The parse of one finding would take more than there is for the hunt: it has to end. Its finding says so, and the hunt goes on.
    pub(super) fn crowded(&mut self, node: NodeRef) -> bool {
        let most = self.config.hunt_memory;
        let over = |d: &Self| 2 * (d.store.held_by_rows() + (d.runs.len() * 2 * (size_of::<Run>() + 16)) as u64) > most;
        if !self.config.hunt || !over(self) || self.store.node(node).ok().is_none_or(|n| n.parent.is_none() || matches!(n.kind, FINDING | CONTENT)) {
            return false;
        }
        if !self.room.ended.is_empty() {
            self.unload_ended();
        }
        // When the finding has ended, this is looked at again in any case.
        self.room.since.0 = 64;
        over(self)
    }

    fn unload_ended(&mut self) {
        for f in core::mem::take(&mut self.room.ended) {
            let below: Vec<NodeRef> = self.store.children(f).map(|c| c.collect()).unwrap_or_default();
            for c in below {
                // What was found in a content is nowhere else.
                if self.store.node(c).is_ok_and(|n| n.kind != CONTENT) {
                    if self.unload(c).is_ok() {
                        self.room.gone.insert(c.id);
                    }
                }
            }
        }
        self.store.compact();
    }

    /// What the process takes for the store and what is known of each run. Tables are half empty on average and freed memory is in pieces:
    /// with 20,000 to 200,000 findings it was 2.3 times what is in the tables.
    fn held(&self) -> u64 {
        2 * (self.store.footprint() + (self.runs.len() * 2 * (size_of::<Run>() + 16)) as u64)
    }

    /// How often each value is in each block of `range`.
    pub(super) fn stats(&mut self, range: Extent, block: u64) -> OwnedReply {
        let blocks = range.length.div_ceil(block).min((WORK / block).clamp(1, MAX_BLOCKS));
        let end = range.offset + range.length.min(blocks * block);
        let mut counts = Vec::with_capacity(blocks as usize * 1024);
        for from in (0..blocks).map(|n| range.offset + n * block) {
            // Four tables, since the same value again and again would wait for itself.
            let mut n = [[0u32; 256]; 4];
            let (mut at, to) = (from, end.min(from + block));
            while at < to {
                let data = self.read_range(Extent { source: range.source, offset: at, length: (to - at).min(PIECE) });
                let mut four = data.chunks_exact(4);
                for b in &mut four {
                    for (n, b) in n.iter_mut().zip(b) {
                        n[usize::from(*b)] += 1;
                    }
                }
                four.remainder().iter().for_each(|b| n[0][usize::from(*b)] += 1);
                if data.is_empty() {
                    break;
                }
                at += data.len() as u64;
            }
            counts.extend((0..256).flat_map(|v| n.iter().map(|n| n[v]).sum::<u32>().to_le_bytes()));
        }
        let mut out = Vec::new();
        msg::Reply { id: 0, result: msg::ReplyResult::Stats { counts: &counts, next: (end < range.offset + range.length).then_some(end) } }.encode(&mut out);
        OwnedReply::Hunt(out)
    }

    pub(super) fn judge(&mut self, space: Extent, hits: &[JudgeHit]) -> OwnedReply {
        let said: Vec<Vec<u8>> = hits.iter().map(|h| self.judge_hit(space, h.entry, h.tag, h.offset)).collect();
        let verdicts = said.iter().map(|v| Verdict::decode(v, &Limits::DEFAULT).unwrap_or(Verdict::Undecided("invalid"))).collect();
        let mut out = Vec::new();
        msg::Reply { id: 0, result: msg::ReplyResult::Judge(verdicts) }.encode(&mut out);
        OwnedReply::Hunt(out)
    }
}

fn encoded(v: &Verdict) -> Vec<u8> {
    let mut out = Vec::new();
    v.encode(&mut out);
    out
}
