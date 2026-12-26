"""The user-facing node handle (host-semantics rule 43): value, path, len, keys and values accesses that
resolve like ``deref`` and, on a loading handle, load an unloaded node they reach before answering.

A load is synchronous and limited by the driver's policy. It never blocks: a node that cannot finish
because the source is short stays waiting, and the access answers what is committed (``complete`` is
false). ``peek()`` gives a handle that never loads and reports ``Unloaded`` for what it cannot see.
"""

from __future__ import annotations

from typing import Any, List, Optional

from . import msg
from .cbor import NodeRef


class Unloaded:
    """A node that is not loaded: what a peek handle reports (and a loading handle, if the load cannot finish)."""

    def __init__(self, ref: NodeRef, kind: str):
        self.ref, self.kind = ref, kind

    def __repr__(self):
        return "Unloaded(%r, %r)" % (self.ref, self.kind)

    def __eq__(self, other):
        return isinstance(other, Unloaded) and (self.ref, self.kind) == (other.ref, other.kind)


class Missing(KeyError):
    """No such key or index (yet, if the container is incomplete)."""


class NodeHandle:
    def __init__(self, driver, ref: NodeRef, load: bool = True):
        self.driver, self.ref, self.loads = driver, ref, load

    def peek(self) -> "NodeHandle":
        """The same node, read without ever loading."""
        return NodeHandle(self.driver, self.ref, False)

    def _read(self, path, op):
        return self.driver.read(self.ref, list(path), op, self.loads)

    def _item(self, item) -> Any:
        if isinstance(item, msg.DerefScalar):
            return item.value
        if isinstance(item, (msg.DerefArray, msg.DerefObject)):
            return NodeHandle(self.driver, item.node, self.loads)
        if isinstance(item, msg.DerefUnloaded):
            return Unloaded(item.node, item.kind)
        raise ValueError(item)

    def value(self, *path) -> Any:
        """A scalar leaf's value; a handle for a container; ``Unloaded`` for a node that is not loaded.
        Raises ``Missing`` where nothing is."""
        r = self._read(path, "value")
        if isinstance(r, msg.DerefMissing):
            raise Missing(path)
        return self._item(r)

    def content(self, *path) -> Any:
        """What was parsed from the node: from an archive's entry, the document in it (a handle, or the
        value of a scalar). Raises ``Missing`` for an entry that has only raw data. A longer path goes
        through by itself: ``archive.value(3, "key")`` reads the document of entry 3."""
        r = self._read(path, "content")
        if isinstance(r, msg.DerefMissing):
            raise Missing(path)
        return self._item(r)

    def about(self, *path) -> Any:
        """The value of a container node itself: what its parser says about it (the pickle parser says
        ``"tuple"`` or ``"call"``, for example), usually None. A leaf's value is ``value``."""
        r = self._read(path, "value")
        if isinstance(r, msg.DerefMissing):
            raise Missing(path)
        return r.value if isinstance(r, (msg.DerefArray, msg.DerefObject)) else None

    def path(self, *steps) -> "NodeHandle":
        """A handle at the end of a path (keys, indexes, ``None`` for the parent), for containers."""
        v = self.value(*steps)
        if isinstance(v, NodeHandle):
            return v
        raise TypeError("the path does not end at a container")

    def len(self, *path) -> int:
        """Items so far of a container, code points of text, bytes of bytes or of a span."""
        return self._len(path)[0]

    def complete(self, *path) -> bool:
        """Is the container finished? False while its node is still being parsed (or waiting)."""
        return self._len(path)[1]

    def _len(self, path):
        r = self._read(path, "len")
        if isinstance(r, msg.DerefMissing):
            raise Missing(path)
        if isinstance(r, msg.DerefUnloaded):
            return 0, False
        return r.len, r.complete

    def keys(self, *path, start: int = 0, count: Optional[int] = None) -> List[Any]:
        r = self._read(path, ("keys", start, (1 << 64) - 1 if count is None else count))
        if isinstance(r, msg.DerefMissing):
            raise Missing(path)
        return [i.value for i in r.items]

    def values(self, *path, start: int = 0, count: Optional[int] = None) -> List[Any]:
        r = self._read(path, ("values", start, (1 << 64) - 1 if count is None else count))
        if isinstance(r, msg.DerefMissing):
            raise Missing(path)
        return [self._item(i) for i in r.items]
