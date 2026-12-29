//! Derived sources: a codec plugin run as steps over an input span, its output kept in a bounded
//! window, checkpoints and holes recorded in the source row (spec/host-semantics.md rules 28, 29;
//! spec/step-contract.md "Codecs").
//!
//! A derived source is decoded lazily. A read at an offset decodes until the output reaches the end
//! of the range; the window behind the read offset is dropped when it exceeds `Config::derived_keep`.
//! A read behind the window resumes from the last checkpoint at or before the offset (or from the
//! start) and decodes forward again; `DerivedStats` reports how many bytes that decoded.
//!
//! The state of a codec can be live, as that of a node (rule 45). The host keeps few such sessions, since each can
//! hold a window of many megabytes: a further one makes it save the one that was used the longest ago.

/// How many derived sources may have their state in a plugin at once.
const SESSIONS: usize = 4;
/// The most that the room for kept output grows ahead of need.
const STEP: usize = 8 << 20;

use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DerivedEnd {
    pub length: u64,
    /// Input bytes the codec used, `None` if it did not finish cleanly.
    pub consumed: Option<u64>,
    pub error: Option<(ErrorCode, String)>,
}

/// What the host did to serve reads of a derived source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DerivedStats {
    /// Output bytes produced by every pass together (a re-decode counts again).
    pub decoded: u64,
    /// How many times decoding restarted behind the window (from a checkpoint or the start).
    pub resumes: u64,
    /// Steps run.
    pub steps: u64,
}

/// A saved state that is not larger is kept in any case.
#[cfg(feature = "hunt")]
const SMALL_STATE: usize = 1 << 12;
/// Output so far of a stream whose state can be large.
#[cfg(feature = "hunt")]
const LARGE: u64 = 1 << 24;

/// How often a hunt may decode as much as `hunt_decoded` says, with what it decodes again.
#[cfg(feature = "hunt")]
pub(super) const AGAIN: u64 = 16;

/// The codec that the host has itself: its output is its inputs, one after the other.
const JOIN: &str = "join";
/// The other one: a value over and over, made for each read.
const FILL: &str = "fill";

pub(super) struct Joined {
    /// With where each one begins.
    pieces: Vec<(u64, Extent)>,
    depth: usize,
}

/// The output that is kept: a ring, since what is in front goes while more comes behind.
#[derive(Default)]
struct Kept(VecDeque<u8>);

impl Kept {
    fn len(&self) -> usize {
        self.0.len()
    }

    /// The bytes from `from` to `to`, or none if they are not all there.
    fn get(&self, from: usize, to: usize) -> Vec<u8> {
        let (a, b) = self.0.as_slices();
        if from > to || to > self.0.len() {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(to - from);
        out.extend_from_slice(&a[from.min(a.len())..to.min(a.len())]);
        out.extend_from_slice(&b[from.saturating_sub(a.len())..to.saturating_sub(a.len())]);
        out
    }

    /// Room for `more`. By itself it would grow to twice of what is kept.
    fn grow(&mut self, more: usize) {
        let need = self.0.len() + more;
        if need > self.0.capacity() {
            self.0.reserve_exact(need.max(self.0.capacity() + (self.0.capacity() / 2).min(STEP)) - self.0.len());
        }
    }

    fn extend(&mut self, data: &[u8]) {
        self.grow(data.len());
        self.0.extend(data);
    }

    fn zeros(&mut self, n: usize) {
        self.grow(n);
        self.0.resize(self.0.len() + n, 0);
    }

    fn drop_front(&mut self, n: usize) {
        self.0.drain(..n);
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}

/// The CRC-32 of the output from its start on, made while it is decoded for the first time. gzip and ZIP have it at the end, and most of
/// what is large would be decoded once for its length and once more for this.
#[derive(Clone, Default)]
struct Crc {
    upto: u64,
    sum: pparse_digest::Crc32,
}

impl Crc {
    fn feed(&mut self, at: u64, data: &[u8]) {
        if let Some(new) = self.upto.checked_sub(at).and_then(|n| data.get(n as usize..)) {
            self.sum.update(new);
            self.upto += new.len() as u64;
        }
    }
}

pub(super) struct DerivedRun {
    codec: String,
    version: String,
    fixed: Digest,
    fixed_enc: Vec<u8>,
    input: Extent,
    /// The inputs after the first.
    more: Vec<Extent>,
    /// How many derived sources lead to it, itself included.
    depth: usize,
    state_enc: Vec<u8>,
    /// The context that holds the state, by its serial number; `state_enc` is null then.
    live: Option<u64>,
    /// Which of the two in `derived_other` it is, for the plugin.
    second: bool,
    /// Decoding started again after the state was lost with its context.
    restarted: bool,
    /// Absolute input offset this pass started at.
    in_off: u64,
    cache_start: u64,
    cache: Kept,
    /// Its place in `Driver::kept`; 0 is none.
    kept: u64,
    crc: Crc,
    out_pos: u64,
    /// The most of the output that was decoded in any pass.
    #[cfg(feature = "hunt")]
    furthest: u64,
    inbox: Vec<Inbound>,
    /// What was in `inbox` until it was let go: the request, its range, and how much of it there was.
    #[cfg(feature = "hunt")]
    again: Vec<(u64, Extent, u64)>,
    pass_done: bool,
    end: Option<DerivedEnd>,
    /// Why a read of the codec's input came back short, when that input is itself a source that failed: the
    /// codec's own end is only a consequence, so this is the error the run ends with.
    input_error: Option<(ErrorCode, String)>,
    stats: DerivedStats,
    /// An encoded output whose requests need bytes that are not there yet.
    unserved: Option<Vec<u8>>,
}

impl DerivedRun {
    #[cfg(feature = "hunt")]
    pub(super) fn held(&self) -> usize {
        let asked: usize = self.inbox.iter().map(|i| if let Inbound::Window { data, .. } = i { data.len() } else { 0 }).sum();
        self.cache.0.capacity() + self.state_enc.len() + asked
    }

    /// The state is gone.
    #[cfg(feature = "hunt")]
    fn forget(&mut self) {
        self.state_enc = enc(&Value::Null);
        if !self.pass_done {
            self.cache = Kept::default();
            self.inbox.clear();
            (self.in_off, self.out_pos, self.cache_start, self.unserved) = (self.input.offset, 0, 0, None);
            self.again.clear();
        }
    }

    /// Let go of the output that is kept, of the input that is there for the next step, and of a large state.
    #[cfg(feature = "hunt")]
    pub(super) fn let_go(&mut self) {
        self.cache = Kept::default();
        self.cache_start = self.out_pos;
        for i in core::mem::take(&mut self.inbox) {
            if let Inbound::Window { id, range, data } = i {
                self.again.push((id, range, data.len() as u64));
            }
        }
        // A saved state has the codec's window, which can be many megabytes. Without it, decoding begins at the start or a checkpoint.
        if self.live.is_none() && self.state_enc.len() > SMALL_STATE {
            self.forget();
        }
    }

    /// Another one of the same source, that has to begin somewhere yet.
    #[cfg(feature = "hunt")]
    fn another(&self) -> DerivedRun {
        DerivedRun {
            codec: self.codec.clone(),
            version: self.version.clone(),
            fixed: self.fixed,
            fixed_enc: self.fixed_enc.clone(),
            input: self.input,
            more: self.more.clone(),
            depth: self.depth,
            state_enc: self.state_enc.clone(),
            live: None,
            second: !self.second,
            restarted: false,
            in_off: self.in_off,
            cache_start: self.out_pos,
            cache: Kept::default(),
            kept: 0,
            crc: Crc::default(),
            out_pos: self.out_pos,
            furthest: self.furthest,
            inbox: Vec::new(),
            #[cfg(feature = "hunt")]
            again: Vec::new(),
            pass_done: self.pass_done,
            end: self.end.clone(),
            input_error: self.input_error.clone(),
            stats: self.stats,
            unserved: None,
        }
    }

    pub(super) fn codec(&self) -> &str {
        &self.codec
    }

    fn new(codec: &str, version: String, fixed: Digest, fixed_enc: Vec<u8>, inputs: &[Extent], depth: usize) -> Option<Self> {
        let (input, more) = inputs.split_first()?;
        Some(DerivedRun {
            codec: codec.into(),
            version,
            fixed,
            fixed_enc,
            input: *input,
            more: more.to_vec(),
            depth,
            state_enc: enc(&Value::Null),
            live: None,
            second: false,
            restarted: false,
            in_off: input.offset,
            cache_start: 0,
            cache: Kept::default(),
            kept: 0,
            crc: Crc::default(),
            out_pos: 0,
            #[cfg(feature = "hunt")]
            furthest: 0,
            inbox: Vec::new(),
            #[cfg(feature = "hunt")]
            again: Vec::new(),
            pass_done: false,
            end: None,
            input_error: None,
            stats: DerivedStats::default(),
            unserved: None,
        })
    }
}

impl<P: Plugins, S: Sources, L: Policy> Driver<P, S, L> {
    /// How many derived sources lead to `source`, itself included. An archive can decode to itself, so
    /// without a limit on this the sources would never end.
    pub(super) fn derived_depth(&self, source: u64) -> usize {
        self.derived.get(&source).map(|r| r.depth).or_else(|| self.joined.get(&source).map(|j| j.depth)).or_else(|| self.maps.of.get(&source).map(|m| m.depth)).unwrap_or(self.filled.contains_key(&source).into())
    }

    /// Create (or find) the derived source for a derive request. Nothing is decoded yet.
    pub fn derive_create(&mut self, codec: &str, params: &Value, inputs: &[Extent]) -> core::result::Result<u64, String> {
        if codec == FILL {
            return self.fill(params, inputs);
        }
        let join = codec == JOIN;
        let (input, version) = match inputs {
            [first, ..] if join => (first, String::new()),
            [first, more @ ..] if !join => {
                let version = self.plugins.version(codec).ok_or_else(|| String::from("unknown codec"))?;
                match self.plugins.inputs(codec) {
                    n if more.len() as u64 >= n => return Err(alloc::format!("the codec takes no more input spans than {n}")),
                    _ => (first, version),
                }
            }
            _ => return Err(alloc::format!("{codec} takes at least one input span")),
        };
        if join && *params != Value::Null {
            return Err(String::from("join takes no parameters"));
        }
        let parent = self.store.source(input.source).map_err(|_| String::from("unknown input source"))?;
        let whole = matches!(parent.end, EndState::Final(n) if n == input.length) && input.offset == 0;
        let mut unipath = parent.unipath.clone();
        if !whole {
            unipath.push_str(&alloc::format!("#dat+slice:/?offset={}&length={}", input.offset, input.length));
        }
        // The name of the element: the codec, or the `name` the params give (a gzip member's data is
        // `dat+gzip:/`, though its codec is deflate).
        let name = match params {
            Value::Map(m) => m.iter().find_map(|(k, v)| match (k, v) {
                (Value::Text("name"), Value::Text(n)) => Some(*n),
                _ => None,
            }),
            _ => None,
        }
        .unwrap_or(codec);
        unipath.push_str(&alloc::format!("#dat+{name}:/"));
        let pid = self.store.intern(params).map_err(|_| String::from("params over the limits"))?;
        let place = (input.source, input.offset, input.length);
        let same = |id: &&u64| {
            let d = self.store.source(**id).ok().and_then(|s| s.derivation.as_ref());
            d.is_some_and(|d| d.codec == codec && d.params == pid && d.inputs == *inputs)
        };
        if let Some(id) = self.derived_from.get(&place).and_then(|ids| ids.iter().find(same)) {
            return Ok(*id);
        }
        let depth = 1 + inputs.iter().map(|i| self.derived_depth(i.source)).max().unwrap_or(0);
        if join {
            return self.join(&unipath, inputs, pid, place, depth);
        }
        let digest = self.store.fixed_put(params).map_err(|_| String::from("params over the limits"))?;
        let mapped = msg::map::length(params);
        let id = self.store.source_add(&unipath, SourceKind::Derived, mapped.map_or(EndState::Unknown, EndState::Final));
        self.store.source_set_derivation(id, Some(Derivation { codec: codec.into(), params: pid, inputs: inputs.to_vec() })).map_err(|_| String::from("store"))?;
        self.derived_from.entry(place).or_default().push(id);
        if let Some(length) = mapped {
            self.maps.of.insert(id, map::Mapped::new((codec.into(), version, digest), enc(params), inputs, length, depth));
        } else if let Some(run) = DerivedRun::new(codec, version, digest, enc(params), inputs, depth) {
            self.derived.insert(id, run);
        }
        Ok(id)
    }

    /// Know the derived sources of a store that comes from a dump. What was decoded of them is decoded again when it is
    /// read, from the nearest checkpoint. False if one cannot be right.
    pub(super) fn adopt_sources(&mut self) -> bool {
        let rows: Vec<(u64, SourceKind, EndState, Option<Derivation>)> = self.store.sources().map(|s| (s.id, s.kind, s.end, s.derivation.clone())).collect();
        rows.into_iter().all(|(id, kind, end, derivation)| match (kind, derivation) {
            (SourceKind::File, None) => true,
            (SourceKind::Derived, Some(d)) => self.adopt(id, end, d).is_some(),
            _ => false,
        })
    }

    fn adopt(&mut self, id: u64, end: EndState, d: Derivation) -> Option<()> {
        if d.inputs.iter().any(|i| i.source >= id || self.store.source(i.source).is_err()) {
            return None;
        }
        let params = enc(&self.store.arena_value(d.params));
        if d.codec == FILL {
            let Value::List(l) = dec(&params) else { return None };
            let ([Value::Bytes(value), Value::Int(length)], EndState::Final(n)) = (&l[..], end) else { return None };
            if !d.inputs.is_empty() || value.is_empty() || i128::from(n) != i128::from(*length) {
                return None;
            }
            self.filled.insert(id, value.to_vec());
            self.derived_from.entry((0, 0, n)).or_default().push(id);
            return Some(());
        }
        let first = *d.inputs.first()?;
        let depth = 1 + d.inputs.iter().map(|i| self.derived_depth(i.source)).max().unwrap_or(0);
        if depth > self.config.derived_depth {
            return None;
        }
        self.derived_from.entry((first.source, first.offset, first.length)).or_default().push(id);
        if d.codec == JOIN {
            let mut length = 0u64;
            let mut pieces = Vec::with_capacity(d.inputs.len());
            for i in &d.inputs {
                pieces.push((length, *i));
                length = length.checked_add(i.length)?;
            }
            self.joined.insert(id, Joined { pieces, depth });
            return (end == EndState::Final(length)).then_some(());
        }
        let version = self.plugins.version(&d.codec)?;
        let digest = self.store.fixed_put(&dec(&params)).ok()?;
        if let Some(length) = msg::map::length(&dec(&params)) {
            self.maps.of.insert(id, map::Mapped::new((d.codec, version, digest), params.clone(), &d.inputs, length, depth));
            return (end == EndState::Final(length)).then_some(());
        }
        self.derived.insert(id, DerivedRun::new(&d.codec, version, digest, params, &d.inputs, depth)?);
        Some(())
    }

    fn join(&mut self, unipath: &str, inputs: &[Extent], params: crate::values::ValueId, place: (u64, u64, u64), depth: usize) -> core::result::Result<u64, String> {
        let mut length = 0u64;
        let mut pieces = Vec::with_capacity(inputs.len());
        for i in inputs {
            pieces.push((length, *i));
            length = length.checked_add(i.length).ok_or_else(|| String::from("the inputs are too long"))?;
        }
        let id = self.store.source_add(unipath, SourceKind::Derived, EndState::Final(length));
        self.store.source_set_derivation(id, Some(Derivation { codec: JOIN.into(), params, inputs: inputs.to_vec() })).map_err(|_| String::from("store"))?;
        self.derived_from.entry(place).or_default().push(id);
        self.joined.insert(id, Joined { pieces, depth });
        Ok(id)
    }

    /// `params` is `[value, length]`.
    fn fill(&mut self, params: &Value, inputs: &[Extent]) -> core::result::Result<u64, String> {
        const WANTS: &str = "fill takes a value of 1 to 65536 bytes and a length that is a multiple of that, and no input";
        let [Value::Bytes(value), Value::Int(length)] = (if let Value::List(l) = params { &l[..] } else { &[] }) else { return Err(String::from(WANTS)) };
        let length = u64::try_from(*length).ok().filter(|n| inputs.is_empty() && (1..=1 << 16).contains(&value.len()) && n % value.len() as u64 == 0);
        let length = length.ok_or_else(|| String::from(WANTS))?;
        let pid = self.store.intern(params).map_err(|_| String::from("params over the limits"))?;
        let place = (0, 0, length);
        let same = |id: &&u64| self.store.source(**id).ok().and_then(|s| s.derivation.as_ref()).is_some_and(|d| d.params == pid);
        if let Some(id) = self.derived_from.get(&place).and_then(|ids| ids.iter().find(same)) {
            return Ok(*id);
        }
        let id = self.store.source_add("dat+fill:/", SourceKind::Derived, EndState::Final(length));
        self.store.source_set_derivation(id, Some(Derivation { codec: FILL.into(), params: pid, inputs: Vec::new() })).map_err(|_| String::from("store"))?;
        self.derived_from.entry(place).or_default().push(id);
        self.filled.insert(id, value.to_vec());
        Ok(id)
    }

    /// The parts of a joined source that a range of it is made of, in order, until `f` says to stop.
    pub(super) fn each_piece(&mut self, range: Extent, mut f: impl FnMut(&mut Self, Extent) -> bool) {
        let Some(joined) = self.joined.get(&range.source) else { return };
        let end = range.offset.saturating_add(range.length);
        let first = joined.pieces.partition_point(|(at, p)| at + p.length <= range.offset);
        let wanted: Vec<Extent> = joined.pieces[first..]
            .iter()
            .take_while(|(at, _)| *at < end)
            .map(|(at, p)| {
                let from = range.offset.max(*at) - at;
                Extent { offset: p.offset + from, length: (end - at).min(p.length) - from, ..*p }
            })
            .filter(|p| p.length > 0)
            .collect();
        for p in wanted {
            if !f(self, p) {
                return;
            }
        }
    }

    pub fn derived_stats(&self, source: u64) -> Option<DerivedStats> {
        self.derived.get(&source).map(|r| r.stats)
    }

    /// How a derived source ended, once decoded to its end.
    pub fn derived_end(&self, source: u64) -> Option<DerivedEnd> {
        if let Some(j) = self.joined.get(&source) {
            let length = j.pieces.last().map_or(0, |(at, p)| at + p.length);
            return Some(DerivedEnd { length, consumed: Some(length), error: None });
        }
        if let (true, Ok(EndState::Final(length))) = (self.filled.contains_key(&source), self.store.source(source).map(|s| s.end)) {
            return Some(DerivedEnd { length, consumed: Some(0), error: None });
        }
        if let Some(m) = self.maps.of.get(&source) {
            return Some(DerivedEnd { length: m.length, consumed: Some(m.consumed()), error: None });
        }
        self.derived.get(&source).and_then(|r| r.end.clone())
    }

    /// Why a read of `range` comes back short: the error of the derived source that failed under it, if one
    /// did. `None` for a source that only ends (a cut file) or that has not been read that far.
    pub fn why_short(&mut self, range: Extent) -> Option<(ErrorCode, String)> {
        if self.joined.contains_key(&range.source) {
            let mut said = None;
            self.each_piece(range, |driver, piece| {
                said = driver.why_short(piece);
                said.is_none()
            });
            return said;
        }
        if self.maps.of.contains_key(&range.source) {
            return self.map_why(range);
        }
        self.derived.get(&range.source).and_then(|r| r.end.as_ref()).and_then(|e| e.error.clone())
    }

    /// Decode a derived source to its end if it has not been, and say how it ended.
    pub fn derived_finish(&mut self, source: u64) -> Option<DerivedEnd> {
        // Only the last part is kept: it can be a bomb.
        self.derived_fill(source, u64::MAX, u64::MAX);
        self.derived_end(source)
    }

    /// Bytes of a range of any source, derived ones decoded on demand. Short at the end of the source
    /// and at a hole; empty inside a hole.
    pub fn read_range(&mut self, range: Extent) -> Vec<u8> {
        if self.joined.contains_key(&range.source) {
            let mut out = Vec::new();
            self.each_piece(range, |driver, piece| {
                let b = driver.read_range(piece);
                out.extend_from_slice(&b);
                b.len() as u64 == piece.length
            });
            return out;
        }
        if let Some(value) = self.filled.get(&range.source) {
            let end = if let Ok(EndState::Final(n)) = self.store.source(range.source).map(|s| s.end) { n } else { 0 };
            let n = end.saturating_sub(range.offset).min(range.length) as usize;
            return value.iter().copied().cycle().skip((range.offset % value.len() as u64) as usize).take(n).collect();
        }
        if self.maps.of.contains_key(&range.source) {
            return self.map_read(range);
        }
        if !self.derived.contains_key(&range.source) {
            self.look(range);
            return self.sources.read_up_to(range);
        }
        let want = self.derived_available(range);
        if want == 0 {
            return Vec::new();
        }
        let Some(run) = self.derived.get(&range.source) else { return Vec::new() };
        if range.offset < run.cache_start {
            return Vec::new();
        }
        let from = (range.offset - run.cache_start) as usize;
        let to = (from + want as usize).min(run.cache.len());
        run.cache.get(from, to)
    }

    /// How many bytes of `range` of a derived source exist (decoding as needed).
    pub(super) fn derived_available(&mut self, range: Extent) -> u64 {
        self.derived_fill(range.source, range.offset, range.offset.saturating_add(range.length));
        match self.derived.get(&range.source) {
            Some(run) if range.offset >= run.cache_start => self.derived_there(range),
            _ => 0,
        }
    }

    /// The CRC-32 of `range` if that is all of a derived source.
    pub(super) fn derived_crc(&mut self, range: Extent) -> Option<u32> {
        if range.offset > 0 || !self.derived.contains_key(&range.source) || self.derived_reach(range) < range.length {
            return None;
        }
        self.derived.get(&range.source).filter(|r| r.crc.upto == range.length).map(|r| r.crc.sum.value())
    }

    /// The same without keeping them.
    pub(super) fn derived_reach(&mut self, range: Extent) -> u64 {
        let end = range.offset.saturating_add(range.length);
        self.derived_fill(range.source, end, end);
        self.derived_there(range)
    }

    /// How many bytes of `range` are behind neither what was decoded nor a hole.
    fn derived_there(&self, range: Extent) -> u64 {
        let Some(run) = self.derived.get(&range.source) else { return 0 };
        let mut have = run.out_pos.saturating_sub(range.offset).min(range.length);
        if let Ok(row) = self.store.source(range.source) {
            for h in &row.holes {
                if h.offset <= range.offset && range.offset < h.offset + h.length {
                    return 0;
                }
                if h.offset > range.offset {
                    have = have.min(h.offset - range.offset);
                }
            }
        }
        have
    }

    /// A hunt reads a source in two places: where it searches, and where what it found says that something is, which can be far ahead. If only one place
    /// were kept, each time would begin at the start again. So the one that `run` is not at is put aside, for one source.
    #[cfg(feature = "hunt")]
    fn derived_other(&mut self, source: u64, run: &mut DerivedRun, offset: u64) {
        // Before anything was read there is no place to keep.
        let far = !run.pass_done && run.out_pos > 0 && offset > run.out_pos.saturating_add(self.config.derived_keep as u64);
        if offset >= run.cache_start && !far {
            return;
        }
        let other = self.inside.other.take_if(|(s, _)| *s == source).map(|(_, o)| o);
        // The one further on is nearer to what is far ahead. Both keep their state in the plugin, since a large one can't be saved.
        let o = other.filter(|o| o.cache_start <= offset && (!far || o.out_pos > run.out_pos));
        let mut o = o.unwrap_or_else(|| {
            let mut new = run.another();
            self.derived_restart(source, &mut new, offset);
            new
        });
        (o.end, o.furthest, o.stats, o.input_error) = (run.end.clone(), run.furthest, run.stats, run.input_error.clone());
        if run.crc.upto > o.crc.upto {
            o.crc = run.crc.clone();
        }
        self.codec_sessions.retain(|s| *s != source);
        if o.live.is_some() {
            self.codec_sessions.push(source);
        }
        let old = self.inside.other.replace((source, core::mem::replace(run, o)));
        // That of another source is not needed any more.
        if let Some((s, mut old)) = old.filter(|(_, o)| o.live.is_some()) {
            let main = self.derived.get(&s).is_some_and(|r| r.live.is_some());
            self.derived_free(s, &mut old);
            self.codec_sessions.retain(|c| *c != s);
            if main {
                self.codec_sessions.push(s);
            }
        }
    }

    /// Decode until the output covers `upto`, keeping `offset` readable.
    fn derived_fill(&mut self, source: u64, offset: u64, upto: u64) {
        let Some(mut run) = self.derived.remove(&source) else { return };
        #[cfg(feature = "hunt")]
        let upto = if self.config.hunt { run.end.as_ref().map_or(upto, |e| upto.min(e.length)) } else { upto };
        #[cfg(feature = "hunt")]
        if self.config.hunt {
            self.derived_other(source, &mut run, offset);
        }
        if offset < run.cache_start || (run.end.is_some() && run.pass_done && offset < run.cache_start) {
            self.derived_restart(source, &mut run, offset);
        } else if !run.pass_done && offset > run.out_pos && self.checkpoint_between(source, run.out_pos, offset) {
            // A read ahead of the output that a checkpoint nearer to it can reach: start there, not decode all between.
            self.derived_restart(source, &mut run, offset);
        }
        let mut idle = 0u32;
        while !run.pass_done && run.out_pos < upto {
            let before = run.out_pos;
            self.derived_step(source, &mut run);
            if run.unserved.is_some() {
                break; // its input is not all there yet
            }
            #[cfg(feature = "hunt")]
            if self.config.hunt {
                // What is decoded once more counts by itself: places far from one another can make each read begin at the start.
                self.inside.work += run.out_pos.saturating_sub(before);
                self.inside.decoded += run.out_pos.saturating_sub(run.furthest);
                run.furthest = run.furthest.max(run.out_pos);
                let most = self.may_decode();
                if self.inside.decoded > most && run.end.is_none() || self.inside.work > most.saturating_mul(AGAIN) {
                    self.derived_finish_pass(source, &mut run, None, Some((ErrorCode::Limit, String::from("the hunt may not decode more"))));
                }
            }
            idle = if run.out_pos == before { idle + 1 } else { 0 };
            if idle > 100_000 {
                self.derived_finish_pass(source, &mut run, None, Some((ErrorCode::Internal, String::from("codec makes no progress"))));
            }
            self.trim(&mut run, offset);
        }
        self.trim(&mut run, offset);
        self.derived.insert(source, run);
        #[cfg(feature = "hunt")]
        if self.config.hunt {
            return self.keep_less(source);
        }
        self.keep_some(source);
    }

    /// A derived source was read: of all that are, those read the longest ago let go of their output if together they have more than
    /// four times what one may keep.
    fn keep_some(&mut self, source: u64) {
        let most = self.config.derived_keep.saturating_mul(4);
        let Some(run) = self.derived.get_mut(&source) else { return };
        let (tick, size) = (self.kept_tick, run.cache.len());
        let before = core::mem::replace(&mut run.kept, tick);
        self.kept_tick += 1;
        self.kept_bytes += size;
        if let Some((_, old)) = self.kept.remove(&before) {
            self.kept_bytes -= old;
        }
        self.kept.insert(tick, (source, size));
        while self.kept_bytes > most {
            let Some((_, (other, size))) = self.kept.first_key_value().map(|(t, k)| (*t, *k)).filter(|(t, _)| *t != tick) else { break };
            self.kept.pop_first();
            self.kept_bytes -= size;
            if let Some(run) = self.derived.get_mut(&other) {
                run.cache = Kept::default();
                run.cache_start = run.out_pos;
            }
        }
    }

    /// A checkpoint of the source after `from` and at or before `to`.
    fn checkpoint_between(&self, source: u64, from: u64, to: u64) -> bool {
        self.store.source(source).is_ok_and(|s| s.checkpoints.iter().any(|c| from < c.output_offset && c.output_offset <= to))
    }

    fn trim(&self, run: &mut DerivedRun, offset: u64) {
        let keep = self.config.derived_keep;
        let have = run.cache.len();
        if have > keep && run.cache_start < offset {
            let drop = (have - keep).min((offset - run.cache_start) as usize);
            run.cache.drop_front(drop);
            run.cache_start += drop as u64;
        }
    }

    fn derived_restart(&mut self, source: u64, run: &mut DerivedRun, offset: u64) {
        let cp = self
            .store
            .source(source)
            .ok()
            .and_then(|s| s.checkpoints.iter().filter(|c| c.output_offset <= offset).max_by_key(|c| c.output_offset).cloned());
        match cp {
            Some(c) => {
                run.state_enc = c.state;
                run.in_off = c.input_offset;
                run.out_pos = c.output_offset;
                run.cache_start = c.output_offset;
            }
            None => {
                run.state_enc = enc(&Value::Null);
                run.in_off = run.input.offset;
                run.out_pos = 0;
                run.cache_start = 0;
            }
        }
        run.live = None;
        self.codec_sessions.retain(|s| *s != source);
        run.cache.clear();
        run.inbox.clear();
        #[cfg(feature = "hunt")]
        run.again.clear();
        run.unserved = None;
        run.pass_done = false;
        run.stats.resumes += 1;
    }

    fn derived_finish_pass(&mut self, source: u64, run: &mut DerivedRun, consumed: Option<u64>, error: Option<(ErrorCode, String)>) {
        run.pass_done = true;
        // It was the host that stopped if the plugin still has the state.
        self.derived_free(source, run);
        run.state_enc = enc(&Value::Null);
        run.inbox = Vec::new();
        self.codec_sessions.retain(|s| *s != source);
        if run.end.is_none() {
            run.end = Some(DerivedEnd { length: run.out_pos, consumed, error });
            let _ = self.store.source_set_end(source, EndState::Final(run.out_pos));
        }
    }

    /// What a codec's step gets, but for the state: `node` stands for the derived source.
    fn derived_input<'a>(&self, source: u64, run: &'a DerivedRun, save: bool) -> InputParts<'a> {
        let input_end = run.input.offset + run.input.length;
        let span = Extent { source: run.input.source, offset: run.in_off, length: input_end.saturating_sub(run.in_off) };
        let end = self.store.source(span.source).map(|s| to_msg_end(s.end)).unwrap_or(msg::EndState::Unknown);
        InputParts {
            node: if run.second { NodeRef { id: u64::MAX, generation: u64::MAX } } else { NodeRef { id: source, generation: u64::MAX } },
            span,
            digest: run.fixed,
            fixed_enc: &run.fixed_enc,
            state_enc: &run.state_enc,
            live: run.live.is_some(),
            save,
            inbox: if save { &[] } else { &run.inbox },
            ends: Vec::from([msg::SourceEnd { source: span.source, end }]),
            budget: self.config.budget,
            inputs: run.more.clone(),
        }
    }

    /// Have the plugin let go of a state that nobody needs any more.
    fn derived_free(&mut self, source: u64, run: &mut DerivedRun) {
        let Some(serial) = run.live else { return };
        let key: CtxKey = (run.codec.clone(), run.version.clone(), run.fixed);
        let mut parts = self.derived_input(source, run, true);
        parts.budget.bytes = 0;
        let _ = self.call(&key, &parts, Some(serial));
        run.live = None;
    }

    /// Get the live state out of the plugin. If that fails, decoding starts again when the source is read.
    fn derived_save(&mut self, source: u64, run: &mut DerivedRun) {
        let Some(serial) = run.live else { return };
        let key: CtxKey = (run.codec.clone(), run.version.clone(), run.fixed);
        let parts = self.derived_input(source, run, true);
        let state = self.call(&key, &parts, Some(serial)).ok().and_then(|(bytes, _)| {
            let out = msg::Output::decode(&bytes, &self.config.limits).ok()?;
            let plain = !out.live && out.ops.is_empty() && out.requests.is_empty() && matches!(out.status, Status::Again);
            plain.then(|| enc(&out.state))
        });
        match state {
            Some(state) => {
                run.state_enc = state;
                run.live = None;
                self.codec_sessions.retain(|s| *s != source);
            }
            None => self.derived_restart(source, run, run.cache_start),
        }
    }

    /// The source's state is in a plugin now: save another one if there are too many.
    fn derived_live(&mut self, source: u64, now: u64) {
        self.codec_sessions.retain(|s| *s != source);
        self.codec_sessions.push(source);
        #[cfg(feature = "hunt")]
        if self.config.hunt {
            // A hunt can have two places in one, and memory for few large ones. No window is larger than the output so far.
            let large = |d: &Self, s: &u64| d.derived.get(s).is_some_and(|r| r.furthest.max(r.out_pos) > LARGE);
            // The one that is read now is not in the table.
            let many = self.codec_sessions.iter().filter(|s| large(self, s)).count() + usize::from(now > LARGE);
            if many > SESSIONS / 2 {
                let old = self.codec_sessions.iter().copied().find(|s| large(self, s));
                if let Some((old, mut run)) = old.and_then(|s| Some((s, self.derived.remove(&s)?))) {
                    // Saving it would take four copies of its window for a moment, and one for as long as nobody reads it.
                    self.derived_free(old, &mut run);
                    self.codec_sessions.retain(|s| *s != old);
                    run.forget();
                    self.derived.insert(old, run);
                }
            }
        }
        #[cfg(not(feature = "hunt"))]
        let _ = now;
        while self.codec_sessions.len() > SESSIONS {
            // One that is being read right now is not in the table.
            let Some(old) = self.codec_sessions.iter().copied().find(|s| self.derived.contains_key(s)) else { return };
            self.derived_out(old);
        }
    }

    fn derived_out(&mut self, source: u64) {
        if let Some(mut run) = self.derived.remove(&source) {
            self.derived_save(source, &mut run);
            self.derived.insert(source, run);
        }
    }

    fn derived_step(&mut self, source: u64, run: &mut DerivedRun) {
        let limits = self.config.limits;
        if let Some(bytes) = run.unserved.take() {
            if let Ok(out) = msg::Output::decode(&bytes, &limits) {
                self.derived_requests(source, run, &out, &bytes);
            }
            return;
        }
        #[cfg(feature = "hunt")]
        for (id, range, length) in core::mem::take(&mut run.again) {
            let data = self.read_range(Extent { length, ..range });
            if data.len() as u64 != length {
                // It was there before. What reads the input decides what that means, from the place before it.
                return self.derived_restart(source, run, run.cache_start);
            }
            run.inbox.push(Inbound::Window { id, range, data });
        }
        let key: CtxKey = (run.codec.clone(), run.version.clone(), run.fixed);
        let out_bytes = {
            let parts = self.derived_input(source, run, false);
            self.call(&key, &parts, run.live)
        };
        run.inbox.clear();
        run.stats.steps += 1;
        let (out_bytes, serial) = match out_bytes {
            Ok(r) => r,
            Err(CallError::Lost) if !run.restarted => {
                run.restarted = true;
                return self.derived_restart(source, run, run.cache_start);
            }
            Err(_) => return self.derived_finish_pass(source, run, None, Some((ErrorCode::Internal, String::from("codec trapped")))),
        };
        let Ok(out) = msg::Output::decode(&out_bytes, &limits) else {
            return self.derived_finish_pass(source, run, None, Some((ErrorCode::Internal, String::from("malformed codec output"))));
        };
        if out.live && (out.state != Value::Null || matches!(out.status, Status::Done(_) | Status::Failed(_))) {
            return self.derived_finish_pass(source, run, None, Some((ErrorCode::Internal, String::from("live output with a state or an end"))));
        }
        for op in &out.ops {
            match op {
                Op::Emit { data, checkpoint } => {
                    run.crc.feed(run.out_pos, data);
                    run.cache.extend(data);
                    run.out_pos += data.len() as u64;
                    run.stats.decoded += data.len() as u64;
                    if let Some((input_offset, state)) = checkpoint {
                        let have = self.store.source(source).map(|s| s.checkpoints.iter().any(|c| c.output_offset == run.out_pos)).unwrap_or(true);
                        if !have {
                            let _ = self.store.source_add_checkpoint(source, Checkpoint { input_offset: *input_offset, output_offset: run.out_pos, state: enc(state) });
                        }
                    }
                }
                Op::Hole { length, error } => {
                    let known = self.store.source(source).map(|s| s.holes.iter().any(|h| h.offset == run.out_pos)).unwrap_or(true);
                    if !known {
                        let _ = self.store.source_add_hole(
                            source,
                            Hole { offset: run.out_pos, length: *length, error: StoredError { code: error.code.name().into(), message: error.message.into() } },
                        );
                    }
                    let zeros = (*length).min(1 << 26) as usize;
                    run.cache.zeros(zeros);
                    run.out_pos += zeros as u64;
                }
                _ => {
                    return self.derived_finish_pass(source, run, None, Some((ErrorCode::Internal, String::from("a codec may only emit and hole"))));
                }
            }
        }
        run.state_enc = enc(&out.state);
        if out.live {
            run.live = Some(serial);
            self.derived_live(source, run.out_pos);
        } else if run.live.take().is_some() {
            self.codec_sessions.retain(|s| *s != source);
        }
        self.derived_requests(source, run, &out, &out_bytes);
    }

    /// The rest of a codec's step: its requests and its status.
    fn derived_requests(&mut self, source: u64, run: &mut DerivedRun, out: &msg::Output, out_bytes: &[u8]) {
        let mut served = false;
        let mut room = self.config.budget.bytes;
        let cause = run.input_error.clone();
        for req in &out.requests {
            if let Request::Bytes { id, ranges } = req {
                for r in ranges {
                    // A codec reads its inputs and nothing else.
                    let of = core::iter::once(&run.input).chain(&run.more).find(|i| i.source == r.source && i.offset <= r.offset && r.offset - i.offset <= i.length);
                    let end = of.map_or(0, |i| i.offset + i.length).min(r.offset.saturating_add(r.length));
                    let want = Extent { length: end.saturating_sub(r.offset).min(room), ..*r };
                    let data = self.read_range(want);
                    let got = data.len() as u64;
                    if got < want.length && run.input_error.is_none() {
                        run.input_error = self.why_short(Extent { offset: want.offset + got, length: want.length - got, ..want });
                    }
                    room = room.saturating_sub(data.len() as u64);
                    run.inbox.push(Inbound::Window { id: *id, range: *r, data });
                    served = true;
                }
            }
        }
        if self.short && served {
            (run.unserved, run.input_error) = (Some(out_bytes.to_vec()), cause);
            run.inbox.clear();
            return;
        }
        match &out.status {
            Status::Again => {}
            Status::Wait if served => {}
            Status::Wait => self.derived_finish_pass(source, run, None, Some((ErrorCode::Internal, String::from("codec waits without a request")))),
            Status::Done(_) if run.input_error.is_some() => {
                let e = run.input_error.clone();
                self.derived_finish_pass(source, run, None, e);
            }
            Status::Done(n) => {
                let consumed = run.in_off - run.input.offset + *n;
                self.derived_finish_pass(source, run, Some(consumed), None);
            }
            Status::Failed(e) => {
                let e = run.input_error.clone().unwrap_or_else(|| (e.code, String::from(e.message)));
                self.derived_finish_pass(source, run, None, Some(e));
            }
        }
        if !self.config.reuse_contexts && run.live.is_some() {
            let inbox = core::mem::take(&mut run.inbox);
            self.derived_save(source, run);
            run.inbox = inbox;
        }
    }
}
