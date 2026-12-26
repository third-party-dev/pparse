"""``deref``: reading a committed tree for a plugin or for the host (spec/step-contract.md,
"Reading trees"; host-semantics rules 30 to 40 and 43), the Python twin of ``pparse-core``'s
``driver/deref.rs``.

The walk reads rows only. When a path reaches an unloaded node and ``load`` is set, the walk reports
the node and the caller loads it (as a required child of the asker) and walks again.
"""

from __future__ import annotations

from dataclasses import dataclass
from itertools import islice
from typing import Any, List, Optional, Tuple

from . import cbor, msg
from .cbor import EncodedText, NodeRef, Span
from .store import StoreError

#: Objects with fewer children than this are looked at afresh; at most ``VIEWS`` views are kept.
VIEW_MIN, VIEWS = 32, 16

REPLY_CAP = 1 << 20  # an encoded deref reply is at most this long (a constant of the contract)

OBJECT, MEMBER, ARRAY, LEAF = "object", "member", "array", "leaf"


@dataclass
class DerefOwned:
    """A deref request kept while it waits for a node to load."""

    id: int
    root: NodeRef
    path: list
    op: Any
    load: bool


class _Load:
    """The walk needs this node loaded first."""

    def __init__(self, node: NodeRef):
        self.node = node


def _error(code: str, message: str) -> msg.ErrorReply:
    return msg.ErrorReply(msg.StepError(code, message))


def _answer(result):
    out = bytearray()
    msg.DEREF_RESULT.enc(out, result)
    if len(out) > REPLY_CAP:
        return _error("limit", "deref reply over 1 MiB: ask for a smaller slice")
    return msg.DerefReply(result)


class DerefMixin:
    """Mixed into ``Driver``: needs ``store``, ``run_state``, ``_in_subtree``, ``_deposit`` and ``load``."""

    def _role(self, n: NodeRef) -> str:
        try:
            kind = self.store.kind_of(n)
        except StoreError:
            return LEAF
        return kind if kind in (OBJECT, MEMBER, ARRAY) else LEAF

    def _value_node(self, n: NodeRef) -> Optional[NodeRef]:
        """The node a member stands for is its value child; every other node stands for itself."""
        if self._role(n) == MEMBER:
            return self.store.child_at(n, 0)
        return n

    def _top(self, n: NodeRef) -> NodeRef:
        while True:
            p = self.store.parent(n)
            if p is None:
                return n
            n = p

    def _in_scope(self, n: NodeRef, root: NodeRef, asker: Optional[NodeRef]) -> bool:
        """May a path that started at ``root`` for ``asker`` be at ``n``? (rule 31)"""
        return self._in_subtree(n, root) or asker is None or self._top(n) == self._top(asker)

    def _readable(self, n: NodeRef, start: NodeRef, asker: Optional[NodeRef]) -> bool:
        """Can the rows under ``n`` be read? A node made by a thunk or child request that the plugin did
        not require, and that no deref has opened, reads as unloaded even if something loaded it, so an
        answer does not depend on the load order (rule 36)."""
        try:
            v = self.store.node(n)
        except StoreError:
            return False
        if self.store.thunk(n) is None:
            return True
        exempt = n == start or (asker is not None and self._in_subtree(asker, n))
        if not v.required and not exempt:
            return False
        return self.run_state(n) != "idle"

    def _complete(self, n: NodeRef) -> bool:
        """The container is complete once the node that builds it has ended (rule 34)."""
        cur = n
        while True:
            if self.store.thunk(cur) is not None:
                truncated = self.store.node(cur).truncated
                return truncated or self.run_state(cur) in ("done", "failed")
            p = self.store.parent(cur)
            if p is None:
                return True
            cur = p

    def _init_views(self) -> None:
        #: views of the large objects read last: object id -> (stamp, view)
        self._views: dict = {}
        #: the nodes a ``supersedes`` overlay hides, and the ``Store.reshaped`` they were taken at
        self._hidden_at: Tuple[int, set] = (-1, set())

    def _hidden(self) -> set:
        if self._hidden_at[0] != self.store.reshaped:
            self._hidden_at = (self.store.reshaped, {o.target for o in self.store.overlays.values() if o.kind == "supersedes"})
        return self._hidden_at[1]

    def _view(self, obj: NodeRef) -> dict:
        """The resolved view of an object (rule 35): (member, value node) by encoded key, in document
        order; members an overlay hides are left out, and of two with the same key the last one is in.
        Views of large objects are kept until they can have changed."""
        count = self.store.child_count(obj)
        # New nodes only matter while the object can still get members.
        stamp = (obj, count, self.store.reshaped, None if self._complete(obj) else self.store.added())
        kept = self._views.get(obj.id)
        if kept is not None and kept[0] == stamp:
            return kept[1]
        hidden = self._hidden()
        view: dict = {}
        for m in self.store.children(obj):
            if self._role(m) != MEMBER:
                continue
            v = self.store.child_at(m, 0)
            if v is None or m in hidden or v in hidden:
                continue
            key = self.store.value_bytes(m)
            view.pop(key, None)
            view[key] = (m, v)
        if count >= VIEW_MIN:
            if len(self._views) >= VIEWS and obj.id not in self._views:
                self._views.clear()
            self._views[obj.id] = (stamp, view)
        return view

    def _page(self, obj: NodeRef, frm: int, count: int) -> list:
        view = self._view(obj)
        # A u64 count may be more than islice takes.
        return list(islice(view.values(), min(frm, len(view)), min(frm + count, len(view))))

    def _count(self, n: NodeRef) -> int:
        return len(self._view(n)) if self._role(n) == OBJECT else self.store.child_count(n)

    def _describe(self, n: NodeRef, start: NodeRef, asker: Optional[NodeRef]):
        v = self.store.node(n)
        if not self._readable(n, start, asker):
            return msg.DerefUnloaded(n, v.kind)
        role = self._role(n)
        if role == OBJECT:
            return msg.DerefObject(self._count(n), n, self._complete(n), v.value)
        if role == ARRAY:
            return msg.DerefArray(self._count(n), n, self._complete(n), v.value)
        return msg.DerefScalar(v.value)

    @staticmethod
    def _leaf_len(v) -> Optional[int]:
        if isinstance(v, str):
            return len(v)
        if isinstance(v, (bytes, bytearray)):
            return len(v)
        if isinstance(v, EncodedText):
            return len(v.raw)
        if isinstance(v, Span):
            return v.length
        return None

    def _content(self, n: NodeRef, start: NodeRef, asker: Optional[NodeRef]):
        """What was parsed from ``n`` (rule 32): the node, a ``_Load`` naming the node that has to load
        first, or None. A container is its own content. A leaf leads through its only child, and so on, to
        a container or to the last node a parser made; an entry with nothing but raw data has none."""
        parsed = False
        while True:
            if not self._readable(n, start, asker):
                return _Load(n)
            if self._role(n) != LEAF:
                return self._value_node(n)
            parsed = parsed or self.store.thunk(n) is not None
            if self.store.child_count(n) != 1:
                return n if parsed else None
            n = self.store.child_at(n, 0)

    def _deref_walk(self, asker: Optional[NodeRef], req: DerefOwned):
        """A reply result, or a ``_Load`` naming the unloaded node a ``load`` must wait for."""
        root = req.root
        missing = lambda: _answer(msg.DerefMissing())  # noqa: E731

        def unreached(n: NodeRef):
            if req.load:
                return _Load(n)
            return _answer(msg.DerefUnloaded(n, self.store.node(n).kind))

        cur = self._value_node(root)
        if cur is None:
            return missing()
        for step in req.path:
            if not self._readable(cur, root, asker):
                return unreached(cur)
            role = self._role(cur)
            if step is not None and role == LEAF:
                # A step into an entry goes on in what was parsed from it.
                inner = self._content(cur, root, asker)
                if isinstance(inner, _Load):
                    return unreached(inner.node)
                if inner is not None:
                    cur, role = inner, self._role(inner)
            if step is None:
                p = self.store.parent(cur)
                if p is None:
                    return missing()
                if self._role(p) == MEMBER:
                    p = self.store.parent(p)
                    if p is None:
                        return missing()
                if not self._in_scope(p, root, asker):
                    return _error("scope", "up step leaves the node's scope")
                cur = p
            elif isinstance(step, str) and role == OBJECT:
                found = self._view(cur).get(cbor.encode(step))
                if found is None:
                    return missing()
                cur = found[1]
            elif isinstance(step, int) and role == ARRAY:
                item = self.store.child_at(cur, step)
                if item is None:
                    return missing()
                cur = item
            else:
                return _error("unsupported", "step does not fit the node")
        if not self._readable(cur, root, asker):
            return unreached(cur)
        op = req.op
        if isinstance(op, tuple) and self._role(cur) == LEAF:
            inner = self._content(cur, root, asker)
            if isinstance(inner, _Load):
                return unreached(inner.node)
            cur = inner or cur
        role = self._role(cur)
        if op == "value":
            return _answer(self._describe(cur, root, asker))
        if op == "content":
            inner = self._content(cur, root, asker)
            if inner is None:
                return missing()
            if isinstance(inner, _Load):
                return unreached(inner.node)
            return _answer(self._describe(inner, root, asker))
        if op == "len":
            if role in (OBJECT, ARRAY):
                return _answer(msg.DerefLen(self._count(cur), self._complete(cur)))
            n = self._leaf_len(self.store.node(cur).value)
            if n is None:
                return _error("unsupported", "len of a leaf that has no length")
            return _answer(msg.DerefLen(n, True))
        name, frm, count = op
        if name == "keys":
            if role != OBJECT:
                return _error("unsupported", "keys of a node that is not an object")
            return _answer(msg.DerefList([msg.DerefScalar(self.store.node(m).value) for m, _ in self._page(cur, frm, count)]))
        if role == OBJECT:
            nodes = [v for _, v in self._page(cur, frm, count)]
        elif role == ARRAY:
            nodes = [self.store.child_at(cur, i) for i in range(frm, min(frm + count, self._count(cur)))]
        else:
            return _error("unsupported", "values of a leaf")
        return _answer(msg.DerefList([self._describe(n, root, asker) for n in nodes]))

    def _node_error(self, n: NodeRef) -> Tuple[str, str]:
        errs = self.store.errors(n)
        if errs:
            return errs[0][1].code, errs[0][1].message
        return "internal", "node failed"

    def _run_deref(self, asker: NodeRef, req: DerefOwned):
        """Answer a deref now, or register it to be answered when the node it needs has loaded
        (``None``). ``load`` makes the unloaded node a required child of the asker (rule 37)."""
        while True:
            r = self._deref_walk(asker, req)
            if not isinstance(r, _Load):
                return r
            x = r.node
            if self._in_subtree(asker, x):
                return _error("scope", "a node cannot wait for itself or an ancestor")
            self.store.set_required(x, True)
            state = self.run_state(x)
            if state == "idle":
                self._deref_waiters.setdefault(x.id, []).append((asker, req))
                self._pending_loads.append(x)
                return None
            if state in ("active", "waiting"):
                self._deref_waiters.setdefault(x.id, []).append((asker, req))
                return None
            if state == "failed":
                code, message = self._node_error(x)
                return _error(code, message)

    def read(self, root: NodeRef, path: list, op, load: bool = False):
        """The host's own read of a tree (rule 43), with no asker: a path may go anywhere. With ``load``
        an unloaded node on the path is loaded first, under the load policy; a node that cannot finish
        (it waits for bytes) is not waited for, and the answer is what is committed. Returns a
        ``msg.DerefResult``; raises ``DerefFailed`` for an error answer."""
        self.store.node(root)
        req = DerefOwned(0, root, list(path), op, load)
        while True:
            r = self._deref_walk(None, req)
            if isinstance(r, msg.DerefReply):
                return r.result
            if isinstance(r, msg.ErrorReply):
                raise DerefFailed(r.error.code, r.error.message)
            x = r.node
            self.store.set_required(x, True)
            if self.run_state(x) == "idle":
                self.load(x)
            state = self.run_state(x)
            if state == "failed":
                code, message = self._node_error(x)
                raise DerefFailed(code, message)
            if state != "done":
                req.load = False  # waiting or busy: answer what is committed


class DerefFailed(Exception):
    """A deref the host cannot answer: the error code and message of the answer."""

    def __init__(self, code: str, message: str):
        super().__init__("%s: %s" % (code, message))
        self.code, self.message = code, message
