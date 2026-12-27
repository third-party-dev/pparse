"""The fields step: where the value of a node was read (spec/fields.md). Nothing of it goes into the store. The twin of the
Rust driver's ``fields.rs``."""

from __future__ import annotations

import hashlib
from dataclasses import dataclass
from typing import Any, List, Optional, Tuple

from . import cbor, msg
from .cbor import CborError, NodeRef, PairMap, Span
from .store import StoreError

#: How many steps it may take, and how many bytes it may read and search in all of them.
FIELDS_STEPS = 16
FIELDS_BYTES = 1 << 20
FIELDS_SCAN = 256 << 20
#: The most fields of one node, and the longest name of one in bytes.
MOST_FIELDS = 4096
LONGEST_NAME = 200


@dataclass(frozen=True)
class Field:
    """Some bytes, and what they gave: ``path`` is where it is in the node's value, None for bytes that are in no value."""

    name: str
    path: Optional[list]
    span: Span


class NoFields(Exception):
    """Why there are no fields: unsupported, unloaded, unknown, limit, trap or invalid."""

    @property
    def reason(self) -> str:
        return self.args[0]


def is_question(state: Any) -> bool:
    return isinstance(state, list) and len(state) >= 5 and state[0] == "fields" and isinstance(state[1], int) and isinstance(state[2], str)


def leads(value: Any, path: list) -> bool:
    """Whether a value has something at a path."""
    for step in path:
        if isinstance(value, PairMap) and isinstance(step, str):
            found = [v for k, v in value.pairs if isinstance(k, str) and k == step]
            if not found:
                return False
            value = found[0]
        elif isinstance(value, list) and isinstance(step, int):
            if step >= len(value):
                return False
            value = value[step]
        else:
            return False
    return True


def _inside(r, space: Span) -> bool:
    return r.source == space.source and r.offset >= space.offset and r.offset + r.length <= space.offset + space.length


def _path(p) -> bool:
    return p is None or (
        isinstance(p, list) and bool(p) and all(isinstance(x, str) or (type(x) is int and 0 <= x < 1 << 64) for x in p)
    )


def checked(answer: Any, value: Any, space: Span) -> List[Field]:
    """What the plugin answered, if it fits the node."""
    if answer is None:
        raise NoFields("unknown")
    if not isinstance(answer, list):
        raise NoFields("invalid")
    if len(answer) > MOST_FIELDS:
        raise NoFields("limit")
    out = []
    for item in answer:
        good = (
            isinstance(item, list) and len(item) == 3 and type(item[0]) is str and 1 <= len(item[0].encode()) <= LONGEST_NAME
            and _path(item[1]) and isinstance(item[2], Span) and item[2].length > 0 and _inside(item[2], space)
            and (item[1] is None or leads(value, item[1]))
        )
        if not good:
            raise NoFields("invalid")
        out.append(Field(item[0], item[1], item[2]))
    return out


class FieldsMixin:
    def owner(self, node: NodeRef) -> Optional[Tuple[NodeRef, int]]:
        """The node whose parser made this one, and how far it is above it."""
        depth = 0
        try:
            while node is not None:
                if self.store.thunk(node) is not None:
                    return node, depth
                node = self.store.parent(node)
                depth += 1
        except StoreError:
            pass
        return None

    def fields(self, node: NodeRef) -> List[Field]:
        """Where the value of a node was read; raises ``NoFields``."""
        found = self.owner(node)
        if found is None:
            raise NoFields("unsupported")
        owner, depth = found
        row = self.store.node(owner)
        if row.span is None or not self.plugins.fields(row.parser.id):
            raise NoFields("unsupported")
        if self.run_state(owner) not in ("done", "failed"):
            raise NoFields("unloaded")
        ctx = None
        try:
            fixed = self.store.fixed_get(row.parser.fixed)
            ctx = self.plugins.probe_context(row.parser.id)
            if ctx is None:
                raise NoFields("unsupported")
            return self._ask_fields(ctx, fixed, row.span, depth, self.store.node(node))
        except KeyError:
            raise NoFields("unsupported") from None
        finally:
            if hasattr(ctx, "close"):
                ctx.close()

    def _ask_fields(self, ctx, fixed, space: Span, depth: int, n) -> List[Field]:
        from .driver import Trap

        digest = hashlib.sha256(cbor.encode(fixed)).digest()
        state = ["fields", depth, n.kind, n.span, n.value]
        end = self.store.source(space.source).end
        end = msg.Final(end[1]) if end[0] == "final" else msg.Pending(end[1]) if end[0] == "pending" else msg.Unknown()
        windows, replies = [], []
        read = searched = 0
        for step in range(FIELDS_STEPS):
            delivery = msg.FixedFull(digest, fixed) if step == 0 else msg.FixedDigest(digest)
            budget = msg.Budget((1 << 64) - 1, 1 << 20, 1 << 24)
            data = msg.encode_input(msg.Input(NodeRef(1, 0), space, delivery, state, windows, replies, [msg.SourceEnd(space.source, end)], budget))
            try:
                raw = ctx.step(data)
            except Trap:
                raise NoFields("trap") from None
            try:
                out = msg.decode_output(raw)
            except CborError:
                raise NoFields("invalid") from None
            if out.live or out.ops:
                raise NoFields("invalid")
            if isinstance(out.status, msg.Done) and not out.requests:
                return checked(out.state, n.value, space)
            if not isinstance(out.status, msg.Wait):
                raise NoFields("invalid")
            # All are looked at before one is served.
            for r in out.requests:
                if not isinstance(r, (msg.BytesReq, msg.ScanReq)):
                    raise NoFields("invalid")
                for x in r.ranges if isinstance(r, msg.BytesReq) else [r.range]:
                    if not _inside(x, space):
                        raise NoFields("invalid")
                    if isinstance(r, msg.BytesReq):
                        read += x.length
                    else:
                        searched += x.length
                    if read > FIELDS_BYTES or searched > FIELDS_SCAN:
                        raise NoFields("limit")
            windows, replies = [], []
            for r in out.requests:
                if isinstance(r, msg.BytesReq):
                    windows.extend(msg.Window(r.id, x, self.read_range(Span(x.source, x.offset, x.length))) for x in r.ranges)
                else:
                    x = r.range
                    replies.append(msg.Reply(r.id, msg.ScanReply(self._scan(r.pattern, Span(x.source, x.offset, x.length)))))
            state = out.state
        raise NoFields("limit")
