"""The driver: runs steps, validates and commits their output, and loads children in order
(spec/host-semantics.md, rules 1 to 20), the Python twin of ``pparse-core``'s driver.

The driver never recurses: loading is an explicit stack of frames. A step's output is checked
completely (``_plan``) before anything is written (``_commit``), so an invalid output or a trapped
plugin leaves the store as it was, apart from the failure record.

A plugin context is any object with ``step(input_bytes) -> output_bytes`` that raises ``Trap`` when it
traps or crashes. ``Plugins`` supplies versions and fresh contexts. ``Sources`` supplies bytes.
"""

from __future__ import annotations

import hashlib
import zlib
from collections import deque
from dataclasses import dataclass, field, replace
from typing import Any, Callable, Deque, Dict, List, Optional, Set, Tuple

from . import cbor, msg
from .cbor import CborError, NodeRef, PairMap, Span
from .deref import DerefFailed, DerefMixin, DerefOwned  # noqa: F401
from .derive import DeriveMixin, DerivedEnd, DerivedStats  # noqa: F401
from .fields import FieldsMixin
from .mapped import Maps
from .contents import CONTENT, FINDING
from .hunt import HuntMixin, inside
from .identify import IdentifyMixin
from .stopped import StoppedMixin
from .store import (
    DEFAULT_KIND, Store, StoreError, edit_value, null_digest,
)

Extent = Span

# ---------- the pieces a host supplies ----------


class Trap(Exception):
    """A plugin context trapped or crashed. The host drops the context and retries once on a fresh one."""


class Plugins:
    """Where the driver finds plugins. Loaders implement this."""

    def version(self, parser: str) -> Optional[str]:  # pragma: no cover
        raise NotImplementedError

    def context(self, parser: str):  # pragma: no cover
        """A fresh context for a parser: an object with ``step(bytes) -> bytes``."""
        raise NotImplementedError

    def probe_context(self, parser: str):
        """A context for a probe. Only differs where contexts are observed: a probe is not recorded."""
        return self.context(parser)

    def judge_context(self, parser: str):
        """A context for one judge step of a hunt, which is recorded."""
        return self.context(parser)

    def scanner(self):
        """The identification table of these plugins (``scanner.Scanner``), for ``identify`` requests and the
        fixed state of profiles. Without one nothing is identified."""
        return None

    def bundle_file(self, profile: str) -> Optional[bytes]:
        """The bytes of the bundle file that a profile opens with."""
        return None

    def inputs(self, codec: str) -> int:
        """How many inputs a codec takes at most (``inputs`` of its manifest)."""
        return 1

    def takes(self, parser: str) -> list:
        """The names of what a parser can be given beside its file (``takes`` of its manifest)."""
        return []

    def fields(self, parser: str) -> bool:
        """Whether a parser has the fields step (role ``fields`` of its manifest)."""
        return False


class Sources:
    """Source bytes. ``read`` gives exactly the range or ``None``; ``read_up_to`` fewer where the source ends."""

    def read(self, r: Extent) -> Optional[bytes]:
        return None

    def read_up_to(self, r: Extent) -> bytes:
        got = self.read(r)
        return got if got is not None else b""

    def prefetch(self, ranges: List[Extent]) -> None:
        pass

    def missing(self, r: Extent) -> bool:
        """Whether some bytes of the range are still to come: they belong to the source, and are not there yet."""
        return False

    def there(self, source: int) -> Optional[int]:
        """How many bytes of such a source are there; ``None`` if all are."""
        return None


class NoSources(Sources):
    pass


class Policy:
    """The host's load policy (rule 9): is this queued child loaded now?"""

    def load_child(self, depth: int, node) -> bool:  # pragma: no cover
        raise NotImplementedError


class Unlimited(Policy):
    def load_child(self, depth, node):
        return True


class MaxDepth(Policy):
    """Load children down to a depth (0: only the node ``load`` was called on)."""

    def __init__(self, depth: int):
        self.depth = depth

    def load_child(self, depth, node):
        return depth <= self.depth


# Which unloaded node a background load takes next (host-semantics rule 41). It never changes what a
# plugin sees, only the order of loads nobody asked for.
BREADTH, DEPTH = "breadth", "depth"
TOO_DEEP = ("limit", "parsers nest too deep")


@dataclass(frozen=True)
class Config:
    order: str = BREADTH  # the order of background loads (``Driver.load_all``)
    budget: msg.Budget = msg.Budget((1 << 64) - 1, 1 << 20, 1 << 24)
    limits: cbor.Limits = cbor.DEFAULT_LIMITS
    reuse_contexts: bool = True  # rule 15; False gives every step a fresh context
    max_fixed_bytes: int = 1 << 24
    derived_keep: int = 1 << 24  # derived output kept behind the read offset
    stuck_bytes: int = 1 << 32  # what a parser with a live state may be given for nothing, in steps in a row (rule 11a)
    derived_depth: int = 16  # how many derived sources can be made from one another (rule 53)
    parser_depth: int = 16  # how many parsers can begin in one another, below the root (rule 54)
    #: what the store of a hunt may hold, in bytes (``Store.held``): near it, what is below its findings is unloaded, and then no more findings are kept
    hunt_memory: int = 256 << 20
    hunt_levels: int = 16  # how many contents of containers may be in one another, and how many there may be in all
    hunt_contents: int = 100_000
    hunt_decoded: Optional[int] = None  # bytes that a hunt may decode; None: 256 MiB and 20 times what its files have
    hunt: bool = False  # this parse is a hunt: its plugin may send ``sweep``, ``judge``, ``stats`` and ``contents`` (spec/hunting.md)


# Where a node is in its run.
IDLE, ACTIVE, WAITING, DONE, FAILED = "idle", "active", "waiting", "done", "failed"

#: Rule 11a: how many steps in a row may be given the same and add nothing, with the state in the store (where the
#: next would be the same again) and with a live state (which may change where the host does not see it).
STUCK_STORED, STUCK_LIVE = 1, 100_000


@dataclass(frozen=True)
class WindowAnswer:
    request: int
    range: Extent
    data: bytes


@dataclass(frozen=True)
class SourceAnswer:
    request: int
    source: int


@dataclass(frozen=True)
class SkippedAnswer:
    request: int
    available: int


@dataclass(frozen=True)
class ScanAnswer:
    request: int
    offset: Optional[int]


@dataclass(frozen=True)
class DigestAnswer:
    request: int
    digest: bytes


@dataclass(frozen=True)
class ErrorAnswer:
    request: int
    code: str
    message: str


class DriverError(Exception):
    """Why a driver call failed. Step failures are not errors: they are recorded on the node."""

    STORE, BUSY, UNKNOWN_PARSER, FIXED_TOO_LARGE, NO_SUCH_REQUEST = "store", "busy", "unknown_parser", "fixed_too_large", "no_such_request"

    def __init__(self, code: str, store_error: Optional[StoreError] = None):
        super().__init__(code if store_error is None else "%s: %s" % (code, store_error))
        self.code = code
        self.store_error = store_error


# ---------- internals ----------


@dataclass
class _Window:
    id: int
    range: Extent
    data: bytes


@dataclass
class _Reply:
    id: int
    result: Any  # a msg reply result


# Where a node's step state is between steps (rules 45 to 48): in the store, or in a context that is
# gone. A live state is given by its context's serial number instead.
_STORED, _LOST = "stored", "lost"


class _Run:
    __slots__ = ("state", "inbox", "error", "session", "refs", "open", "restarted", "last", "idle", "idle_bytes", "unserved", "output")

    def __init__(self):
        self.state = IDLE
        self.inbox: list = []
        self.error: Optional[Tuple[str, str]] = None
        self.session: Any = _STORED
        self.refs: Set[NodeRef] = set()  # given in earlier steps of a live session (rule 3)
        self.open: List[NodeRef] = []  # nodes this run opened and has not closed
        self.restarted = False  # started again after its live state was lost
        self.last: Any = None  # what the last step was given, to see a step that gets nowhere (rule 11a)
        self.idle = 0
        self.idle_bytes = 0  # what the windows of those steps had
        self.unserved: List[int] = []  # requests that need bytes that are not there yet, and those after them
        self.output: Optional[bytes] = None  # an output that cannot be checked before such bytes are there


@dataclass(frozen=True)
class _Link:
    parent: NodeRef
    request: int
    want_value: bool


class _Slot:
    __slots__ = ("ctx", "sent", "serial")

    def __init__(self, ctx, serial):
        self.ctx, self.sent, self.serial = ctx, False, serial


class _Lost(Exception):
    """The context that held the node's live state is gone."""


class Invalid(Exception):
    """An output the host rejects."""

    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code, self.message = code, message


def _internal(message: str) -> Invalid:
    return Invalid("internal", message)


class _Fx:
    """A child's fixed state once validated: ready (digest and, when not yet stored, its encoding) or
    the value of a node, read at commit because the child loads after the step (rule 5)."""

    __slots__ = ("digest", "value", "node")

    def __init__(self, digest=None, value=None, node=None):
        self.digest, self.value, self.node = digest, value, node


@dataclass
class _Frame:
    node: NodeRef
    depth: int
    step_pending: bool = True
    queue: Deque[NodeRef] = field(default_factory=deque)
    after: str = "again"


def refs_in(v: Any, out: list) -> None:
    if isinstance(v, NodeRef):
        out.append(v)
    elif isinstance(v, (list, tuple)):
        for x in v:
            refs_in(x, out)
    elif isinstance(v, PairMap):
        for k, x in v.pairs:
            refs_in(k, out)
            refs_in(x, out)


def _enc(v: Any) -> bytes:
    return cbor.encode(v)


def _dec(b: bytes) -> Any:
    return cbor.decode(b)


def _request_need(value: Any) -> Tuple[int, int]:
    """(id, number of answers needed) of a stored request."""
    if isinstance(value, list):
        rid = value[1] if len(value) > 1 and isinstance(value[1], int) else 0
        n = len(value[2]) if value and value[0] == "bytes" and len(value) > 2 and isinstance(value[2], list) else 1
        return rid, n
    return 0, 1


def _is_child_request(value: Any) -> bool:
    return isinstance(value, list) and bool(value) and value[0] == "child"


def _msg_end(e: tuple):
    return {"unknown": lambda: msg.Unknown(), "pending": lambda: msg.Pending(e[1] if len(e) > 1 else 0), "final": lambda: msg.Final(e[1] if len(e) > 1 else 0)}[e[0]]()


def _sha256(b: bytes) -> bytes:
    return hashlib.sha256(b).digest()


_CRC32C_TABLE: List[int] = []


def _crc32c(data: bytes, crc: int = 0) -> int:
    if not _CRC32C_TABLE:
        for i in range(256):
            c = i
            for _ in range(8):
                c = (c >> 1) ^ 0x82F63B78 if c & 1 else c >> 1
            _CRC32C_TABLE.append(c)
    c = crc ^ 0xFFFFFFFF
    t = _CRC32C_TABLE
    for b in data:
        c = t[(c ^ b) & 0xFF] ^ (c >> 8)
    return c ^ 0xFFFFFFFF


_CHUNK = 1 << 16


class _Ctx:
    """What validation knows about the step being checked."""

    __slots__ = ("node", "span", "parser", "given", "outstanding")

    def __init__(self, node, span, parser, given, outstanding):
        self.node, self.span, self.parser, self.given, self.outstanding = node, span, parser, given, outstanding


class Driver(DerefMixin, DeriveMixin, FieldsMixin, IdentifyMixin, StoppedMixin, HuntMixin):
    def __init__(self, store: Store, plugins: Plugins, sources: Sources, policy: Policy, config: Config = Config()):
        self.store = store
        self.plugins = plugins
        self.sources = sources
        self.policy = policy
        self.config = config
        self._runs: Dict[int, _Run] = {}
        self._contexts: Dict[tuple, _Slot] = {}
        self._serial = 0
        self._links: Dict[int, _Link] = {}
        self._value_waiters: Dict[int, List[Tuple[NodeRef, int]]] = {}
        self._deref_waiters: Dict[int, List[Tuple[NodeRef, DerefOwned]]] = {}
        self._pending_loads: List[NodeRef] = []
        self._ready: Deque[NodeRef] = deque()
        self._derived: Dict[int, Any] = {}
        self._kept: Dict[int, int] = {}  # how much output of which derived source is in memory, the one read last at the end
        self._kept_bytes = 0
        #: sources that are the bytes of others one after the other
        self._joined: Dict[int, Any] = {}
        #: sources that are one value over and over
        self._filled: Dict[int, Any] = {}
        #: sources that are read where a plugin says (mapped.py)
        self._maps = Maps()
        #: what the user gave beside the file, by name (``give``)
        self._gifts: Dict[str, list] = {}
        #: the derived sources by where their first input is
        self._derived_from: Dict[tuple, int] = {}  # the codec, the digest of the params and the inputs of a derived source: its id
        #: derived sources whose codec has the state, the least recently used first
        self._codec_sessions: List[int] = []
        self._scanner = None
        #: the stack of a parse that has stopped, and whether bytes that are not there yet were asked for (stopped.py)
        self._stopped: Optional[List[_Frame]] = None
        self._short = False
        self._init_views()
        self._init_hunt()
        self._window_cls = _Window
        self._deref_owned = lambda r: DerefOwned(r.id, r.node, list(r.path), r.op, r.load)
        self._msg_end_of = _msg_end

    # ---------- setup and answers ----------

    def give(self, name: str, spans: list) -> None:
        """Give parsers something beside their file, such as the updates before the one that is read (``earlier``). A parser
        whose manifest ``takes`` the name, and that has no fixed state of its own, gets it as its fixed state: a map with a list
        of spans for each name. So it is in the store which files a parse used. To be called before anything is opened."""
        self._gifts[name] = [Span(s.source, s.offset, s.length) for s in spans]

    def _given(self, parser: str) -> bytes:
        """The encoded fixed state of a parser that has none of its own: null, or what it takes of what was given."""
        takes = self.plugins.takes(parser) if self._gifts else ()
        pairs = [(n, self._gifts[n]) for n in sorted(self._gifts) if n in takes]
        return cbor.encode(cbor.PairMap(pairs) if pairs else None)

    def was_taken(self, name: str) -> bool:
        """Whether a parser has been opened that takes what was given under this name."""
        fixed = (cbor.decode(e) for e in self.store.fixed.values())
        return name in self._gifts and any(isinstance(v, cbor.PairMap) and any(k == name for k, _ in v.pairs) for v in fixed)

    def add_root(self, parser: str, fixed: Any, init_state: Any, span: Extent) -> NodeRef:
        """Create a root node as a thunk: it loads when ``load`` is called on it."""
        version = self.plugins.version(parser)
        if version is None:
            raise DriverError(DriverError.UNKNOWN_PARSER)
        if len(_enc(fixed)) > self.config.max_fixed_bytes:
            raise DriverError(DriverError.FIXED_TOO_LARGE)
        try:
            digest = self.store.fixed_put(fixed)
            from .store import ParserIdentity

            return self.store.thunk_add(None, ParserIdentity(parser, version, digest), init_state, span, True)
        except StoreError as e:
            raise DriverError(DriverError.STORE, e) from None

    def run_state(self, node: NodeRef) -> str:
        run = self._runs.get(node.id)
        if run is not None:
            return run.state
        try:
            v = self.store.node(node)
        except StoreError:
            return IDLE
        if v.failed:
            return FAILED
        return DONE if v.loaded else IDLE

    def provide(self, node: NodeRef, answer) -> None:
        """Hand a window or reply to a node that waits for it. The node runs on the next ``load``."""
        self._store_call(self.store.node, node)
        if isinstance(answer, WindowAnswer):
            inbound = _Window(answer.request, answer.range, bytes(answer.data))
        else:
            result = {
                SourceAnswer: lambda a: msg.SourceReply(a.source),
                SkippedAnswer: lambda a: msg.SkippedReply(a.available),
                ScanAnswer: lambda a: msg.ScanReply(a.offset),
                DigestAnswer: lambda a: msg.DigestReply(bytes(a.digest)),
                ErrorAnswer: lambda a: msg.ErrorReply(msg.StepError(a.code, a.message)),
            }[type(answer)](answer)
            inbound = _Reply(answer.request, result)
        rows = self._store_call(self.store.requests, node)
        if not any(rid == inbound.id for rid, _ in rows):
            raise DriverError(DriverError.NO_SUCH_REQUEST)
        self._run(node).inbox.append(inbound)

    @staticmethod
    def _store_call(f, *args):
        try:
            return f(*args)
        except StoreError as e:
            raise DriverError(DriverError.STORE, e) from None

    def unload(self, node: NodeRef) -> None:
        """Unload a node back to its thunk; run records of its subtree are dropped."""
        if self.run_state(node) == ACTIVE:
            raise DriverError(DriverError.BUSY)
        gone: List[int] = []
        self._store_call(self.store.walk, node, lambda n, _d: gone.append(n.id) or True)
        self._store_call(self.store.unload, node)
        self._runs.pop(node.id, None)
        self._forget(nid for nid in gone if nid != node.id)
        self._ready = deque(r for r in self._ready if r.id != node.id)

    def _forget(self, gone) -> None:
        """Drop the records of nodes that are gone."""
        for nid in gone:
            for table in (self._runs, self._links, self._value_waiters, self._deref_waiters):
                table.pop(nid, None)

    def _run(self, node: NodeRef) -> _Run:
        run = self._runs.get(node.id)
        if run is None:
            run = self._runs[node.id] = _Run()
        return run

    # ---------- the load loop ----------

    def load(self, root: NodeRef) -> str:
        """Load a node: run its steps, then each queued child and everything under it, depth first
        (rules 5 to 10), until the node is done, failed or waiting. Returns the node's state."""
        self._store_call(self.store.node, root)
        state = self.run_state(root)
        if self.stopped:
            return state
        if state == ACTIVE:
            raise DriverError(DriverError.BUSY)
        if state in (DONE, FAILED):
            return state
        # Nothing it waits for has arrived: running it again would only repeat its requests.
        if state == WAITING and not self._deliverable(root):
            return WAITING
        # An open node has no steps of its own: the node that builds it runs.
        if state == IDLE and self.store.thunk(root) is None:
            return IDLE
        stack: List[_Frame] = []
        self._start(stack, root, 0)
        self._drive(stack)
        return self.run_state(root)

    def load_all(self, root: NodeRef) -> str:
        """Load a node, then the unloaded nodes under it that the policy accepts, one at a time in
        ``Config.order`` (host-semantics rule 41): the nodes steps left as thunks and the optional children
        the policy skipped on the way. Each runs its own requested children by rule 6."""
        state = self.load(root)
        while not self.stopped and self._load_pass(root):
            pass
        return state

    def _load_pass(self, root: NodeRef) -> bool:
        """One walk over the tree under ``root`` that loads what it meets, visiting a node's children after
        the node has loaded. Returns whether to walk again: a load can add nodes where the walk has
        already been."""
        any_ = False
        breadth = self.config.order == BREADTH
        todo = deque([(0, root)])
        while todo:
            depth, n = todo.popleft()
            if n != root and self._wants_load(n, depth):
                self.load(n)
                if self.stopped or self.run_state(n) == IDLE:  # a load that leaves the node idle would be tried forever
                    return False
                any_ = True
            try:
                children = self.store.children(n)
            except StoreError:  # gone
                continue
            # A leaf has nothing to load.
            below = [(depth + 1, c) for c in children if self.store.child_count(c) or self.store.thunk(c) is not None]
            if breadth:
                todo.extend(below)
            else:
                todo.extendleft(reversed(below))
        return any_

    def _wants_load(self, n: NodeRef, depth: int) -> bool:
        if self.run_state(n) != IDLE or self.store.thunk(n) is None or n.id in self._gone:
            return False
        view = self.store.node(n)
        return view.required or self.policy.load_child(depth, view)

    def handle(self, ref: NodeRef, load: bool = True):
        """A node handle (rule 43): reads that load on access, or never load when ``load`` is false."""
        from .handle import NodeHandle

        return NodeHandle(self, ref, load)

    def unload(self, node: NodeRef) -> None:
        """Back to the thunk: the subtree is removed with what the driver knows of it. A later load parses it again."""
        if self.run_state(node) == ACTIVE:
            raise DriverError(DriverError.BUSY)
        gone: List[int] = []
        self.store.walk(node, lambda n, _d: gone.append(n.id) or True)
        self.store.unload(node)
        self._runs.pop(node.id, None)
        self._forget(nid for nid in gone if nid != node.id)
        self._ready = deque(n for n in self._ready if n.id != node.id)

    def resume(self) -> None:
        """Run the nodes that became deliverable since the last call (for example after ``source_changed``)."""
        self._drive([])

    def _frame(self, node: NodeRef, depth: int, queue, after: str) -> _Frame:
        return _Frame(node, depth, False, queue, after)

    def _link(self, child: NodeRef, parent: NodeRef, request: int, want_value: bool) -> None:
        self._links[child.id] = _Link(parent, request, want_value)

    @staticmethod
    def _reply_in(run: _Run, rid: int, result) -> None:
        run.inbox.append(_Reply(rid, result))

    def _drive(self, stack: List[_Frame]) -> None:
        if self.stopped:  # nothing goes on before the place where it stopped does
            return
        while True:
            if self._pending_loads:
                # A deref asked for these: they load on the frame that is running, before its next step.
                loads, self._pending_loads = self._pending_loads, []
                if stack:
                    stack[-1].queue.extend(loads)
                else:
                    self._start(stack, loads[0], 0)
                    stack[0].queue.extend(loads[1:])
            if not stack:
                if not self._ready:
                    break
                n = self._ready.popleft()
                if self.run_state(n) == WAITING and self._deliverable(n):
                    self._start(stack, n, 0)
                else:
                    continue
            f = stack[-1]
            node = f.node
            if f.step_pending:
                # What the last step asked for may have been read after the time was up: no plugin gets to see it.
                if self.halt is not None and self.halt():
                    self._stopped = stack
                    return
                end, children = self._run_step(node)
                if end == "stopped":
                    self._stopped = stack
                    return
                f.step_pending = False
                if end == "failed":
                    stack.pop()
                    self._finish(node, FAILED)
                else:
                    f.queue.extend(children)
                    f.after = {"again": "again", "wait": "park"}.get(end, "done")
                    if self._run(node).unserved:
                        self._stopped = stack
                        return
                continue
            if f.queue:
                child = f.queue.popleft()
                depth = f.depth + 1
                try:
                    view = self.store.node(child)
                except StoreError:
                    continue
                wanted = self.policy.load_child(depth, view)
                if (wanted or view.required) and self.run_state(child) == IDLE:
                    self._start(stack, child, depth)
                continue
            if f.after == "again":
                f.step_pending = True
            elif f.after == "park":
                if self._deliverable(node):
                    f.step_pending = True
                else:
                    stack.pop()
                    self._save_session(node)
                    self._run(node).state = WAITING
            else:
                stack.pop()
                self._finish(node, DONE)

    def _start(self, stack: List[_Frame], node: NodeRef, depth: int) -> None:
        self._run(node).state = ACTIVE
        stack.append(_Frame(node, depth))

    def _deliverable(self, node: NodeRef) -> bool:
        """Every outstanding request of the node has its answer in the inbox."""
        try:
            rows = self.store.requests(node)
        except StoreError:
            return False
        run = self._runs.get(node.id)
        inbox = run.inbox if run is not None else []
        if not rows:
            return False
        for rid, enc in rows:
            _, need = _request_need(_dec(enc))
            if sum(1 for i in inbox if i.id == rid) < need:
                return False
        return True

    def _finish(self, node: NodeRef, state: str) -> None:
        """The node has ended (or failed): tell whoever waits for it."""
        run = self._run(node)
        run.state = state
        run.inbox.clear()
        run.refs = set()
        run.open = []
        error = run.error
        if state == DONE:
            self._drop_requests(node, lambda _v: True)
        link = self._links.pop(node.id, None)
        if link is not None:
            if state == DONE:
                value = None
                if link.want_value:
                    try:
                        value = self.store.node(node).value
                    except StoreError:
                        value = None
                try:
                    consumed = self.store.node(node).span.length
                except (StoreError, AttributeError):
                    consumed = 0
                self._deposit(link.parent, link.request, msg.ChildReply(node, value, consumed))
            elif link.want_value:
                code, message = error or ("internal", "")
                self._deposit(link.parent, link.request, msg.ErrorReply(msg.StepError(code, message)))
            else:
                # A failed child the parent did not ask the value of: the parent is not told.
                try:
                    self.store.request_remove(link.parent, link.request)
                except StoreError:
                    pass
        if self.config.hunt:
            self._make_room(node)
        for asker, req in self._deref_waiters.pop(node.id, []):
            if state == DONE:
                r = self._run_deref(asker, req)
            else:
                code, message = error or ("internal", "node failed")
                r = msg.ErrorReply(msg.StepError(code, message))
            if r is not None:
                self._deposit(asker, req.id, r)
        for parent, request in self._value_waiters.pop(node.id, []):
            try:
                if state != DONE:
                    raise StoreError("failed")
                r = msg.ValueReply(self.store.node(node).value)
            except StoreError:
                r = msg.ErrorReply(msg.StepError("internal", "node failed"))
            self._deposit(parent, request, r)

    def _deposit(self, to: NodeRef, request: int, result) -> None:
        if not self.store.is_current(to):
            return
        state = self.run_state(to)
        if state in (DONE, FAILED):
            try:
                self.store.request_remove(to, request)
            except StoreError:
                pass
            return
        self._run(to).inbox.append(_Reply(request, result))
        if state == WAITING and self._deliverable(to):
            self._ready.append(to)

    def _drop_requests(self, node: NodeRef, pred: Callable[[Any], bool]) -> None:
        try:
            ids = [rid for rid, e in self.store.requests(node) if pred(_dec(e))]
        except StoreError:
            return
        for rid in ids:
            try:
                self.store.request_remove(node, rid)
            except StoreError:
                pass

    def _fail_node(self, node: NodeRef, code: str, message: str) -> None:
        """Record a failure on the node. The run loop finishes it."""
        self._drop_session(node)
        try:
            self.store.error_add(node, code, message)
            self.store.set_failed(node, True)
        except StoreError:
            pass
        self._fail_open(node)
        self._drop_requests(node, lambda v: not _is_child_request(v))
        self._run(node).error = (code, message)

    def _fail_open(self, node: NodeRef) -> None:
        """The nodes a failed run left open were cut too (rule 50)."""
        run = self._run(node)
        for n in run.open:
            self.store.set_failed(n, True)
        run.open = []

    def _past_end(self, span: Optional[Span]) -> bool:
        """Rule 23: the span reaches past the final end of its source."""
        if span is None:
            return False
        try:
            end = self.store.source(span.source).end
        except StoreError:
            return False
        return end[0] == "final" and span.offset + span.length > end[1]

    def _mark_past_end(self, n: NodeRef, span: Optional[Span]) -> None:
        if self._past_end(span):
            self.store.set_truncated(n, True)

    def _mark_truncated(self, node: NodeRef, on: bool) -> None:
        """Mark a node, and the nodes its run has open, as cut by the end of the source or not."""
        if self.store.node(node).truncated == on:
            return
        for n in [node] + self._run(node).open:
            self.store.set_truncated(n, on)

    # ---------- live state ----------

    def _take_session(self, node: NodeRef):
        """Ask the plugin for the live state of a node and end the session (rule 46): ``(state,)``, or
        ``None`` if the plugin does not give a state the host can keep."""
        run = self._run(node)
        serial = run.session
        if serial in (_STORED, _LOST):
            return None
        run.session = _LOST
        try:
            view = self.store.node(node)
            end = self.store.source(view.span.source).end
            key = (view.parser.id, view.parser.version, view.parser.fixed)
            ends = [msg.SourceEnd(view.span.source, _msg_end(end))]
            data, _ = self._call(key, node, view.span, view.parser.fixed, None, None, [], ends, self.config.budget, live=serial, save=True)
            out = msg.decode_output(data, self.config.limits)
        except (StoreError, CborError, Invalid, _Lost):
            return None
        if out.live or out.ops or out.requests or not isinstance(out.status, msg.Again):
            return None
        return (out.state,)

    def _save_session(self, node: NodeRef) -> None:
        """Move the live state of a node that pauses into the store. If that fails the state is lost, and
        the node starts again when it goes on."""
        got = self._take_session(node)
        if got is None:
            return
        run = self._run(node)
        refs: List[NodeRef] = []
        refs_in(got[0], refs)
        if not all(r == node or r in run.refs or self._in_subtree(r, node) for r in refs):
            return
        try:
            self.store.set_state(node, got[0])
        except (StoreError, CborError):
            return
        run.session = _STORED
        run.refs = set()

    def _drop_session(self, node: NodeRef) -> None:
        """The node ends here: the plugin can forget its state."""
        self._take_session(node)
        self._run(node).session = _STORED

    def _restart(self, node: NodeRef):
        """The live state of a running node is gone. Start the node again from its initial state, once
        (rule 47)."""
        if self._run(node).restarted:
            raise _internal("plugin trapped twice")
        gone: List[int] = []
        try:
            required = self.store.node(node).required
            self.store.walk(node, lambda n, _d: gone.append(n.id) or True)
            self.store.unload(node)
            self.store.set_required(node, required)
        except StoreError:
            raise _internal("plugin trapped twice") from None
        self._forget(nid for nid in gone if nid != node.id)
        run = self._runs[node.id] = _Run()
        run.state, run.restarted = ACTIVE, True
        return "again", []

    # ---------- one step ----------

    def _run_step(self, node: NodeRef):
        try:
            return self._try_step(node)
        except Invalid as inv:
            self._fail_node(node, inv.code, inv.message)
            return "failed", []

    def _try_step(self, node: NodeRef):
        if self.config.hunt and self._crowded(node):
            raise Invalid("limit", "the parse takes more memory than there is for a hunt")
        limits, budget = self.config.limits, self.config.budget
        try:
            view = self.store.node(node)
        except StoreError:
            raise _internal("stale node") from None
        if view.span is None:
            raise _internal("node has no span")
        span = view.span
        parser = view.parser
        session = self._run(node).session
        if session == _LOST:
            return self._restart(node)
        live = None if session == _STORED else session
        state = view.state if live is None else None
        try:
            fixed_value = self.store.fixed_get(parser.fixed)
        except KeyError:
            raise _internal("fixed state missing") from None
        try:
            th = self.store.thunk(node)
        except StoreError:
            th = None
        init = th.init_state if th is not None else None

        run = self._runs.get(node.id)
        inbox = list(run.inbox) if run is not None else []
        if sum(len(i.data) for i in inbox if isinstance(i, _Window)) > budget.bytes:
            raise Invalid("limit", "windows exceed the byte budget")
        # Nothing at all is only given behind the end of a source (``_serve_bytes``), and a parser would ask for it again and again.
        if self.config.hunt and any(isinstance(i, _Window) and not i.data and i.range.length for i in inbox):
            raise Invalid("truncated", "the source ends before the bytes that are needed")
        sources = [span.source]
        for i in inbox:
            if isinstance(i, _Window) and i.range.source not in sources:
                sources.append(i.range.source)
        ends = []
        for s in sources:
            try:
                row = self.store.source(s)
            except StoreError:
                raise _internal("unknown source") from None
            ends.append(msg.SourceEnd(s, _msg_end(row.end)))

        # References the step was given (rule 3): fixed state, state, initial state, replies, itself.
        given_list: List[NodeRef] = [node]
        refs_in(fixed_value, given_list)
        refs_in(state, given_list)
        if th is not None:
            refs_in(init, given_list)
        for i in inbox:
            if isinstance(i, _Reply):
                r = i.result
                if isinstance(r, msg.ChildReply):
                    given_list.append(r.node)
                    refs_in(r.value, given_list)
                elif isinstance(r, msg.DerefReply):
                    self._refs_in_result(r.result, given_list)
                elif isinstance(r, msg.ValueReply):
                    refs_in(r.value, given_list)
        given = set(given_list)
        if live is not None:
            given |= self._run(node).refs

        key = (parser.id, parser.version, parser.fixed)
        run = self._run(node)
        held, run.output = run.output, None
        if held is not None:
            out_bytes, serial = held, session
        else:
            try:
                out_bytes, serial = self._call(key, node, span, parser.fixed, fixed_value, state, inbox, ends, budget, live=live)
            except _Lost:
                return self._restart(node)
        try:
            out = msg.decode_output(out_bytes, limits)
        except CborError:
            raise _internal("malformed output") from None
        # From here on a node that fails also ends the session this output began or kept.
        self._run(node).session = serial if out.live else _STORED
        if out.live and (out.state is not None or isinstance(out.status, (msg.Done, msg.Failed))):
            raise _internal("live output with a state or an end")

        if held is None:
            self._check_progress(node, live, (span, state, init, inbox, ends), out)
        delivered = {i.id for i in inbox}
        try:
            outstanding = {rid for rid, _ in self.store.requests(node) if rid not in delivered}
        except StoreError:
            raise _internal("stale node") from None
        ctx = _Ctx(node, span, parser, given, outstanding)
        self._short = False
        try:
            plan = self._plan(ctx, out)
        except Invalid:
            if not self._short:
                raise
            # A fixed state whose bytes are not there yet: the output is checked again when they are.
            run = self._run(node)
            run.output, run.refs = out_bytes, given
            return "stopped", []
        if len(out.ops) > budget.ops:
            raise Invalid("limit", "more operations than the budget allows")
        result = self._commit(ctx, out, plan, delivered, inbox)
        run = self._run(node)
        if out.live:
            # Nodes under this one are always in its scope: only the others are remembered.
            run.refs = {r for r in given if not self._in_subtree(r, node)}
            if not self.config.reuse_contexts:
                self._save_session(node)
        else:
            run.refs = set()
        return result

    def _check_progress(self, node: NodeRef, live, given, out: msg.Output) -> None:
        """Rule 11a: a step given what the step before it was given, after a step that added nothing (no operation, no
        child), would add nothing again. With the state in the store that is certain at once; with a live state only after many such steps."""
        span, state, init, inbox, ends = given
        seen = (span, cbor.encode(state), cbor.encode(init), tuple(ends),
                tuple((i.id, i.range, hashlib.sha256(i.data).digest()) if isinstance(i, _Window) else repr(i) for i in inbox))
        run = self._run(node)
        added = out.ops or any(isinstance(r, msg.ChildReq) for r in out.requests)
        same = not added and seen == run.last
        run.idle = run.idle + 1 if same else 0
        run.idle_bytes = run.idle_bytes + sum(len(i.data) for i in inbox if isinstance(i, _Window)) if same else 0
        run.last = seen
        if run.idle >= (STUCK_STORED if live is None else STUCK_LIVE) or run.idle_bytes > self.config.stuck_bytes:
            raise Invalid("limit", "the parser is given the same again and gets nowhere")

    def _call(self, key, node, span, digest, fixed_value, state, inbox, ends, budget, live=None, save=False, inputs=None) -> Tuple[bytes, int]:
        """Call the plugin: the output and the serial number of the context that gave it. A trap drops the
        context and retries the same input once on a fresh one, unless the state was in the context
        (``live`` names it): then ``_Lost`` is raised."""
        if live is None and not self.config.reuse_contexts:
            self._contexts.pop(key, None)
        for _ in range(2):
            slot = self._contexts.get(key)
            if live is not None and (slot is None or slot.serial != live):
                raise _Lost()
            if slot is None:
                ctx = self.plugins.context(key[0])
                if ctx is None:
                    raise Invalid("unsupported", "no plugin for the parser")
                self._serial += 1
                slot = _Slot(ctx, self._serial)
            data = self._encode_input(node, span, digest, fixed_value, state, inbox, ends, budget, not slot.sent, live is not None, save, inputs)
            try:
                out = slot.ctx.step(data)
            except Trap:
                self._contexts.pop(key, None)
                if live is not None:
                    raise _Lost() from None
                continue
            slot.sent = True
            self._contexts[key] = slot
            return out, slot.serial
        raise _internal("plugin trapped twice")

    @staticmethod
    def _encode_input(node, span, digest, fixed_value, state, inbox, ends, budget, full: bool, live: bool, save: bool, inputs=None) -> bytes:
        windows, replies = [], []
        for i in inbox:
            if isinstance(i, _Window):
                windows.append(msg.Window(i.id, msg.Range(i.range.source, i.range.offset, i.range.length), i.data))
            else:
                replies.append(msg.Reply(i.id, i.result))
        fixed = msg.FixedFull(digest, fixed_value) if full else msg.FixedDigest(digest)
        return msg.encode_input(msg.Input(node, span, fixed, state, windows, replies, list(ends), budget, live, save, list(inputs) if inputs else None))

    # ---------- validation ----------

    def _in_subtree(self, r: NodeRef, root: NodeRef) -> bool:
        cur = r
        for _ in range(1_000_000):
            if cur.id == root.id:
                return self.store.is_current(r) and cur.generation == root.generation
            try:
                p = self.store.parent(cur)
            except StoreError:
                return False
            if p is None:
                return False
            cur = p
        return False

    def _allowed(self, ctx: _Ctx, r: NodeRef) -> bool:
        return self.store.is_current(r) and (r in ctx.given or self._in_subtree(r, ctx.node))

    def _check_refs(self, ctx: _Ctx, v: Any) -> None:
        refs: List[NodeRef] = []
        refs_in(v, refs)
        if not all(self._allowed(ctx, r) for r in refs):
            raise Invalid("scope", "reference the node was not given")

    def _target(self, ctx: _Ctx, t, locals_: Dict[int, Optional[NodeRef]], subtree_only: bool):
        if isinstance(t, msg.SelfNode):
            return ("e", ctx.node)
        if isinstance(t, msg.Local):
            if t.n in locals_:
                r = locals_[t.n]
                return ("l", t.n) if r is None else ("e", r)
            raise Invalid("scope", "local node not added earlier in this output")
        ok = self._in_subtree(t, ctx.node) if subtree_only else self._allowed(ctx, t)
        if ok:
            return ("e", t)
        raise Invalid("scope", "node outside the step's scope")

    def _resolve_fixed(self, ctx: _Ctx, src, child_parser: str) -> _Fx:
        cap = self.config.max_fixed_bytes

        def from_value(v) -> _Fx:
            e = _enc(v)
            if len(e) > cap:
                raise Invalid("limit", "fixed state over the size cap")
            return _Fx(_sha256(e), e)

        if isinstance(src, msg.Inherit):
            if child_parser == ctx.parser.id:
                return _Fx(ctx.parser.fixed, None)
            raise Invalid("scope", "inherit is only for the same parser")
        if isinstance(src, msg.Empty):
            e = self._given(child_parser)
            return _Fx(_sha256(e), None if e == b"\xf6" else e)
        if isinstance(src, msg.FromValue):
            self._check_refs(ctx, src.value)
            return from_value(src.value)
        if isinstance(src, msg.FromSpan):
            s = src.span
            if s.length > min(self.config.limits.string_bytes, cap):
                raise Invalid("limit", "fixed state span over the limit")
            data = self.read_range(s)
            if len(data) != s.length:
                raise Invalid("truncated", "fixed state span unreadable")
            return from_value(bytes(data))
        if isinstance(src, msg.FromProfile):
            e = self._profile_fixed(child_parser, src.name)
            if e is None:
                raise Invalid("unsupported", "unknown profile")
            if len(e) > cap:
                raise Invalid("limit", "fixed state over the size cap")
            return _Fx(_sha256(e), e)
        if not self._allowed(ctx, src.node):
            raise Invalid("scope", "fixed state node was not given")
        return _Fx(node=src.node)

    def _source_known(self, source: int, message: str) -> None:
        try:
            self.store.source(source)
        except StoreError:
            raise _internal(message) from None

    def _parsers_nest_too_deep(self, node: NodeRef) -> bool:
        """Rule 54: whether no more parsers may begin below the node. A hunt limits the levels of contents instead."""
        if self.config.hunt:
            return False
        begun = 0
        parent = self.store.parent(node)
        while parent is not None:  # the root does not count
            begun += self.store.begins(node)
            node, parent = parent, self.store.parent(parent)
        return begun >= self.config.parser_depth

    def _plan(self, ctx: _Ctx, out: msg.Output):
        limits = self.config.limits
        # Status rules (rules 2 and 18).
        new_ids: Set[int] = set()
        for r in out.requests:
            if r.id in ctx.outstanding or r.id in new_ids:
                raise _internal("duplicate request id")
            new_ids.add(r.id)
        status = out.status
        if isinstance(status, msg.Wait):
            if len(ctx.outstanding) + len(new_ids) == 0:
                raise _internal("wait with no outstanding request")
        elif isinstance(status, msg.Done) and status.consumed > ctx.span.length:
            raise _internal("consumed exceeds the span")
        self._check_refs(ctx, out.state)

        # Operations.
        ops: list = []
        # An existing node an ``at`` op named, or None for a node this output adds.
        locals_: Dict[int, Optional[NodeRef]] = {}
        run_open = self._run(ctx.node).open
        spans: Dict[int, Extent] = {}
        opened: Dict[int, int] = {}  # nodes this output opens: the length they have
        closed: Set[NodeRef] = set()
        shadow: Dict[tuple, bytes] = {}
        deep: Optional[bool] = None  # asked for once, and only when a parser is to begin

        def too_deep() -> bool:
            nonlocal deep
            if deep is None:
                deep = self._parsers_nest_too_deep(ctx.node)
            return deep

        for op in out.ops:
            if isinstance(op, msg.AddOp):
                parent = self._target(ctx, op.parent, locals_, True)
                self._check_refs(ctx, op.value)
                if op.local in locals_:
                    raise _internal("local node id used twice")
                locals_[op.local] = None
                shadow[("l", op.local)] = _enc(op.value)
                if op.span is not None:
                    self._source_known(op.span.source, "span names an unknown source")
                    spans[op.local] = op.span
                ops.append(("add", op.local, parent, op.kind, op.span, op.value))
            elif isinstance(op, msg.SetOp):
                node = self._target(ctx, op.node, locals_, True)
                self._check_refs(ctx, op.value)
                for p in op.path:
                    self._check_refs(ctx, p)
                if node in shadow:
                    cur = shadow[node]
                elif node[0] == "e":
                    try:
                        cur = _enc(self.store.node(node[1]).value)
                    except StoreError:
                        raise _internal("stale node") from None
                else:
                    raise _internal("local node has no value")
                try:
                    edited = edit_value(_dec(cur), list(op.path), op.value)
                except StoreError:
                    raise _internal("set path does not lead into the value") from None
                e = _enc(edited)
                try:
                    cbor.decode(e, limits)
                except CborError:
                    raise Invalid("limit", "value over the decode limits") from None
                shadow[node] = e
                ops.append(("set", node, list(op.path), op.value))
            elif isinstance(op, msg.ThunkOp):
                parent = self._target(ctx, op.parent, locals_, True)
                self._check_refs(ctx, op.init_state)
                self._source_known(op.span.source, "span names an unknown source")
                if op.local in locals_:
                    raise _internal("local node id used twice")
                locals_[op.local] = None
                shadow[("l", op.local)] = _enc(None)
                version = self.plugins.version(op.parser)
                if isinstance(op.fixed, msg.FromProfile) and not self._has_profile(op.parser, op.fixed.name):
                    version = None
                if version is None:
                    # A failed node, not a failed step.
                    ops.append(("missing", op.local, parent, ("unsupported", "no plugin for the parser " + op.parser), op.span, op.kind))
                    continue
                if op.init_state is None and too_deep():
                    ops.append(("missing", op.local, parent, TOO_DEEP, op.span, op.kind))
                    continue
                fixed = self._resolve_fixed(ctx, op.fixed, op.parser)
                ops.append(("thunk", op.local, parent, op.parser, version, fixed, op.init_state, op.span, op.required, op.kind))
            elif isinstance(op, msg.OverlayOp):
                target = self._target(ctx, op.target, locals_, False)
                by = self._target(ctx, op.by, locals_, False)
                self._check_refs(ctx, op.detail)
                self._source_known(ctx.span.source, "unknown source")
                ops.append(("overlay", op.kind, target, by, op.detail))
            elif isinstance(op, msg.ErrorOp):
                node = self._target(ctx, op.node, locals_, True)
                ops.append(("error", node, op.error))
            elif isinstance(op, msg.AtOp):
                parent = self._target(ctx, op.parent, locals_, True)
                if parent[0] != "e":
                    raise _internal("at names a child of a node added in this output")
                child = self.store.lookup(parent[1], [op.ordinal])
                if child is None:
                    raise Invalid("scope", "the node has no child with that ordinal")
                if op.local in locals_:
                    raise _internal("local node id used twice")
                locals_[op.local] = child
            elif isinstance(op, msg.OpenOp):
                if op.local not in spans:
                    raise _internal("open names no node with a span added in this output")
                if op.local in opened:
                    raise _internal("node opened twice")
                opened[op.local] = spans[op.local].length
                ops.append(("open", op.local))
            elif isinstance(op, msg.CloseOp):
                node = self._target(ctx, op.node, locals_, True)
                room = None
                if node[0] == "l":
                    room = opened.pop(node[1], None)
                elif node[1] not in closed and node[1] in run_open:
                    closed.add(node[1])
                    room = self.store.node(node[1]).span.length
                if room is None:
                    raise _internal("close of a node that is not open")
                if op.length > room:
                    raise _internal("close makes the span longer")
                ops.append(("close", node, op.length))
            else:  # EmitOp, HoleOp
                raise Invalid("unsupported", "emit and hole are for codecs")

        if isinstance(status, msg.Done) and (opened or len(closed) < len(run_open)):
            raise _internal("done with a node still open")

        # Requests.
        requests: list = []
        for req in out.requests:
            if isinstance(req, msg.ChildReq):
                self._check_refs(ctx, req.init_state)
                self._source_known(req.span.source, "span names an unknown source")
                parser, fixed = req.parser, req.fixed
                version = self.plugins.version(parser)
                if version is None and isinstance(fixed, msg.Empty):
                    # The name of a format can be that of a profile, which says what its parser opens with.
                    parser, fixed = self._profile_plugin(parser) or parser, msg.FromProfile(parser)
                    version = self.plugins.version(parser)
                if version is None:
                    requests.append(("no_child", req, ("unsupported", "no plugin for the parser " + req.parser), "unknown parser"))
                elif req.init_state is None and too_deep():
                    requests.append(("no_child", req, TOO_DEEP, TOO_DEEP[1]))
                else:
                    requests.append(("child", req, parser, version, self._resolve_fixed(ctx, fixed, parser)))
            elif isinstance(req, msg.DerefReq):
                if not self._allowed(ctx, req.node):
                    raise Invalid("scope", "deref of a reference the node was not given")
                requests.append(("plain", req))
            elif isinstance(req, msg.NodeValueReq):
                if not self._allowed(ctx, req.node):
                    raise Invalid("scope", "node_value of a reference the node was not given")
                requests.append(("plain", req))
            elif isinstance(req, msg.DeriveReq):
                self._check_refs(ctx, req.params)
                for i in req.inputs:
                    self._source_known(i.source, "derive names an unknown source")
                requests.append(("plain", req))
            elif isinstance(req, msg.ChildAtReq):
                requests.append(("plain", req))
            elif isinstance(req, msg.DerivedReq):
                if req.source not in self._derived and req.source not in self._joined and req.source not in self._filled and req.source not in self._maps.of:
                    raise _internal("derived names a source that is not derived")
                requests.append(("plain", req))
            elif isinstance(req, msg.BytesReq):
                for r in req.ranges:
                    self._source_known(r.source, "range names an unknown source")
                requests.append(("plain", req))
            elif self.config.hunt and isinstance(req, (msg.SweepReq, msg.JudgeReq, msg.StatsReq)):
                self._source_known(req.range.source, "range names an unknown source")
                if not inside(ctx.span, req.range):
                    raise Invalid("scope", {msg.SweepReq: "sweep of", msg.JudgeReq: "judge in", msg.StatsReq: "stats of"}[type(req)] + " a range outside the node's span")
                requests.append(("plain", req))
            elif self.config.hunt and isinstance(req, msg.ContentsReq):
                if not self._allowed(ctx, req.node):
                    raise Invalid("scope", "contents of a reference the node was not given")
                requests.append(("plain", req))
            elif isinstance(req, msg.HUNT_REQUESTS):  # spec/hunting.md
                raise Invalid("unsupported", "sweep, judge, stats and contents are only for a hunt")
            else:  # Skip, Scan, Digest, Identify
                self._source_known(req.range.source, "range names an unknown source")
                requests.append(("plain", req))

        # A fixed state taken from a node is that node's value after this output's operations,
        # because the child loads after the step commits (rule 5).
        cap = self.config.max_fixed_bytes

        def settle(fx: _Fx) -> None:
            if fx.node is None:
                return
            key = ("e", fx.node)
            if key in shadow:
                e = shadow[key]
            else:
                try:
                    e = _enc(self.store.node(fx.node).value)
                except StoreError:
                    raise _internal("stale node") from None
            if len(e) > cap:
                raise Invalid("limit", "fixed state over the size cap")
            fx.digest, fx.value, fx.node = _sha256(e), e, None

        for op in ops:
            if op[0] == "thunk":
                settle(op[5])
        for r in requests:
            if r[0] == "child":
                settle(r[4])
        return ops, requests

    # ---------- commit ----------

    def _commit(self, ctx: _Ctx, out: msg.Output, plan, delivered: Set[int], inbox: list):
        node = ctx.node
        # The inbox was consumed by this step: its requests are answered.
        for rid in delivered:
            try:
                self.store.request_remove(node, rid)
            except StoreError:
                pass
        run = self._runs.get(node.id)
        if run is not None:
            del run.inbox[: len(inbox)]
        try:
            return self._commit_rows(ctx, out, plan)
        except StoreError:
            raise _internal("store rejected a validated operation") from None

    def _commit_rows(self, ctx: _Ctx, out: msg.Output, plan):
        from .store import ParserIdentity

        node = ctx.node
        ops, requests = plan
        locals_: Dict[int, NodeRef] = {}

        def resolve(t):
            return t[1] if t[0] == "e" else locals_[t[1]]

        own = ParserIdentity(ctx.parser.id, ctx.parser.version, ctx.parser.fixed)
        for op in ops:
            tag = op[0]
            if tag == "add":
                _, local, parent, kind, span, value = op
                locals_[local] = self.store.node_add(resolve(parent), kind, span, own, value)
                self._mark_past_end(locals_[local], span)
            elif tag == "set":
                _, target, path, value = op
                self.store.set_value(resolve(target), path, value)
            elif tag == "thunk":
                _, local, parent, parser, version, fixed, init, span, required, kind = op
                digest = self._put_fixed(fixed)
                locals_[local] = self.store.thunk_add(resolve(parent), ParserIdentity(parser, version, digest), init, span, required, kind)
                self._mark_past_end(locals_[local], span)
            elif tag == "missing":
                _, local, parent, error, span, kind = op
                n = locals_[local] = self.store.node_add(resolve(parent), kind or "node", span, own, None)
                self._mark_past_end(n, span)
                self.store.error_add(n, *error)
                self.store.set_failed(n, True)
            elif tag == "overlay":
                _, kind, target, by, detail = op
                self.store.overlay_add(kind, resolve(target), resolve(by), detail, ctx.span.source, None)
            elif tag == "open":
                n = locals_[op[1]]
                self.store.set_loaded(n, False)
                self._run(node).open.append(n)
            elif tag == "close":
                n = resolve(op[1])
                self.store.set_span(n, replace(self.store.node(n).span, length=op[2]))
                self.store.set_loaded(n, True)
                self.store.set_truncated(n, self._past_end(self.store.node(n).span))
                self._run(node).open.remove(n)
            else:
                _, target, error = op
                self.store.error_add(resolve(target), error.code, error.message)
        if not out.live:
            self.store.set_state(node, out.state)

        children: List[NodeRef] = []
        early: List[Tuple[int, Any]] = []
        for preq in requests:
            if preq[0] == "no_child":
                # Recorded, or the node would not be seen to have its answer. What the parser makes of the answer need
                # not say why there is no child, so the node does.
                _, req, error, answer = preq
                self._record_request(node, req)
                self.store.error_add(node, *error)
                early.append((req.id, msg.ErrorReply(msg.StepError(error[0], answer))))
            elif preq[0] == "plain":
                self._record_request(node, preq[1])
                self._serve(node, preq[1])
            elif self._full and preq[1].kind in (FINDING, CONTENT):
                self._record_request(node, preq[1])
                early.append((preq[1].id, msg.ErrorReply(msg.StepError("limit", "the hunt has no memory left for more findings"))))
            else:
                _, req, parser, version, fixed = preq
                self._record_request(node, req)
                digest = self._put_fixed(fixed)
                child = self.store.thunk_add(node, ParserIdentity(parser, version, digest), req.init_state, req.span, req.required, req.kind)
                self._mark_past_end(child, req.span)
                self._links[child.id] = _Link(node, req.id, req.want_value)
                children.append(child)
        for rid, result in early:
            self._deposit(node, rid, result)

        status = out.status
        if isinstance(status, msg.Again):
            end = "again"
        elif isinstance(status, msg.Wait):
            end = "wait"
        elif isinstance(status, msg.Done):
            self.store.set_span(node, replace(ctx.span, length=status.consumed))
            self.store.set_loaded(node, True)
            end = "done"
        else:
            e = status.error
            self.store.error_add(node, e.code, e.message)
            self.store.set_failed(node, True)
            self._fail_open(node)
            self._drop_requests(node, lambda v: not _is_child_request(v))
            self._run(node).error = (e.code, e.message)
            self._run(node).unserved = []
            children = []
            self._pending_loads = []
            end = "failed"
        children.extend(self._pending_loads)
        self._pending_loads = []
        return end, children

    def _put_fixed(self, f: _Fx) -> bytes:
        if f.node is not None:
            raise _internal("fixed state not settled")
        if f.value is not None:
            try:
                v = cbor.decode(f.value)
            except CborError:
                raise Invalid("limit", "fixed state over the decode limits") from None
            self.store.fixed_put(v)
        return f.digest

    def _record_request(self, node: NodeRef, req) -> None:
        out = bytearray()
        msg.REQUEST.enc(out, req)
        try:
            v = cbor.decode(bytes(out))
        except CborError:
            raise _internal("request over the decode limits") from None
        self.store.request_add(node, v)

    # ---------- host primitives ----------

    def _available(self, r: Extent) -> int:
        """How many bytes of ``r`` exist now: the part below the source's end, or, for an unknown end,
        whatever the source can read."""
        try:
            end = self.store.source(r.source).end
        except StoreError:
            return 0
        if r.source in self._derived:
            return self._derived_available(r)
        if r.source in self._joined:
            have = 0
            for piece in self._pieces(r):
                n = self._available(piece)
                have += n
                if n != piece.length:
                    break
            return have
        if r.source in self._maps.of:
            return self._map_there(r)
        self._look(r)
        if end[0] in ("final", "pending"):
            return min(max(end[1] - r.offset, 0), r.length)
        return len(self.read_range(r))

    def _reach(self, r: Extent) -> int:
        """The same, for one who does not read the range next: what is decoded on the way is not kept."""
        return self._derived_reach(r) if r.source in self._derived else self._available(r)

    def _until(self, r: Extent) -> int:
        """Up to where a loop that reads parts of ``r`` may go: it sees itself where the output of a codec ends, and looking for
        that before would keep all of it."""
        return r.offset + (r.length if r.source in self._derived or r.source in self._maps.of else self._available(r))

    def _serve(self, node: NodeRef, req) -> None:
        """Answer a request the host can answer itself. Requests it cannot answer yet (bytes beyond a
        pending end) stay outstanding. One that needs bytes which are still to come stops the parse: what
        was found without them is thrown away, and it and the requests after it are answered by ``go_on``."""
        run = self._run(node)
        if not run.unserved:
            have = len(run.inbox)
            self._short = False
            self._answer(node, req)
            if not self._short:
                return
            del run.inbox[have:]
        run.unserved.append(req.id)

    def _answer(self, node: NodeRef, req) -> None:
        if isinstance(req, msg.NodeValueReq):
            self._answer_node_value(node, req.id, req.node)
        elif isinstance(req, msg.BytesReq):
            self._serve_bytes(node, req.id, [Span(r.source, r.offset, r.length) for r in req.ranges])
        elif isinstance(req, msg.SkipReq):
            self._deposit(node, req.id, msg.SkippedReply(self._reach(_extent(req.range))))
        elif isinstance(req, msg.ScanReq):
            self._deposit(node, req.id, msg.ScanReply(self._scan(req.pattern, _extent(req.range))))
        elif isinstance(req, msg.IdentifyReq):
            self._deposit(node, req.id, msg.ValueReply([list(x) for x in self.identify(req.name, _extent(req.range))]))
        elif isinstance(req, msg.DigestReq):
            d = (self._digest_once if self.config.hunt else self._digest)(req.algorithm, _extent(req.range))
            result = msg.DigestReply(d) if d is not None else msg.ErrorReply(msg.StepError("truncated", "range extends past the end of the source"))
            self._deposit(node, req.id, result)
        elif isinstance(req, msg.DerefReq):
            r = self._run_deref(node, DerefOwned(req.id, req.node, list(req.path), req.op, req.load))
            if r is not None:
                self._deposit(node, req.id, r)
        elif isinstance(req, msg.DeriveReq):
            if any(self._derived_depth(i.source) >= self.config.derived_depth for i in req.inputs):
                self._deposit(node, req.id, msg.ErrorReply(msg.StepError("limit", "derived sources nest too deep")))
                return
            sid, err = self._derive_create(req.codec, req.params, req.inputs)
            self._deposit(node, req.id, msg.SourceReply(sid) if err is None else msg.ErrorReply(msg.StepError("unsupported", err)))
        elif isinstance(req, msg.ChildAtReq):
            r = self.store.lookup(node, [req.ordinal])
            if r is not None and r != node:
                self._deposit(node, req.id, msg.ValueReply(r))
            else:
                self._deposit(node, req.id, msg.ErrorReply(msg.StepError("scope", "the node has no child with that ordinal")))
        elif isinstance(req, msg.HUNT_REQUESTS):
            self._deposit(node, req.id, self._answer_hunt(node, req))
        elif isinstance(req, msg.DerivedReq):
            e = self.derived_finish(req.source)
            if e is None:
                self._deposit(node, req.id, msg.ErrorReply(msg.StepError("internal", "the derived source did not finish")))
            else:
                err = msg.StepError(e.error[0], e.error[1]) if e.error is not None else None
                self._deposit(node, req.id, msg.DerivedReply(e.length, e.consumed, err))

    @staticmethod
    def _refs_in_result(result, out: list) -> None:
        """Every node reference a deref result holds, including those inside scalar leaves."""
        items = result.items if isinstance(result, msg.DerefList) else [result]
        for i in items:
            if isinstance(i, msg.DerefScalar):
                refs_in(i.value, out)
            elif isinstance(i, (msg.DerefArray, msg.DerefObject)):
                out.append(i.node)
                refs_in(i.value, out)
            elif isinstance(i, msg.DerefUnloaded):
                out.append(i.node)

    def _window_bytes_in_inbox(self, node: NodeRef) -> int:
        run = self._runs.get(node.id)
        return sum(len(i.data) for i in run.inbox if isinstance(i, _Window)) if run is not None else 0

    def _in_hole(self, source: int, at: int) -> bool:
        """Is this byte one that its codec could not produce? It never comes."""
        try:
            return any(h.offset <= at < h.offset + h.length for h in self.store.source(source).holes)
        except StoreError:
            return False

    def _serve_bytes(self, node: NodeRef, rid: int, ranges: List[Extent]) -> bool:
        """Deliver one window per range, tagged with the request id (rules 21 and 22). A range cut by a
        final end or a hole gives a short window; ranges beyond a pending or unknown end are not answered until the
        source grows; a range wholly beyond a final end can never be answered, so the node is marked
        truncated and keeps its request. All ranges are served or none."""
        plan: List[Tuple[Extent, int]] = []
        for r in ranges:
            # Decoding up to the range can be what finds the end of a derived source, so the end is looked at after it.
            have = self._available(r)
            try:
                end = self.store.source(r.source).end
            except StoreError:
                end = ("unknown",)
            if end[0] == "final":
                # A hunt that may decode no more ends a source that said it is longer. Its findings get nothing and end with that, or all of the hunt would
                # wait for them.
                if r.offset >= end[1] and r.length > 0 and not self.config.hunt:
                    self._try(self._mark_truncated, node, True)
                    return False
            elif have < r.length and not self._in_hole(r.source, r.offset + have):
                return False
            plan.append((r, have))
        self._try(self._mark_truncated, node, False)
        # Windows over the byte budget would make the step invalid: cut them short instead.
        self.sources.prefetch([replace(r, length=have) for r, have in plan])
        room = max(self.config.budget.bytes - self._window_bytes_in_inbox(node), 0)
        for r, have in plan:
            take = min(have, room)
            data = self.read_range(replace(r, length=take)) if take else b""
            room = max(room - len(data), 0)
            self._run(node).inbox.append(_Window(rid, r, bytes(data)))
        return True

    @staticmethod
    def _try(f, *args) -> None:
        try:
            f(*args)
        except StoreError:
            pass

    def _scan(self, pattern: bytes, r: Extent) -> Optional[int]:
        """The absolute offset of the first match of ``pattern`` in the available part of ``r``."""
        if not pattern:
            return r.offset
        end = self._until(r)
        overlap = len(pattern) - 1
        pos = r.offset
        while pos + len(pattern) <= end:
            if r.source in self._maps.of:
                pos = self._map_over(r.source, pos, end, pattern)
            want = min(_CHUNK + overlap, end - pos)
            data = self.read_range(replace(r, offset=pos, length=want))
            if len(data) < len(pattern):
                break
            i = data.find(pattern)
            if i >= 0:
                return pos + i
            advance = len(data) - overlap
            if advance <= 0 or len(data) < want:
                break
            pos += advance
        return None

    def _digest(self, algorithm: str, r: Extent) -> Optional[bytes]:
        """crc32 and crc32c as 4 bytes big-endian, sha256 as 32; ``None`` if the range is not all there."""
        known = self._derived_crc(r) if algorithm == "crc32" else None
        if known is not None:
            return known.to_bytes(4, "big")
        if self._until(r) < r.offset + r.length:
            return None
        crc, crcc, sha = 0, 0, hashlib.sha256()
        done = 0
        while done < r.length:
            n = min(_CHUNK, r.length - done)
            data = self.read_range(replace(r, offset=r.offset + done, length=n))
            if len(data) != n:
                return None
            if algorithm == "crc32":
                crc = zlib.crc32(data, crc)
            elif algorithm == "crc32c":
                crcc = _crc32c(data, crcc)
            else:
                sha.update(data)
            done += n
        if algorithm == "crc32":
            return crc.to_bytes(4, "big")
        if algorithm == "crc32c":
            return crcc.to_bytes(4, "big")
        return sha.digest()

    def source_changed(self, source: int) -> None:
        """A source's end state changed (it grew or became final): answer the bytes requests that were
        waiting for it. Call ``resume`` to run the nodes that can now go on."""
        waiting = [nid for nid, r in self._runs.items() if r.state == WAITING]
        for nid in waiting:
            try:
                node = self.store.node_ref(nid)
                rows = [_dec(e) for _, e in self.store.requests(node)]
            except StoreError:
                continue
            for row in rows:
                if not (isinstance(row, list) and len(row) == 3 and row[0] == "bytes" and isinstance(row[1], int) and isinstance(row[2], list)):
                    continue
                rid = row[1]
                ranges = [Span(*x) for x in row[2] if isinstance(x, list) and len(x) == 3]
                run = self._runs.get(nid)
                already = run is not None and any(i.id == rid for i in run.inbox)
                if not already and any(x.source == source for x in ranges) and self._serve_bytes(node, rid, ranges) and self._deliverable(node):
                    self._ready.append(node)

    def _answer_node_value(self, asker: NodeRef, request: int, target: NodeRef) -> None:
        def value():
            try:
                return self.store.node(target).value
            except StoreError:
                return None

        # A node cannot wait for itself, or for an ancestor that is waiting for it: those answer now
        # with the value committed so far.
        if self._in_subtree(asker, target):
            self._deposit(asker, request, msg.ValueReply(value()))
            return
        state = self.run_state(target)
        if state == DONE:
            self._deposit(asker, request, msg.ValueReply(value()))
        elif state == FAILED:
            self._deposit(asker, request, msg.ErrorReply(msg.StepError("internal", "node failed")))
        else:
            self._value_waiters.setdefault(target.id, []).append((asker, request))


def _extent(r: msg.Range) -> Extent:
    return Span(r.source, r.offset, r.length)
