//! The hunt: what begins where in bytes that nobody has named, such as an image of a disk (spec/hunting.md). It asks the host where tags are
//! (`sweep`), asks the plugins of those formats about each place (`judge`), and makes a node of the kind `finding` for each candidate.
//!
//! * The root is `{searched, hits, undecided, skipped, sure, likely, weak}`; the last three count the findings, and `not_kept` those for which the
//!   host had no memory. `searched` grows as the hunt goes on.
//! * A `finding` has the widest range that the format can have ([`finding`] says what is in it). Below it is what the format's parser makes of the
//!   range. Findings come in the order in which they were certain, and none is taken back.
//! * Hits are looked at one after the other, in order of offset. So neither the size of a batch nor of a step changes a result.
//!
//! What a container holds is a space of its own: below its finding there is a node of the kind `content` for each, which this plugin runs as well.
//! One that is a known format has a finding for that, and any other is hunted like a file.
//!
//! Three rules relate candidates of one format:
//! * **Parts are joined** where one starts at the end of another.
//! * **A whole candidate takes over** the parts inside it, and ends one that comes before it and has no end.
//! * **The hunt goes on behind** a candidate whose end is exact, or claimed and confirmed: something begins there, or the space ends. What it
//!   passes over is counted. With `everything`, nothing is.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod finding;
mod region;
mod relate;
mod state;

use alloc::vec;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::msg::hunt::{End, JudgeHit, MAX_JUDGED};
use pparse_sdk::msg::*;
use pparse_sdk::{Plugin, Probe, Sessions, export_plugin};
use finding::Finding;
use state::{About, Found, Hit, Said, St, Stage, opt, text};

/// Parts that are kept because they could still be continued.
const MAX_RUNS: usize = 1024;
/// How far behind a claimed end something that begins there may have its tag, and how many of those places are judged.
const BEHIND: u64 = 4096;
const MAX_BEHIND: u64 = 64;

const SWEEP: u64 = 1;
const SWEEP_BEHIND: u64 = 2;
const JUDGE_BEHIND: u64 = 3;
const JUDGE: u64 = 4;
const IDENTIFY: u64 = 5;
const KNOWN: u64 = 6;
/// The first finding; more than 65,536 hits are never judged at once.
const FINDING: u64 = 1 << 32;
const STATS: u64 = 7;
/// Findings that are requested in one step.
const MAX_FINDINGS: usize = 256;

/// Places in `counts`.
const HITS: usize = 0;
const UNDECIDED: usize = 1;
const SKIPPED: usize = 2;
/// The first of the levels of [`finding::LEVELS`].
const FINDINGS: usize = 3;
const NOT_KEPT: usize = 6;

pub struct Options {
    /// The start of a format is a multiple of this, from the start of the space.
    align: u64,
    /// Hits that a sweep is asked for. With few, a sweep through data that is full of hits begins again and again in the same block.
    batch: u64,
    everything: bool,
    /// Of a file, with the formats that have the extension.
    name: Option<Vec<u8>>,
    formats: Vec<String>,
    /// Parse a list of findings instead of a file.
    relate: bool,
}

pub struct Hunt {
    options: Options,
    sessions: Sessions<St>,
    findings: Sessions<Finding>,
    /// Lists that are being related.
    lists: BTreeMap<(u64, u64), relate::Relate>,
    /// What this step's output borrows from.
    st: St,
    finding: Option<Finding>,
    /// The nodes whose state these two are if they go on. They are put back at the next step, since a copy of thousands of hits takes time.
    st_of: Option<(u64, u64)>,
    finding_of: Option<(u64, u64)>,
    space: Span,
    /// The findings that this step requests.
    found: Vec<Found>,
    /// What this step says about bytes that nothing explains: from, to, and the place of its name.
    regions: Vec<(u64, u64, usize)>,
}

/// Added to the place of the open finding if this step doesn't request it yet.
const LATER: u64 = 1 << 32;

/// What a step ends with.
enum Next {
    Sweep(u64),
    Judge,
    SweepBehind(u64),
    JudgeBehind,
    /// Only findings are left.
    Findings,
    /// What the file is as a whole.
    File,
    /// How often each value is in bytes that belong to no finding.
    Stats(u64, u64),
    Done,
}

impl Hunt {
    fn emit(&mut self, mut f: Found) {
        self.st.first |= f.start == self.space.offset;
        if f.parts > 0 && f.end == End::Exact {
            // Where the last part ends is known, and not where the format does.
            f.end = End::Claimed;
        }
        self.st.ready.push(f);
    }

    /// A content of a container, before it is hunted: what it is by the rules for files. `None` if it is to be hunted.
    fn content(&mut self, input: &Input) -> Option<bool> {
        let about = self.st.about.as_mut().filter(|a| a.stage != Stage::Hunt)?;
        let reply = input.replies.first().map(|r| &r.result);
        match about.stage {
            Stage::Begin if !about.gap => {
                about.stage = Stage::Identify;
                return Some(false);
            }
            Stage::Identify => {
                if let Some((parser, profile)) = reply.and_then(|r| if let ReplyResult::Value(v) = r { one(v) } else { None }) {
                    self.finding = Some(Finding::known(about, parser, profile, input.span));
                    about.stage = Stage::Known;
                    return Some(false);
                }
            }
            Stage::Known => {
                if matches!(reply, Some(ReplyResult::Error(e)) if e.code == ErrorCode::Limit) {
                    self.st.counts[NOT_KEPT] += 1;
                }
                return Some(true);
            }
            _ => {}
        }
        about.stage = Stage::Hunt;
        None
    }

    /// What a step for a content asks, or its value at the end.
    fn about<'a>(&'a self, about: &'a About, done: bool, space: Span) -> Output<'a> {
        let mut value = named(about);
        if self.st.counts[NOT_KEPT] > 0 {
            value.push((Value::Text("not_kept"), Value::Int(self.st.counts[NOT_KEPT].into())));
        }
        let requests = match (done, &self.finding) {
            (true, _) => vec![],
            (_, Some(f)) => vec![f.request(KNOWN, space)],
            _ => vec![Request::Identify { id: IDENTIFY, name: about.readable(), range: space }],
        };
        let ops = vec![Op::Set { node: NodeTarget::SelfNode, path: vec![], value: Value::Map(value) }];
        Output { live: !done, state: Value::Null, ops, requests, status: if done { Status::Done(space.length) } else { Status::Wait } }
    }

    /// In a gap of a container, its own parts are no findings.
    fn own(&self, f: &Found) -> bool {
        let elsewhere = |w: &alloc::string::String| ["start-missing", "start-wrong", "anywhere"].contains(&w.as_str());
        self.st.about.as_ref().is_some_and(|a| a.gap && a.own == f.entry && (f.parts > 0 || f.evidence.iter().any(elsewhere)))
    }

    /// Take the replies to what the last step asked.
    fn replies(&mut self, input: &Input) -> Result<(), ErrorCode> {
        let mut confirmed = None;
        for r in &input.replies {
            match &r.result {
                // A finding says how sure it is.
                ReplyResult::Child { value, consumed, .. } if r.id >= FINDING => {
                    let level = value.as_ref().and_then(finding::level).unwrap_or(finding::WEAK);
                    if let Some((_, start, entry)) = self.st.open.take_if(|(n, ..)| FINDING + *n == r.id) {
                        // If its parser could read it, the hunt goes on behind it.
                        if let Some(skipped) = value.as_ref().and_then(finding::ended) {
                            let to = start.saturating_add(*consumed);
                            self.st.counts[SKIPPED] += skipped;
                            if !self.options.everything {
                                self.st.skip = self.st.skip.max(to);
                            }
                            state::cover(&mut self.st.read, &entry, to);
                            self.st.explained.push((start, to));
                        }
                    }
                    self.st.counts[FINDINGS + level] += 1;
                }
                ReplyResult::Error(e) if r.id >= FINDING => {
                    self.st.open.take_if(|(n, ..)| FINDING + *n == r.id);
                    self.st.counts[if e.code == ErrorCode::Limit { NOT_KEPT } else { FINDINGS + finding::WEAK }] += 1;
                }
                // Nobody can say what the file is.
                ReplyResult::Error(_) if r.id == IDENTIFY => {}
                ReplyResult::Value(v) if r.id == IDENTIFY => {
                    let [_, _, _, sure, likely, _, not_kept] = self.st.counts;
                    if let Some((parser, profile)) = one(v) {
                        self.st.file = 2;
                        self.finding = Some(Finding::file(&self.options.formats, sure + likely + not_kept == 0, parser, profile, input.span));
                    }
                }
                ReplyResult::Error(e) => return Err(e.code),
                ReplyResult::Sweep { hits, next } => {
                    let new = hits.iter().map(|h| Hit { entry: h.entry.into(), tag: h.tag.into(), offset: h.offset, said: Said::Waiting });
                    if r.id == SWEEP {
                        self.st.at = *next;
                        self.st.hits.extend(new);
                    } else {
                        self.st.there = new.take(MAX_BEHIND as usize).collect();
                        confirmed = self.st.there.is_empty().then_some(false);
                    }
                }
                ReplyResult::Stats { counts, .. } => self.regions(counts),
                ReplyResult::Judge(verdicts) if r.id == JUDGE_BEHIND => {
                    let end = self.st.confirming.as_ref().map(|(f, _)| f.to());
                    confirmed = Some(verdicts.iter().any(|v| matches!(v, hunt::Verdict::Candidate(c) if Some(c.start) == end)));
                }
                ReplyResult::Judge(verdicts) => {
                    let first = (r.id - JUDGE) as usize * MAX_JUDGED;
                    for (h, v) in self.st.hits.iter_mut().skip(first).zip(verdicts) {
                        h.said = Said::new(&h.entry, v);
                    }
                }
                _ => return Err(ErrorCode::Internal),
            }
        }
        if let (Some(yes), Some((mut f, hit))) = (confirmed, self.st.confirming.take_if(|_| confirmed.is_some())) {
            self.st.there.clear();
            f.confirmed = yes;
            self.whole(f, hit);
        }
        Ok(())
    }

    fn covered(&self, h: &Hit) -> bool {
        let inside = |ends: &[(String, u64)]| ends.iter().any(|(e, to)| *e == h.entry && h.offset < *to);
        inside(&self.st.read) || (!self.options.everything && (h.offset < self.st.skip || inside(&self.st.covered)))
    }

    /// Look at the hits in order, until something has to be asked.
    fn advance(&mut self, space: Span) -> Next {
        let end = space.offset.saturating_add(space.length);
        if !self.st.began {
            self.st.began = true;
            self.st.at = (space.length > 0).then_some(space.offset);
        }
        if self.st.confirming.is_some() {
            return Next::JudgeBehind;
        }
        if let Some((n, ..)) = &mut self.st.open {
            *n %= LATER;
            return Next::Findings;
        }
        let hits = core::mem::take(&mut self.st.hits);
        let mut rest = hits.into_iter();
        while let Some(h) = rest.next() {
            if self.covered(&h) {
                continue;
            }
            match h.said {
                Said::Waiting => {
                    // Only of a batch that was not judged yet.
                    self.st.hits = core::iter::once(h).chain(rest).filter(|h| !self.covered(h)).collect();
                    return Next::Judge;
                }
                Said::No => self.st.counts[HITS] += 1,
                Said::Undecided => {
                    self.st.counts[HITS] += 1;
                    self.st.counts[UNDECIDED] += 1;
                }
                Said::Yes(f) if self.own(&f) => self.st.counts[HITS] += 1,
                Said::Yes(f) if f.parts > 0 => {
                    self.st.counts[HITS] += 1;
                    self.join(f);
                }
                Said::Yes(mut f) => {
                    self.st.counts[HITS] += 1;
                    if f.end == End::Open {
                        let (start, entry) = (f.start, f.entry.clone());
                        self.whole(f, h.offset);
                        self.st.open = Some((self.st.ready.len() as u64 - 1, start, entry));
                        self.st.hits = rest.collect();
                        return Next::Findings;
                    } else if f.end != End::Claimed || f.to() <= h.offset {
                        self.whole(f, h.offset);
                    } else if f.to() == end {
                        // A header that goes on behind the space is cut there, which confirms nothing.
                        f.confirmed = f.evidence.iter().all(|w| w != "cut");
                        self.whole(f, h.offset);
                    } else {
                        let behind = f.to();
                        self.st.confirming = Some((f, h.offset));
                        self.st.hits = rest.collect();
                        return Next::SweepBehind(behind);
                    }
                }
            }
        }
        if let Some(at) = self.st.at {
            let at = if self.options.everything { at } else { at.max(self.st.skip) };
            if at < end {
                self.st.at = Some(at);
                return Next::Sweep(at);
            }
            self.st.at = None;
        }
        let mut runs = core::mem::take(&mut self.st.runs);
        runs.sort_by(|a, b| (a.start, &a.entry).cmp(&(b.start, &b.entry)));
        runs.into_iter().for_each(|f| self.emit(f));
        if !self.st.ready.is_empty() {
            return Next::Findings;
        }
        if self.st.file == 0 && self.options.name.is_some() && self.st.about.is_none() && !self.st.first && space.length > 0 {
            self.st.file = 1;
            return Next::File;
        }
        if self.finding.is_some() {
            return Next::Findings;
        }
        // A file that is one format has no other bytes, and what a container holds is explained by that.
        if self.st.file == 2 || self.st.about.is_some() {
            return Next::Done;
        }
        self.next_stats(space)
    }

    /// The next part of what no finding explains.
    fn next_stats(&mut self, space: Span) -> Next {
        let end = space.offset.saturating_add(space.length);
        if self.st.gap.is_none() {
            self.st.explained.push((end, end));
            self.st.explained.sort_unstable();
            self.st.gap = Some((space.offset, space.offset));
        }
        while let Some(&(from, to)) = self.st.explained.first() {
            let (start, at) = self.st.gap.unwrap_or((end, end));
            if from.saturating_sub(at) >= region::LEAST {
                return Next::Stats(at, from);
            }
            self.close();
            // What is left of a gap can be too short to ask for.
            self.st.gap = Some((start.max(to), at.max(to)));
            self.st.explained.remove(0);
        }
        Next::Done
    }

    /// Blocks beside one another that resemble the same are one region.
    fn regions(&mut self, counts: &[u8]) {
        let (Some((_, at)), Some(&(to, _))) = (&mut self.st.gap, self.st.explained.first()) else { return };
        let mut done = Vec::new();
        for block in counts.chunks_exact(region::COUNTS) {
            let (from, next) = (*at, to.min(*at + region::BLOCK));
            *at = next;
            let new = region::resembles(block);
            match &mut self.st.region {
                Some((_, end, name)) if Some(*name) == new => *end = next,
                r => done.extend(core::mem::replace(r, new.map(|n| (from, next, n)))),
            }
        }
        done.into_iter().for_each(|r| self.keep(r));
    }

    fn close(&mut self) {
        if let Some(r) = self.st.region.take() {
            self.keep(r);
        }
    }

    /// One block alone is chance too often, but if it is all that there is.
    fn keep(&mut self, (from, to, name): (u64, u64, usize)) {
        let alone = self.st.gap.is_some_and(|g| g.0 == from) && self.st.explained.first().is_some_and(|e| e.0 == to);
        if to - from > region::BLOCK || alone {
            self.regions.push((from, to, name));
        }
    }

    /// A part: it continues one that ends where it starts.
    fn join(&mut self, f: Found) {
        let runs = &mut self.st.runs;
        let Some(i) = runs.iter().rposition(|r| r.entry == f.entry && r.end == End::Exact && r.to() == f.start) else {
            runs.push(f);
            if runs.len() > MAX_RUNS {
                let oldest = runs.remove(0);
                self.emit(oldest);
            }
            return;
        };
        let mut r = runs.remove(i);
        if r.checked == f.start - r.start {
            r.checked += f.checked;
        }
        r.length = f.to() - r.start;
        r.end = f.end;
        r.parts += f.parts;
        for w in f.evidence {
            if !r.evidence.contains(&w) && r.evidence.len() < 16 {
                r.evidence.push(w);
            }
        }
        r.variant = r.variant.or(f.variant);
        runs.push(r);
    }

    /// A whole candidate, whose hit was at `hit`.
    fn whole(&mut self, mut f: Found, hit: u64) {
        let to = f.to();
        if f.end != End::Open {
            self.st.runs.retain_mut(|r| {
                if r.entry == f.entry && r.start < f.start && r.end == End::Open {
                    // What begins here is not in it.
                    r.length = f.start - r.start;
                    r.checked = r.checked.min(r.length);
                    r.end = End::Claimed;
                }
                r.entry != f.entry || r.start < f.start || r.start >= to
            });
        }
        if !self.options.everything && to > hit && (f.end == End::Exact || f.confirmed) {
            f.skipped = to - hit.max(self.st.skip);
            self.st.counts[SKIPPED] += f.skipped;
            self.st.skip = to;
        }
        if f.end == End::Exact || f.confirmed {
            self.st.explained.push((f.start, to));
        }
        let checked = f.start.saturating_add(f.checked);
        state::cover(&mut self.st.covered, &f.entry, checked);
        self.emit(f);
    }

    fn ask<'a>(&'a self, next: &Next, space: Span) -> Vec<Request<'a>> {
        let end = space.offset.saturating_add(space.length);
        let to_end = |from: u64| Range { source: space.source, offset: from, length: end - from };
        let judge = |id: u64, hits: &'a [Hit]| Request::Judge {
            id,
            range: space,
            hits: hits.iter().map(|h| JudgeHit { entry: &h.entry, tag: &h.tag, offset: h.offset }).collect(),
        };
        match next {
            Next::Done | Next::Findings if self.finding.is_none() => vec![],
            Next::Done | Next::Findings => self.finding.iter().map(|f| f.request(FINDING, space)).collect(),
            Next::File => vec![Request::Identify { id: IDENTIFY, name: state::readable(self.options.name.as_deref().unwrap_or(&[])), range: space }],
            // As much as one reply can have.
            Next::Stats(from, to) => vec![Request::Stats { id: STATS, range: Range { source: space.source, offset: *from, length: (to - from).min(256 * region::BLOCK) }, block: region::BLOCK }],
            Next::Sweep(at) => vec![Request::Sweep { id: SWEEP, range: to_end(*at), tags: None, align: if self.st.about.is_some() { 1 } else { self.options.align }, max: self.options.batch }],
            Next::SweepBehind(at) => {
                let near = Range { length: BEHIND.min(end - at), ..to_end(*at) };
                vec![Request::Sweep { id: SWEEP_BEHIND, range: near, tags: None, align: 1, max: MAX_BEHIND }]
            }
            Next::JudgeBehind => vec![judge(JUDGE_BEHIND, &self.st.there)],
            Next::Judge => self.st.hits.chunks(MAX_JUDGED).enumerate().map(|(n, hits)| judge(JUDGE + n as u64, hits)).collect(),
        }
    }

    fn output<'a>(&'a self, next: Next, space: Span) -> Output<'a> {
        let int = |n: u64| Value::Int(n.into());
        let [hits, undecided, skipped, sure, likely, weak, not_kept] = self.st.counts;
        let end = space.offset.saturating_add(space.length);
        // Hits that wait are not looked at yet.
        let searched = self.st.hits.first().map(|h| h.offset).or(self.st.at).unwrap_or(end) - space.offset;
        let mut value = vec![("searched", searched), ("hits", hits), ("undecided", undecided), ("skipped", skipped), ("sure", sure), ("likely", likely), ("weak", weak)];
        if not_kept > 0 {
            value.push(("not_kept", not_kept));
        }
        let mut all = self.st.about.as_ref().map(named).unwrap_or_default();
        all.extend(value.into_iter().map(|(k, n)| (Value::Text(k), int(n))));
        let value = Value::Map(all);
        let mut ops = vec![Op::Set { node: NodeTarget::SelfNode, path: vec![], value }];
        ops.extend(self.regions.iter().enumerate().map(|(n, (from, to, name))| Op::Add {
            local: n as u64,
            parent: NodeTarget::SelfNode,
            kind: "region",
            span: Some(Span { source: space.source, offset: *from, length: to - from }),
            value: Value::Map(vec![(Value::Text("resembles"), Value::Text(region::NAMES[*name]))]),
        }));
        let done = matches!(next, Next::Done);
        let status = if done { Status::Done(space.length) } else { Status::Wait };
        // In the same step, so that the host can sweep and parse at once.
        let mut requests: Vec<Request> = self.found.iter().enumerate().map(|(n, f)| finding::request(FINDING + n as u64, f, space.source)).collect();
        requests.extend(self.ask(&next, space));
        Output { live: !done, state: Value::Null, ops, requests, status }
    }
}

/// The only winner of an `identify`: the parser, and the profile if it is one.
fn one(names: &Value) -> Option<(String, Option<String>)> {
    let Value::List(names) = names else { return None };
    let [Value::List(one)] = names.as_slice() else { return None };
    Some((one.first().and_then(text)?, one.get(1).and_then(text)))
}

/// What the value of a content says about the container's entry.
fn named(a: &About) -> Vec<(Value<'_>, Value<'_>)> {
    let mut value = vec![(Value::Text("name"), state::name(&a.name)), (Value::Text("kind"), Value::Text(if a.gap { "gap" } else { "entry" })), (Value::Text("at"), state::places(&a.at))];
    if let Some(n) = a.occurrence {
        value.push((Value::Text("occurrence"), Value::Int(n.into())));
    }
    if a.error.is_some() {
        value.push((Value::Text("error"), opt(&a.error)));
    }
    value
}

/// The same hunt with another step for the start of a format.
fn aligned(name: &'static str, align: i128) -> Profile<'static> {
    Profile { name, fixed: Value::Map(vec![(Value::Text("align"), Value::Int(align))]), bundle_file: None, identification: nothing() }
}

/// The parser of a list of findings.
fn relate() -> Profile<'static> {
    Profile { name: "relate", fixed: Value::Map(vec![(Value::Text("relate"), Value::Bool(true))]), bundle_file: None, identification: nothing() }
}

/// No file is a hunt by itself.
fn nothing() -> Identification<'static> {
    Identification {
        extensions: vec![],
        magic: vec![],
        rank: Rank::Extension,
        supersedes: vec![],
        load_policy: LoadPolicy::Full,
        claims: vec![],
        container: None,
        ..Default::default()
    }
}

impl Plugin for Hunt {
    const HUNTS: bool = true;

    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "hunt",
            version: "0.2.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: nothing(),
            // A file on a disk starts at a sector, and what a program has in memory mostly at 16 bytes.
            profiles: vec![aligned("hunt-disk", 512), aligned("hunt-memory", 16), relate()],
            unipath_drivers: vec![],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        let options = Options { align: 1, batch: 4096, everything: false, name: None, formats: Vec::new(), relate: false };
        Hunt { options, lists: BTreeMap::new(), sessions: Sessions::default(), findings: Sessions::default(), st: St::default(), finding: None, st_of: None, finding_of: None, space: Span { source: 0, offset: 0, length: 0 }, found: Vec::new(), regions: Vec::new() }
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        let bad = Err(StepError { code: ErrorCode::Unsupported, message: "an option of the hunt that is not known" });
        let pairs = match value {
            Value::Null => return Ok(()),
            Value::Map(pairs) => pairs,
            _ => return bad,
        };
        for (k, v) in pairs {
            match (k, v) {
                (Value::Text("align"), Value::Int(n @ 1..=65_536)) => self.options.align = *n as u64,
                (Value::Text("batch"), Value::Int(n @ 1..=65_536)) => self.options.batch = *n as u64,
                (Value::Text("everything"), Value::Bool(b)) => self.options.everything = *b,
                (Value::Text("relate"), Value::Bool(b)) => self.options.relate = *b,
                (Value::Text("name"), Value::Text(t)) => self.options.name = Some(t.as_bytes().to_vec()),
                (Value::Text("name"), Value::Bytes(b)) => self.options.name = Some(b.to_vec()),
                (Value::Text("formats"), v) => match state::all(v, text) {
                    Some(names) => self.options.formats = names,
                    None => return bad,
                },
                _ => return bad,
            }
        }
        Ok(())
    }

    fn probe(&mut self, _name: &str, _input: &Input) -> Probe {
        Probe::Is(false)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        let failed = |code, message| Output { live: false, state: Value::Null, ops: vec![], requests: vec![], status: Status::Failed(StepError { code, message }) };
        if self.options.relate {
            self.lists.retain(|_, l| !l.done());
            let id = (input.node.id, input.node.generation);
            let list = match (input.live, relate::Relate::decode(&input.state)) {
                (true, _) => self.lists.get_mut(&id),
                (false, Some(new)) => Some(self.lists.entry(id).insert_entry(new).into_mut()),
                _ => None,
            };
            return list.map_or_else(|| failed(ErrorCode::Internal, "unknown state"), |l| l.step(input));
        }
        self.found.clear();
        let node = (input.node.id, input.node.generation);
        if let Some(of) = self.st_of.take() {
            self.sessions.put_at(of, core::mem::take(&mut self.st));
        }
        if let (Some(of), Some(f)) = (self.finding_of.take(), self.finding.take()) {
            self.findings.put_at(of, f);
        }
        let finding = if input.live { self.findings.take(input) } else { Finding::decode(&input.state) };
        if let Some(mut f) = finding {
            if !input.save && f.advance(input, !self.options.everything) {
                self.finding_of = Some(node);
            }
            return self.finding.insert(f).output(input);
        }
        let st = if input.live { self.sessions.take(input) } else { St::decode(&input.state) };
        let Some(st) = st else { return failed(ErrorCode::Internal, "unknown state") };
        self.st = st;
        if input.save {
            return Output { live: false, state: self.st.encode(), ops: vec![], requests: vec![], status: Status::Again };
        }
        self.finding = None;
        self.regions.clear();
        self.space = input.span;
        match self.content(input) {
            Some(done) => {
                if !done {
                    self.st_of = Some(node);
                }
                let Some(about) = &self.st.about else { return failed(ErrorCode::Internal, "unknown state") };
                return self.about(about, done, input.span);
            }
            // The first step has no replies, or that of `identify`.
            None if !self.st.began => {}
            None => {
                if let Err(code) = self.replies(input) {
                    return failed(code, "the host could not search");
                }
            }
        }
        let next = self.advance(input.span);
        let some = self.st.ready.len().min(MAX_FINDINGS);
        self.found = self.st.ready.drain(..some).collect();
        if let Some((n, ..)) = self.st.open.as_mut().filter(|(n, ..)| *n >= some as u64) {
            *n += LATER - some as u64;
        }
        if !matches!(next, Next::Done) {
            self.st_of = Some(node);
        }
        self.output(next, input.span)
    }
}

export_plugin!(pparse_plugin_v1_hunt, Hunt);
