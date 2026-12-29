use alloc::vec::Vec;
use pparse_cbor::{Limits, Value, encode_value};
use pparse_digest::sha256;
use pparse_msg::fields::{Asked, Field};
use pparse_msg::hunt::Verdict;
use pparse_msg::map::{self, Piece};
use pparse_msg::{ErrorCode, Fixed, Input, Manifest, Output, Range, Request, Status, StepError};

/// What a plugin implements. A plugin holds no global state; per-context state (for
/// example a parsed fixed state, or live node state) lives in the value returned by `new`.
pub trait Plugin: Sized {
    fn manifest() -> Manifest<'static>;
    fn new() -> Self;
    /// Called once per context with the fixed-state value. Copy what you need: the value
    /// borrows the input buffer, which the next `alloc` reuses. An error fails the step.
    fn fixed(&mut self, _value: &Value<'_>) -> Result<(), StepError<'static>> {
        Ok(())
    }
    /// One step of a probe: is this source in the plugin's format? Called instead of `step` when a host
    /// identifies a source and the manifest's rank is `structure`. `name` is the source's base name.
    /// Nothing carries over from one step of a probe to the next but the windows it asked for.
    fn probe(&mut self, _name: &str, _input: &Input) -> Probe {
        Probe::Unknown
    }
    /// Whether `fields` is there; then the manifest has `Role::Fields`. Without it, its code is not in the plugin.
    const FIELDS: bool = false;
    /// One step of the question where the value of a node was read (spec/fields.md). Called instead of `step`. `input.span` is the span of the node whose parser this is.
    /// Nothing carries over but the windows and replies it asked for, and its `note`.
    fn fields<'a>(&mut self, _asked: &'a Asked<'a>, _input: &'a Input<'a>) -> Fields<'a> {
        Fields::Unknown
    }
    /// Whether this is a parser that hunts: only then the replies to `sweep`, `judge` and `stats` can be read.
    const HUNTS: bool = false;
    /// Whether `judge` is there. Without it, its code is not in the plugin.
    const JUDGES: bool = false;
    /// One step of a judge: is the hit of `tag` at `offset` in this format (spec/hunting.md, "judge")? Called instead of `step` in a hunt.
    /// Nothing carries over but the windows it asked for. `input.span` is the space, with foreign bytes before and behind the format.
    fn judge(&mut self, _tag: &str, _offset: u64, _input: &Input) -> Judged {
        Judged::Is(Verdict::Undecided("unavailable"))
    }
    /// Whether `map` is there; then the manifest has `Role::Map`. Without it, its code is not in the plugin.
    const MAPS: bool = false;
    /// One step of the question where the bytes from `offset` on are, of which `length` are wanted (spec/step-contract.md, "Maps"). Called instead of `step`.
    /// The fixed state are the params of the source, `input.span` is what it is made from, and `input.inputs` what it is built on.
    /// Nothing carries over but the windows it asked for, and its `note`, empty in the first step.
    fn map<'a>(&'a mut self, _offset: u64, _length: u64, _note: &[u64], _input: &'a Input<'a>) -> Mapping<'a> {
        Mapping::Failed(StepError { code: ErrorCode::Unsupported, message: "the plugin has no maps" })
    }
    /// One step. State lives in the messages, or, for a plugin that returns `live` outputs, in a
    /// [`Sessions`](crate::Sessions) the plugin keeps. Nothing else may carry over between steps.
    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a>;
}

/// What a step of a probe answers.
pub enum Probe {
    /// Read these ranges and probe again: (request id, range), inside the source, few and small
    /// (spec/identification.md has the limits).
    Read(Vec<(u64, Range)>),
    /// The source is, or is not, in this format.
    Is(bool),
    /// What was read does not say.
    Unknown,
}

/// What a step of the fields question answers.
pub enum Fields<'a> {
    /// Ask for these, few and small, and come again with this note (`Asked::note`).
    Ask(Vec<Want>, Vec<u64>),
    Are(Vec<Field<'a>>),
    /// What was read does not say.
    Unknown,
}

/// What the fields question may ask for, with the id of the request.
pub enum Want {
    Bytes(u64, Range),
    /// The first place of these bytes in the range.
    Scan(u64, Vec<u8>, Range),
}

impl<'a> Fields<'a> {
    /// Read one range, with 1 as the id of the request.
    pub fn read(range: Range, note: Vec<u64>) -> Self {
        Fields::Ask(alloc::vec![Want::Bytes(1, range)], note)
    }

    fn encode(self, asked: &Asked<'a>, out: &mut Vec<u8>) {
        let mut wants = Vec::new();
        let (state, status) = match self {
            Fields::Ask(w, note) => {
                wants = w;
                (Asked { note, ..asked.clone() }.state(), Status::Wait)
            }
            Fields::Are(f) => (Value::List(f.into_iter().map(Field::value).collect()), Status::Done(0)),
            Fields::Unknown => (Value::Null, Status::Done(0)),
        };
        let request = |w| match w {
            &Want::Bytes(id, r) => Request::Bytes { id, ranges: alloc::vec![r] },
            Want::Scan(id, pattern, range) => Request::Scan { id: *id, pattern, range: *range },
        };
        Output { live: false, state, ops: Vec::new(), requests: wants.iter().map(request).collect(), status }.encode(out)
    }
}

/// What a step of a map answers.
pub enum Mapping<'a> {
    /// Read these, a few and small, and come again with this note.
    Read(Vec<Range>, Vec<u64>),
    /// From the offset on, side by side.
    Are(Vec<Piece<'a>>),
    Failed(StepError<'a>),
}

impl<'a> Mapping<'a> {
    /// `asked` is the state of the first step.
    fn encode(self, asked: Value<'a>, out: &mut Vec<u8>) {
        let mut wants = Vec::new();
        let (state, status) = match self {
            Mapping::Read(ranges, note) => {
                wants.push(Request::Bytes { id: 1, ranges });
                let Value::List(mut l) = asked else { return };
                l.extend(note.iter().map(|n| Value::Int((*n).into())));
                (Value::List(l), Status::Wait)
            }
            Mapping::Are(p) => (Value::List(p.into_iter().map(Piece::value).collect()), Status::Done(0)),
            Mapping::Failed(e) => (Value::Null, Status::Failed(e)),
        };
        Output { live: false, state, ops: Vec::new(), requests: wants, status }.encode(out)
    }
}

/// What a step of a judge answers.
pub enum Judged {
    /// Read these ranges and judge again: (request id, range), inside the space, few and small.
    Read(Vec<(u64, Range)>),
    Is(Verdict<'static>),
}

fn done(state: Value) -> Output {
    Output { live: false, state, ops: Vec::new(), requests: Vec::new(), status: Status::Done(0) }
}

fn read<'a>(state: &Value<'a>, ranges: Vec<(u64, Range)>) -> Output<'a> {
    Output {
        live: false,
        state: state.clone(),
        ops: Vec::new(),
        requests: ranges.into_iter().map(|(id, r)| Request::Bytes { id, ranges: alloc::vec![r] }).collect(),
        status: Status::Wait,
    }
}

impl Judged {
    fn output<'a>(self, state: &Value<'a>) -> Output<'a> {
        match self {
            Judged::Is(v) => done(v.value()),
            Judged::Read(ranges) => read(state, ranges),
        }
    }
}

impl Probe {
    fn output<'a>(self, state: &Value<'a>) -> Output<'a> {
        match self {
            Probe::Is(b) => done(Value::Bool(b)),
            Probe::Unknown => done(Value::Null),
            Probe::Read(ranges) => read(state, ranges),
        }
    }
}

/// The source's name, when the input is a step of a probe.
fn probe_name<'a>(input: &Input<'a>) -> Option<&'a str> {
    match &input.state {
        Value::List(s) if !input.live => match s.as_slice() {
            [Value::Text("probe"), Value::Text(name)] => Some(name),
            _ => None,
        },
        _ => None,
    }
}

/// The tag and the offset of the hit, when the input is a step of a judge.
fn judge_hit<'a>(input: &Input<'a>) -> Option<(&'a str, u64)> {
    match &input.state {
        Value::List(s) if !input.live => match s.as_slice() {
            [Value::Text("judge"), Value::Text(tag), Value::Int(offset)] => Some((tag, u64::try_from(*offset).ok()?)),
            _ => None,
        },
        _ => None,
    }
}

/// Bump arena. Offset 0 is never valid, so the first bytes are reserved. Everything above
/// the watermark is reset by `alloc`; the fixed-state record lives below it.
pub struct Arena {
    buf: Vec<u8>,
    watermark: usize,
}

const RESERVED: usize = 8;
const MAX_ARENA: usize = u32::MAX as usize;
/// An arena that is not larger stays as it is.
const LARGE: usize = 4 << 20;

impl Arena {
    pub fn new() -> Self {
        Self { buf: alloc::vec![0; RESERVED], watermark: RESERVED }
    }

    /// Reset above the watermark and reserve `len` bytes; returns the offset.
    pub fn alloc(&mut self, len: usize) -> Option<u32> {
        self.buf.truncate(self.watermark);
        if self.watermark.checked_add(len)? > MAX_ARENA {
            return None;
        }
        // One large message, such as a saved state with a dictionary, would be kept for as long as the context otherwise.
        if self.buf.capacity() > LARGE && self.buf.capacity() / 4 > self.watermark + len {
            self.buf.shrink_to(self.watermark + len);
        }
        self.buf.resize(self.watermark + len, 0);
        Some(self.watermark as u32)
    }

    /// Append bytes above everything so far; returns (offset, length).
    pub fn append(&mut self, bytes: &[u8]) -> Option<(u32, u32)> {
        let off = self.buf.len();
        if off.checked_add(bytes.len())? > MAX_ARENA {
            return None;
        }
        self.buf.extend_from_slice(bytes);
        Some((off as u32, bytes.len() as u32))
    }

    /// Keep everything so far (the fixed-state record) across later resets.
    pub fn set_watermark(&mut self) {
        self.watermark = self.buf.len();
    }

    pub fn slice(&self, off: u32, len: u32) -> Option<&[u8]> {
        self.buf.get(off as usize..(off as usize).checked_add(len as usize)?)
    }

    pub fn slice_mut(&mut self, off: u32, len: u32) -> Option<&mut [u8]> {
        self.buf.get_mut(off as usize..(off as usize).checked_add(len as usize)?)
    }

    /// The current native address of offset 0. Changes when the arena grows.
    pub fn base_addr(&self) -> usize {
        self.buf.as_ptr() as usize
    }
}

impl Default for Arena {
    fn default() -> Self {
        Self::new()
    }
}

pub fn pack(offset: u32, len: u32) -> u64 {
    (offset as u64) << 32 | len as u64
}

/// One context: an arena, the plugin instance and the fixed-state digest it holds.
pub struct Context<P: Plugin> {
    arena: Arena,
    plugin: P,
    fixed: Option<[u8; 32]>,
    limits: Limits,
}

impl<P: Plugin> Context<P> {
    pub fn new() -> Self {
        Self { arena: Arena::new(), plugin: P::new(), fixed: None, limits: Limits::DEFAULT }
    }

    pub fn arena(&self) -> &Arena {
        &self.arena
    }

    /// Reserve room for an input of `len` bytes; 0 on failure.
    pub fn alloc(&mut self, len: u32) -> u32 {
        self.arena.alloc(len as usize).unwrap_or(0)
    }

    /// The reserved input bytes, for the host to fill.
    pub fn input_mut(&mut self, off: u32, len: u32) -> Option<&mut [u8]> {
        self.arena.slice_mut(off, len)
    }

    /// Decode the `Input` at (off, len), run the plugin, return the packed `Output`; 0 on failure.
    pub fn step(&mut self, off: u32, len: u32) -> u64 {
        self.try_step(off, len).unwrap_or(0)
    }

    fn try_step(&mut self, off: u32, len: u32) -> Option<u64> {
        let bytes = self.arena.slice(off, len)?.to_vec();
        let input = if P::HUNTS { Input::decode(&bytes, &self.limits) } else { Input::decode_plain(&bytes, &self.limits) }.ok()?;
        let mut out = Vec::new();
        match self.check_fixed(&input) {
            Err(e) => Output { live: false, state: input.state.clone(), ops: Vec::new(), requests: Vec::new(), status: Status::Failed(e) }
                .encode(&mut out),
            Ok(()) if P::FIELDS && !input.live && Asked::read(&input.state).is_some() => {
                if let Some(asked) = Asked::read(&input.state) {
                    self.plugin.fields(&asked, &input).encode(&asked, &mut out);
                }
            }
            Ok(()) if P::MAPS && !input.live && map::question(&input.state).is_some() => {
                if let Some((offset, length, note)) = map::question(&input.state) {
                    self.plugin.map(offset, length, &note, &input).encode(map::asked(offset, length), &mut out);
                }
            }
            Ok(()) if P::JUDGES && judge_hit(&input).is_some() => {
                let (tag, offset) = judge_hit(&input).unwrap_or(("", 0));
                self.plugin.judge(tag, offset, &input).output(&input.state).encode(&mut out)
            }
            Ok(()) => match probe_name(&input) {
                Some(name) => self.plugin.probe(name, &input).output(&input.state).encode(&mut out),
                None => self.plugin.step(&input).encode(&mut out),
            },
        }
        let (o, l) = self.arena.append(&out)?;
        Some(pack(o, l))
    }

    /// The first step delivers the fixed state in full; later steps must match its digest.
    fn check_fixed(&mut self, input: &Input) -> Result<(), StepError<'static>> {
        let bad = |m: &'static str| StepError { code: ErrorCode::Internal, message: m };
        match (&input.fixed, self.fixed) {
            (Fixed::Full { digest, value }, None) => {
                let mut enc = Vec::new();
                encode_value(&mut enc, value);
                let d = sha256(&enc);
                if d[..] != **digest {
                    return Err(bad("fixed state digest does not match its value"));
                }
                self.plugin.fixed(value)?;
                // Keep the digest and canonical fixed value below the watermark.
                self.arena.set_watermark_after(&d, &enc);
                self.fixed = Some(d);
                Ok(())
            }
            (Fixed::Digest(d), Some(mine)) if d[..] == mine => Ok(()),
            (Fixed::Digest(_), Some(_)) => Err(bad("fixed state digest mismatch")),
            (Fixed::Full { .. }, Some(_)) => Err(bad("fixed state delivered twice")),
            (Fixed::Digest(_), None) => Err(bad("no fixed state held")),
        }
    }

    /// The packed CBOR manifest, or 0.
    pub fn manifest(&mut self) -> u64 {
        let mut out = Vec::new();
        P::manifest().encode(&mut out);
        match self.arena.append(&out) {
            Some((o, l)) => pack(o, l),
            None => 0,
        }
    }
}

impl<P: Plugin> Default for Context<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl Arena {
    /// Store the fixed-state record at the current end and move the watermark above it.
    /// The input being processed sits above the old watermark, so truncation is deferred:
    /// the record is placed after it and the watermark covers both for this context's life.
    fn set_watermark_after(&mut self, digest: &[u8; 32], canonical: &[u8]) {
        let _ = self.append(digest);
        let _ = self.append(canonical);
        self.set_watermark();
    }
}
