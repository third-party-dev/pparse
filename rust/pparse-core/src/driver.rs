//! The driver: runs steps, validates and commits their output, and loads children in order
//! (spec/host-semantics.md, "Driver, scope and budgets", rules 1 to 20).
//!
//! The driver never recurses: loading is an explicit stack of frames. A step's output is
//! checked completely (`plan`) before anything is written (`commit`), so an invalid output or a
//! trapped plugin leaves the store as it was, apart from the failure record.

use crate::store::*;
use crate::Error;
use crate::scanner::Scanner;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use pparse_cbor::{Limits, Value, decode_value, encode_value};
use pparse_digest::sha256;
use pparse_msg as msg;
use pparse_msg::{ErrorCode, NodeTarget, Op, Request, Status};

mod deref;
mod derive;
mod fields;
#[cfg(feature = "hunt")]
mod contents;
#[cfg(feature = "hunt")]
mod hunt;
mod identify;
mod map;
mod resolve;
pub mod stopped;
pub use derive::{DerivedEnd, DerivedStats};
pub use deref::DerefOwned;
pub use fields::{FIELDS_BYTES, FIELDS_SCAN, FIELDS_STEPS, FieldOwned, NoFields, PathOwned};
#[cfg(feature = "hunt")]
pub use hunt::Swept;
pub use resolve::{At, OpenFile, Place, Resolver};

/// A plugin context trapped or crashed. The host drops the context and retries once on a fresh one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trap;

/// One live plugin context: encoded `Input` in, encoded `Output` out.
pub trait Context {
    fn step(&mut self, input: &[u8]) -> core::result::Result<Vec<u8>, Trap>;
}

/// Where the driver finds plugins. Loaders implement this.
pub trait Plugins {
    /// The version of a parser, `None` if no plugin provides it.
    fn version(&self, parser: &str) -> Option<String>;
    /// A fresh context for a parser.
    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>>;
    /// A context for a probe. Only differs where contexts are observed: a probe is not recorded.
    fn probe_context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        self.context(parser)
    }
    /// A context for one judge step of a hunt, which is recorded.
    #[cfg(feature = "hunt")]
    fn judge_context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        self.context(parser)
    }
    /// The identification table of these plugins, for `identify` requests and the fixed state of
    /// profiles. Without one nothing is identified.
    fn scanner(&self) -> Option<Rc<Scanner>> {
        None
    }
    /// The bytes of the bundle file that a profile opens with.
    fn bundle_file(&self, _profile: &str) -> Option<Vec<u8>> {
        None
    }
    /// How many inputs a codec takes at most (`inputs` of its manifest).
    fn inputs(&self, _codec: &str) -> u64 {
        1
    }
    /// The names of what a parser can be given beside its file (`takes` of its manifest).
    fn takes(&self, _parser: &str) -> Vec<String> {
        Vec::new()
    }
    /// Whether a parser has the fields step (role `fields` of its manifest).
    fn fields(&self, _parser: &str) -> bool {
        false
    }
}

/// Source bytes for `["span", s]` fixed state. Platform sources implement this.
pub trait Sources {
    /// Exactly the bytes of `range`, or `None` if they are not available.
    fn read(&mut self, range: Extent) -> Option<Vec<u8>>;

    /// Up to `range.length` bytes at `range.offset`: fewer where the source ends, none beyond it.
    /// The default reads the whole range or nothing; sources that can be short override it.
    fn read_up_to(&mut self, range: Extent) -> Vec<u8> {
        self.read(range).unwrap_or_default()
    }

    /// A hint that these ranges are about to be read, so a source can fetch them in batches.
    fn prefetch(&mut self, _ranges: &[Extent]) {}

    /// Whether some bytes of the range are still to come: they belong to the source, and are not there yet.
    fn missing(&self, _range: Extent) -> bool {
        false
    }

    /// How many bytes of such a source are there; `None` if all are.
    fn there(&self, _source: u64) -> Option<u64> {
        None
    }
}

/// No sources: every read fails.
pub struct NoSources;

impl Sources for NoSources {
    fn read(&mut self, _: Extent) -> Option<Vec<u8>> {
        None
    }
}

/// The host's load policy (rule 9): is this queued child loaded now?
pub trait Policy {
    /// Called for every queued child, `required` or not; for a required child the answer is
    /// ignored. `depth` is the child's depth below the node `load` was called on.
    fn load_child(&mut self, depth: usize, node: &NodeView) -> bool;
}

/// Load everything.
pub struct Unlimited;

impl Policy for Unlimited {
    fn load_child(&mut self, _: usize, _: &NodeView) -> bool {
        true
    }
}

/// Load children down to a depth (0: only the node `load` was called on).
pub struct MaxDepth(pub usize);

impl Policy for MaxDepth {
    fn load_child(&mut self, depth: usize, _: &NodeView) -> bool {
        depth <= self.0
    }
}

/// Which unloaded node a background load takes next (host-semantics rule 41). It never changes
/// what a plugin sees, only the order of loads nobody asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Order {
    /// The smallest depth below the root first, then tree order. The default: large leaves stay
    /// unloaded and the shape of the tree comes first.
    #[default]
    Breadth,
    /// Tree order (pre-order), the pparse-1 behaviour.
    Depth,
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// The order of background loads (`Driver::load_all`).
    pub order: Order,
    /// The budget every step is given.
    pub budget: msg::Budget,
    /// Decode limits for plugin output and fixed state.
    pub limits: Limits,
    /// Reuse a context for later steps of the same plugin and fixed state (rule 15).
    /// When false every step gets a fresh context.
    pub reuse_contexts: bool,
    /// The largest fixed state (canonical encoding) the host accepts (plan 4.4).
    pub max_fixed_bytes: usize,
    /// Output of a derived source kept in memory behind the read offset (a read further behind
    /// resumes from a checkpoint).
    pub derived_keep: usize,
    /// How many derived sources can be made from one another (host-semantics rule 53).
    pub derived_depth: usize,
    /// How many parsers can begin in one another, below the root (host-semantics rule 54).
    pub parser_depth: usize,
    /// How many bytes of windows a parser with a live state may be given for nothing, in steps in a row (rule 11a).
    pub stuck_bytes: u64,
    /// This parse is a hunt: its plugin may send `sweep`, `judge` and `stats` (spec/hunting.md).
    #[cfg(feature = "hunt")]
    pub hunt: bool,
    /// What the store of a hunt may hold, in bytes (`Store::footprint`, and what the driver knows of each node): near it, what is below its findings is unloaded, and then no more
    /// findings are kept.
    #[cfg(feature = "hunt")]
    pub hunt_memory: u64,
    /// How many contents of containers may be in one another, and how many there may be in all.
    #[cfg(feature = "hunt")]
    pub hunt_levels: usize,
    #[cfg(feature = "hunt")]
    pub hunt_contents: u64,
    /// Bytes that a hunt may decode; `None`: 256 MiB and 20 times what its files have.
    #[cfg(feature = "hunt")]
    pub hunt_decoded: Option<u64>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            order: Order::Breadth,
            budget: msg::Budget { substeps: u64::MAX, ops: 1 << 20, bytes: 1 << 24 },
            limits: Limits::DEFAULT,
            reuse_contexts: true,
            max_fixed_bytes: 1 << 24,
            derived_keep: 1 << 24,
            derived_depth: 16,
            parser_depth: 16,
            stuck_bytes: 1 << 32,
            #[cfg(feature = "hunt")]
            hunt: false,
            #[cfg(feature = "hunt")]
            hunt_memory: 256 << 20,
            #[cfg(feature = "hunt")]
            hunt_levels: 16,
            #[cfg(feature = "hunt")]
            hunt_contents: 100_000,
            #[cfg(feature = "hunt")]
            hunt_decoded: None,
        }
    }
}

/// Where a node is in its run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RunState {
    /// Never run (a thunk), or unloaded.
    #[default]
    Idle,
    /// On the load stack now.
    Active,
    /// Returned `wait` and is not yet deliverable.
    Waiting,
    /// Finished.
    Done,
    /// Failed; see the node's error rows.
    Failed,
}

/// An answer the host (or a test) hands to a waiting node.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Window { request: u64, range: Extent, data: Vec<u8> },
    Source { request: u64, source: u64 },
    Skipped { request: u64, available: u64 },
    Scan { request: u64, offset: Option<u64> },
    Digest { request: u64, digest: Vec<u8> },
    Error { request: u64, code: ErrorCode, message: String },
}

/// Why a driver call failed. Step failures are not errors: they are recorded on the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverError {
    Store(Error),
    /// The node is on the load stack.
    Busy,
    /// No such parser.
    UnknownParser,
    /// A fixed state over `Config::max_fixed_bytes`.
    FixedTooLarge,
    /// The answer matches no outstanding request of the node.
    NoSuchRequest,
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        DriverError::Store(e)
    }
}

#[derive(Clone, Debug)]
enum OwnedReply {
    Child { node: NodeRef, value: Option<Vec<u8>>, consumed: u64 },
    /// An encoded `msg::DerefResult`.
    Deref(Vec<u8>),
    Value(Vec<u8>),
    Source(u64),
    Derived { length: u64, consumed: Option<u64>, error: Option<(ErrorCode, String)> },
    Skipped(u64),
    Scan(Option<u64>),
    Digest(Vec<u8>),
    /// An encoded reply of a hunt.
    Hunt(Vec<u8>),
    Error(ErrorCode, String),
}

impl OwnedReply {
    fn result(&self) -> msg::ReplyResult<'_> {
        match self {
            OwnedReply::Child { node, value, consumed } => msg::ReplyResult::Child {
                node: *node,
                value: value.as_deref().map(dec),
                consumed: *consumed,
            },
            OwnedReply::Deref(b) => match msg::DerefResult::decode(b, &Limits::DEFAULT) {
                Ok(r) => msg::ReplyResult::Deref(r),
                Err(_) => msg::ReplyResult::Deref(msg::DerefResult::Missing),
            },
            OwnedReply::Value(v) => msg::ReplyResult::Value(dec(v)),
            OwnedReply::Source(s) => msg::ReplyResult::Source(*s),
            OwnedReply::Derived { length, consumed, error } => msg::ReplyResult::Derived {
                length: *length,
                consumed: *consumed,
                error: error.as_ref().map(|(code, message)| msg::StepError { code: *code, message }),
            },
            OwnedReply::Skipped(n) => msg::ReplyResult::Skipped(*n),
            OwnedReply::Scan(o) => msg::ReplyResult::Scan(*o),
            OwnedReply::Digest(d) => msg::ReplyResult::Digest(d),
            OwnedReply::Hunt(b) => msg::Reply::decode(b, &Limits::DEFAULT).map_or(msg::ReplyResult::Error(msg::StepError { code: ErrorCode::Internal, message: "the reply was lost" }), |r| r.result),
            OwnedReply::Error(code, message) => msg::ReplyResult::Error(msg::StepError { code: *code, message }),
        }
    }
}

#[derive(Clone, Debug)]
enum Inbound {
    Reply { id: u64, reply: OwnedReply },
    Window { id: u64, range: Extent, data: Vec<u8> },
}

impl Inbound {
    fn id(&self) -> u64 {
        match self {
            Inbound::Reply { id, .. } | Inbound::Window { id, .. } => *id,
        }
    }
}

/// Where a node's step state is between steps (rules 45 to 48).
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Session {
    /// In the store: the node's `state`.
    #[default]
    Stored,
    /// In the plugin context with this serial number.
    Live(u64),
    /// It was in a context that is gone.
    Lost,
}

#[derive(Default)]
struct Run {
    state: RunState,
    inbox: Vec<Inbound>,
    error: Option<(ErrorCode, String)>,
    session: Session,
    /// References the node was given in earlier steps of a live session (rule 3).
    refs: BTreeSet<NodeRef>,
    /// Nodes this run opened and has not closed, in the order they were opened.
    open: Vec<NodeRef>,
    /// The node was started again after its live state was lost.
    restarted: bool,
    /// The digest of the last step's input, to see a step that gets nowhere (rule 11a), and how many steps in a row
    /// were given the same and added nothing.
    last: Option<[u64; 2]>,
    idle: u64,
    /// What the windows of those steps had.
    idle_bytes: u64,
    /// Requests that need bytes which are not there yet, and those after them.
    unserved: Vec<u64>,
    /// An output that cannot be checked before such bytes are there.
    output: Option<Vec<u8>>,
}

/// Rule 11a: how many steps in a row may be given the same and add nothing, with the state in the store (where the
/// next would be the same again) and with a live state (which may change where the host does not see it).
const STUCK_STORED: u64 = 1;

/// To see that a step is given the same as the one before: megabytes each time, so SHA-256 took a third of some parses. It stays in the host, and a file
/// that is made so that two inputs look alike only makes its own parse end sooner.
fn glance(parts: &[&[u8]]) -> [u64; 2] {
    let mix = |a: u64, b: u64| {
        let n = u128::from(a) * u128::from(b);
        n as u64 ^ (n >> 64) as u64
    };
    let (mut one, mut two) = (0x9e37_79b9_7f4a_7c15_u64, 0xd1b5_4a32_d192_ed03_u64);
    for part in parts {
        for c in part.chunks(16) {
            let mut b = [0; 16];
            b[..c.len()].copy_from_slice(c);
            let n = u128::from_le_bytes(b);
            one = mix(one ^ n as u64, 0xa076_1d64_78bd_642f ^ (n >> 64) as u64);
            two = two.rotate_left(23).wrapping_add(one);
        }
        one = mix(one ^ part.len() as u64, 0xe703_7ed1_a0b4_28db);
    }
    [one, two]
}
const STUCK_LIVE: u64 = 100_000;

#[derive(Clone, Copy)]
struct Link {
    parent: NodeRef,
    request: u64,
    want_value: bool,
}

type CtxKey = (String, String, Digest);

struct Slot {
    ctx: Box<dyn Context>,
    sent: bool,
    /// Tells one context from the next under the same key.
    serial: u64,
}

/// Why a plugin call gave no output.
enum CallError {
    Invalid(Invalid),
    /// The context that held the node's live state is gone.
    Lost,
}

/// An output the host rejects. Messages are static text; the host formats them.
struct Invalid {
    code: ErrorCode,
    message: &'static str,
}

fn invalid(code: ErrorCode, message: &'static str) -> Invalid {
    Invalid { code, message }
}

fn internal(message: &'static str) -> Invalid {
    invalid(ErrorCode::Internal, message)
}

fn store_invalid(_: Error) -> Invalid {
    internal("store rejected a validated operation")
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum PT {
    Existing(NodeRef),
    Local(u64),
}

struct Parser {
    id: String,
    version: String,
    fixed: Digest,
}

struct Fixed {
    digest: Digest,
    /// The encoded Value to store in the fixed table, when it is not already there.
    value: Option<Vec<u8>>,
}

/// Where a child's fixed state comes from, once the step is validated. A node's value is read
/// at commit, after the step's own operations, because the child loads after the step (rule 5).
enum FixedPlan {
    Ready(Fixed),
    Node(NodeRef),
}

enum POp<'o> {
    Add { local: u64, parent: PT, kind: &'o str, span: Option<Extent>, value: &'o Value<'o> },
    Set { node: PT, path: &'o [Value<'o>], value: &'o Value<'o> },
    /// A thunk whose parser or profile the host does not have, or that is too deep: a failed node, not a failed step.
    Missing { local: u64, parent: PT, why: NoParser<'o>, span: Extent, kind: Option<&'o str> },
    Thunk { local: u64, parent: PT, parser: &'o str, version: String, fixed: FixedPlan, init: &'o Value<'o>, span: Extent, required: bool, kind: Option<&'o str> },
    Overlay { kind: msg::OverlayKind, target: PT, by: PT, detail: &'o Value<'o> },
    Error { node: PT, error: &'o msg::StepError<'o> },
    Open { local: u64 },
    Close { node: PT, length: u64 },
}

/// A node's value while an output is checked.
enum Shadow<'o> {
    Given(&'o Value<'o>),
    Edited(Vec<u8>),
}

impl Shadow<'_> {
    fn encoded(&self) -> Vec<u8> {
        match self {
            Shadow::Given(v) => enc(v),
            Shadow::Edited(e) => e.clone(),
        }
    }
}

/// The locals of an output being checked: an existing node an `at` op named, or `None` for a node
/// the output adds.
type Locals = BTreeMap<u64, Option<NodeRef>>;

static NULL: Value<'static> = Value::Null;

enum PReq<'o> {
    Plain(&'o Request<'o>),
    Child { req: &'o Request<'o>, parser: String, version: String, fixed: FixedPlan },
    /// The parser is unknown, or too deep: the request is answered with an error, no node is made.
    NoChild { req: &'o Request<'o>, why: NoParser<'o> },
}

/// Why a parser does not begin (rules 51 and 54).
#[derive(Clone, Copy)]
enum NoParser<'o> {
    Unknown(&'o str),
    TooDeep,
}

impl NoParser<'_> {
    fn error(self) -> (ErrorCode, String) {
        match self {
            NoParser::Unknown(parser) => (ErrorCode::Unsupported, alloc::format!("no plugin for the parser {parser}")),
            NoParser::TooDeep => (ErrorCode::Limit, String::from("parsers nest too deep")),
        }
    }
}

struct Plan<'o> {
    ops: Vec<POp<'o>>,
    requests: Vec<PReq<'o>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum StepEnd {
    Again,
    Wait,
    Done,
    Failed,
    /// The output is kept until more of the file is there.
    Stopped,
}

struct StepResult {
    end: StepEnd,
    children: Vec<NodeRef>,
}

#[derive(Clone, Copy)]
enum After {
    Again,
    Park,
    Done,
}

struct Frame {
    node: NodeRef,
    depth: usize,
    step_pending: bool,
    queue: VecDeque<NodeRef>,
    after: After,
}

pub struct Driver<P: Plugins, S: Sources, L: Policy> {
    pub store: Store,
    plugins: P,
    sources: S,
    policy: L,
    config: Config,
    runs: BTreeMap<u64, Run>,
    contexts: BTreeMap<CtxKey, Slot>,
    /// Derived sources whose codec has the state, the least recently used first.
    codec_sessions: Vec<u64>,
    serial: u64,
    links: BTreeMap<u64, Link>,
    value_waiters: BTreeMap<u64, Vec<(NodeRef, u64)>>,
    /// Derefs with `load: true` waiting for a node to load, by the awaited node.
    deref_waiters: BTreeMap<u64, Vec<(NodeRef, DerefOwned)>>,
    /// Resolved views of large objects, rebuilt when they may have changed.
    views: core::cell::RefCell<deref::Views>,
    /// The plugins' identification table, once asked for.
    /// All tags of the table, once something has asked for them.
    #[cfg(feature = "hunt")]
    matcher: Option<Rc<pparse_hunt::Matcher>>,
    #[cfg(feature = "hunt")]
    room: hunt::Room,
    #[cfg(feature = "hunt")]
    inside: contents::Inside,
    scanner: Option<Rc<Scanner>>,
    /// Nodes a deref asked to load, to be queued on the frame that loads them.
    pending_loads: Vec<NodeRef>,
    ready: VecDeque<NodeRef>,
    /// The stack of a parse that has stopped, and whether bytes that are not there yet were asked for (stopped.rs).
    stopped: Option<Vec<Frame>>,
    /// Asked before each step of a hunt, which ends there if it says yes.
    #[cfg(feature = "hunt")]
    halt: Option<Box<dyn Fn() -> bool>>,
    short: bool,
    derived: BTreeMap<u64, derive::DerivedRun>,
    /// Which derived sources have output in memory, and how much, by when they were read last; and the sum. One that is being read is
    /// not in `derived`, and keeps what it has.
    kept: BTreeMap<u64, (u64, usize)>,
    kept_tick: u64,
    kept_bytes: usize,
    /// Sources that are the bytes of others one after the other.
    joined: BTreeMap<u64, derive::Joined>,
    /// Sources that are one value over and over: the value.
    filled: BTreeMap<u64, Vec<u8>>,
    /// Sources that are read where a plugin says.
    maps: map::Maps,
    /// The derived sources by where their first input is.
    derived_from: BTreeMap<Derivation, u64>,
    /// What the user gave beside the file, by name ([`Driver::give`]).
    given: BTreeMap<String, Vec<Extent>>,
    /// The SHA-256 of ranges that were asked for ([`Resolver::digest`]), by source, offset and length.
    digests: BTreeMap<(u64, u64, u64), Digest>,
}

fn refs_in(v: &Value, out: &mut Vec<NodeRef>) {
    match v {
        Value::NodeRef { id, generation } => out.push(NodeRef { id: *id, generation: *generation }),
        Value::List(items) => items.iter().for_each(|i| refs_in(i, out)),
        Value::Map(pairs) => pairs.iter().for_each(|(k, x)| {
            refs_in(k, out);
            refs_in(x, out);
        }),
        _ => {}
    }
}

fn enc(v: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    encode_value(&mut out, v);
    out
}

fn dec(b: &[u8]) -> Value<'_> {
    decode_value(b, &Limits::DEFAULT).unwrap_or(Value::Null)
}

/// `(id, number of answers needed)` of a stored request.
fn request_need(encoded: &[u8]) -> (u64, usize) {
    if let Value::List(items) = dec(encoded) {
        let id = match items.get(1) {
            Some(Value::Int(i)) => *i as u64,
            _ => 0,
        };
        let n = match (items.first(), items.get(2)) {
            (Some(Value::Text("bytes")), Some(Value::List(r))) => r.len(),
            _ => 1,
        };
        return (id, n);
    }
    (0, 1)
}

fn is_child_request(encoded: &[u8]) -> bool {
    matches!(dec(encoded), Value::List(items) if matches!(items.first(), Some(Value::Text("child"))))
}

fn to_msg_end(e: EndState) -> msg::EndState {
    match e {
        EndState::Unknown => msg::EndState::Unknown,
        EndState::Pending(n) => msg::EndState::Pending(n),
        EndState::Final(n) => msg::EndState::Final(n),
    }
}

impl<P: Plugins, S: Sources, L: Policy> Driver<P, S, L> {
    pub fn new(store: Store, plugins: P, sources: S, policy: L, config: Config) -> Self {
        Driver {
            store,
            plugins,
            sources,
            policy,
            config,
            runs: BTreeMap::new(),
            contexts: BTreeMap::new(),
            codec_sessions: Vec::new(),
            serial: 0,
            links: BTreeMap::new(),
            value_waiters: BTreeMap::new(),
            deref_waiters: BTreeMap::new(),
            views: Default::default(),
            scanner: None,
            #[cfg(feature = "hunt")]
            matcher: None,
            #[cfg(feature = "hunt")]
            room: hunt::Room::default(),
            #[cfg(feature = "hunt")]
            inside: contents::Inside::default(),
            pending_loads: Vec::new(),
            ready: VecDeque::new(),
            stopped: None,
            #[cfg(feature = "hunt")]
            halt: None,
            short: false,
            derived: BTreeMap::new(),
            kept: BTreeMap::new(),
            kept_tick: 1,
            kept_bytes: 0,
            joined: BTreeMap::new(),
            filled: BTreeMap::new(),
            maps: Default::default(),
            derived_from: BTreeMap::new(),
            digests: BTreeMap::new(),
            given: BTreeMap::new(),
        }
    }

    pub fn into_store(self) -> Store {
        self.store
    }

    /// The store and the sources together, for hosts that update a source's end state.
    pub fn parts_mut(&mut self) -> (&mut Store, &mut S) {
        (&mut self.store, &mut self.sources)
    }

    pub fn plugins_mut(&mut self) -> &mut P {
        &mut self.plugins
    }

    /// End the hunt before the first step for which this says yes. The store keeps what was found, and `stopped` says that it is not all.
    #[cfg(feature = "hunt")]
    pub fn halt_when(&mut self, up: impl Fn() -> bool + 'static) {
        self.halt = Some(Box::new(up));
    }

    pub fn policy_mut(&mut self) -> &mut L {
        &mut self.policy
    }

    /// The store, the plugins and the sources back, for a caller that goes on with another store (a scan of many files).
    pub fn into_parts(self) -> (Store, P, S) {
        (self.store, self.plugins, self.sources)
    }

    /// Give parsers something beside their file, such as the updates before the one that is read (`earlier`). A parser whose
    /// manifest `takes` the name, and that has no fixed state of its own, gets it as its fixed state: a map with a list of spans
    /// for each name. So it is in the store which files a parse used. To be called before anything is opened.
    pub fn give(&mut self, name: &str, spans: Vec<Extent>) {
        self.given.insert(name.into(), spans);
    }

    /// The encoded fixed state of a parser that has none of its own: null, or what it takes of what was given.
    pub(crate) fn given(&self, parser: &str) -> Vec<u8> {
        let span = |e: &Extent| Value::Span { source: e.source, offset: e.offset, length: e.length };
        let takes = if self.given.is_empty() { Vec::new() } else { self.plugins.takes(parser) };
        let mut pairs = Vec::new();
        for (name, spans) in self.given.iter().filter(|(n, _)| takes.contains(n)) {
            pairs.push((Value::Text(name.as_str()), Value::List(spans.iter().map(span).collect())));
        }
        enc(&if pairs.is_empty() { Value::Null } else { Value::Map(pairs) })
    }

    /// Whether a parser has been opened that takes what was given under this name.
    pub fn was_taken(&self, name: &str) -> bool {
        let has = |v: &Value| matches!(v, Value::Map(m) if m.iter().any(|(k, _)| *k == Value::Text(name)));
        self.store.fixed_states().any(|(_, v)| has(&v)) && self.given.contains_key(name)
    }

    /// Create a root node as a thunk: it loads when `load` is called on it.
    pub fn add_root(&mut self, parser: &str, fixed: &Value, init_state: &Value, span: Extent) -> core::result::Result<NodeRef, DriverError> {
        let version = self.plugins.version(parser).ok_or(DriverError::UnknownParser)?;
        if enc(fixed).len() > self.config.max_fixed_bytes {
            return Err(DriverError::FixedTooLarge);
        }
        let digest = self.store.fixed_put(fixed)?;
        let id = ParserIdentity { id: parser, version: &version, fixed: digest };
        Ok(self.store.thunk_add(None, &id, init_state, span, true)?)
    }

    pub fn run_state(&self, node: NodeRef) -> RunState {
        match self.runs.get(&node.id) {
            Some(r) => r.state,
            None => match self.store.node(node) {
                Ok(v) if v.failed => RunState::Failed,
                Ok(v) if v.loaded => RunState::Done,
                _ => RunState::Idle,
            },
        }
    }

    fn state_of(&self, node: NodeRef) -> RunState {
        self.run_state(node)
    }

    /// Hand a window or reply to a node that waits for it. The node runs on the next `load`.
    pub fn provide(&mut self, node: NodeRef, answer: Answer) -> core::result::Result<(), DriverError> {
        self.store.node(node)?;
        let (id, inbound) = match answer {
            Answer::Window { request, range, data } => (request, Inbound::Window { id: request, range, data }),
            Answer::Source { request, source } => (request, reply(request, OwnedReply::Source(source))),
            Answer::Skipped { request, available } => (request, reply(request, OwnedReply::Skipped(available))),
            Answer::Scan { request, offset } => (request, reply(request, OwnedReply::Scan(offset))),
            Answer::Digest { request, digest } => (request, reply(request, OwnedReply::Digest(digest))),
            Answer::Error { request, code, message } => (request, reply(request, OwnedReply::Error(code, message))),
        };
        if !self.store.requests(node)?.iter().any(|(rid, _)| *rid == id) {
            return Err(DriverError::NoSuchRequest);
        }
        self.runs.entry(node.id).or_default().inbox.push(inbound);
        Ok(())
    }

    /// Unload a node back to its thunk; run records of its subtree are dropped.
    pub fn unload(&mut self, node: NodeRef) -> core::result::Result<(), DriverError> {
        if self.state_of(node) == RunState::Active {
            return Err(DriverError::Busy);
        }
        let mut gone = Vec::new();
        self.store.walk(node, |n, _| {
            gone.push(n.id);
            true
        })?;
        self.store.unload(node)?;
        self.runs.remove(&node.id);
        self.forget(gone.into_iter().filter(|id| *id != node.id));
        self.ready.retain(|r| r.id != node.id);
        Ok(())
    }

    // ---------- the load loop ----------

    /// Load a node: run its steps, then each queued child and everything under it, depth first
    /// (rules 5 to 10), until the node is done, failed or waiting. Returns the node's state.
    pub fn load(&mut self, root: NodeRef) -> core::result::Result<RunState, DriverError> {
        self.store.node(root)?;
        if self.stopped() {
            return Ok(self.state_of(root));
        }
        match self.state_of(root) {
            RunState::Active => return Err(DriverError::Busy),
            s @ (RunState::Done | RunState::Failed) => return Ok(s),
            // Nothing it waits for has arrived: running it again would only repeat its requests.
            RunState::Waiting if !self.deliverable(root) => return Ok(RunState::Waiting),
            // An open node has no steps of its own: the node that builds it runs.
            RunState::Idle if self.store.thunk(root)?.is_none() => return Ok(RunState::Idle),
            RunState::Idle | RunState::Waiting => {}
        }
        let mut stack = Vec::new();
        self.start(&mut stack, root, 0);
        self.drive(stack)?;
        Ok(self.state_of(root))
    }

    /// Load a node, then the unloaded nodes under it that the policy accepts, one at a time in
    /// `Config::order` (host-semantics rule 41): the nodes steps left as thunks and the optional
    /// children the policy skipped on the way. Each of these runs its own requested children by
    /// rule 6. A node that waits is parked and the next one loads (rule 44).
    pub fn load_all(&mut self, root: NodeRef) -> core::result::Result<RunState, DriverError> {
        let state = self.load(root)?;
        while !self.stopped() && self.load_pass(root)? {}
        Ok(state)
    }

    /// One walk over the tree under `root` that loads what it meets, visiting a node's children after
    /// the node has loaded. Returns whether to walk again: a load can add nodes where the walk has
    /// already been.
    fn load_pass(&mut self, root: NodeRef) -> core::result::Result<bool, DriverError> {
        let mut any = false;
        let mut todo = VecDeque::from([(0usize, root)]);
        while let Some((depth, n)) = todo.pop_front() {
            if n != root && self.wants_load(n, depth) {
                self.load(n)?;
                // A load that leaves the node idle would be tried forever.
                if self.stopped() || self.state_of(n) == RunState::Idle {
                    return Ok(false);
                }
                any = true;
            }
            // A leaf has nothing to load. (A node that is gone has no children.)
            let Ok(children) = self.store.children(n) else { continue };
            let next = children.filter(|c| self.store.child_count(*c).unwrap_or(0) > 0 || matches!(self.store.thunk(*c), Ok(Some(_)))).map(|c| (depth + 1, c));
            match self.config.order {
                Order::Breadth => todo.extend(next),
                Order::Depth => next.collect::<Vec<_>>().into_iter().rev().for_each(|c| todo.push_front(c)),
            }
        }
        Ok(any)
    }

    fn wants_load(&mut self, n: NodeRef, depth: usize) -> bool {
        if self.state_of(n) != RunState::Idle || !matches!(self.store.thunk(n), Ok(Some(_))) {
            return false;
        }
        #[cfg(feature = "hunt")]
        if self.room.gone.contains(&n.id) {
            return false;
        }
        match self.store.node(n) {
            Ok(view) => view.required || self.policy.load_child(depth, &view),
            Err(_) => false,
        }
    }

    /// Run the nodes that became deliverable since the last call (for example after
    /// [`Driver::source_changed`]).
    pub fn resume(&mut self) -> core::result::Result<(), DriverError> {
        self.drive(Vec::new())
    }

    fn drive(&mut self, mut stack: Vec<Frame>) -> core::result::Result<(), DriverError> {
        if self.stopped() {
            return Ok(()); // nothing goes on before the place where it stopped does
        }
        loop {
            if !self.pending_loads.is_empty() {
                // A deref asked for these: they load on the frame that is running, before its next step.
                let loads: Vec<NodeRef> = core::mem::take(&mut self.pending_loads);
                match stack.last_mut() {
                    Some(f) => f.queue.extend(loads),
                    None => {
                        let mut it = loads.into_iter();
                        if let Some(first) = it.next() {
                            self.start(&mut stack, first, 0);
                            stack[0].step_pending = true;
                            stack[0].queue.extend(it);
                        }
                    }
                }
            }
            if stack.is_empty() {
                match self.ready.pop_front() {
                    Some(n) if self.state_of(n) == RunState::Waiting && self.deliverable(n) => self.start(&mut stack, n, 0),
                    Some(_) => continue,
                    None => break,
                }
            }
            let i = stack.len() - 1;
            let node = stack[i].node;
            if stack[i].step_pending {
                // What the last step asked for may have been read after the time was up: no plugin gets to see it.
                #[cfg(feature = "hunt")]
                if self.halt.as_ref().is_some_and(|h| h()) {
                    self.stopped = Some(stack);
                    return Ok(());
                }
                let res = self.run_step(node);
                if res.end == StepEnd::Stopped {
                    self.stopped = Some(stack);
                    return Ok(());
                }
                let f = &mut stack[i];
                f.step_pending = false;
                match res.end {
                    StepEnd::Failed => {
                        stack.pop();
                        self.finish(node, RunState::Failed);
                    }
                    end => {
                        f.queue.extend(res.children);
                        f.after = match end {
                            StepEnd::Again => After::Again,
                            StepEnd::Wait => After::Park,
                            _ => After::Done,
                        };
                        if self.runs.get(&node.id).is_some_and(|r| !r.unserved.is_empty()) {
                            self.stopped = Some(stack);
                            return Ok(());
                        }
                    }
                }
                continue;
            }
            if let Some(child) = stack[i].queue.pop_front() {
                let depth = stack[i].depth + 1;
                let Ok(view) = self.store.node(child) else { continue };
                let required = view.required;
                let wanted = self.policy.load_child(depth, &view);
                if (wanted || required) && self.state_of(child) == RunState::Idle {
                    self.start(&mut stack, child, depth);
                }
                continue;
            }
            match stack[i].after {
                After::Again => stack[i].step_pending = true,
                After::Park => {
                    if self.deliverable(node) {
                        stack[i].step_pending = true;
                    } else {
                        stack.pop();
                        self.save_session(node);
                        self.runs.entry(node.id).or_default().state = RunState::Waiting;
                    }
                }
                After::Done => {
                    stack.pop();
                    self.finish(node, RunState::Done);
                }
            }
        }
        Ok(())
    }

    fn start(&mut self, stack: &mut Vec<Frame>, node: NodeRef, depth: usize) {
        self.runs.entry(node.id).or_default().state = RunState::Active;
        stack.push(Frame { node, depth, step_pending: true, queue: VecDeque::new(), after: After::Again });
    }

    /// Every outstanding request of the node has its answer in the inbox.
    fn deliverable(&self, node: NodeRef) -> bool {
        let Ok(rows) = self.store.requests(node) else { return false };
        let inbox = self.runs.get(&node.id).map(|r| r.inbox.as_slice()).unwrap_or(&[]);
        !rows.is_empty()
            && rows.iter().all(|(id, e)| {
                let (_, need) = request_need(e);
                inbox.iter().filter(|i| i.id() == *id).count() >= need
            })
    }

    /// The node has ended (or failed): tell whoever waits for it.
    fn finish(&mut self, node: NodeRef, state: RunState) {
        let error = {
            let run = self.runs.entry(node.id).or_default();
            run.state = state;
            run.inbox.clear();
            run.refs.clear();
            run.open = Vec::new();
            run.error.clone()
        };
        if state == RunState::Done {
            self.drop_requests(node, |_| true);
        }
        if let Some(link) = self.links.remove(&node.id) {
            match state {
                RunState::Done => {
                    let value = link.want_value.then(|| self.store.node(node).map(|v| enc(&v.value)).unwrap_or_default());
                    let consumed = self.store.node(node).ok().and_then(|v| v.span).map_or(0, |s| s.length);
                    self.deposit(link.parent, link.request, OwnedReply::Child { node, value, consumed });
                }
                _ if link.want_value => {
                    let (code, message) = error.clone().unwrap_or((ErrorCode::Internal, String::new()));
                    self.deposit(link.parent, link.request, OwnedReply::Error(code, message));
                }
                // A failed child the parent did not ask the value of: the parent is not told.
                _ => {
                    let _ = self.store.request_remove(link.parent, link.request);
                }
            }
        }
        #[cfg(feature = "hunt")]
        self.make_room(node);
        if let Some(waiters) = self.deref_waiters.remove(&node.id) {
            for (asker, req) in waiters {
                let r = match state {
                    RunState::Done => self.run_deref(asker, &req),
                    _ => Some(OwnedReply::Error(error.as_ref().map_or(ErrorCode::Internal, |e| e.0), error.as_ref().map(|e| e.1.clone()).unwrap_or_else(|| String::from("node failed")))),
                };
                if let Some(r) = r {
                    self.deposit(asker, req.id, r);
                }
            }
        }
        if let Some(waiters) = self.value_waiters.remove(&node.id) {
            for (parent, request) in waiters {
                let r = match (state, self.store.node(node)) {
                    (RunState::Done, Ok(v)) => OwnedReply::Value(enc(&v.value)),
                    _ => OwnedReply::Error(ErrorCode::Internal, String::from("node failed")),
                };
                self.deposit(parent, request, r);
            }
        }
    }

    fn deposit(&mut self, to: NodeRef, request: u64, r: OwnedReply) {
        if !self.store.is_current(to) {
            return;
        }
        match self.state_of(to) {
            RunState::Done | RunState::Failed => {
                let _ = self.store.request_remove(to, request);
            }
            state => {
                self.runs.entry(to.id).or_default().inbox.push(Inbound::Reply { id: request, reply: r });
                if state == RunState::Waiting && self.deliverable(to) {
                    self.ready.push_back(to);
                }
            }
        }
    }

    fn drop_requests(&mut self, node: NodeRef, mut pred: impl FnMut(&[u8]) -> bool) {
        let ids: Vec<u64> = match self.store.requests(node) {
            Ok(rows) => rows.iter().filter(|(_, e)| pred(e)).map(|(id, _)| *id).collect(),
            Err(_) => return,
        };
        for id in ids {
            let _ = self.store.request_remove(node, id);
        }
    }

    /// Record a failure on the node. The run loop finishes it.
    fn fail_node(&mut self, node: NodeRef, code: ErrorCode, message: &str) {
        self.drop_session(node);
        let _ = self.store.error_add(node, code.name(), message);
        let _ = self.store.set_failed(node, true);
        self.fail_open(node);
        self.drop_requests(node, |e| !is_child_request(e));
        self.runs.entry(node.id).or_default().error = Some((code, String::from(message)));
    }

    /// The nodes a failed run left open were cut too (rule 50).
    fn fail_open(&mut self, node: NodeRef) {
        let open = self.runs.get_mut(&node.id).map(|r| core::mem::take(&mut r.open)).unwrap_or_default();
        for n in open {
            let _ = self.store.set_failed(n, true);
        }
    }

    /// Rule 23: the span reaches past the final end of its source.
    fn past_end(&self, span: Option<Extent>) -> bool {
        span.is_some_and(|e| matches!(self.store.source(e.source).map(|s| s.end), Ok(EndState::Final(n)) if e.offset.saturating_add(e.length) > n))
    }

    fn mark_past_end(&mut self, node: NodeRef, span: Option<Extent>) {
        if self.past_end(span) {
            let _ = self.store.set_truncated(node, true);
        }
    }

    /// Mark a node, and the nodes its run has open, as cut by the end of the source or not.
    fn mark_truncated(&mut self, node: NodeRef, on: bool) {
        if self.store.node(node).is_ok_and(|v| v.truncated == on) {
            return;
        }
        let _ = self.store.set_truncated(node, on);
        for n in self.runs.get(&node.id).map(|r| r.open.as_slice()).unwrap_or(&[]) {
            let _ = self.store.set_truncated(*n, on);
        }
    }

    // ---------- live state ----------

    fn session(&self, node: NodeRef) -> Session {
        self.runs.get(&node.id).map_or(Session::Stored, |r| r.session)
    }

    /// Ask the plugin for the live state of a node and end the session (rule 46). `None` if the
    /// plugin does not give a state the host can keep.
    fn take_session(&mut self, node: NodeRef) -> Option<Vec<u8>> {
        let Session::Live(serial) = self.session(node) else { return None };
        self.runs.entry(node.id).or_default().session = Session::Lost;
        let (key, span) = {
            let v = self.store.node(node).ok()?;
            let key: CtxKey = (v.parser.id.into(), v.parser.version.into(), v.parser.fixed);
            (key, v.span?)
        };
        let end = to_msg_end(self.store.source(span.source).ok()?.end);
        let parts = InputParts {
            node,
            span,
            digest: key.2,
            fixed_enc: &[],
            state_enc: &enc(&Value::Null),
            live: true,
            save: true,
            inbox: &[],
            ends: Vec::from([msg::SourceEnd { source: span.source, end }]),
            budget: self.config.budget,
            inputs: Vec::new(),
        };
        let (bytes, _) = self.call(&key, &parts, Some(serial)).ok()?;
        let out = msg::Output::decode(&bytes, &self.config.limits).ok()?;
        let plain = !out.live && out.ops.is_empty() && out.requests.is_empty() && matches!(out.status, Status::Again);
        plain.then(|| enc(&out.state))
    }

    /// Move the live state of a node that pauses into the store. If that fails the state is lost,
    /// and the node starts again when it goes on.
    fn save_session(&mut self, node: NodeRef) {
        let Some(state) = self.take_session(node) else { return };
        let state = dec(&state);
        let mut refs = Vec::new();
        refs_in(&state, &mut refs);
        let given = |r: &NodeRef| *r == node || self.runs.get(&node.id).is_some_and(|run| run.refs.contains(r)) || self.in_subtree(*r, node);
        if refs.iter().all(given) && self.store.set_state(node, &state).is_ok() {
            let run = self.runs.entry(node.id).or_default();
            run.session = Session::Stored;
            run.refs.clear();
        }
    }

    /// The node ends here: the plugin can forget its state.
    fn drop_session(&mut self, node: NodeRef) {
        let _ = self.take_session(node);
        if let Some(run) = self.runs.get_mut(&node.id) {
            run.session = Session::Stored;
        }
    }

    /// The live state of a running node is gone. Start the node again from its initial state, once
    /// (rule 47).
    fn restart(&mut self, node: NodeRef) -> core::result::Result<StepResult, Invalid> {
        let trapped = || internal("plugin trapped twice");
        if self.runs.get(&node.id).is_some_and(|r| r.restarted) {
            return Err(trapped());
        }
        let required = self.store.node(node).map_err(|_| internal("stale node"))?.required;
        let mut gone = Vec::new();
        let _ = self.store.walk(node, |n, _| {
            gone.push(n.id);
            true
        });
        self.store.unload(node).map_err(|_| trapped())?;
        let _ = self.store.set_required(node, required);
        self.forget(gone.into_iter().filter(|id| *id != node.id));
        self.runs.insert(node.id, Run { state: RunState::Active, restarted: true, ..Run::default() });
        Ok(StepResult { end: StepEnd::Again, children: Vec::new() })
    }

    /// Drop the records of nodes that are gone.
    fn forget(&mut self, gone: impl Iterator<Item = u64>) {
        for id in gone {
            self.runs.remove(&id);
            self.links.remove(&id);
            self.value_waiters.remove(&id);
            self.deref_waiters.remove(&id);
        }
    }

    // ---------- one step ----------

    fn run_step(&mut self, node: NodeRef) -> StepResult {
        match self.try_step(node) {
            Ok(r) => r,
            Err(inv) => {
                self.fail_node(node, inv.code, inv.message);
                StepResult { end: StepEnd::Failed, children: Vec::new() }
            }
        }
    }

    fn try_step(&mut self, node: NodeRef) -> core::result::Result<StepResult, Invalid> {
        #[cfg(feature = "hunt")]
        if self.crowded(node) {
            return Err(invalid(ErrorCode::Limit, "the parse takes more memory than there is for a hunt"));
        }
        let limits = self.config.limits;
        let budget = self.config.budget;
        let view = self.store.node(node).map_err(|_| internal("stale node"))?;
        let span = view.span.ok_or_else(|| internal("node has no span"))?;
        let parser = Parser { id: view.parser.id.into(), version: view.parser.version.into(), fixed: view.parser.fixed };
        let live = match self.session(node) {
            Session::Stored => None,
            Session::Live(serial) => Some(serial),
            Session::Lost => return self.restart(node),
        };
        let state_enc = if live.is_some() { enc(&Value::Null) } else { enc(&view.state) };
        let fixed_enc = enc(&self.store.fixed_get(&parser.fixed).ok_or_else(|| internal("fixed state missing"))?);
        let init_enc = self.store.thunk(node).ok().flatten().map(|t| enc(&t.init_state));
        drop(view);

        let inbox: Vec<Inbound> = self.runs.get(&node.id).map(|r| r.inbox.clone()).unwrap_or_default();
        let window_bytes: u64 = inbox.iter().map(|i| if let Inbound::Window { data, .. } = i { data.len() as u64 } else { 0 }).sum();
        if window_bytes > budget.bytes {
            return Err(invalid(ErrorCode::Limit, "windows exceed the byte budget"));
        }
        // Nothing at all is only given behind the end of a source (`serve_bytes`), and a parser would ask for it again and again.
        if self.hunts() && inbox.iter().any(|i| matches!(i, Inbound::Window { range, data, .. } if data.is_empty() && range.length > 0)) {
            return Err(invalid(ErrorCode::Truncated, "the source ends before the bytes that are needed"));
        }
        let mut ends = Vec::new();
        let mut sources = Vec::from([span.source]);
        for i in &inbox {
            if let Inbound::Window { range, .. } = i {
                if !sources.contains(&range.source) {
                    sources.push(range.source);
                }
            }
        }
        for s in sources {
            let row = self.store.source(s).map_err(|_| internal("unknown source"))?;
            ends.push(msg::SourceEnd { source: s, end: to_msg_end(row.end) });
        }

        // References the step was given (rule 3): fixed state, state, initial state, replies, itself.
        let mut given = Vec::from([node]);
        refs_in(&dec(&fixed_enc), &mut given);
        refs_in(&dec(&state_enc), &mut given);
        if let Some(e) = &init_enc {
            refs_in(&dec(e), &mut given);
        }
        for i in &inbox {
            if let Inbound::Reply { reply, .. } = i {
                match reply {
                    OwnedReply::Deref(bytes) => {
                        if let Ok(r) = msg::DerefResult::decode(bytes, &limits) {
                            r.refs(&mut given);
                        }
                    }
                    OwnedReply::Child { node, value, .. } => {
                        given.push(*node);
                        if let Some(v) = value {
                            refs_in(&dec(v), &mut given);
                        }
                    }
                    OwnedReply::Value(v) => refs_in(&dec(v), &mut given),
                    _ => {}
                }
            }
        }
        let mut given: BTreeSet<NodeRef> = given.into_iter().collect();
        if live.is_some() {
            given.extend(self.runs.get(&node.id).into_iter().flat_map(|r| r.refs.iter().copied()));
        }

        let parts = InputParts {
            node,
            span,
            digest: parser.fixed,
            fixed_enc: &fixed_enc,
            state_enc: &state_enc,
            live: live.is_some(),
            save: false,
            inbox: &inbox,
            ends,
            budget,
            inputs: Vec::new(),
        };
        let seen = glance(&[&parts.encode(false), init_enc.as_deref().unwrap_or(&[])]);
        let key: CtxKey = (parser.id.clone(), parser.version.clone(), parser.fixed);
        let held = self.runs.get_mut(&node.id).and_then(|r| r.output.take());
        let checked = held.is_some();
        let (out_bytes, session) = match held {
            Some(o) => (o, self.session(node)),
            None => match self.call(&key, &parts, live) {
                Ok((o, serial)) => (o, Session::Live(serial)),
                Err(CallError::Invalid(i)) => return Err(i),
                Err(CallError::Lost) => return self.restart(node),
            },
        };
        let out = msg::Output::decode(&out_bytes, &limits).map_err(|_| internal("malformed output"))?;
        // From here on a node that fails also ends the session this output began or kept.
        self.runs.entry(node.id).or_default().session = if out.live { session } else { Session::Stored };
        if out.live && (out.state != Value::Null || matches!(out.status, Status::Done(_) | Status::Failed(_))) {
            return Err(internal("live output with a state or an end"));
        }
        // Rule 11a: given what the step before was given, after a step that added nothing (no operation, no child).
        let added = !out.ops.is_empty() || out.requests.iter().any(|r| matches!(r, Request::Child { .. }));
        let run = self.runs.entry(node.id).or_default();
        if !checked {
            (run.idle, run.idle_bytes) = if !added && run.last == Some(seen) { (run.idle + 1, run.idle_bytes + window_bytes) } else { (0, 0) };
            run.last = Some(seen);
        }
        if run.idle >= if live.is_none() { STUCK_STORED } else { STUCK_LIVE } || run.idle_bytes > self.config.stuck_bytes {
            return Err(invalid(ErrorCode::Limit, "the parser is given the same again and gets nowhere"));
        }

        let delivered: BTreeSet<u64> = inbox.iter().map(|i| i.id()).collect();
        let outstanding: BTreeSet<u64> = self
            .store
            .requests(node)
            .map_err(|_| internal("stale node"))?
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| !delivered.contains(id))
            .collect();
        let ctx = PlanCtx { node, span, parser: &parser, given: &given, outstanding: &outstanding };
        self.short = false;
        let plan = match self.plan(&ctx, &out) {
            Err(_) if self.short => {
                // A fixed state whose bytes are not there yet: the output is checked again when they are.
                let run = self.runs.entry(node.id).or_default();
                (run.refs, run.output) = (given, Some(out_bytes.clone()));
                return Ok(StepResult { end: StepEnd::Stopped, children: Vec::new() });
            }
            plan => plan?,
        };
        if out.ops.len() as u64 > budget.ops {
            return Err(invalid(ErrorCode::Limit, "more operations than the budget allows"));
        }
        let result = self.commit(&ctx, &out, plan, &delivered, &inbox)?;
        if out.live {
            // Nodes under this one are always in its scope: only the others are remembered.
            let refs = given.iter().copied().filter(|r| !self.in_subtree(*r, node)).collect();
            self.runs.entry(node.id).or_default().refs = refs;
            if !self.config.reuse_contexts {
                self.save_session(node);
            }
        } else {
            self.runs.entry(node.id).or_default().refs.clear();
        }
        Ok(result)
    }

    /// Call the plugin; the output and the serial number of the context that gave it. A trap drops
    /// the context and retries the same input once on a fresh one, unless the state was in the
    /// context (`live` names it).
    fn call(&mut self, key: &CtxKey, parts: &InputParts, live: Option<u64>) -> core::result::Result<(Vec<u8>, u64), CallError> {
        if live.is_none() && !self.config.reuse_contexts {
            self.contexts.remove(key);
        }
        for _ in 0..2 {
            let mut slot = match self.contexts.remove(key) {
                Some(s) => s,
                None if live.is_some() => return Err(CallError::Lost),
                None => {
                    self.serial += 1;
                    let ctx = self.plugins.context(&key.0);
                    let ctx = ctx.ok_or_else(|| CallError::Invalid(invalid(ErrorCode::Unsupported, "no plugin for the parser")))?;
                    Slot { ctx, sent: false, serial: self.serial }
                }
            };
            if live.is_some_and(|s| s != slot.serial) {
                self.contexts.insert(key.clone(), slot);
                return Err(CallError::Lost);
            }
            let input = parts.encode(!slot.sent);
            if let Ok(out) = slot.ctx.step(&input) {
                slot.sent = true;
                let serial = slot.serial;
                self.contexts.insert(key.clone(), slot);
                return Ok((out, serial));
            }
            if live.is_some() {
                return Err(CallError::Lost);
            }
        }
        Err(CallError::Invalid(internal("plugin trapped twice")))
    }

    // ---------- validation ----------

    fn in_subtree(&self, r: NodeRef, root: NodeRef) -> bool {
        let mut cur = r;
        for _ in 0..1_000_000 {
            if cur.id == root.id {
                return self.store.is_current(r) && cur.generation == root.generation;
            }
            match self.store.parent(cur) {
                Ok(Some(p)) => cur = p,
                _ => return false,
            }
        }
        false
    }

    fn allowed(&self, ctx: &PlanCtx, r: NodeRef) -> bool {
        self.store.is_current(r) && (ctx.given.contains(&r) || self.in_subtree(r, ctx.node))
    }

    fn check_refs(&self, ctx: &PlanCtx, v: &Value) -> core::result::Result<(), Invalid> {
        let mut refs = Vec::new();
        refs_in(v, &mut refs);
        if refs.iter().all(|r| self.allowed(ctx, *r)) { Ok(()) } else { Err(invalid(ErrorCode::Scope, "reference the node was not given")) }
    }

    fn target(&self, ctx: &PlanCtx, t: &NodeTarget, locals: &Locals, subtree_only: bool) -> core::result::Result<PT, Invalid> {
        match t {
            NodeTarget::SelfNode => Ok(PT::Existing(ctx.node)),
            NodeTarget::Local(n) => match locals.get(n) {
                Some(Some(r)) => Ok(PT::Existing(*r)),
                Some(None) => Ok(PT::Local(*n)),
                None => Err(invalid(ErrorCode::Scope, "local node not added earlier in this output")),
            },
            NodeTarget::Node(r) => {
                let ok = if subtree_only { self.in_subtree(*r, ctx.node) } else { self.allowed(ctx, *r) };
                if ok { Ok(PT::Existing(*r)) } else { Err(invalid(ErrorCode::Scope, "node outside the step's scope")) }
            }
        }
    }

    fn resolve_fixed(
        &mut self,
        ctx: &PlanCtx,
        src: &msg::FixedSource,
        child_parser: &str,
    ) -> core::result::Result<FixedPlan, Invalid> {
        let cap = self.config.max_fixed_bytes;
        let from_value = |v: &Value| {
            let e = enc(v);
            if e.len() > cap {
                return Err(invalid(ErrorCode::Limit, "fixed state over the size cap"));
            }
            Ok(FixedPlan::Ready(Fixed { digest: sha256(&e), value: Some(e) }))
        };
        match src {
            msg::FixedSource::Inherit if child_parser == ctx.parser.id => {
                Ok(FixedPlan::Ready(Fixed { digest: ctx.parser.fixed, value: None }))
            }
            msg::FixedSource::Inherit => Err(invalid(ErrorCode::Scope, "inherit is only for the same parser")),
            msg::FixedSource::Empty => {
                let e = self.given(child_parser);
                Ok(FixedPlan::Ready(Fixed { digest: sha256(&e), value: (e[..] != [0xf6]).then_some(e) }))
            }
            msg::FixedSource::Value(v) => {
                self.check_refs(ctx, v)?;
                from_value(v)
            }
            msg::FixedSource::Span(s) => {
                if s.length as usize > self.config.limits.string_bytes.min(cap) {
                    return Err(invalid(ErrorCode::Limit, "fixed state span over the limit"));
                }
                let bytes = Some(self.read_range(*s)).filter(|b| b.len() as u64 == s.length).ok_or_else(|| invalid(ErrorCode::Truncated, "fixed state span unreadable"))?;
                from_value(&Value::Bytes(&bytes))
            }
            msg::FixedSource::Node(r) => {
                if !self.allowed(ctx, *r) {
                    return Err(invalid(ErrorCode::Scope, "fixed state node was not given"));
                }
                Ok(FixedPlan::Node(*r))
            }
            msg::FixedSource::Profile(name) => match self.profile_fixed(child_parser, name) {
                None => Err(invalid(ErrorCode::Unsupported, "unknown profile")),
                Some(e) if e.len() > cap => Err(invalid(ErrorCode::Limit, "fixed state over the size cap")),
                Some(e) => Ok(FixedPlan::Ready(Fixed { digest: sha256(&e), value: Some(e) })),
            },
        }
    }

    /// Rule 54: whether no more parsers may begin below the node. A hunt limits the levels of contents instead.
    fn parsers_nest_too_deep(&self, mut node: NodeRef) -> bool {
        #[cfg(feature = "hunt")]
        if self.config.hunt {
            return false;
        }
        let mut begun = 0;
        // The root does not count.
        while let Some(parent) = self.store.node(node).ok().and_then(|n| n.parent) {
            begun += usize::from(self.store.begins(node));
            node = parent;
        }
        begun >= self.config.parser_depth
    }

    fn plan<'o>(&mut self, ctx: &PlanCtx, out: &'o msg::Output<'o>) -> core::result::Result<Plan<'o>, Invalid> {
        let limits = self.config.limits;
        // Status rules (rules 2 and 18).
        let mut new_ids = BTreeSet::new();
        let mut request_ids = Vec::new();
        for r in &out.requests {
            request_ids.push(r.id());
        }
        for id in request_ids {
            if ctx.outstanding.contains(&id) || !new_ids.insert(id) {
                return Err(internal("duplicate request id"));
            }
        }
        match &out.status {
            Status::Wait => {
                if ctx.outstanding.len() + new_ids.len() == 0 {
                    return Err(internal("wait with no outstanding request"));
                }
            }
            Status::Done(n) if *n > ctx.span.length => return Err(internal("consumed exceeds the span")),
            _ => {}
        }
        self.check_refs(ctx, &out.state)?;

        // Operations.
        let mut ops = Vec::new();
        let mut locals = Locals::new();
        let mut shadow: BTreeMap<PT, Shadow> = BTreeMap::new();
        // Spans of the nodes this output opens, and the open nodes it closes.
        let mut spans: BTreeMap<u64, Extent> = BTreeMap::new();
        let mut opened: BTreeMap<u64, u64> = BTreeMap::new();
        let mut closed: BTreeSet<NodeRef> = BTreeSet::new();
        // Asked for once, and only when a parser is to begin.
        let mut deep: Option<bool> = None;
        for op in &out.ops {
            match op {
                Op::Add { local, parent, kind, span, value } => {
                    let parent = self.target(ctx, parent, &locals, true)?;
                    self.check_refs(ctx, value)?;
                    if locals.insert(*local, None).is_some() {
                        return Err(internal("local node id used twice"));
                    }
                    shadow.insert(PT::Local(*local), Shadow::Given(value));
                    if let Some(s) = span {
                        self.store.source(s.source).map_err(|_| internal("span names an unknown source"))?;
                        spans.insert(*local, *s);
                    }
                    ops.push(POp::Add { local: *local, parent, kind, span: *span, value });
                }
                Op::Set { node, path, value } => {
                    let node = self.target(ctx, node, &locals, true)?;
                    self.check_refs(ctx, value)?;
                    for p in path {
                        self.check_refs(ctx, p)?;
                    }
                    let cur = match shadow.get(&node) {
                        Some(e) => e.encoded(),
                        None => match node {
                            PT::Existing(r) => enc(&self.store.node(r).map_err(|_| internal("stale node"))?.value),
                            PT::Local(_) => return Err(internal("local node has no value")),
                        },
                    };
                    let edited = edit_value(dec(&cur), path, value).map_err(|_| internal("set path does not lead into the value"))?;
                    let e = enc(&edited);
                    decode_value(&e, &limits).map_err(|_| invalid(ErrorCode::Limit, "value over the decode limits"))?;
                    shadow.insert(node, Shadow::Edited(e));
                    ops.push(POp::Set { node, path, value });
                }
                Op::Thunk { local, parent, parser, fixed, init_state, span, required, kind } => {
                    let parent = self.target(ctx, parent, &locals, true)?;
                    self.check_refs(ctx, init_state)?;
                    self.store.source(span.source).map_err(|_| internal("span names an unknown source"))?;
                    if locals.insert(*local, None).is_some() {
                        return Err(internal("local node id used twice"));
                    }
                    shadow.insert(PT::Local(*local), Shadow::Given(&NULL));
                    let version = match fixed {
                        msg::FixedSource::Profile(p) if !self.has_profile(parser, p) => None,
                        _ => self.plugins.version(parser),
                    };
                    let Some(version) = version else {
                        ops.push(POp::Missing { local: *local, parent, why: NoParser::Unknown(parser), span: *span, kind: *kind });
                        continue;
                    };
                    if *init_state == NULL && *deep.get_or_insert_with(|| self.parsers_nest_too_deep(ctx.node)) {
                        ops.push(POp::Missing { local: *local, parent, why: NoParser::TooDeep, span: *span, kind: *kind });
                        continue;
                    }
                    let fixed = self.resolve_fixed(ctx, fixed, parser)?;
                    ops.push(POp::Thunk { local: *local, parent, parser, version, fixed, init: init_state, span: *span, required: *required, kind: *kind });
                }
                Op::Overlay { kind, target, by, detail } => {
                    let target = self.target(ctx, target, &locals, false)?;
                    let by = self.target(ctx, by, &locals, false)?;
                    self.check_refs(ctx, detail)?;
                    self.store.source(ctx.span.source).map_err(|_| internal("unknown source"))?;
                    ops.push(POp::Overlay { kind: *kind, target, by, detail });
                }
                Op::Error { node, error } => {
                    let node = self.target(ctx, node, &locals, true)?;
                    ops.push(POp::Error { node, error });
                }
                Op::At { local, parent, ordinal } => {
                    let PT::Existing(p) = self.target(ctx, parent, &locals, true)? else {
                        return Err(internal("at names a child of a node added in this output"));
                    };
                    let child = self.store.lookup(p, &[*ordinal]).ok().flatten().ok_or_else(|| invalid(ErrorCode::Scope, "the node has no child with that ordinal"))?;
                    if locals.insert(*local, Some(child)).is_some() {
                        return Err(internal("local node id used twice"));
                    }
                }
                Op::Open { local } => {
                    let span = spans.get(local).ok_or_else(|| internal("open names no node with a span added in this output"))?;
                    if opened.insert(*local, span.length).is_some() {
                        return Err(internal("node opened twice"));
                    }
                    ops.push(POp::Open { local: *local });
                }
                Op::Close { node, length } => {
                    let node = self.target(ctx, node, &locals, true)?;
                    let room = match node {
                        PT::Local(n) => opened.remove(&n),
                        // The node opened last is usually the first to close.
                        PT::Existing(r) => (closed.insert(r) && self.runs.get(&ctx.node.id).is_some_and(|run| run.open.iter().rev().any(|o| *o == r)))
                            .then(|| self.store.node(r).ok().and_then(|v| v.span).map(|s| s.length))
                            .flatten(),
                    };
                    match room {
                        None => return Err(internal("close of a node that is not open")),
                        Some(room) if *length > room => return Err(internal("close makes the span longer")),
                        Some(_) => ops.push(POp::Close { node, length: *length }),
                    }
                }
                Op::Emit { .. } | Op::Hole { .. } => return Err(invalid(ErrorCode::Unsupported, "emit and hole are for codecs")),
            }
        }

        let still_open = self.runs.get(&ctx.node.id).map_or(0, |r| r.open.len()) - closed.len();
        if matches!(out.status, Status::Done(_)) && (still_open > 0 || !opened.is_empty()) {
            return Err(internal("done with a node still open"));
        }

        // Requests.
        let mut requests = Vec::new();
        for req in &out.requests {
            match req {
                Request::Child { parser, fixed, init_state, span, .. } => {
                    self.check_refs(ctx, init_state)?;
                    self.store.source(span.source).map_err(|_| internal("span names an unknown source"))?;
                    // The name of a format can be that of a profile, which says what its parser opens with.
                    let of = match (self.plugins.version(parser), fixed) {
                        (None, msg::FixedSource::Empty) => self.profile_plugin(parser),
                        _ => None,
                    };
                    let (plugin, fixed) = match &of {
                        Some(plugin) => (plugin.as_str(), &msg::FixedSource::Profile(parser)),
                        None => (*parser, fixed),
                    };
                    match self.plugins.version(plugin) {
                        None => requests.push(PReq::NoChild { req, why: NoParser::Unknown(parser) }),
                        Some(_) if *init_state == NULL && *deep.get_or_insert_with(|| self.parsers_nest_too_deep(ctx.node)) => {
                            requests.push(PReq::NoChild { req, why: NoParser::TooDeep })
                        }
                        Some(version) => {
                            let fixed = self.resolve_fixed(ctx, fixed, plugin)?;
                            requests.push(PReq::Child { req, parser: plugin.into(), version, fixed });
                        }
                    }
                }
                Request::NodeValue { node, .. } => {
                    if !self.allowed(ctx, *node) {
                        return Err(invalid(ErrorCode::Scope, "node_value of a reference the node was not given"));
                    }
                    requests.push(PReq::Plain(req));
                }
                Request::Deref { node, .. } => {
                    if !self.allowed(ctx, *node) {
                        return Err(invalid(ErrorCode::Scope, "deref of a reference the node was not given"));
                    }
                    requests.push(PReq::Plain(req));
                }
                Request::Derive { params, inputs, .. } => {
                    self.check_refs(ctx, params)?;
                    for i in inputs {
                        self.store.source(i.source).map_err(|_| internal("derive names an unknown source"))?;
                    }
                    requests.push(PReq::Plain(req));
                }
                Request::ChildAt { .. } => requests.push(PReq::Plain(req)),
                Request::Derived { source, .. } => {
                    if ![self.derived.contains_key(source), self.joined.contains_key(source), self.filled.contains_key(source), self.maps.of.contains_key(source)].contains(&true) {
                        return Err(internal("derived names a source that is not derived"));
                    }
                    requests.push(PReq::Plain(req));
                }
                Request::Bytes { ranges, .. } => {
                    for r in ranges {
                        self.store.source(r.source).map_err(|_| internal("range names an unknown source"))?;
                    }
                    requests.push(PReq::Plain(req));
                }
                #[cfg(feature = "hunt")]
                Request::Sweep { range, .. } | Request::Judge { range, .. } | Request::Stats { range, .. } if self.config.hunt => {
                    self.store.source(range.source).map_err(|_| internal("range names an unknown source"))?;
                    if !hunt::inside(ctx.span, *range) {
                        let what = match req {
                            Request::Sweep { .. } => "sweep of a range outside the node's span",
                            Request::Judge { .. } => "judge in a range outside the node's span",
                            _ => "stats of a range outside the node's span",
                        };
                        return Err(invalid(ErrorCode::Scope, what));
                    }
                    requests.push(PReq::Plain(req));
                }
                #[cfg(feature = "hunt")]
                Request::Contents { node, .. } if self.config.hunt => {
                    if !self.allowed(ctx, *node) {
                        return Err(invalid(ErrorCode::Scope, "contents of a reference the node was not given"));
                    }
                    requests.push(PReq::Plain(req));
                }
                Request::Sweep { .. } | Request::Judge { .. } | Request::Stats { .. } | Request::Contents { .. } => {
                    return Err(invalid(ErrorCode::Unsupported, "sweep, judge, stats and contents are only for a hunt"));
                }
                Request::Skip { range, .. } | Request::Scan { range, .. } | Request::Digest { range, .. } | Request::Identify { range, .. } => {
                    self.store.source(range.source).map_err(|_| internal("range names an unknown source"))?;
                    requests.push(PReq::Plain(req));
                }
            }
        }
        // A fixed state taken from a node is that node's value after this output's operations,
        // because the child loads after the step commits (rule 5).
        let cap = self.config.max_fixed_bytes;
        let settle = |this: &Self, f: &mut FixedPlan| -> core::result::Result<(), Invalid> {
            if let FixedPlan::Node(r) = f {
                let e = match shadow.get(&PT::Existing(*r)) {
                    Some(e) => e.encoded(),
                    None => enc(&this.store.node(*r).map_err(|_| internal("stale node"))?.value),
                };
                if e.len() > cap {
                    return Err(invalid(ErrorCode::Limit, "fixed state over the size cap"));
                }
                *f = FixedPlan::Ready(Fixed { digest: sha256(&e), value: Some(e) });
            }
            Ok(())
        };
        for op in &mut ops {
            if let POp::Thunk { fixed, .. } = op {
                settle(self, fixed)?;
            }
        }
        for r in &mut requests {
            if let PReq::Child { fixed, .. } = r {
                settle(self, fixed)?;
            }
        }
        Ok(Plan { ops, requests })
    }

    // ---------- commit ----------

    fn commit(
        &mut self,
        ctx: &PlanCtx,
        out: &msg::Output,
        plan: Plan,
        delivered: &BTreeSet<u64>,
        inbox: &[Inbound],
    ) -> core::result::Result<StepResult, Invalid> {
        let node = ctx.node;
        let s = store_invalid;
        // The inbox was consumed by this step: its requests are answered.
        for id in delivered {
            let _ = self.store.request_remove(node, *id);
        }
        if let Some(run) = self.runs.get_mut(&node.id) {
            let n = inbox.len();
            run.inbox.drain(..n.min(run.inbox.len()));
        }

        let mut locals: BTreeMap<u64, NodeRef> = BTreeMap::new();
        let resolve = |locals: &BTreeMap<u64, NodeRef>, t: PT| match t {
            PT::Existing(r) => r,
            PT::Local(n) => locals[&n],
        };
        let own = ParserIdentity { id: &ctx.parser.id, version: &ctx.parser.version, fixed: ctx.parser.fixed };
        for op in &plan.ops {
            match op {
                POp::Add { local, parent, kind, span, value } => {
                    let p = resolve(&locals, *parent);
                    let r = self.store.node_add(Some(p), kind, *span, &own, value).map_err(s)?;
                    self.mark_past_end(r, *span);
                    locals.insert(*local, r);
                }
                POp::Set { node, path, value } => {
                    let r = resolve(&locals, *node);
                    self.store.set_value(r, path, value).map_err(s)?;
                }
                POp::Thunk { local, parent, parser, version, fixed, init, span, required, kind } => {
                    let p = resolve(&locals, *parent);
                    let digest = self.put_fixed(fixed)?;
                    let id = ParserIdentity { id: parser, version, fixed: digest };
                    let r = self.store.thunk_add_kind(Some(p), &id, init, *span, *required, *kind).map_err(s)?;
                    self.mark_past_end(r, Some(*span));
                    locals.insert(*local, r);
                }
                POp::Missing { local, parent, why, span, kind } => {
                    let p = resolve(&locals, *parent);
                    let r = self.store.node_add(Some(p), kind.unwrap_or("node"), Some(*span), &own, &NULL).map_err(s)?;
                    let (code, message) = why.error();
                    self.store.error_add(r, code.name(), &message).map_err(s)?;
                    self.store.set_failed(r, true).map_err(s)?;
                    self.mark_past_end(r, Some(*span));
                    locals.insert(*local, r);
                }
                POp::Overlay { kind, target, by, detail } => {
                    let k = match kind {
                        msg::OverlayKind::Supersedes => OverlayKind::Supersedes,
                        msg::OverlayKind::Masks => OverlayKind::Masks,
                        msg::OverlayKind::Patches => OverlayKind::Patches,
                    };
                    let (t, b) = (resolve(&locals, *target), resolve(&locals, *by));
                    self.store.overlay_add(k, t, b, detail, ctx.span.source, None).map_err(s)?;
                }
                POp::Error { node, error } => {
                    let r = resolve(&locals, *node);
                    self.store.error_add(r, error.code.name(), error.message).map_err(s)?;
                }
                POp::Open { local } => {
                    let r = locals[local];
                    self.store.set_loaded(r, false).map_err(s)?;
                    self.runs.entry(node.id).or_default().open.push(r);
                }
                POp::Close { node: n, length } => {
                    let r = resolve(&locals, *n);
                    let span = self.store.node(r).map_err(s)?.span;
                    self.store.set_span(r, span.map(|e| Extent { length: *length, ..e })).map_err(s)?;
                    self.store.set_loaded(r, true).map_err(s)?;
                    let past = self.past_end(self.store.node(r).map_err(s)?.span);
                    self.store.set_truncated(r, past).map_err(s)?;
                    let open = &mut self.runs.entry(node.id).or_default().open;
                    if let Some(i) = open.iter().rposition(|o| *o == r) {
                        open.remove(i);
                    }
                }
            }
        }
        if !out.live {
            self.store.set_state(node, &out.state).map_err(s)?;
        }

        let mut children = Vec::new();
        let mut early = Vec::new();
        for preq in &plan.requests {
            match preq {
                PReq::NoChild { req, why } => {
                    let Request::Child { id, .. } = req else { continue };
                    // Recorded, or the node would not be seen to have its answer. What the parser makes of the answer
                    // need not say why there is no child, so the node does.
                    self.record_request(node, req)?;
                    let (code, message) = why.error();
                    self.store.error_add(node, code.name(), &message).map_err(s)?;
                    let answer = if let NoParser::Unknown(_) = why { String::from("unknown parser") } else { message };
                    early.push((*id, OwnedReply::Error(code, answer)));
                }
                PReq::Plain(req) => {
                    self.record_request(node, req)?;
                    self.serve(node, req);
                }
                PReq::Child { req, parser, version, fixed } => {
                    let Request::Child { id, init_state, span, required, want_value, kind, .. } = req else { continue };
                    #[cfg(feature = "hunt")]
                    if self.room.full && matches!(*kind, Some(hunt::FINDING | hunt::CONTENT)) {
                        self.record_request(node, req)?;
                        early.push((*id, OwnedReply::Error(ErrorCode::Limit, String::from("the hunt has no memory left for more findings"))));
                        continue;
                    }
                    self.record_request(node, req)?;
                    let digest = self.put_fixed(fixed)?;
                    let identity = ParserIdentity { id: parser, version, fixed: digest };
                    let child = self.store.thunk_add_kind(Some(node), &identity, init_state, *span, *required, *kind).map_err(s)?;
                    self.mark_past_end(child, Some(*span));
                    self.links.insert(child.id, Link { parent: node, request: *id, want_value: *want_value });
                    children.push(child);
                }
            }
        }
        for (id, r) in early {
            self.deposit(node, id, r);
        }

        let end = match &out.status {
            Status::Again => StepEnd::Again,
            Status::Wait => StepEnd::Wait,
            Status::Done(consumed) => {
                self.store.set_span(node, Some(Extent { length: *consumed, ..ctx.span })).map_err(s)?;
                self.store.set_loaded(node, true).map_err(s)?;
                StepEnd::Done
            }
            Status::Failed(e) => {
                self.store.error_add(node, e.code.name(), e.message).map_err(s)?;
                self.store.set_failed(node, true).map_err(s)?;
                self.fail_open(node);
                self.drop_requests(node, |e| !is_child_request(e));
                let run = self.runs.entry(node.id).or_default();
                run.error = Some((e.code, String::from(e.message)));
                run.unserved.clear();
                children.clear();
                self.pending_loads.clear();
                StepEnd::Failed
            }
        };
        children.append(&mut self.pending_loads);
        Ok(StepResult { end, children })
    }

    fn put_fixed(&mut self, f: &FixedPlan) -> core::result::Result<Digest, Invalid> {
        let FixedPlan::Ready(f) = f else { return Err(internal("fixed state not settled")) };
        if let Some(e) = &f.value {
            let v = decode_value(e, &Limits::DEFAULT).map_err(|_| invalid(ErrorCode::Limit, "fixed state over the decode limits"))?;
            self.store.fixed_put(&v).map_err(store_invalid)?;
        }
        Ok(f.digest)
    }

    fn record_request(&mut self, node: NodeRef, req: &Request) -> core::result::Result<(), Invalid> {
        let mut bytes = Vec::new();
        req.encode(&mut bytes);
        let v = decode_value(&bytes, &Limits::DEFAULT).map_err(|_| internal("request over the decode limits"))?;
        self.store.request_add(node, &v).map(|_| ()).map_err(store_invalid)
    }

    // ---------- host primitives ----------

    /// How many bytes of `range` exist now: the part below the source's end, or, for an unknown
    /// end, whatever the source can read.
    fn available(&mut self, range: Extent) -> u64 {
        if self.derived.contains_key(&range.source) {
            return self.derived_available(range);
        }
        if self.joined.contains_key(&range.source) {
            let mut have = 0;
            self.each_piece(range, |driver, piece| {
                let n = driver.available(piece);
                have += n;
                n == piece.length
            });
            return have;
        }
        if self.maps.of.contains_key(&range.source) {
            return self.map_there(range);
        }
        self.look(range);
        match self.store.source(range.source).map(|s| s.end) {
            Ok(EndState::Final(n) | EndState::Pending(n)) => n.saturating_sub(range.offset).min(range.length),
            Ok(EndState::Unknown) => self.read_range(range).len() as u64,
            Err(_) => 0,
        }
    }

    /// The same, for one who does not read the range next: what is decoded on the way is not kept.
    fn reach(&mut self, range: Extent) -> u64 {
        if self.derived.contains_key(&range.source) {
            return self.derived_reach(range);
        }
        self.available(range)
    }

    /// Up to where a loop that reads parts of `range` may go: it sees itself where the output of a codec ends, and looking for that before
    /// would keep all of it.
    fn until(&mut self, range: Extent) -> u64 {
        let seen = self.derived.contains_key(&range.source) || self.maps.of.contains_key(&range.source);
        let length = if seen { range.length } else { self.available(range) };
        range.offset.saturating_add(length)
    }

    /// Answer a request the host can answer itself. Requests it cannot answer yet (bytes beyond a
    /// pending end) stay outstanding. One that needs bytes which are still to come stops the parse: what was found
    /// without them is thrown away, and it and the requests after it are answered by [`Driver::go_on`].
    fn serve(&mut self, node: NodeRef, req: &Request) {
        let run = self.runs.entry(node.id).or_default();
        if run.unserved.is_empty() {
            let have = run.inbox.len();
            self.short = false;
            self.answer(node, req);
            if !self.short {
                return;
            }
            self.runs.entry(node.id).or_default().inbox.truncate(have);
        }
        self.runs.entry(node.id).or_default().unserved.push(req.id());
    }

    fn answer(&mut self, node: NodeRef, req: &Request) {
        match req {
            Request::NodeValue { id, node: target } => self.answer_node_value(node, *id, *target),
            Request::Bytes { id, ranges } => {
                self.serve_bytes(node, *id, ranges);
            }
            Request::Skip { id, range } => {
                let n = self.reach(*range);
                self.deposit(node, *id, OwnedReply::Skipped(n));
            }
            Request::Scan { id, pattern, range } => {
                let found = self.scan(pattern, *range);
                self.deposit(node, *id, OwnedReply::Scan(found));
            }
            Request::Digest { id, algorithm, range } => {
                #[cfg(feature = "hunt")]
                let digest = if self.config.hunt { self.digest_once(*algorithm, *range) } else { self.digest(*algorithm, *range) };
                #[cfg(not(feature = "hunt"))]
                let digest = self.digest(*algorithm, *range);
                let reply = match digest {
                    Some(d) => OwnedReply::Digest(d),
                    None => OwnedReply::Error(ErrorCode::Truncated, String::from("range extends past the end of the source")),
                };
                self.deposit(node, *id, reply);
            }
            Request::Derive { id, codec, params, inputs } => {
                let reply = if inputs.iter().any(|i| self.derived_depth(i.source) >= self.config.derived_depth) {
                    OwnedReply::Error(ErrorCode::Limit, String::from("derived sources nest too deep"))
                } else {
                    match self.derive_create(codec, params, inputs) {
                        Ok(source) => OwnedReply::Source(source),
                        Err(m) => OwnedReply::Error(ErrorCode::Unsupported, m),
                    }
                };
                self.deposit(node, *id, reply);
            }
            Request::ChildAt { id, ordinal } => {
                let reply = match self.store.lookup(node, &[*ordinal]) {
                    Ok(Some(r)) if r != node => OwnedReply::Value(enc(&Value::NodeRef { id: r.id, generation: r.generation })),
                    _ => OwnedReply::Error(ErrorCode::Scope, String::from("the node has no child with that ordinal")),
                };
                self.deposit(node, *id, reply);
            }
            Request::Derived { id, source } => {
                let reply = match self.derived_finish(*source) {
                    Some(e) => OwnedReply::Derived { length: e.length, consumed: e.consumed, error: e.error },
                    None => OwnedReply::Error(ErrorCode::Internal, String::from("the derived source did not finish")),
                };
                self.deposit(node, *id, reply);
            }
            Request::Deref { id, node: root, path, op, load } => {
                let req = DerefOwned::new(*id, *root, path, *op, *load);
                if let Some(r) = self.run_deref(node, &req) {
                    self.deposit(node, *id, r);
                }
            }
            Request::Identify { id, name, range } => {
                let found = self.identify(name, *range);
                let list = found.iter().map(|(plugin, profile)| Value::List(alloc::vec![Value::Text(plugin), profile.as_deref().map_or(Value::Null, Value::Text)]));
                let reply = OwnedReply::Value(enc(&Value::List(list.collect())));
                self.deposit(node, *id, reply);
            }
            #[cfg(feature = "hunt")]
            Request::Sweep { id, range, tags, align, max } => {
                let reply = self.sweep(node, *range, tags.as_deref(), *align, *max);
                self.deposit(node, *id, reply);
            }
            #[cfg(feature = "hunt")]
            Request::Judge { id, range, hits } => {
                let reply = self.judge(*range, hits);
                self.deposit(node, *id, reply);
            }
            #[cfg(feature = "hunt")]
            Request::Contents { id, node: of, after, max } => {
                let reply = self.contents(node, *of, *after, *max);
                self.deposit(node, *id, reply);
            }
            #[cfg(feature = "hunt")]
            Request::Stats { id, range, block } => {
                let reply = self.stats(*range, *block);
                self.deposit(node, *id, reply);
            }
            // The plan refused them.
            #[cfg(not(feature = "hunt"))]
            Request::Sweep { .. } | Request::Judge { .. } | Request::Stats { .. } | Request::Contents { .. } => {}
            Request::Child { .. } => {}
        }
    }

    fn hunts(&self) -> bool {
        #[cfg(feature = "hunt")]
        return self.config.hunt;
        #[cfg(not(feature = "hunt"))]
        false
    }

    /// Is this byte one that its codec could not produce? It never comes.
    fn in_hole(&self, source: u64, at: u64) -> bool {
        self.store.source(source).is_ok_and(|s| s.holes.iter().any(|h| h.offset <= at && at - h.offset < h.length))
    }

    /// Deliver one window per range, tagged with the request id (rules 21 and 22). A range cut by
    /// a final end or a hole gives a short window; ranges beyond a pending or unknown end are not answered
    /// until the source grows; a range wholly beyond a final end can never be answered, so the
    /// node is marked truncated and keeps its request. All ranges are served or none.
    fn serve_bytes(&mut self, node: NodeRef, id: u64, ranges: &[Extent]) -> bool {
        let mut plan = Vec::new();
        for r in ranges {
            // Decoding up to the range can be what finds the end of a derived source, so the end is looked at after it.
            let have = self.available(*r);
            let end = self.store.source(r.source).map(|s| s.end).unwrap_or(EndState::Unknown);
            match end {
                // A hunt that may decode no more ends a source that said it is longer. Its findings get nothing and end with that, or all of the hunt would wait for them.
                EndState::Final(n) if r.offset >= n && r.length > 0 && !self.hunts() => {
                    self.mark_truncated(node, true);
                    return false;
                }
                EndState::Final(_) => {}
                _ if have < r.length && !self.in_hole(r.source, r.offset.saturating_add(have)) => return false,
                _ => {}
            }
            plan.push((*r, have));
        }
        self.mark_truncated(node, false);
        // Windows over the byte budget would make the step invalid: cut them short instead.
        self.sources.prefetch(&plan.iter().map(|(r, have)| Extent { length: *have, ..*r }).collect::<Vec<_>>());
        let mut room = self.config.budget.bytes.saturating_sub(
            self.runs
                .get(&node.id)
                .map(|r| r.inbox.iter().map(|i| if let Inbound::Window { data, .. } = i { data.len() as u64 } else { 0 }).sum::<u64>())
                .unwrap_or(0),
        );
        for (r, have) in plan {
            let take = have.min(room);
            let data = if take == 0 { Vec::new() } else { self.read_range(Extent { length: take, ..r }) };
            room = room.saturating_sub(data.len() as u64);
            self.runs.entry(node.id).or_default().inbox.push(Inbound::Window { id, range: r, data });
        }
        true
    }

    /// The absolute offset of the first match of `pattern` in the available part of `range`.
    fn scan(&mut self, pattern: &[u8], range: Extent) -> Option<u64> {
        if pattern.is_empty() {
            return Some(range.offset);
        }
        const CHUNK: u64 = 1 << 16;
        let end = self.until(range);
        let overlap = pattern.len() as u64 - 1;
        let mut pos = range.offset;
        while pos + pattern.len() as u64 <= end {
            pos = self.map_over(range.source, pos, end, pattern);
            let want = (CHUNK + overlap).min(end - pos);
            let data = self.read_range(Extent { offset: pos, length: want, ..range });
            if data.len() < pattern.len() {
                break;
            }
            let first = pattern[0];
            let hit = (0..=data.len() - pattern.len()).find(|&i| data[i] == first && data[i..i + pattern.len()] == *pattern);
            if let Some(i) = hit {
                return Some(pos + i as u64);
            }
            let advance = data.len() as u64 - overlap;
            if advance == 0 || (data.len() as u64) < want {
                break;
            }
            pos += advance;
        }
        None
    }

    /// crc32 and crc32c as 4 bytes big-endian, sha256 as 32; `None` if the range is not all there.
    fn digest(&mut self, algorithm: msg::Algorithm, range: Extent) -> Option<Vec<u8>> {
        if algorithm == msg::Algorithm::Crc32 {
            if let Some(crc) = self.derived_crc(range) {
                return Some(crc.to_be_bytes().to_vec());
            }
        }
        if self.until(range) < range.offset.saturating_add(range.length) {
            return None;
        }
        const CHUNK: u64 = 1 << 16;
        let mut crc = pparse_digest::Crc32::new();
        let mut crcc = pparse_digest::Crc32c::new();
        let mut sha = pparse_digest::Sha256::new();
        let mut done = 0;
        while done < range.length {
            let n = CHUNK.min(range.length - done);
            let data = self.read_range(Extent { offset: range.offset + done, length: n, ..range });
            if data.len() as u64 != n {
                return None;
            }
            match algorithm {
                msg::Algorithm::Crc32 => crc.update(&data),
                msg::Algorithm::Crc32c => crcc.update(&data),
                msg::Algorithm::Sha256 => sha.update(&data),
            }
            done += n;
        }
        Some(match algorithm {
            msg::Algorithm::Crc32 => crc.value().to_be_bytes().to_vec(),
            msg::Algorithm::Crc32c => crcc.value().to_be_bytes().to_vec(),
            msg::Algorithm::Sha256 => sha.finalize().to_vec(),
        })
    }

    /// A source's end state changed (it grew or became final): answer the bytes requests that
    /// were waiting for it. Call [`Driver::resume`] to run the nodes that can now go on.
    pub fn source_changed(&mut self, source: u64) {
        let waiting: Vec<u64> = self.runs.iter().filter(|(_, r)| r.state == RunState::Waiting).map(|(id, _)| *id).collect();
        for id in waiting {
            let Ok(node) = self.store.node_ref(id) else { continue };
            let rows: Vec<Vec<u8>> = match self.store.requests(node) {
                Ok(rows) => rows.iter().map(|(_, e)| e.to_vec()).collect(),
                Err(_) => continue,
            };
            for row in rows {
                let Value::List(items) = dec(&row) else { continue };
                let (Some(Value::Text("bytes")), Some(Value::Int(rid)), Some(Value::List(rs))) = (items.first(), items.get(1), items.get(2)) else {
                    continue;
                };
                let ranges: Vec<Extent> = rs
                    .iter()
                    .filter_map(|r| match r {
                        Value::List(v) => match (v.first(), v.get(1), v.get(2)) {
                            (Some(Value::Int(s)), Some(Value::Int(o)), Some(Value::Int(l))) => {
                                Some(Extent { source: *s as u64, offset: *o as u64, length: *l as u64 })
                            }
                            _ => None,
                        },
                        _ => None,
                    })
                    .collect();
                let already = self.runs.get(&id).is_some_and(|r| r.inbox.iter().any(|i| i.id() == *rid as u64));
                if !already && ranges.iter().any(|r| r.source == source) && self.serve_bytes(node, *rid as u64, &ranges) && self.deliverable(node) {
                    self.ready.push_back(node);
                }
            }
        }
    }

    fn answer_node_value(&mut self, asker: NodeRef, request: u64, target: NodeRef) {
        // A node cannot wait for itself, or for an ancestor that is waiting for it: those answer
        // now with the value committed so far.
        if self.in_subtree(asker, target) {
            let v = self.store.node(target).map(|v| enc(&v.value)).unwrap_or_default();
            self.deposit(asker, request, OwnedReply::Value(v));
            return;
        }
        match self.state_of(target) {
            RunState::Done => {
                let v = self.store.node(target).map(|v| enc(&v.value)).unwrap_or_default();
                self.deposit(asker, request, OwnedReply::Value(v));
            }
            RunState::Failed => {
                self.deposit(asker, request, OwnedReply::Error(ErrorCode::Internal, String::from("node failed")));
            }
            _ => self.value_waiters.entry(target.id).or_default().push((asker, request)),
        }
    }
}

fn reply(id: u64, reply: OwnedReply) -> Inbound {
    Inbound::Reply { id, reply }
}

struct PlanCtx<'a> {
    node: NodeRef,
    span: Extent,
    parser: &'a Parser,
    given: &'a BTreeSet<NodeRef>,
    outstanding: &'a BTreeSet<u64>,
}

struct InputParts<'a> {
    node: NodeRef,
    span: Extent,
    digest: Digest,
    fixed_enc: &'a [u8],
    state_enc: &'a [u8],
    live: bool,
    save: bool,
    inbox: &'a [Inbound],
    ends: Vec<msg::SourceEnd>,
    budget: msg::Budget,
    inputs: Vec<Extent>,
}

impl InputParts<'_> {
    /// The encoded `Input`; `full` carries the fixed state, otherwise only its digest.
    fn encode(&self, full: bool) -> Vec<u8> {
        let mut windows = Vec::new();
        let mut replies = Vec::new();
        for i in self.inbox {
            match i {
                Inbound::Window { id, range, data } => windows.push(msg::Window { request: *id, range: *range, data }),
                Inbound::Reply { id, reply } => {
                    let result = reply.result();
                    replies.push(msg::Reply { id: *id, result });
                }
            }
        }
        let fixed = if full {
            msg::Fixed::Full { digest: &self.digest, value: dec(self.fixed_enc) }
        } else {
            msg::Fixed::Digest(&self.digest)
        };
        let input = msg::Input {
            node: self.node,
            span: self.span,
            fixed,
            state: dec(self.state_enc),
            live: self.live,
            save: self.save,
            windows,
            replies,
            ends: self.ends.clone(),
            budget: self.budget,
            inputs: self.inputs.clone(),
        };
        let mut out = Vec::new();
        input.encode(&mut out);
        out
    }
}
