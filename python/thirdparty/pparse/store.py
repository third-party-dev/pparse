"""The graph store: the same tables and the same deterministic dump as ``pparse-core``.

Rows are plain Python objects; values are kept as canonical CBOR bytes (so a stored value cannot be
changed by mutating what was put in). The dump (spec/store-dump.md) writes values inline and tables
in key order, so it is byte-identical to the Rust store's for the same operations
(``fixtures/store/*.dump`` are the shared cases).

Node references are ``cbor.NodeRef(id, generation)`` and extents ``cbor.Span(source, offset,
length)``. A reference to a replaced or removed row raises ``StoreError("stale")``.
"""

from __future__ import annotations

import copy
import hashlib
import uuid
from bisect import bisect_left
from dataclasses import dataclass, field
from typing import Any, Callable, Iterator, List, Optional, Tuple

from . import cbor
from .cbor import CborError, NodeRef, PairMap, Span

Extent = Span

# Error codes of StoreError, the same set as pparse-core's Error.
STALE, NO_SUCH_NODE, NO_SUCH_SOURCE, CBOR, BAD_PATH, DUPLICATE, NO_THUNK, NO_SUCH_FIXED, DUMP = (
    "stale", "no_such_node", "no_such_source", "cbor", "bad_path", "duplicate", "no_thunk", "no_such_fixed", "dump",
)


class StoreError(Exception):
    """A store operation failed; ``code`` is one of the constants above."""

    def __init__(self, code: str, detail: str = ""):
        super().__init__(f"{code}: {detail}" if detail else code)
        self.code = code


SOURCE_KINDS = ("file", "http", "derived", "spliced", "slice")
ALGORITHMS = ("crc32", "crc32c", "sha256")
OVERLAY_KINDS = ("supersedes", "masks", "patches")

UNKNOWN = ("unknown",)


def pending(n: int) -> tuple:
    return ("pending", n)


def final(n: int) -> tuple:
    return ("final", n)


DEFAULT_KIND = "node"
LOADED, TRUNCATED, FAILED, REQUIRED = 1, 2, 4, 8


def null_digest() -> bytes:
    """SHA-256 of ``f6``: the digest of the empty fixed state."""
    return hashlib.sha256(b"\xf6").digest()


def fixed_digest(v: Any) -> bytes:
    return hashlib.sha256(_enc(v)).digest()


def _enc(v: Any) -> bytes:
    """Canonical bytes of a Value, which must also decode within the default limits."""
    try:
        b = cbor.encode(v)
        cbor.decode(b)
    except (CborError, UnicodeError, TypeError) as e:
        raise StoreError(CBOR, str(e)) from None
    return b


def _dec(b: bytes) -> Any:
    return cbor.decode(b)


def _is_uint(v: Any) -> bool:
    return isinstance(v, int) and not isinstance(v, bool) and 0 <= v < 1 << 64


def _is_int(v: Any) -> bool:
    return isinstance(v, int) and not isinstance(v, bool)


@dataclass(frozen=True)
class ParserIdentity:
    id: str
    version: str
    fixed: bytes = field(default_factory=null_digest)


@dataclass
class StoredError:
    code: str
    message: str


@dataclass
class Hole:
    offset: int
    length: int
    error: StoredError


@dataclass
class Checkpoint:
    input_offset: int
    output_offset: int
    state: bytes


@dataclass
class Verification:
    size: int
    algorithm: str
    samples: List[Tuple[int, int, bytes]] = field(default_factory=list)  # (offset, length, digest)


@dataclass
class Derivation:
    codec: str
    params: Any
    inputs: List[Extent]


@dataclass
class SourceRow:
    id: int
    generation: int
    unipath: str
    kind: str
    end: tuple
    verification: Optional[Verification] = None
    derivation: Optional[Derivation] = None
    holes: List[Hole] = field(default_factory=list)
    checkpoints: List[Checkpoint] = field(default_factory=list)


@dataclass
class OverlayRow:
    kind: str
    target: NodeRef
    by: NodeRef
    detail: Any
    source: int
    source_order: Optional[int]
    emission_order: int


@dataclass(frozen=True)
class NodeView:
    node: NodeRef
    parent: Optional[NodeRef]
    ordinal: int
    kind: str
    span: Optional[Extent]
    parser: ParserIdentity
    state: Any
    value: Any
    loaded: bool
    truncated: bool
    failed: bool
    required: bool


@dataclass(frozen=True)
class ThunkView:
    node: NodeRef
    parser: ParserIdentity
    init_state: Any
    span: Extent
    required: bool


class _Node:
    __slots__ = ("generation", "parent", "ordinal", "kind", "span", "parser", "state", "value", "flags", "next_ordinal", "children")

    def __init__(self):
        self.generation = 0
        self.parent = 0
        self.ordinal = 0
        self.kind = ""
        self.span = None
        self.parser = ("", "", b"")
        self.state = b"\xf6"
        self.value = b"\xf6"
        self.flags = 0
        self.next_ordinal = 0
        self.children: List[int] = []


@dataclass
class _Thunk:
    parser: tuple
    init: bytes
    span: Extent
    required: bool


NULL = b"\xf6"
#: What a node takes beside its value and its state, with what the driver knows of it.
ROW = 1000


class _Ordinals:
    """The ordinals of children, for ``bisect``, which has ``key`` only from Python 3.10 on."""

    def __init__(self, nodes, children):
        self.nodes, self.children = nodes, children

    def __len__(self) -> int:
        return len(self.children)

    def __getitem__(self, i: int) -> int:
        return self.nodes[self.children[i] - 1].ordinal


class Store:
    """The graph store. ``snapshot()`` copies it."""

    def __init__(self):
        #: bytes of the nodes that are there, as an estimate: their values and states, and ROW for each
        self.held = 0
        self._nodes: List[Optional[_Node]] = []  # node id n is _nodes[n - 1]; None once it was removed
        self._roots: List[int] = []  # ids of the nodes that were added without a parent
        self.thunks: dict = {}
        self.fixed: dict = {}  # digest -> canonical bytes
        self.sources: dict = {}
        self.stopped: Optional[bytes] = None  # what a parse that has stopped needs to go on, encoded (stopped.py)
        self.overlays: dict = {}  # (source, emission_order) -> OverlayRow
        self._last_overlay: dict = {}  # source -> the greatest emission_order in it
        self.errors_: dict = {}  # node id -> {ordinal: StoredError}
        self.requests_: dict = {}  # node id -> {request id: canonical bytes}
        #: changes when nodes are removed or replaced or an overlay is added
        self.reshaped = 0
        #: The UUID of this parse, from which every node has its own (spec/identity.md). The host mints it; None until then.
        self.parse_id: Optional[uuid.UUID] = None

    def snapshot(self) -> "Store":
        """A copy that later changes to ``self`` do not affect."""
        return copy.deepcopy(self)

    # ---------- sources ----------

    def source_add(self, unipath: str, kind: str, end: tuple) -> int:
        if kind not in SOURCE_KINDS:
            raise ValueError(f"unknown source kind {kind!r}")
        sid = max(self.sources, default=0) + 1
        self.sources[sid] = SourceRow(sid, 0, unipath, kind, end)
        return sid

    def source(self, sid: int) -> SourceRow:
        try:
            return self.sources[sid]
        except KeyError:
            raise StoreError(NO_SUCH_SOURCE) from None

    def source_set_end(self, sid: int, end: tuple) -> None:
        self.source(sid).end = end

    def source_set_verification(self, sid: int, v: Optional[Verification]) -> None:
        self.source(sid).verification = v

    def source_set_derivation(self, sid: int, d: Optional[Derivation]) -> None:
        row = self.source(sid)
        if d is not None:
            d = Derivation(d.codec, _dec(_enc(d.params)), list(d.inputs))
        row.derivation = d

    def source_add_hole(self, sid: int, h: Hole) -> None:
        self.source(sid).holes.append(h)

    def source_add_checkpoint(self, sid: int, c: Checkpoint) -> None:
        self.source(sid).checkpoints.append(c)

    # ---------- fixed state ----------

    def fixed_put(self, v: Any) -> bytes:
        """Store a fixed state once, by digest; ``null`` is the default and is not stored."""
        enc = _enc(v)
        d = hashlib.sha256(enc).digest()
        if d != null_digest() and d not in self.fixed:
            self.fixed[d] = enc
        return d

    def fixed_get(self, d: bytes) -> Any:
        """A stored fixed state; ``None`` (null) for the null digest. Raises KeyError for an unknown digest."""
        if d == null_digest():
            return None
        return _dec(self.fixed[d])

    def fixed_states(self) -> List[Tuple[bytes, Any]]:
        return [(d, _dec(self.fixed[d])) for d in sorted(self.fixed)]

    # ---------- nodes ----------

    def _parser(self, p: ParserIdentity) -> tuple:
        if p.fixed != null_digest() and p.fixed not in self.fixed:
            raise StoreError(NO_SUCH_FIXED)
        return (p.id, p.version, bytes(p.fixed))

    def _row(self, r: NodeRef) -> _Node:
        i = r.id - 1
        if r.id < 1 or i >= len(self._nodes):
            raise StoreError(NO_SUCH_NODE)
        n = self._nodes[i]
        if n is None or n.generation != r.generation:
            raise StoreError(STALE)
        return n

    def node_ref(self, nid: int) -> NodeRef:
        """The current reference to a live node id."""
        if nid < 1 or nid > len(self._nodes):
            raise StoreError(NO_SUCH_NODE)
        n = self._nodes[nid - 1]
        if n is None:
            raise StoreError(STALE)
        return NodeRef(nid, n.generation)

    def alive(self) -> List[NodeRef]:
        """All nodes, in the order of their ids."""
        return [NodeRef(i, n.generation) for i, n in enumerate(self._nodes, 1) if n is not None]

    def is_current(self, r: NodeRef) -> bool:
        try:
            self._row(r)
            return True
        except StoreError:
            return False

    def node_count(self) -> int:
        return sum(1 for n in self._nodes if n is not None)

    def _push(self, parent: Optional[NodeRef], kind: str, span, parser: tuple, value: bytes, flags: int) -> NodeRef:
        prow = self._row(parent) if parent is not None else None
        nid = len(self._nodes) + 1
        n = _Node()
        if prow is not None:
            n.ordinal = prow.next_ordinal
            prow.next_ordinal += 1
            prow.children.append(nid)
            n.parent = parent.id
        else:
            self._roots.append(nid)
        n.generation, n.kind, n.span, n.parser, n.value, n.flags = 0, kind, span, parser, value, flags
        self._nodes.append(n)
        self.held += ROW + len(value) + len(n.state)
        return NodeRef(nid, 0)

    def node_add(self, parent: Optional[NodeRef], kind: str, span: Optional[Extent], parser: ParserIdentity, value: Any) -> NodeRef:
        """Add a finished node (what an ``add`` op creates): loaded, with a value and no thunk."""
        p = self._parser(parser)
        v = _enc(value)
        return self._push(parent, kind, span, p, v, LOADED)

    def thunk_add(
        self, parent: Optional[NodeRef], parser: ParserIdentity, init_state: Any, span: Extent, required: bool, kind: Optional[str] = None
    ) -> NodeRef:
        """Add an unloaded node with its thunk; ``kind`` is the kind the request or op named (``None`` is "node")."""
        p = self._parser(parser)
        init = _enc(init_state)
        r = self._push(parent, kind or DEFAULT_KIND, span, p, NULL, REQUIRED if required else 0)
        self._nodes[r.id - 1].state = init
        self.held += len(init) - len(NULL)
        self.thunks[r.id] = _Thunk(p, init, span, required)
        return r

    def node(self, r: NodeRef) -> NodeView:
        n = self._row(r)
        parent = NodeRef(n.parent, self._nodes[n.parent - 1].generation) if n.parent else None
        return NodeView(
            r, parent, n.ordinal, n.kind, n.span, ParserIdentity(*n.parser), _dec(n.state), _dec(n.value),
            bool(n.flags & LOADED), bool(n.flags & TRUNCATED), bool(n.flags & FAILED), bool(n.flags & REQUIRED),
        )

    def parent(self, r: NodeRef) -> Optional[NodeRef]:
        n = self._row(r)
        return NodeRef(n.parent, self._nodes[n.parent - 1].generation) if n.parent else None

    def children(self, r: NodeRef) -> List[NodeRef]:
        n = self._row(r)
        return [NodeRef(c, self._nodes[c - 1].generation) for c in n.children]

    def child_count(self, r: NodeRef) -> int:
        return len(self._row(r).children)

    def child_at(self, r: NodeRef, position: int) -> Optional[NodeRef]:
        """The child at a position (not an ordinal) in child order."""
        kids = self._row(r).children
        return NodeRef(kids[position], self._nodes[kids[position] - 1].generation) if position < len(kids) else None

    def kind_of(self, r: NodeRef) -> str:
        return self._row(r).kind

    def value_bytes(self, r: NodeRef) -> bytes:
        """The canonical encoding of a node's value. Equal bytes mean equal values."""
        return self._row(r).value

    def added(self) -> int:
        """Nodes ever added: changes with every added node."""
        return len(self._nodes)

    def walk(self, root: NodeRef, f: Callable[[NodeRef, int], bool]) -> None:
        """Depth-first pre-order walk with an explicit stack; ``f(node, depth)`` returns False to skip the children."""
        self._row(root)
        stack = [(root, 0)]
        while stack:
            n, depth = stack.pop()
            if f(n, depth):
                for k in reversed(self.children(n)):
                    stack.append((k, depth + 1))

    def roots(self) -> List[NodeRef]:
        return [NodeRef(i, self._nodes[i - 1].generation) for i in self._roots if self._nodes[i - 1] is not None]

    def lookup(self, start: NodeRef, ordinals) -> Optional[NodeRef]:
        """Follow a path of child ordinals from ``start``."""
        cur = start
        for o in ordinals:
            n = self._row(cur)
            # Children are in ordinal order.
            at = bisect_left(_Ordinals(self._nodes, n.children), o)
            nxt = n.children[at] if at < len(n.children) and self._nodes[n.children[at] - 1].ordinal == o else None
            if nxt is None:
                return None
            cur = NodeRef(nxt, self._nodes[nxt - 1].generation)
        return cur

    def thunk(self, r: NodeRef) -> Optional[ThunkView]:
        self._row(r)
        t = self.thunks.get(r.id)
        if t is None:
            return None
        return ThunkView(r, ParserIdentity(*t.parser), _dec(t.init), t.span, t.required)

    def begins(self, r: NodeRef) -> bool:
        """Whether a parser begins with a content in this node: its initial state is null (rule 54)."""
        t = self.thunks.get(r.id)
        return t is not None and t.init == NULL

    def set_state(self, r: NodeRef, state: Any) -> None:
        n = self._row(r)
        self.held -= len(n.state)
        n.state = _enc(state)
        self.held += len(n.state)

    def set_kind(self, r: NodeRef, kind: str) -> None:
        self._row(r).kind = kind

    def set_span(self, r: NodeRef, span: Optional[Extent]) -> None:
        self._row(r).span = span

    def set_value(self, r: NodeRef, path, value: Any) -> None:
        """Refine a node's value (what a ``set`` op does); see ``edit_value``."""
        n = self._row(r)
        new = _enc(edit_value(_dec(n.value), list(path), value))
        self.held += len(new) - len(n.value)
        n.value = new

    def _flag(self, r: NodeRef, bit: int, on: bool) -> None:
        n = self._row(r)
        n.flags = n.flags | bit if on else n.flags & ~bit

    def set_loaded(self, r: NodeRef, on: bool) -> None:
        self._flag(r, LOADED, on)

    def set_truncated(self, r: NodeRef, on: bool) -> None:
        self._flag(r, TRUNCATED, on)

    def set_failed(self, r: NodeRef, on: bool) -> None:
        self._flag(r, FAILED, on)

    def set_required(self, r: NodeRef, on: bool) -> None:
        self._flag(r, REQUIRED, on)

    def _remove_descendants(self, row: _Node) -> None:
        dead = set()
        stack = row.children
        row.children = []
        while stack:
            nid = stack.pop()
            dead.add(nid)
            n = self._nodes[nid - 1]
            self.held -= ROW + len(n.value) + len(n.state)
            stack.extend(n.children)
            self._nodes[nid - 1] = None  # its memory is given back; the id is not used again
        if not dead:
            return
        self.reshaped += 1
        for nid in dead:
            self.thunks.pop(nid, None)
            self.errors_.pop(nid, None)
            self.requests_.pop(nid, None)
        self._drop_overlays(dead)

    def _drop_overlays(self, dead) -> None:
        """Drop the overlays from or to the nodes with these ids."""
        gone = [k for k, o in self.overlays.items() if o.target.id in dead or o.by.id in dead]
        for k in gone:
            del self.overlays[k]
        for source in {k[0] for k in gone}:
            last = max((k[1] for k in self.overlays if k[0] == source), default=None)
            if last is None:
                self._last_overlay.pop(source, None)
            else:
                self._last_overlay[source] = last

    def unload(self, r: NodeRef) -> None:
        """Back to the thunk: remove the subtree, reset state, value and flags, drop the node's own errors and requests.
        What the removed nodes held is given back at once (the Rust store does so in ``compact``)."""
        n = self._row(r)
        t = self.thunks.get(r.id)
        if t is None:
            raise StoreError(NO_THUNK)
        self._remove_descendants(n)
        self.held += len(t.init) + len(NULL) - len(n.state) - len(n.value)
        n.state = t.init
        n.value = NULL
        n.flags = REQUIRED if t.required else 0
        n.next_ordinal = 0
        self.errors_.pop(r.id, None)
        self.requests_.pop(r.id, None)

    def replace_node(self, r: NodeRef, kind: str, span: Optional[Extent], parser: ParserIdentity, value: Any) -> NodeRef:
        """Replace a node's identity and content; its generation moves on, so earlier references are stale."""
        n = self._row(r)
        p = self._parser(parser)
        v = _enc(value)
        self._remove_descendants(n)
        self.thunks.pop(r.id, None)
        self.errors_.pop(r.id, None)
        self.requests_.pop(r.id, None)
        self._drop_overlays({r.id})
        self.reshaped += 1
        n.generation += 1
        self.held += len(NULL) + len(v) - len(n.state) - len(n.value)
        n.kind, n.span, n.parser, n.state, n.value, n.flags, n.next_ordinal = kind, span, p, NULL, v, LOADED, 0
        return NodeRef(r.id, n.generation)

    # ---------- overlays, errors, requests ----------

    def overlay_add(self, kind: str, target: NodeRef, by: NodeRef, detail: Any, source: int, source_order: Optional[int]) -> int:
        """Add an overlay row; the store assigns and returns ``emission_order``."""
        if kind not in OVERLAY_KINDS:
            raise ValueError(f"unknown overlay kind {kind!r}")
        self._row(target)
        self._row(by)
        self.source(source)
        detail = _dec(_enc(detail))
        order = self._last_overlay.get(source, -1) + 1
        self._last_overlay[source] = order
        self.reshaped += 1
        self.overlays[(source, order)] = OverlayRow(kind, target, by, detail, source, source_order, order)
        return order

    def overlay_rows(self) -> List[OverlayRow]:
        """All overlays, by (source, emission_order)."""
        return [self.overlays[k] for k in sorted(self.overlays)]

    def error_add(self, r: NodeRef, code: str, message: str) -> int:
        self._row(r)
        mine = self.errors_.setdefault(r.id, {})
        ordinal = max(mine, default=-1) + 1
        mine[ordinal] = StoredError(code, message)
        return ordinal

    def errors(self, r: NodeRef) -> List[Tuple[int, StoredError]]:
        self._row(r)
        return sorted(self.errors_.get(r.id, {}).items(), key=lambda e: e[0])

    def request_add(self, r: NodeRef, request: Any) -> int:
        """Record a request the node waits on: a list whose second item is the request id."""
        self._row(r)
        rid = _request_id(request)
        mine = self.requests_.setdefault(r.id, {})
        if rid in mine:
            raise StoreError(DUPLICATE)
        mine[rid] = _enc(request)
        return rid

    def request_remove(self, r: NodeRef, rid: int) -> bool:
        self._row(r)
        mine = self.requests_.get(r.id, {})
        found = mine.pop(rid, None) is not None
        if found and not mine:
            del self.requests_[r.id]
        return found

    def requests(self, r: NodeRef) -> List[Tuple[int, bytes]]:
        self._row(r)
        return sorted(self.requests_.get(r.id, {}).items())

    # ---------- the dump ----------

    def dump(self) -> bytes:
        """The deterministic dump (spec/store-dump.md): the same store always gives the same bytes."""
        out = bytearray()

        def rec(tag: str, *body: Any) -> None:
            out.extend(cbor.encode([tag, *body]))

        rec("header", 1, *([self.parse_id.bytes] if self.parse_id is not None else []))
        for sid in sorted(self.sources):
            rec("source", self._source_value(self.sources[sid]))
        for i, n in enumerate(self._nodes):
            if n is None:
                continue
            nid = i + 1
            parent = NodeRef(n.parent, self._nodes[n.parent - 1].generation) if n.parent else None
            rec(
                "node",
                [
                    nid, n.generation, parent, n.ordinal, n.kind, n.span, _parser_v(n.parser), _dec(n.state), _dec(n.value),
                    bool(n.flags & LOADED), bool(n.flags & TRUNCATED), bool(n.flags & FAILED), bool(n.flags & REQUIRED),
                ],
            )
        for d in sorted(self.fixed):
            rec("fixed", [d, _dec(self.fixed[d])])
        for nid in sorted(self.thunks):
            t = self.thunks[nid]
            rec("thunk", [self.node_ref(nid), _parser_v(t.parser), _dec(t.init), t.span, t.required])
        for k in sorted(self.overlays):
            o = self.overlays[k]
            rec("overlay", [o.kind, o.target, o.by, o.detail, o.source, o.source_order, o.emission_order])
        for k in sorted((nid, i) for nid, mine in self.errors_.items() for i in mine):
            e = self.errors_[k[0]][k[1]]
            rec("error", [self.node_ref(k[0]), k[1], [e.code, e.message]])
        for nid in sorted(self.requests_):
            for rid in sorted(self.requests_[nid]):
                rec("request", [self.node_ref(nid), _dec(self.requests_[nid][rid])])
        if self.stopped is not None:
            rec("stopped", _dec(self.stopped))
        rec("end")
        return bytes(out)

    @staticmethod
    def _source_value(s: SourceRow) -> list:
        v = s.verification
        verification = None if v is None else [v.size, v.algorithm, [[[o, ln], bytes(d)] for o, ln, d in v.samples]]
        d = s.derivation
        derivation = None if d is None else [d.codec, d.params, list(d.inputs)]
        return [
            s.id, s.generation, s.unipath, s.kind, list(s.end), verification, derivation,
            [[h.offset, h.length, [h.error.code, h.error.message]] for h in s.holes],
            [[c.input_offset, c.output_offset, bytes(c.state)] for c in s.checkpoints],
        ]

    @classmethod
    def import_dump(cls, buf: bytes) -> "Store":
        """Rebuild a store from a dump. It must be in canonical order with unique keys and resolvable references."""
        try:
            return cls._import(bytes(buf))
        except CborError as e:
            raise StoreError(CBOR, str(e)) from None

    from_dump = import_dump

    @classmethod
    def _import(cls, buf: bytes) -> "Store":
        recs = []
        pos = 0
        while pos < len(buf):
            r = cbor.Reader(buf[pos:])
            recs.append(r.value())
            pos += r.pos
        tables_names = ["header", "source", "node", "fixed", "thunk", "overlay", "error", "request", "stopped", "end"]
        tables: List[list] = [[] for _ in tables_names]
        last = 0
        for i, rec in enumerate(recs):
            items = _items(rec)
            if not items or not isinstance(items[0], str) or items[0] not in tables_names:
                raise StoreError(DUMP)
            ti = tables_names.index(items[0])
            want = (2, 3) if ti == 0 else (1,) if ti == 9 else (2,)
            if len(items) not in want or ti < last or (i == 0) != (ti == 0):
                raise StoreError(DUMP)
            last = ti
            tables[ti].append(rec)
        if len(tables[0]) != 1 or len(tables[8]) > 1 or len(tables[9]) != 1 or len(recs) < 2:
            raise StoreError(DUMP)
        if _items(recs[-1])[0] != "end":
            raise StoreError(DUMP)
        if _uint(_items(tables[0][0])[1]) != 1:
            raise StoreError(DUMP)

        def body(ti: int) -> list:
            return [_items(r)[1] for r in tables[ti]]

        s = cls()
        if len(tables[0][0]) == 3:
            pid = _bytes(tables[0][0][2])
            if len(pid) != 16:
                raise StoreError(DUMP)
            s.parse_id = uuid.UUID(bytes=bytes(pid))

        prev = None
        for row in body(1):
            f = _fixed_list(row, 9)
            sid = _uint(f[0])
            prev = _strictly_after(prev, sid)
            derivation = None
            if f[6] is not None:
                d = _fixed_list(f[6], 3)
                inputs = [_extent(e) for e in _items(d[2])]
                derivation = Derivation(_text(d[0]), d[1], inputs)
            s.sources[sid] = SourceRow(
                sid, _uint(f[1]), _text(f[2]), _choice(_text(f[3]), SOURCE_KINDS), _end_of(f[4]),
                None if f[5] is None else _verification_of(f[5]), derivation,
                [Hole(_uint(h[0]), _uint(h[1]), _stored_error(h[2])) for h in (_fixed_list(h, 3) for h in _items(f[7]))],
                [Checkpoint(_uint(c[0]), _uint(c[1]), _bytes(c[2])) for c in (_fixed_list(c, 3) for c in _items(f[8]))],
            )

        prev_d = None
        for row in body(3):
            f = _fixed_list(row, 2)
            d = _bytes(f[0])
            if len(d) != 32 or (prev_d is not None and prev_d >= d) or hashlib.sha256(cbor.encode(f[1])).digest() != d:
                raise StoreError(DUMP)
            prev_d = d
            if d != null_digest():
                s.fixed[d] = _enc(f[1])

        rows = body(2)
        top = 0
        prev = None
        for row in rows:
            nid = _uint(_fixed_list(row, 13)[0])
            prev = _strictly_after(prev, nid)
            top = nid
        s._nodes = [None] * top
        parents = []
        for row in rows:
            f = _fixed_list(row, 13)
            nid = _uint(f[0])
            parent = 0
            if f[2] is not None:
                ref = _noderef(f[2])
                parents.append(ref)
                parent = ref.id
            flags = sum(bit for v, bit in zip(f[9:13], (LOADED, TRUNCATED, FAILED, REQUIRED)) if _bool(v))
            n = s._nodes[nid - 1] = _Node()
            try:
                p = s._parser(_parser_of(f[6]))
            except StoreError as e:
                raise StoreError(DUMP) if e.code == NO_SUCH_FIXED else e
            n.generation, n.parent, n.ordinal, n.kind = _uint(f[1]), parent, _uint(f[3]), _text(f[4])
            n.span = None if f[5] is None else _extent(f[5])
            n.parser, n.state, n.value, n.flags = p, _enc(f[7]), _enc(f[8]), flags
        for p in parents:
            if p.id > len(s._nodes) or s._nodes[p.id - 1] is None or s._nodes[p.id - 1].generation != p.generation:
                raise StoreError(DUMP)
        s._roots = [i + 1 for i, n in enumerate(s._nodes) if n is not None and n.parent == 0]
        by_parent: dict = {}
        for i, n in enumerate(s._nodes):
            if n is not None and n.parent != 0:
                by_parent.setdefault(n.parent, []).append((n.ordinal, i + 1))
        for p, kids in by_parent.items():
            kids.sort()
            s._nodes[p - 1].next_ordinal = kids[-1][0] + 1
            s._nodes[p - 1].children = [k[1] for k in kids]

        def check(v: Any) -> NodeRef:
            r = _noderef(v)
            if not s.is_current(r):
                raise StoreError(DUMP)
            return r

        prev = None
        for row in body(4):
            f = _fixed_list(row, 5)
            r = check(f[0])
            prev = _strictly_after(prev, r.id)
            try:
                p = s._parser(_parser_of(f[1]))
            except StoreError:
                raise StoreError(DUMP) from None
            s.thunks[r.id] = _Thunk(p, _enc(f[2]), _extent(f[3]), _bool(f[4]))

        prev_o = None
        for row in body(5):
            f = _fixed_list(row, 7)
            source, order = _uint(f[4]), _uint(f[6])
            if (prev_o is not None and prev_o >= (source, order)) or source not in s.sources:
                raise StoreError(DUMP)
            prev_o = (source, order)
            s._last_overlay[source] = order  # rows are in order
            s.overlays[(source, order)] = OverlayRow(
                _choice(_text(f[0]), OVERLAY_KINDS), check(f[1]), check(f[2]), _dec(_enc(f[3])), source,
                None if f[5] is None else _uint(f[5]), order,
            )

        prev_e = None
        for row in body(6):
            f = _fixed_list(row, 3)
            r = check(f[0])
            key = (r.id, _uint(f[1]))
            if prev_e is not None and prev_e >= key:
                raise StoreError(DUMP)
            prev_e = key
            s.errors_.setdefault(key[0], {})[key[1]] = _stored_error(f[2])

        prev_r = None
        for row in body(7):
            f = _fixed_list(row, 2)
            r = check(f[0])
            key = (r.id, _request_id(f[1]))
            if prev_r is not None and prev_r >= key:
                raise StoreError(DUMP)
            prev_r = key
            s.requests_.setdefault(key[0], {})[key[1]] = _enc(f[1])
        for row in body(8):
            s.stopped = _enc(row)
        return s


def _parser_v(p: tuple) -> list:
    return [p[0], p[1], bytes(p[2])]


def _request_id(v: Any) -> int:
    if isinstance(v, (list, tuple)) and len(v) > 1 and _is_uint(v[1]):
        return v[1]
    raise StoreError(DUMP)


def edit_value(cur: Any, path: list, new: Any) -> Any:
    """Apply a ``set`` path to a value: a key into a map (a missing key is added at the last step), an
    integer into a list (an index equal to the length appends at the last step); a key step into null
    starts a map. Anything else raises ``StoreError("bad_path")``."""
    if not path:
        return new
    step, rest = path[0], path[1:]
    if cur is None and not _is_int(step):
        cur = PairMap(())
    if isinstance(cur, (list, tuple)):
        items = list(cur)
        if _is_int(step) and 0 <= step < len(items):
            items[step] = edit_value(items[step], rest, new)
            return items
        if _is_int(step) and step == len(items) and not rest:
            items.append(new)
            return items
        raise StoreError(BAD_PATH)
    if isinstance(cur, PairMap):
        pairs = list(cur.pairs)
        want = _enc(step)
        for i, (k, v) in enumerate(pairs):
            if _enc(k) == want:
                pairs[i] = (k, edit_value(v, rest, new))
                return PairMap(pairs)
        if not rest:
            pairs.append((step, new))
            return PairMap(pairs)
        raise StoreError(BAD_PATH)
    raise StoreError(BAD_PATH)


# ---------- import helpers ----------


def _strictly_after(prev: Optional[int], nid: int) -> int:
    if nid == 0 or (prev is not None and prev >= nid):
        raise StoreError(DUMP)
    return nid


def _items(v: Any) -> list:
    if isinstance(v, list):
        return v
    raise StoreError(DUMP)


def _fixed_list(v: Any, n: int) -> list:
    items = _items(v)
    if len(items) != n:
        raise StoreError(DUMP)
    return items


def _uint(v: Any) -> int:
    if _is_uint(v):
        return v
    raise StoreError(DUMP)


def _text(v: Any) -> str:
    if isinstance(v, str):
        return v
    raise StoreError(DUMP)


def _bytes(v: Any) -> bytes:
    if isinstance(v, bytes):
        return v
    raise StoreError(DUMP)


def _bool(v: Any) -> bool:
    if isinstance(v, bool):
        return v
    raise StoreError(DUMP)


def _noderef(v: Any) -> NodeRef:
    if isinstance(v, NodeRef):
        return v
    raise StoreError(DUMP)


def _extent(v: Any) -> Extent:
    if isinstance(v, Span):
        return v
    raise StoreError(DUMP)


def _choice(v: str, names: tuple) -> str:
    if v in names:
        return v
    raise StoreError(DUMP)


def _end_of(v: Any) -> tuple:
    items = _items(v)
    head = items[0] if items else None
    if head == "unknown" and len(items) == 1:
        return UNKNOWN
    if head in ("pending", "final") and len(items) == 2:
        return (head, _uint(items[1]))
    raise StoreError(DUMP)


def _stored_error(v: Any) -> StoredError:
    f = _fixed_list(v, 2)
    return StoredError(_text(f[0]), _text(f[1]))


def _verification_of(v: Any) -> Verification:
    f = _fixed_list(v, 3)
    samples = []
    for s in _items(f[2]):
        s = _fixed_list(s, 2)
        r = _fixed_list(s[0], 2)
        samples.append((_uint(r[0]), _uint(r[1]), _bytes(s[1])))
    return Verification(_uint(f[0]), _choice(_text(f[1]), ALGORITHMS), samples)


def _parser_of(v: Any) -> ParserIdentity:
    f = _fixed_list(v, 3)
    d = _bytes(f[2])
    if len(d) != 32:
        raise StoreError(DUMP)
    return ParserIdentity(_text(f[0]), _text(f[1]), d)
