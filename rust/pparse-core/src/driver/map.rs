//! Mapped sources: a plugin says where the bytes at an offset are, and the host reads them there (spec/step-contract.md, "Maps").
//! Only pieces that were asked for lately and a few decoded blocks are kept, so a disk of a terabyte takes no more than a small one.

use super::*;
use msg::map::{From, MOST_DECODED, MOST_PIECES, Piece};

/// How many steps a question may take, and how many bytes it may ask for in all of them.
const STEPS: usize = 8;
const ASKED: u64 = 1 << 20;
/// The pieces of all answers that are kept, and the decoded blocks: how many, and their bytes.
const KEPT_PIECES: usize = 65_536;
const BLOCKS: usize = 1024;
const BLOCK_BYTES: usize = 32 << 20;
/// How often a codec may make nothing.
const IDLE: u32 = 1000;

/// A run of one value is stepped over if it is longer than this, but for its last bytes: a tag of the longest kind could begin there.
#[cfg(feature = "hunt")]
const LONG: u64 = 65_536;
#[cfg(feature = "hunt")]
const MARGIN: u64 = 255;
/// How many pieces one reply to a sweep looks at. In a hunt each one counts as so many bytes, since a small file can name one table again and again.
#[cfg(feature = "hunt")]
const WALK: u64 = 1 << 20;
#[cfg(feature = "hunt")]
const PIECE_COUNTS: u64 = 16;

const MALFORMED: &str = "malformed map output";

type Why = (ErrorCode, String);
type Res<T> = core::result::Result<T, Why>;

fn why(code: ErrorCode, message: &str) -> Why {
    (code, message.into())
}

struct Block {
    codec: String,
    params: Vec<u8>,
    span: Extent,
}

/// Where bytes are, from the one that was asked for on.
#[derive(Clone)]
enum Place {
    Span(Extent),
    Fill(u8),
    Codec(Rc<Block>, u64),
    Missing(Rc<Why>),
}

impl Place {
    fn at(&self, by: u64) -> Place {
        match self {
            Place::Span(s) => Place::Span(Extent { offset: s.offset + by, length: s.length - by, ..*s }),
            Place::Codec(b, skip) => Place::Codec(b.clone(), skip + by),
            other => other.clone(),
        }
    }
}

struct Decoded {
    data: Vec<u8>,
    /// Why there is no more; `None` if the decoder was not at its end.
    error: Option<Why>,
}

pub(super) struct Mapped {
    pub key: CtxKey,
    params: Vec<u8>,
    inputs: Vec<Extent>,
    pub length: u64,
    pub depth: usize,
    /// By where they begin: the pieces with where each one begins, and where the last one ends.
    answers: BTreeMap<u64, (Vec<(u64, Place)>, u64)>,
    /// The last place that has no answer.
    failed: Option<(u64, Why)>,
    /// Bytes that a hunt decoded, and that its sweeps went through.
    #[cfg(feature = "hunt")]
    decoded: u64,
    #[cfg(feature = "hunt")]
    passed: u64,
}

impl Mapped {
    pub fn new(key: CtxKey, params: Vec<u8>, inputs: &[Extent], length: u64, depth: usize) -> Self {
        Mapped {
            key,
            params,
            inputs: inputs.to_vec(),
            length,
            depth,
            answers: BTreeMap::new(),
            failed: None,
            #[cfg(feature = "hunt")]
            decoded: 0,
            #[cfg(feature = "hunt")]
            passed: 0,
        }
    }

    /// All of the first input.
    pub fn consumed(&self) -> u64 {
        self.inputs.first().map_or(0, |i| i.length)
    }

    fn has(&self, s: &Extent) -> bool {
        self.inputs.iter().any(|i| i.source == s.source && s.offset >= i.offset && s.offset.checked_add(s.length).is_some_and(|e| e <= i.offset + i.length))
    }
}

/// All mapped sources, and what is kept for them.
#[derive(Default)]
pub(super) struct Maps {
    pub of: BTreeMap<u64, Mapped>,
    /// The answers that are kept, the oldest first: the source, and where they begin.
    order: VecDeque<(u64, u64)>,
    pieces: usize,
    /// The one used last at the end.
    blocks: Vec<(Rc<Block>, Rc<Decoded>)>,
}

/// What of `r` is in one of the inputs: the one that goes on the furthest, since another can end where `r` begins.
fn clamped(inputs: &[Extent], r: &Extent, room: u64) -> Extent {
    let ends = inputs.iter().filter(|i| i.source == r.source && i.offset <= r.offset).map(|i| i.offset + i.length);
    let end = ends.max().unwrap_or(0).min(r.offset.saturating_add(r.length));
    Extent { length: end.saturating_sub(r.offset).min(room), ..*r }
}

impl<P: Plugins, S: Sources, L: Policy> Driver<P, S, L> {
    /// Windows for the requests of a step, which may only be for bytes, and how many bytes that were. Why the first short one is short is put into `cause`.
    fn map_serve(&mut self, inputs: &[Extent], requests: &[Request], room: u64, cause: &mut Option<Why>) -> Option<(Vec<Inbound>, u64)> {
        let (mut inbox, mut sum) = (Vec::new(), 0);
        for r in requests {
            let Request::Bytes { id, ranges } = r else { return None };
            for r in ranges {
                let want = clamped(inputs, r, room - sum);
                let data = self.read_range(want);
                let got = data.len() as u64;
                if got < want.length && cause.is_none() {
                    *cause = self.why_short(Extent { offset: want.offset + got, length: want.length - got, ..want });
                }
                sum += want.length;
                inbox.push(Inbound::Window { id: *id, range: *r, data });
            }
        }
        Some((inbox, sum))
    }

    fn map_input<'a>(&self, source: u64, digest: Digest, fixed: &'a [u8], span: Extent, state: &'a [u8], inbox: &'a [Inbound]) -> InputParts<'a> {
        let end = self.store.source(span.source).map(|s| to_msg_end(s.end)).unwrap_or(msg::EndState::Unknown);
        InputParts {
            node: NodeRef { id: source, generation: u64::MAX },
            span,
            digest,
            fixed_enc: fixed,
            state_enc: state,
            live: false,
            save: false,
            inbox,
            ends: Vec::from([msg::SourceEnd { source: span.source, end }]),
            budget: self.config.budget,
            inputs: Vec::new(),
        }
    }

    /// Ask the plugin where the bytes from `offset` on are.
    fn map_question(&mut self, source: u64, offset: u64, wanted: u64) -> Res<Vec<(u64, Place)>> {
        let Some(m) = self.maps.of.get(&source) else { return Err(why(ErrorCode::Internal, MALFORMED)) };
        let (key, params, inputs) = (m.key.clone(), m.params.clone(), m.inputs.clone());
        let bad = || why(ErrorCode::Internal, MALFORMED);
        let much = || why(ErrorCode::Limit, "the map asks for too much");
        let limits = self.config.limits;
        let mut state = enc(&msg::map::asked(offset, wanted));
        let (mut inbox, mut asked, mut cause) = (Vec::new(), 0, None);
        for _ in 0..STEPS {
            let bytes = {
                let mut parts = self.map_input(source, key.2, &params, inputs[0], &state, &inbox);
                parts.inputs = inputs[1..].to_vec();
                self.call(&key, &parts, None).map_err(|_| why(ErrorCode::Internal, "map trapped"))?.0
            };
            let out = msg::Output::decode(&bytes, &limits).map_err(|_| bad())?;
            if out.live || !out.ops.is_empty() {
                return Err(bad());
            }
            match &out.status {
                Status::Done(_) if out.requests.is_empty() => {
                    let Value::List(l) = &out.state else { return Err(bad()) };
                    if l.is_empty() || l.len() > MOST_PIECES {
                        return Err(bad());
                    }
                    let Some(m) = self.maps.of.get(&source) else { return Err(bad()) };
                    return l.iter().map(|v| Piece::read(v).and_then(|p| Some((p.length, own(p.from, m)?)))).collect::<Option<_>>().ok_or_else(bad);
                }
                Status::Failed(e) => return Err(cause.unwrap_or_else(|| (e.code, e.message.into()))),
                Status::Wait if !out.requests.is_empty() => {}
                _ => return Err(bad()),
            }
            let wants: u64 = out.requests.iter().flat_map(|r| if let Request::Bytes { ranges, .. } = r { &ranges[..] } else { &[] }).fold(0, |n, r| clamped(&inputs, r, u64::MAX).length.saturating_add(n));
            asked = wants.saturating_add(asked);
            if asked > ASKED {
                return Err(much());
            }
            inbox = self.map_serve(&inputs, &out.requests, ASKED, &mut cause).ok_or_else(bad)?.0;
            state = enc(&out.state);
        }
        Err(much())
    }

    /// Where the byte at `offset` is, which is in the source, and up to where the same holds. `wanted` is for the question.
    fn map_at(&mut self, source: u64, offset: u64, wanted: u64) -> Res<(u64, Place)> {
        for asked in [false, true] {
            let Some(m) = self.maps.of.get(&source) else { break };
            if let Some((_, (pieces, end))) = m.answers.range(..=offset).next_back().filter(|(_, (_, end))| *end > offset) {
                let i = pieces.partition_point(|(at, _)| *at <= offset) - 1;
                let (at, place) = &pieces[i];
                return Ok((pieces.get(i + 1).map_or(*end, |p| p.0), place.at(offset - at)));
            }
            if let Some((_, e)) = m.failed.as_ref().filter(|(at, _)| *at == offset) {
                return Err(e.clone());
            }
            if asked {
                break;
            }
            let length = m.length;
            let before = core::mem::take(&mut self.short);
            let said = self.map_question(source, offset, wanted);
            let short = self.short;
            self.short |= before;
            if short {
                return Err(why(ErrorCode::Truncated, "not there yet"));
            }
            let Some(m) = self.maps.of.get_mut(&source) else { break };
            match said {
                Err(e) => m.failed = Some((offset, e)),
                Ok(said) => {
                    // It ends where the source does, or where another answer goes on.
                    let end = m.answers.range(offset..).next().map_or(length, |(at, _)| *at);
                    let (mut at, mut pieces) = (offset, Vec::new());
                    for (n, place) in said {
                        if at >= end {
                            break;
                        }
                        pieces.push((at, place));
                        at = at.saturating_add(n);
                    }
                    self.maps.pieces += pieces.len();
                    self.maps.order.push_back((source, offset));
                    m.answers.insert(offset, (pieces, at.min(end)));
                }
            }
            while self.maps.pieces > KEPT_PIECES && self.maps.order.len() > 1 {
                let Some((s, at)) = self.maps.order.pop_front() else { break };
                self.maps.pieces -= self.maps.of.get_mut(&s).and_then(|m| m.answers.remove(&at)).map_or(0, |(p, _)| p.len());
            }
        }
        Err(why(ErrorCode::Internal, MALFORMED))
    }

    /// The first `need` bytes or more of what the codec makes of a block, or what there is of it.
    fn map_block(&mut self, source: u64, block: &Rc<Block>, need: u64) -> Rc<Decoded> {
        let same = |b: &Block| b.span == block.span && b.codec == block.codec && b.params == block.params;
        // Whoever reads on in small steps would have it decoded from the beginning each time.
        let mut more = need;
        if let Some(i) = self.maps.blocks.iter().position(|(b, _)| same(b)) {
            let kept = self.maps.blocks.remove(i);
            if kept.1.error.is_some() || kept.1.data.len() as u64 >= need {
                self.maps.blocks.push(kept.clone());
                return kept.1;
            }
            more = need.max((4 * kept.1.data.len() as u64).min(MOST_DECODED));
        }
        let none = |code, message: &str| Rc::new(Decoded { data: Vec::new(), error: Some(why(code, message)) });
        #[cfg(feature = "hunt")]
        if self.config.hunt {
            let most = self.may_decode();
            if self.inside.decoded > most || self.inside.work > most.saturating_mul(derive::AGAIN) {
                return none(ErrorCode::Limit, "the hunt may not decode more");
            }
        }
        let before = core::mem::take(&mut self.short);
        let made = self.map_decode(source, block, more);
        let short = self.short && (made.data.len() as u64) < need;
        self.short |= before;
        if short {
            return none(ErrorCode::Truncated, "not there yet");
        }
        #[cfg(feature = "hunt")]
        if let (true, Some(m)) = (self.config.hunt, self.maps.of.get_mut(&source)) {
            // What is decoded once more counts by itself (derive.rs).
            let n = made.data.len() as u64;
            let first = n.min(m.length.saturating_sub(m.decoded));
            m.decoded += first;
            self.inside.decoded += first;
            self.inside.work += n;
        }
        let made = Rc::new(made);
        self.maps.blocks.push((block.clone(), made.clone()));
        while self.maps.blocks.len() > 1 && (self.maps.blocks.len() > BLOCKS || self.maps.blocks.iter().map(|(_, d)| d.data.len()).sum::<usize>() > BLOCK_BYTES) {
            self.maps.blocks.remove(0);
        }
        made
    }

    fn map_decode(&mut self, source: u64, block: &Block, need: u64) -> Decoded {
        let mut data = Vec::new();
        let Some(version) = self.plugins.version(&block.codec) else {
            return Decoded { data, error: Some((ErrorCode::Unsupported, alloc::format!("no plugin for the codec {}", block.codec))) };
        };
        let digest = sha256(&block.params);
        let key: CtxKey = (block.codec.clone(), version, digest);
        let null = enc(&Value::Null);
        let (mut state, mut live, mut inbox, mut idle, mut cause) = (null.clone(), None, Vec::new(), 0, None);
        let limits = self.config.limits;
        let internal = |message: &str| Some(why(ErrorCode::Internal, message));
        let error = loop {
            let called = {
                let mut parts = self.map_input(source, digest, &block.params, block.span, if live.is_some() { &null } else { &state }, &inbox);
                parts.live = live.is_some();
                self.call(&key, &parts, live)
            };
            let Ok((bytes, serial)) = called else {
                live = None;
                break internal("codec trapped");
            };
            let Ok(out) = msg::Output::decode(&bytes, &limits) else { break internal("malformed codec output") };
            if out.live && (out.state != Value::Null || matches!(out.status, Status::Done(_) | Status::Failed(_))) {
                break internal("live output with a state or an end");
            }
            live = out.live.then_some(serial);
            state = enc(&out.state);
            let before = data.len();
            let mut stop = None;
            for op in &out.ops {
                match op {
                    Op::Emit { data: d, .. } => data.extend_from_slice(d),
                    Op::Hole { error, .. } => stop = Some((error.code, error.message.into())),
                    _ => stop = internal("a codec may only emit and hole"),
                }
                if stop.is_some() {
                    break;
                }
            }
            if stop.is_some() || data.len() as u64 >= need {
                break stop;
            }
            idle = if data.len() == before { idle + 1 } else { 0 };
            if idle > IDLE {
                break internal("codec makes no progress");
            }
            inbox = match self.map_serve(&[block.span], &out.requests, self.config.budget.bytes, &mut cause) {
                Some((inbox, _)) => inbox,
                None => break internal("malformed codec output"),
            };
            if self.short {
                break None;
            }
            match &out.status {
                Status::Again => {}
                Status::Wait if !inbox.is_empty() => {}
                Status::Wait => break internal("codec waits without a request"),
                Status::Done(_) => break cause.or_else(|| Some(why(ErrorCode::Truncated, "the data of a block ends too early"))),
                Status::Failed(e) => break cause.or_else(|| Some((e.code, e.message.into()))),
            }
        };
        // Have the plugin let go of a state that nobody needs any more.
        if live.is_some() {
            let mut parts = self.map_input(source, digest, &block.params, block.span, &null, &[]);
            (parts.live, parts.save, parts.budget.bytes) = (true, true, 0);
            let _ = self.call(&key, &parts, live);
        }
        Decoded { data, error }
    }

    /// What a range of a mapped source has, piece by piece, until one is short: `f` gets where the bytes are and how many are wanted, and says how many there are.
    fn map_each(&mut self, range: Extent, mut f: impl FnMut(&mut Self, &Place, u64) -> u64) {
        let Some(length) = self.maps.of.get(&range.source).map(|m| m.length) else { return };
        let (mut at, end) = (range.offset, range.offset.saturating_add(range.length).min(length));
        while at < end {
            let Ok((stop, place)) = self.map_at(range.source, at, end - at) else { return };
            let n = stop.min(end) - at;
            if f(self, &place, n) < n {
                return;
            }
            at += n;
        }
    }

    pub(super) fn map_read(&mut self, range: Extent) -> Vec<u8> {
        let mut out = Vec::new();
        self.map_each(range, |d, place, n| {
            let before = out.len();
            match place {
                Place::Span(s) => out.extend(d.read_range(Extent { length: n, ..*s })),
                Place::Fill(v) => out.resize(before + n as usize, *v),
                Place::Codec(b, skip) => {
                    let made = d.map_block(range.source, b, skip + n);
                    out.extend(made.data.iter().skip(*skip as usize).take(n as usize));
                }
                Place::Missing(_) => {}
            }
            (out.len() - before) as u64
        });
        out
    }

    /// How many bytes of a range exist.
    pub(super) fn map_there(&mut self, range: Extent) -> u64 {
        let mut have = 0;
        self.map_each(range, |d, place, n| {
            let here = match place {
                Place::Span(s) => d.available(Extent { length: n, ..*s }),
                Place::Fill(_) => n,
                Place::Codec(b, skip) => (d.map_block(range.source, b, skip + n).data.len() as u64).saturating_sub(*skip).min(n),
                Place::Missing(_) => 0,
            };
            have += here;
            here
        });
        have
    }

    /// Why nothing can be read at the start of a range.
    pub(super) fn map_why(&mut self, range: Extent) -> Option<Why> {
        let length = self.maps.of.get(&range.source)?.length;
        if range.offset >= length || range.length == 0 {
            return None;
        }
        match self.map_at(range.source, range.offset, range.length) {
            Err(e) => Some(e),
            Ok((stop, Place::Span(s))) => self.why_short(Extent { length: range.length.min(stop - range.offset), ..s }),
            Ok((_, Place::Fill(_))) => None,
            Ok((_, Place::Codec(b, skip))) => self.map_block(range.source, &b, skip + 1).error.clone(),
            Ok((_, Place::Missing(e))) => Some((*e).clone()),
        }
    }

    /// If one value is at `at` and on, or nothing: the value, and up to where, but at most `end` and so many pieces. Otherwise only up to where one piece goes.
    /// With how many pieces that were; `None` if nobody knows.
    fn map_run(&mut self, source: u64, at: u64, end: u64, most: u64) -> Option<(Option<Option<u8>>, u64, u64)> {
        let of = |p: &Place| match p {
            Place::Fill(v) => Some(Some(*v)),
            Place::Missing(_) => Some(None),
            _ => None,
        };
        let (mut stop, place) = self.map_at(source, at, end - at).ok()?;
        let (value, mut n) = (of(&place), 1);
        while value.is_some() && stop < end && n < most {
            match self.map_at(source, stop, end - stop) {
                Ok((next, p)) if of(&p) == value => (stop, n) = (next, n + 1),
                _ => break,
            }
        }
        Some((value, stop.min(end), n))
    }

    /// Where a search for `pattern` may go on instead of at `at`: behind a run of a value that has none.
    pub(super) fn map_over(&mut self, source: u64, at: u64, end: u64, pattern: &[u8]) -> u64 {
        let end = self.maps.of.get(&source).map_or(at, |m| end.min(m.length));
        if at >= end {
            return at;
        }
        match self.map_run(source, at, end, u64::MAX) {
            Some((Some(Some(v)), stop, _)) if pattern.iter().any(|b| *b != v) => at.max(stop.saturating_sub(pattern.len() as u64 - 1)),
            _ => at,
        }
    }

    /// The bytes of a range, with zeros for those that can't be read.
    #[cfg(feature = "hunt")]
    fn map_read_over(&mut self, range: Extent) -> Vec<u8> {
        let end = self.maps.of.get(&range.source).map_or(0, |m| m.length).min(range.offset.saturating_add(range.length));
        let mut out = Vec::new();
        let mut at = range.offset;
        while at < end {
            let data = self.map_read(Extent { offset: at, length: end - at, ..range });
            at += data.len() as u64;
            out.extend(data);
            if at < end {
                let Ok((stop, _)) = self.map_at(range.source, at, end - at) else { break };
                out.resize(out.len() + (stop.min(end) - at) as usize, 0);
                at = stop;
            }
        }
        out
    }

    /// A sweep through a mapped source (spec/hunting.md, "sweep"). The last one is false if the hunt may not go on in it.
    #[cfg(feature = "hunt")]
    pub(super) fn map_sweep(&mut self, matcher: &pparse_hunt::Matcher, space: Extent, range: Extent, align: u64, max: usize) -> (Vec<pparse_hunt::Hit>, Option<u64>, bool) {
        use pparse_hunt::Bounds;
        let last = range.offset.saturating_add(range.length);
        let end = self.maps.of.get(&range.source).map_or(0, |m| m.length).min(last);
        let bounds = Bounds { from: space.offset, to: space.offset.saturating_add(space.length) };
        let (mut hits, mut pos, mut work, mut walked) = (Vec::new(), range.offset, pparse_hunt::WORK, 0);
        while pos < end {
            let (mut to, mut over, mut lost, before) = (pos, None, false, walked);
            while to < end && to - pos < work && walked < WALK {
                let Some((value, stop, n)) = self.map_run(range.source, to, end, WALK - walked) else {
                    lost = true;
                    break;
                };
                walked += n;
                if value.is_some_and(|v| stop - to > LONG + MARGIN && v.is_none_or(|v| !matcher.all(v))) {
                    over = Some(stop - MARGIN);
                    break;
                }
                to = stop;
            }
            let to = to.min(pos + work);
            if to > pos {
                let read = |offset, length| self.map_read_over(Extent { source: range.source, offset, length });
                let (new, next) = matcher.sweep(read, bounds, Bounds { from: pos, to }, align, if max == 0 { 0 } else { max - hits.len() }, to - pos);
                hits.extend(new);
                if next.is_some() || max > 0 && hits.len() >= max {
                    return (hits, next.or((to < last).then_some(to)), true);
                }
                work -= to - pos;
            }
            if !self.map_passed(range.source, to - pos + PIECE_COUNTS * (walked - before)) {
                return (hits, None, false);
            }
            if lost {
                return (hits, None, true);
            }
            pos = over.unwrap_or(to);
            if pos < end && (work == 0 || walked >= WALK) {
                return (hits, Some(pos), true);
            }
        }
        (hits, None, true)
    }

    /// A hunt went through so many bytes of a mapped source. A small image can have one block a million times: what is much more than the image counts as decoded.
    #[cfg(feature = "hunt")]
    fn map_passed(&mut self, source: u64, n: u64) -> bool {
        if !self.config.hunt {
            return true;
        }
        let most = self.may_decode();
        let Some(m) = self.maps.of.get_mut(&source) else { return true };
        let free = m.inputs.iter().fold(1u64 << 22, |s, i| s.saturating_add(i.length)).saturating_mul(4);
        let before = m.passed.max(free);
        m.passed = m.passed.saturating_add(n);
        self.inside.decoded += m.passed.saturating_sub(before);
        self.inside.decoded <= most
    }
}

/// A piece that is right for this source.
fn own(from: From, m: &Mapped) -> Option<Place> {
    Some(match from {
        From::Span(s) => Place::Span(Some(s).filter(|s| m.has(s))?),
        From::Fill(v) => Place::Fill(v),
        From::Codec { codec, params, span, skip } => Place::Codec(Rc::new(Block { codec: codec.into(), params: enc(&params), span: Some(span).filter(|s| m.has(s))? }), skip),
        From::Missing(e) => Place::Missing(Rc::new((e.code, e.message.into()))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_goes_to_the_input_that_has_the_bytes() {
        let e = |source, offset, length| Extent { source, offset, length };
        let inputs = [e(1, 0, 100), e(2, 0, 900), e(1, 100, 50), e(1, 90, 20)];
        for (start, length, room, want) in [(100, 80, 999, 50), (100, 80, 9, 9), (95, 80, 999, 15), (90, 5, 999, 5), (150, 9, 999, 0), (300, 9, 999, 0)] {
            assert_eq!(clamped(&inputs, &e(1, start, length), room), e(1, start, want));
        }
    }
}
