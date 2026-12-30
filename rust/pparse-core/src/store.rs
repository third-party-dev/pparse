//! The graph store: struct-of-arrays tables, generations, laziness and overlays (plan section 6).
//!
//! The store is a mutable fact base with no query language, only tree walks and lookups.
//! Who may change what (plan 6.2) is the driver's business; this module only guarantees
//! structure: references carry a generation and a replaced or removed row is detected, never
//! silently replaced by a newer one.

use crate::values::{ValueId, Values};
use crate::{Error, Result};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use pparse_cbor::{Limits, Value, decode_value, encode_value};
use pparse_digest::{Uuid, sha256};

/// A node state whose encoding is longer than this is kept outside the interning arena.
const BIG_STATE: usize = 1024;

/// SHA-256 of the canonical encoding of a fixed-state Value.
pub type Digest = [u8; 32];

/// The digest of the empty fixed state `null`: SHA-256 of `f6`.
pub fn null_digest() -> Digest {
    // Each node that is added is compared with it.
    [
        0xb0, 0xb2, 0x98, 0x8b, 0x6b, 0xbe, 0x72, 0x4b, 0xac, 0xda, 0x5e, 0x9e, 0x52, 0x47, 0x36, 0xde,
        0x0b, 0xc7, 0xda, 0xe4, 0x1c, 0x46, 0xb4, 0x21, 0x3c, 0x50, 0xe1, 0xd3, 0x5d, 0x4e, 0x5f, 0x13,
    ]
}

#[test]
fn the_null_digest_is_that_of_null() {
    assert_eq!(null_digest(), sha256(&[0xf6]));
}

/// The digest of a fixed-state Value (spec/step-contract.md).
pub fn fixed_digest(v: &Value) -> Digest {
    let mut enc = Vec::new();
    encode_value(&mut enc, v);
    sha256(&enc)
}

pub use pparse_msg::{Extent, NodeRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    File,
    Http,
    Derived,
    Spliced,
    Slice,
}

impl SourceKind {
    pub const fn name(self) -> &'static str {
        match self {
            SourceKind::File => "file",
            SourceKind::Http => "http",
            SourceKind::Derived => "derived",
            SourceKind::Spliced => "spliced",
            SourceKind::Slice => "slice",
        }
    }
    pub(crate) fn from_name(s: &str) -> Option<Self> {
        [Self::File, Self::Http, Self::Derived, Self::Spliced, Self::Slice].into_iter().find(|k| k.name() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndState {
    Unknown,
    Pending(u64),
    Final(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Crc32,
    Crc32c,
    Sha256,
}

impl Algorithm {
    pub const fn name(self) -> &'static str {
        match self {
            Algorithm::Crc32 => "crc32",
            Algorithm::Crc32c => "crc32c",
            Algorithm::Sha256 => "sha256",
        }
    }
    pub(crate) fn from_name(s: &str) -> Option<Self> {
        [Self::Crc32, Self::Crc32c, Self::Sha256].into_iter().find(|k| k.name() == s)
    }
}

/// Sampled-hash verification of a source (plan 5.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verification {
    pub size: u64,
    pub algorithm: Algorithm,
    /// `(offset, length, digest)` samples.
    pub samples: Vec<(u64, u64, Vec<u8>)>,
}

/// How a derived, spliced or slice source is made.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Derivation {
    pub codec: String,
    pub params: ValueId,
    pub inputs: Vec<Extent>,
}

/// An error as stored: the code is one of the step error codes, kept as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredError {
    pub code: String,
    pub message: String,
}

/// An output range a codec could not produce. It is not zero bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hole {
    pub offset: u64,
    pub length: u64,
    pub error: StoredError,
}

/// Codec state at an output boundary, enough to resume decoding there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub input_offset: u64,
    pub output_offset: u64,
    pub state: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SourceRow {
    pub id: u64,
    pub generation: u64,
    pub unipath: String,
    pub kind: SourceKind,
    pub end: EndState,
    pub verification: Option<Verification>,
    pub derivation: Option<Derivation>,
    pub holes: Vec<Hole>,
    pub checkpoints: Vec<Checkpoint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayKind {
    Supersedes,
    Masks,
    Patches,
}

impl OverlayKind {
    pub const fn name(self) -> &'static str {
        match self {
            OverlayKind::Supersedes => "supersedes",
            OverlayKind::Masks => "masks",
            OverlayKind::Patches => "patches",
        }
    }
    pub(crate) fn from_name(s: &str) -> Option<Self> {
        [Self::Supersedes, Self::Masks, Self::Patches].into_iter().find(|k| k.name() == s)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OverlayRow {
    pub kind: OverlayKind,
    pub target: NodeRef,
    pub by: NodeRef,
    pub detail: ValueId,
    pub source: u64,
    /// Position of the source in an explicit chain; `None` when it is not in one.
    pub source_order: Option<u64>,
    /// Order within the source; assigned by the store.
    pub emission_order: u64,
}

/// Parser identity as plans and rows use it: plugin id, version and fixed-state digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParserIdentity<'a> {
    pub id: &'a str,
    pub version: &'a str,
    pub fixed: Digest,
}

/// A read-only view of a node row.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeView<'a> {
    pub node: NodeRef,
    pub parent: Option<NodeRef>,
    pub ordinal: u64,
    pub kind: &'a str,
    pub span: Option<Extent>,
    pub parser: ParserIdentity<'a>,
    pub state: Value<'a>,
    pub value: Value<'a>,
    pub loaded: bool,
    pub truncated: bool,
    pub failed: bool,
    pub required: bool,
}

/// A read-only view of a thunk row.
#[derive(Clone, Debug, PartialEq)]
pub struct ThunkView<'a> {
    pub node: NodeRef,
    pub parser: ParserIdentity<'a>,
    pub init_state: Value<'a>,
    pub span: Extent,
    pub required: bool,
}

const LOADED: u8 = 1;
const TRUNCATED: u8 = 2;
const FAILED: u8 = 4;
const REQUIRED: u8 = 8;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Thunk {
    pub parser: u32,
    pub init: ValueId,
    pub span: Extent,
    pub required: bool,
}

/// The kind a node gets when a request or thunk creates it, until its steps refine it.
pub const DEFAULT_KIND: &str = "node";

#[derive(Clone, Debug, Default)]
struct Strings {
    list: Vec<Rc<str>>,
    index: BTreeMap<Rc<str>, u32>,
}

impl Strings {
    fn intern(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.index.get(s) {
            return i;
        }
        let rc: Rc<str> = Rc::from(s);
        let i = self.list.len() as u32;
        self.list.push(rc.clone());
        self.index.insert(rc, i);
        i
    }
    fn get(&self, i: u32) -> &str {
        &self.list[i as usize]
    }
}

/// The store. Rows are columns: node `id` lives at index `id - 1` of every `n_*` column, or where `ids` has it.
/// `Clone` takes a snapshot.
#[derive(Clone, Debug)]
pub struct Store {
    pub(crate) values: Values,
    strings: Strings,
    parsers: Vec<(u32, u32, Digest)>,
    parser_index: BTreeMap<(u32, u32, Digest), u32>,

    /// Ids of the nodes that were added without a parent.
    roots: Vec<u64>,
    /// How many nodes were ever added: the greatest id.
    added: u64,
    /// The id of each row, ascending, once [`Store::compact`] has taken rows out. Until then node `id` is row `id - 1`.
    ids: Option<Vec<u64>>,
    /// How many of them can have gaps between them.
    sparse: usize,
    n_alive: Vec<bool>,
    n_generation: Vec<u64>,
    n_parent: Vec<u64>,
    n_ordinal: Vec<u64>,
    n_kind: Vec<u32>,
    n_span: Vec<Option<Extent>>,
    n_parser: Vec<u32>,
    n_state: Vec<ValueId>,
    /// States too large to intern (a growing state is replaced every step): by node index, owned
    /// canonical encodings, so a replaced state is freed (the arena keeps every value for good).
    big_state: BTreeMap<usize, Vec<u8>>,
    n_value: Vec<ValueId>,
    n_flags: Vec<u8>,
    n_next_ordinal: Vec<u64>,
    n_children: Vec<Vec<u64>>,
    /// Counts changes that can alter a finished container's resolved view: nodes removed or
    /// replaced, overlays added.
    reshaped: u64,
    parse_id: Option<Uuid>,

    pub(crate) thunks: BTreeMap<u64, Thunk>,
    pub(crate) fixed: BTreeMap<Digest, ValueId>,
    pub(crate) sources: BTreeMap<u64, SourceRow>,
    pub(crate) overlays: BTreeMap<(u64, u64), OverlayRow>,
    pub(crate) errors: BTreeMap<(u64, u64), StoredError>,
    pub(crate) requests: BTreeMap<(u64, u64), Vec<u8>>,
    /// What a parse that has stopped needs to go on, encoded (driver/stopped.rs).
    pub stopped: Option<Vec<u8>>,
}

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}

/// Iterator over the live children of a node, in ordinal order.
pub struct Children<'a> {
    store: &'a Store,
    ids: core::slice::Iter<'a, u64>,
}

impl Iterator for Children<'_> {
    type Item = NodeRef;
    fn next(&mut self) -> Option<NodeRef> {
        let &id = self.ids.next()?;
        Some(NodeRef { id, generation: self.store.n_generation[self.store.at(id)] })
    }
}

impl Store {
    pub fn new() -> Self {
        Store {
            values: Values::new(),
            strings: Strings::default(),
            parsers: Vec::new(),
            parser_index: BTreeMap::new(),
            roots: Vec::new(),
            added: 0,
            ids: None,
            sparse: 0,
            n_alive: Vec::new(),
            n_generation: Vec::new(),
            n_parent: Vec::new(),
            n_ordinal: Vec::new(),
            n_kind: Vec::new(),
            n_span: Vec::new(),
            n_parser: Vec::new(),
            n_state: Vec::new(),
            big_state: BTreeMap::new(),
            n_value: Vec::new(),
            n_flags: Vec::new(),
            n_next_ordinal: Vec::new(),
            n_children: Vec::new(),
            reshaped: 0,
            parse_id: None,
            thunks: BTreeMap::new(),
            fixed: BTreeMap::new(),
            sources: BTreeMap::new(),
            overlays: BTreeMap::new(),
            errors: BTreeMap::new(),
            requests: BTreeMap::new(),
            stopped: None,
        }
    }

    /// A copy of the whole store that later changes to `self` do not affect.
    pub fn snapshot(&self) -> Store {
        self.clone()
    }

    /// The UUID of this parse, from which every node has its own (spec/identity.md). The host mints it (version 4); `None` until then.
    pub fn parse_id(&self) -> Option<Uuid> {
        self.parse_id
    }

    pub fn set_parse_id(&mut self, id: Option<Uuid>) {
        self.parse_id = id;
    }

    /// The UUID of a node of this parse, if the parse has one. It says nothing about the node's parent or its place.
    pub fn node_id(&self, r: NodeRef) -> Result<Option<Uuid>> {
        self.index(r)?;
        Ok(self.parse_id.map(|p| crate::identity::node_id(p, r)))
    }

    /// The values arena (read access, for decoding stored `ValueId`s such as overlay details).
    pub fn values(&self) -> &Values {
        &self.values
    }

    /// Intern a Value into the arena.
    pub fn intern(&mut self, v: &Value) -> Result<ValueId> {
        self.values.intern(v)
    }

    // ---------- sources ----------

    /// Add a source and return its id (ids start at 1 and are never reused).
    pub fn source_add(&mut self, unipath: &str, kind: SourceKind, end: EndState) -> u64 {
        let id = self.sources.keys().next_back().map_or(1, |k| k + 1);
        self.sources.insert(
            id,
            SourceRow {
                id,
                generation: 0,
                unipath: unipath.into(),
                kind,
                end,
                verification: None,
                derivation: None,
                holes: Vec::new(),
                checkpoints: Vec::new(),
            },
        );
        id
    }

    pub fn source(&self, id: u64) -> Result<&SourceRow> {
        self.sources.get(&id).ok_or(Error::NoSuchSource)
    }

    fn source_mut(&mut self, id: u64) -> Result<&mut SourceRow> {
        self.sources.get_mut(&id).ok_or(Error::NoSuchSource)
    }

    /// A value of the arena.
    pub(crate) fn arena_value(&self, id: ValueId) -> Value<'_> {
        self.values.get(id)
    }

    pub fn sources(&self) -> impl Iterator<Item = &SourceRow> {
        self.sources.values()
    }

    /// Record a new end state (growth, or a final length).
    pub fn source_set_end(&mut self, id: u64, end: EndState) -> Result<()> {
        self.source_mut(id)?.end = end;
        Ok(())
    }

    pub fn source_set_verification(&mut self, id: u64, v: Option<Verification>) -> Result<()> {
        self.source_mut(id)?.verification = v;
        Ok(())
    }

    pub fn source_set_derivation(&mut self, id: u64, d: Option<Derivation>) -> Result<()> {
        self.source_mut(id)?.derivation = d;
        Ok(())
    }

    pub fn source_add_hole(&mut self, id: u64, h: Hole) -> Result<()> {
        self.source_mut(id)?.holes.push(h);
        Ok(())
    }

    pub fn source_add_checkpoint(&mut self, id: u64, c: Checkpoint) -> Result<()> {
        self.source_mut(id)?.checkpoints.push(c);
        Ok(())
    }

    // ---------- fixed state ----------

    /// Store a fixed state once, by digest, and return the digest. `null` is the default and is
    /// not stored (its digest is [`null_digest`]).
    pub fn fixed_put(&mut self, v: &Value) -> Result<Digest> {
        let d = fixed_digest(v);
        if d != null_digest() && !self.fixed.contains_key(&d) {
            let id = self.values.intern(v)?;
            self.fixed.insert(d, id);
        }
        Ok(d)
    }

    /// A stored fixed state; `null` for [`null_digest`].
    pub fn fixed_get(&self, d: &Digest) -> Option<Value<'_>> {
        if *d == null_digest() {
            return Some(Value::Null);
        }
        self.fixed.get(d).map(|&id| self.values.get(id))
    }

    /// Stored fixed states as `(digest, value)`, by digest.
    pub fn fixed_states(&self) -> impl Iterator<Item = (&Digest, Value<'_>)> {
        self.fixed.iter().map(|(d, &id)| (d, self.values.get(id)))
    }

    // ---------- parsers ----------

    fn parser_intern(&mut self, p: &ParserIdentity) -> Result<u32> {
        if p.fixed != null_digest() && !self.fixed.contains_key(&p.fixed) {
            return Err(Error::NoSuchFixed);
        }
        let key = (self.strings.intern(p.id), self.strings.intern(p.version), p.fixed);
        if let Some(&i) = self.parser_index.get(&key) {
            return Ok(i);
        }
        let i = self.parsers.len() as u32;
        self.parsers.push(key);
        self.parser_index.insert(key, i);
        Ok(i)
    }

    fn parser_identity(&self, i: u32) -> ParserIdentity<'_> {
        let (id, version, fixed) = self.parsers[i as usize];
        ParserIdentity { id: self.strings.get(id), version: self.strings.get(version), fixed }
    }

    // ---------- nodes ----------

    /// The row of a node id, if it has one.
    fn row_of(&self, id: u64) -> Result<usize> {
        if id == 0 || id > self.added {
            return Err(Error::NoSuchNode);
        }
        match &self.ids {
            None => Ok(id as usize - 1),
            // Those added since rows were taken out are without gaps, and are asked for the most.
            Some(ids) => match (self.added - id) as usize {
                n if n < ids.len() - self.sparse => Ok(ids.len() - 1 - n),
                _ => ids[..self.sparse].binary_search(&id).map_err(|_| Error::Stale),
            },
        }
    }

    /// The row of a node that a live row names (its parent, a child): it is there.
    fn at(&self, id: u64) -> usize {
        self.row_of(id).unwrap_or(usize::MAX)
    }

    fn id_of(&self, row: usize) -> u64 {
        self.ids.as_ref().map_or(row as u64 + 1, |ids| ids[row])
    }

    fn index(&self, r: NodeRef) -> Result<usize> {
        let i = self.row_of(r.id)?;
        if self.n_alive[i] && self.n_generation[i] == r.generation { Ok(i) } else { Err(Error::Stale) }
    }

    /// The current reference to a live node id.
    pub fn node_ref(&self, id: u64) -> Result<NodeRef> {
        let i = self.row_of(id)?;
        if self.n_alive[i] { Ok(NodeRef { id, generation: self.n_generation[i] }) } else { Err(Error::Stale) }
    }

    /// Whether `r` names the live row it was made for.
    pub fn is_current(&self, r: NodeRef) -> bool {
        self.index(r).is_ok()
    }

    /// What the store holds, in bytes, as an estimate: the value arena and a fixed cost for each row. Neither shrinks when a subtree is
    /// unloaded (rows stay, marked dead, and values stay interned) until [`Store::compact`].
    pub fn footprint(&self) -> u64 {
        const ROW: u64 = 128;
        let children: u64 = self.n_children.iter().map(|c| c.len() as u64 * 8).sum();
        self.values.footprint() + self.n_alive.len() as u64 * ROW + children
    }

    /// The same without the lists of children, which takes no walk over the rows.
    pub fn held_by_rows(&self) -> u64 {
        self.values.footprint() + self.n_alive.len() as u64 * 128
    }

    /// Give back what removed nodes and replaced values and states held: the rows of removed nodes are taken out, and the arena is built
    /// again from the values that something still names. Nothing that can be read changes: a [`NodeRef`] names the same node as before, one
    /// to a removed node is still stale, ids are not used again, and the dump is the same. A [`ValueId`] of before means nothing after.
    ///
    /// It costs a walk over all that is kept, and memory for a second copy of it, so call it after a large subtree was unloaded, not after
    /// each. From then on finding a row takes a binary search.
    pub fn compact(&mut self) {
        let keep: Vec<usize> = (0..self.n_alive.len()).filter(|&i| self.n_alive[i]).collect();
        if keep.len() != self.n_alive.len() {
            fn kept<T: Clone>(column: &mut Vec<T>, keep: &[usize]) {
                *column = keep.iter().map(|&i| column[i].clone()).collect();
            }
            let ids: Vec<u64> = keep.iter().map(|&i| self.id_of(i)).collect();
            let children = keep.iter().map(|&i| core::mem::take(&mut self.n_children[i])).collect();
            self.n_children = children;
            let mut big = core::mem::take(&mut self.big_state);
            self.big_state = keep.iter().enumerate().filter_map(|(new, old)| Some((new, big.remove(old)?))).collect();
            self.roots.retain(|id| ids.binary_search(id).is_ok());
            self.sparse = ids.len();
            self.ids = Some(ids);
            kept(&mut self.n_alive, &keep);
            kept(&mut self.n_generation, &keep);
            kept(&mut self.n_parent, &keep);
            kept(&mut self.n_ordinal, &keep);
            kept(&mut self.n_kind, &keep);
            kept(&mut self.n_span, &keep);
            kept(&mut self.n_parser, &keep);
            kept(&mut self.n_state, &keep);
            kept(&mut self.n_value, &keep);
            kept(&mut self.n_flags, &keep);
            kept(&mut self.n_next_ordinal, &keep);
        }
        let mut values = self.values.moving();
        for id in self.n_state.iter_mut().chain(&mut self.n_value) {
            *id = values.keep(*id);
        }
        for t in self.thunks.values_mut() {
            t.init = values.keep(t.init);
        }
        for id in self.fixed.values_mut() {
            *id = values.keep(*id);
        }
        for d in self.sources.values_mut().filter_map(|s| s.derivation.as_mut()) {
            d.params = values.keep(d.params);
        }
        for o in self.overlays.values_mut() {
            o.detail = values.keep(o.detail);
        }
        self.values = values.done();
    }

    /// Number of live nodes.
    pub fn node_count(&self) -> usize {
        self.n_alive.iter().filter(|&&a| a).count()
    }

    fn push_node(
        &mut self,
        parent: Option<NodeRef>,
        kind: &str,
        span: Option<Extent>,
        parser: u32,
        value: ValueId,
        flags: u8,
    ) -> Result<NodeRef> {
        let pidx = parent.map(|p| self.index(p)).transpose()?;
        self.added += 1;
        let id = self.added;
        if let Some(ids) = &mut self.ids {
            ids.push(id);
        }
        let kind = self.strings.intern(kind);
        let ordinal = match pidx {
            Some(p) => {
                let o = self.n_next_ordinal[p];
                self.n_next_ordinal[p] += 1;
                self.n_children[p].push(id);
                o
            }
            None => 0,
        };
        if parent.is_none() {
            self.roots.push(id);
        }
        self.n_alive.push(true);
        self.n_generation.push(0);
        self.n_parent.push(parent.map_or(0, |p| p.id));
        self.n_ordinal.push(ordinal);
        self.n_kind.push(kind);
        self.n_span.push(span);
        self.n_parser.push(parser);
        self.n_state.push(Values::NULL);
        self.n_value.push(value);
        self.n_flags.push(flags);
        self.n_next_ordinal.push(0);
        self.n_children.push(Vec::new());
        Ok(NodeRef { id, generation: 0 })
    }

    /// Add a finished node (what an `add` op creates): loaded, with a value and no thunk.
    pub fn node_add(
        &mut self,
        parent: Option<NodeRef>,
        kind: &str,
        span: Option<Extent>,
        parser: &ParserIdentity,
        value: &Value,
    ) -> Result<NodeRef> {
        let p = self.parser_intern(parser)?;
        let v = self.values.intern(value)?;
        self.push_node(parent, kind, span, p, v, LOADED)
    }

    /// Add an unloaded node with its thunk (what a `thunk` op or a deferred `child` request creates).
    pub fn thunk_add(
        &mut self,
        parent: Option<NodeRef>,
        parser: &ParserIdentity,
        init_state: &Value,
        span: Extent,
        required: bool,
    ) -> Result<NodeRef> {
        self.thunk_add_kind(parent, parser, init_state, span, required, None)
    }

    /// [`Store::thunk_add`] with the node kind the request or op named (`None` is "node").
    pub fn thunk_add_kind(
        &mut self,
        parent: Option<NodeRef>,
        parser: &ParserIdentity,
        init_state: &Value,
        span: Extent,
        required: bool,
        kind: Option<&str>,
    ) -> Result<NodeRef> {
        let p = self.parser_intern(parser)?;
        let init = self.values.intern(init_state)?;
        let flags = if required { REQUIRED } else { 0 };
        let r = self.push_node(parent, kind.unwrap_or(DEFAULT_KIND), Some(span), p, Values::NULL, flags)?;
        let i = self.at(r.id);
        self.put_state(i, init);
        self.thunks.insert(r.id, Thunk { parser: p, init, span, required });
        Ok(r)
    }

    /// The kind of a node, without decoding the rest of its row.
    pub fn kind_of(&self, r: NodeRef) -> Result<&str> {
        let i = self.index(r)?;
        Ok(self.strings.get(self.n_kind[i]))
    }

    /// The value of a node, without decoding the rest of its row.
    pub fn value_of(&self, r: NodeRef) -> Result<Value<'_>> {
        let i = self.index(r)?;
        Ok(self.values.get(self.n_value[i]))
    }

    pub fn node(&self, r: NodeRef) -> Result<NodeView<'_>> {
        let i = self.index(r)?;
        let f = self.n_flags[i];
        Ok(NodeView {
            node: r,
            parent: if self.n_parent[i] == 0 {
                None
            } else {
                Some(NodeRef { id: self.n_parent[i], generation: self.n_generation[self.at(self.n_parent[i])] })
            },
            ordinal: self.n_ordinal[i],
            kind: self.strings.get(self.n_kind[i]),
            span: self.n_span[i],
            parser: self.parser_identity(self.n_parser[i]),
            state: match self.big_state.get(&i) {
                Some(b) => decode_value(b, &Limits::DEFAULT).unwrap_or(Value::Null),
                None => self.values.get(self.n_state[i]),
            },
            value: self.values.get(self.n_value[i]),
            loaded: f & LOADED != 0,
            truncated: f & TRUNCATED != 0,
            failed: f & FAILED != 0,
            required: f & REQUIRED != 0,
        })
    }

    pub fn parent(&self, r: NodeRef) -> Result<Option<NodeRef>> {
        let p = self.n_parent[self.index(r)?];
        Ok((p != 0).then(|| NodeRef { id: p, generation: self.n_generation[self.at(p)] }))
    }

    pub fn child_count(&self, r: NodeRef) -> Result<usize> {
        Ok(self.n_children[self.index(r)?].len())
    }

    /// The child at a position (not an ordinal) in child order.
    pub fn child_at(&self, r: NodeRef, position: usize) -> Result<Option<NodeRef>> {
        let i = self.index(r)?;
        Ok(self.n_children[i].get(position).map(|&id| NodeRef { id, generation: self.n_generation[self.at(id)] }))
    }

    /// The canonical encoding of a node's value. Equal bytes mean equal values.
    pub(crate) fn value_bytes(&self, r: NodeRef) -> Result<&[u8]> {
        let i = self.index(r)?;
        Ok(self.values.encoded(self.n_value[i]))
    }

    /// Changes when nodes are removed or replaced or an overlay is added.
    pub(crate) fn reshaped(&self) -> u64 {
        self.reshaped
    }

    /// Nodes ever added: changes with every added node.
    pub(crate) fn added(&self) -> usize {
        self.added as usize
    }

    pub fn children(&self, r: NodeRef) -> Result<Children<'_>> {
        let i = self.index(r)?;
        Ok(Children { store: self, ids: self.n_children[i].iter() })
    }

    /// Depth-first pre-order walk from `root` with an explicit stack. `f` gets each node and its
    /// depth below `root`; return `false` to skip that node's children.
    pub fn walk(&self, root: NodeRef, mut f: impl FnMut(NodeRef, usize) -> bool) -> Result<()> {
        self.index(root)?;
        let mut stack = alloc::vec![(root, 0usize)];
        while let Some((n, depth)) = stack.pop() {
            if f(n, depth) {
                let kids: Vec<NodeRef> = self.children(n)?.collect();
                for k in kids.into_iter().rev() {
                    stack.push((k, depth + 1));
                }
            }
        }
        Ok(())
    }

    /// The live nodes with no parent, by id.
    pub fn roots(&self) -> Vec<NodeRef> {
        let live = self.roots.iter().filter(|&&id| self.n_alive[self.at(id)]);
        live.map(|&id| NodeRef { id, generation: self.n_generation[self.at(id)] }).collect()
    }

    /// Follow a path of child ordinals from `from`.
    pub fn lookup(&self, from: NodeRef, ordinals: &[u64]) -> Result<Option<NodeRef>> {
        let mut cur = from;
        for &o in ordinals {
            let i = self.index(cur)?;
            // Children are in ordinal order.
            let kids = &self.n_children[i];
            let next = kids.binary_search_by_key(&o, |&c| self.n_ordinal[self.at(c)]).ok().map(|at| kids[at]);
            match next {
                Some(c) => cur = NodeRef { id: c, generation: self.n_generation[self.at(c)] },
                None => return Ok(None),
            }
        }
        Ok(Some(cur))
    }

    pub fn thunk(&self, r: NodeRef) -> Result<Option<ThunkView<'_>>> {
        self.index(r)?;
        Ok(self.thunks.get(&r.id).map(|t| ThunkView {
            node: r,
            parser: self.parser_identity(t.parser),
            init_state: self.values.get(t.init),
            span: t.span,
            required: t.required,
        }))
    }

    /// Whether a parser begins with a content in this node: its initial state is null (rule 54).
    pub fn begins(&self, r: NodeRef) -> bool {
        self.thunks.get(&r.id).is_some_and(|t| self.values.get(t.init) == Value::Null)
    }

    pub fn set_state(&mut self, r: NodeRef, state: &Value) -> Result<()> {
        let i = self.index(r)?;
        let mut enc = Vec::new();
        encode_value(&mut enc, state);
        if enc.len() > BIG_STATE {
            decode_value(&enc, &Limits::DEFAULT)?;
            self.n_state[i] = Values::NULL;
            self.big_state.insert(i, enc);
        } else {
            let id = self.values.intern_encoded(&enc)?;
            self.put_state(i, id);
        }
        Ok(())
    }

    fn put_state(&mut self, i: usize, id: ValueId) {
        self.big_state.remove(&i);
        self.n_state[i] = id;
    }

    pub fn set_kind(&mut self, r: NodeRef, kind: &str) -> Result<()> {
        let i = self.index(r)?;
        self.n_kind[i] = self.strings.intern(kind);
        Ok(())
    }

    pub fn set_span(&mut self, r: NodeRef, span: Option<Extent>) -> Result<()> {
        let i = self.index(r)?;
        self.n_span[i] = span;
        Ok(())
    }

    /// Refine a node's value (what a `set` op does). An empty path replaces the value. Otherwise
    /// each path item steps into the value: a text or other key into a map (a missing key is added
    /// at the last step), an integer into a list (an index equal to the length appends at the last
    /// step). A key step into a null value starts a map. Anything else is [`Error::BadPath`].
    pub fn set_value(&mut self, r: NodeRef, path: &[Value], value: &Value) -> Result<()> {
        let i = self.index(r)?;
        let mut enc = Vec::new();
        {
            let out = edit_value(self.values.get(self.n_value[i]), path, value)?;
            encode_value(&mut enc, &out);
        }
        self.n_value[i] = self.values.intern_encoded(&enc)?;
        Ok(())
    }

    fn set_flag(&mut self, r: NodeRef, bit: u8, on: bool) -> Result<()> {
        let i = self.index(r)?;
        if on {
            self.n_flags[i] |= bit;
        } else {
            self.n_flags[i] &= !bit;
        }
        Ok(())
    }

    pub fn set_loaded(&mut self, r: NodeRef, on: bool) -> Result<()> {
        self.set_flag(r, LOADED, on)
    }
    pub fn set_truncated(&mut self, r: NodeRef, on: bool) -> Result<()> {
        self.set_flag(r, TRUNCATED, on)
    }
    pub fn set_failed(&mut self, r: NodeRef, on: bool) -> Result<()> {
        self.set_flag(r, FAILED, on)
    }
    pub fn set_required(&mut self, r: NodeRef, on: bool) -> Result<()> {
        self.set_flag(r, REQUIRED, on)
    }

    /// Remove every descendant of the node at `idx`. Their ids are never reused; their
    /// generations move on so stale references are detected. Rows that name a removed node
    /// (thunks, errors, requests, overlays) go with it.
    fn remove_descendants(&mut self, idx: usize) {
        let mut dead = BTreeSet::new();
        let mut stack: Vec<u64> = core::mem::take(&mut self.n_children[idx]);
        while let Some(id) = stack.pop() {
            let i = self.at(id);
            dead.insert(id);
            self.n_alive[i] = false;
            self.n_generation[i] += 1;
            self.n_value[i] = Values::NULL;
            self.put_state(i, Values::NULL);
            stack.append(&mut self.n_children[i]);
        }
        if dead.is_empty() {
            return;
        }
        self.reshaped += 1;
        for id in &dead {
            self.thunks.remove(id);
            drop_rows(&mut self.errors, *id);
            drop_rows(&mut self.requests, *id);
        }
        self.overlays.retain(|_, o| !dead.contains(&o.target.id) && !dead.contains(&o.by.id));
    }

    /// Unload a node back to its thunk: remove its subtree, reset its state to the thunk's
    /// initial state and its value and flags to those of an unloaded node, and drop its own
    /// errors and requests (a reload replays them from the initial state). The node keeps its id,
    /// generation, span, parser and `required`. Requests of its ancestors survive.
    /// Descendant references become stale. Fails with [`Error::NoThunk`] for a node no thunk made.
    pub fn unload(&mut self, r: NodeRef) -> Result<()> {
        let i = self.index(r)?;
        let t = *self.thunks.get(&r.id).ok_or(Error::NoThunk)?;
        self.remove_descendants(i);
        self.put_state(i, t.init);
        self.n_value[i] = Values::NULL;
        self.n_flags[i] = if t.required { REQUIRED } else { 0 };
        self.n_next_ordinal[i] = 0;
        drop_rows(&mut self.errors, r.id);
        drop_rows(&mut self.requests, r.id);
        Ok(())
    }

    /// Replace a node's identity and content (re-identify, import): the subtree is removed, the
    /// node's thunk is dropped and its generation is incremented, so every earlier reference to it
    /// is stale. Returns the new reference. Overlays that name the node are removed.
    pub fn replace_node(
        &mut self,
        r: NodeRef,
        kind: &str,
        span: Option<Extent>,
        parser: &ParserIdentity,
        value: &Value,
    ) -> Result<NodeRef> {
        let i = self.index(r)?;
        let p = self.parser_intern(parser)?;
        let v = self.values.intern(value)?;
        self.remove_descendants(i);
        self.thunks.remove(&r.id);
        drop_rows(&mut self.errors, r.id);
        drop_rows(&mut self.requests, r.id);
        self.overlays.retain(|_, o| o.target.id != r.id && o.by.id != r.id);
        self.reshaped += 1;
        self.n_generation[i] += 1;
        self.n_kind[i] = self.strings.intern(kind);
        self.n_span[i] = span;
        self.n_parser[i] = p;
        self.put_state(i, Values::NULL);
        self.n_value[i] = v;
        self.n_flags[i] = LOADED;
        self.n_next_ordinal[i] = 0;
        Ok(NodeRef { id: r.id, generation: self.n_generation[i] })
    }

    // ---------- overlays ----------

    /// Add an overlay row. The store assigns `emission_order`: the number of overlays the source
    /// has emitted so far (its highest plus one). Returns it.
    pub fn overlay_add(
        &mut self,
        kind: OverlayKind,
        target: NodeRef,
        by: NodeRef,
        detail: &Value,
        source: u64,
        source_order: Option<u64>,
    ) -> Result<u64> {
        self.index(target)?;
        self.index(by)?;
        self.source(source)?;
        let detail = self.values.intern(detail)?;
        self.reshaped += 1;
        let emission_order =
            self.overlays.range((source, 0)..=(source, u64::MAX)).next_back().map_or(0, |(k, _)| k.1 + 1);
        self.overlays
            .insert((source, emission_order), OverlayRow { kind, target, by, detail, source, source_order, emission_order });
        Ok(emission_order)
    }

    /// All overlays, by `(source, emission_order)`.
    pub fn overlays(&self) -> impl Iterator<Item = &OverlayRow> {
        self.overlays.values()
    }

    // ---------- errors ----------

    /// Record an error on a node; returns its ordinal (errors of a node count from 0).
    pub fn error_add(&mut self, r: NodeRef, code: &str, message: &str) -> Result<u64> {
        self.index(r)?;
        let ordinal = self.errors.range((r.id, 0)..=(r.id, u64::MAX)).next_back().map_or(0, |(k, _)| k.1 + 1);
        self.errors.insert((r.id, ordinal), StoredError { code: code.into(), message: message.into() });
        Ok(ordinal)
    }

    pub fn errors(&self, r: NodeRef) -> Result<Vec<(u64, &StoredError)>> {
        self.index(r)?;
        Ok(self.errors.range((r.id, 0)..=(r.id, u64::MAX)).map(|(k, e)| (k.1, e)).collect())
    }

    // ---------- outstanding requests ----------

    /// Record a request the node waits on. `request` is the step request as a Value (an array
    /// whose second item is the request id); ids are unique per node.
    pub fn request_add(&mut self, r: NodeRef, request: &Value) -> Result<u64> {
        self.index(r)?;
        let id = request_id(request)?;
        if self.requests.contains_key(&(r.id, id)) {
            return Err(Error::Duplicate);
        }
        let mut enc = Vec::new();
        encode_value(&mut enc, request);
        pparse_cbor::decode_value(&enc, &pparse_cbor::Limits::DEFAULT)?;
        self.requests.insert((r.id, id), enc);
        Ok(id)
    }

    /// Drop an answered request; whether it was outstanding.
    pub fn request_remove(&mut self, r: NodeRef, id: u64) -> Result<bool> {
        self.index(r)?;
        Ok(self.requests.remove(&(r.id, id)).is_some())
    }

    /// The node's outstanding requests, by id, as encoded Values.
    pub fn requests(&self, r: NodeRef) -> Result<Vec<(u64, &[u8])>> {
        self.index(r)?;
        Ok(self.requests.range((r.id, 0)..=(r.id, u64::MAX)).map(|(k, v)| (k.1, v.as_slice())).collect())
    }

    // ---------- import support (dump.rs) ----------

    /// Create the slots for node ids `1..=n` as removed rows; `fill_node` then revives live ones.
    pub(crate) fn alloc_dead_nodes(&mut self, n: usize) -> Result<()> {
        let p = self.parser_intern(&ParserIdentity { id: "", version: "", fixed: null_digest() })?;
        let k = self.strings.intern("");
        self.added += n as u64;
        for _ in 0..n {
            self.n_alive.push(false);
            self.n_generation.push(0);
            self.n_parent.push(0);
            self.n_ordinal.push(0);
            self.n_kind.push(k);
            self.n_span.push(None);
            self.n_parser.push(p);
            self.n_state.push(Values::NULL);
            self.n_value.push(Values::NULL);
            self.n_flags.push(0);
            self.n_next_ordinal.push(0);
            self.n_children.push(Vec::new());
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fill_node(
        &mut self,
        id: u64,
        generation: u64,
        parent: u64,
        ordinal: u64,
        kind: &str,
        span: Option<Extent>,
        parser: &ParserIdentity,
        state: &Value,
        value: &Value,
        flags: u8,
    ) -> Result<()> {
        let i = id as usize - 1;
        let p = self.parser_intern(parser)?;
        self.n_alive[i] = true;
        self.n_generation[i] = generation;
        self.n_parent[i] = parent;
        self.n_ordinal[i] = ordinal;
        self.n_kind[i] = self.strings.intern(kind);
        self.n_span[i] = span;
        self.n_parser[i] = p;
        let id = self.values.intern(state)?;
        self.put_state(i, id);
        self.n_value[i] = self.values.intern(value)?;
        self.n_flags[i] = flags;
        Ok(())
    }

    /// Rebuild child lists and ordinal counters from parent and ordinal columns.
    pub(crate) fn link_children(&mut self) {
        let mut by_parent: BTreeMap<u64, Vec<(u64, u64)>> = BTreeMap::new();
        for i in 0..self.n_alive.len() {
            if self.n_alive[i] && self.n_parent[i] == 0 {
                self.roots.push(i as u64 + 1);
            } else if self.n_alive[i] {
                by_parent.entry(self.n_parent[i]).or_default().push((self.n_ordinal[i], i as u64 + 1));
            }
        }
        for (p, mut kids) in by_parent {
            kids.sort();
            let pi = p as usize - 1;
            self.n_next_ordinal[pi] = kids.last().map_or(0, |k| k.0 + 1);
            self.n_children[pi] = kids.into_iter().map(|k| k.1).collect();
        }
    }

    pub(crate) fn parser_for_thunk(&mut self, p: &ParserIdentity) -> Result<u32> {
        self.parser_intern(p)
    }

    pub(crate) fn parser_parts(&self, i: u32) -> (&str, &str, &Digest) {
        let (id, version, fixed) = &self.parsers[i as usize];
        (self.strings.get(*id), self.strings.get(*version), fixed)
    }

    pub(crate) fn node_parser(&self, id: u64) -> u32 {
        self.n_parser[self.at(id)]
    }

    pub(crate) fn alive_ids(&self) -> impl Iterator<Item = u64> + '_ {
        (0..self.n_alive.len()).filter(|&i| self.n_alive[i]).map(|i| self.id_of(i))
    }
}

pub(crate) const FLAG_LOADED: u8 = LOADED;
pub(crate) const FLAG_TRUNCATED: u8 = TRUNCATED;
pub(crate) const FLAG_FAILED: u8 = FAILED;
pub(crate) const FLAG_REQUIRED: u8 = REQUIRED;

/// The id of a request Value: `[name, id, ...]`.
pub(crate) fn request_id(v: &Value) -> Result<u64> {
    match v {
        Value::List(items) => match items.get(1) {
            Some(Value::Int(i)) if (0..=u64::MAX as i128).contains(i) => Ok(*i as u64),
            _ => Err(Error::Dump),
        },
        _ => Err(Error::Dump),
    }
}

/// Apply a `set` path to a value (see [`Store::set_value`]).
pub fn edit_value<'a>(cur: Value<'a>, path: &[Value<'a>], new: &Value<'a>) -> Result<Value<'a>> {
    let Some((step, rest)) = path.split_first() else { return Ok(new.clone()) };
    // A node's value starts as null; a key step into null starts a map (an integer step cannot say
    // whether a list or a map is meant, so it stays an error).
    let cur = match cur {
        Value::Null if !matches!(step, Value::Int(_)) => Value::Map(Vec::new()),
        other => other,
    };
    match cur {
        Value::List(mut items) => match step {
            Value::Int(i) if *i >= 0 && (*i as usize) < items.len() => {
                let at = *i as usize;
                let old = core::mem::replace(&mut items[at], Value::Null);
                items[at] = edit_value(old, rest, new)?;
                Ok(Value::List(items))
            }
            Value::Int(i) if *i == items.len() as i128 && rest.is_empty() => {
                items.push(new.clone());
                Ok(Value::List(items))
            }
            _ => Err(Error::BadPath),
        },
        Value::Map(mut pairs) => {
            if let Some(at) = pairs.iter().position(|(k, _)| k == step) {
                let old = core::mem::replace(&mut pairs[at].1, Value::Null);
                pairs[at].1 = edit_value(old, rest, new)?;
                Ok(Value::Map(pairs))
            } else if rest.is_empty() {
                pairs.push((step.clone(), new.clone()));
                Ok(Value::Map(pairs))
            } else {
                Err(Error::BadPath)
            }
        }
        _ => Err(Error::BadPath),
    }
}

/// Take out the rows of one node, without a look at those of all others.
fn drop_rows<T>(rows: &mut BTreeMap<(u64, u64), T>, id: u64) {
    let keys: Vec<(u64, u64)> = rows.range((id, 0)..=(id, u64::MAX)).map(|(k, _)| *k).collect();
    for k in keys {
        rows.remove(&k);
    }
}
