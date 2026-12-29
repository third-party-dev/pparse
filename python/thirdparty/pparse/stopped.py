"""A parse that stops because its file is not all there yet, and goes on later, also in another process (spec/store-dump.md, "A parse
that has stopped"). The twin of ``pparse-core``'s ``driver/stopped.rs``.

Nothing is guessed when bytes are missing: the answer that needed them is thrown away, and the whole parse stops where it is, with its
stack. So a parse that went on gives the same nodes, in the same order, as one that never stopped."""

from __future__ import annotations

import hashlib
from collections import deque
from typing import Any, List, Optional, Tuple

from . import cbor, msg
from .cbor import CborError, NodeRef, Span
from .store import StoreError

#: A file of at most this many bytes is compared whole.
WHOLE = 1 << 20
#: Of a larger one, this many stretches of this many bytes, evenly spread, the first and the last bytes among them.
STRETCHES, STRETCH = 16, 1 << 16
AGAIN, WAIT, DONE = "again", "wait", "done"
_AFTER = {"again": AGAIN, "park": WAIT, "done": DONE}
_BEFORE = {v: k for k, v in _AFTER.items()}


class CannotGoOn(Exception):
    """Why a parse that has stopped cannot go on."""


DAMAGED = "the dump is damaged"


def stretches(length: int) -> List[Tuple[int, int]]:
    """What of the first ``length`` bytes of a file is compared."""
    if length <= WHOLE:
        return [(0, length)]
    return [(i * (length - STRETCH) // (STRETCHES - 1), STRETCH) for i in range(STRETCHES)]


def _list(v: Any, n: Optional[int] = None) -> list:
    if not isinstance(v, (list, tuple)) or n is not None and len(v) != n:
        raise CannotGoOn(DAMAGED)
    return list(v)


def _uint(v: Any) -> int:
    if type(v) is not int or not 0 <= v < 1 << 64:
        raise CannotGoOn(DAMAGED)
    return v


def _is(v: Any, kind: type) -> Any:
    if not isinstance(v, kind):
        raise CannotGoOn(DAMAGED)
    return v


def settings(store) -> Tuple[NodeRef, str, Optional[int], int]:
    """The root, the load order, the depth and the substeps of the parse that a store has stopped."""
    if store.stopped is None:
        raise CannotGoOn("the parse that the dump is of has not stopped: there is nothing to go on with")
    root, order, depth, substeps = _list(_list(cbor.decode(store.stopped), 9)[0], 4)
    if order not in ("breadth", "depth") or not store.is_current(_is(root, NodeRef)):
        raise CannotGoOn(DAMAGED)
    return root, order, None if depth is None else _uint(depth), _uint(substeps)


def files(store) -> List[Tuple[int, str, int, int, list]]:
    """The files of a parse that has stopped, that of the parse first: id, unipath, length, how much was there, and the digests of
    what is compared."""
    out = []
    for f in _list(_list(cbor.decode(store.stopped), 9)[2]):
        sid, there, digests = _list(f, 3)
        try:
            row = store.source(_uint(sid))
        except StoreError:
            raise CannotGoOn(DAMAGED) from None
        if row.kind != "file" or row.end[0] != "final" or _uint(there) > row.end[1]:
            raise CannotGoOn(DAMAGED)
        out.append((sid, row.unipath, row.end[1], there, [bytes(_is(d, bytes)) for d in _list(digests)]))
    if not out or {s[0] for s in out} != {i for i, r in store.sources.items() if r.kind == "file"}:
        raise CannotGoOn(DAMAGED)
    return out


class StoppedMixin:
    """Mixed into ``Driver``. ``_stopped`` is the stack where the parse stopped, or ``None``."""

    @property
    def stopped(self) -> bool:
        """Whether the parse has stopped because bytes of a file are not there yet (``Sources.missing``)."""
        return self._stopped is not None

    def _look(self, r: Span) -> None:
        """Bytes of a file are about to be used: note if they are not there yet."""
        if self.sources.missing(r):
            self._short = True

    def go_on(self) -> bool:
        """More of the file is there: answer what the parse stopped at, and go on. Whether it went on to its end; the rest of the
        tree is loaded by ``load_all``."""
        stack = self._stopped
        if stack is None:
            return True
        node = stack[-1].node
        run = self._run(node)
        todo, run.unserved = run.unserved, []
        for rid in todo:
            encoded = dict(self.store.requests(node)).get(rid)
            if encoded is not None:
                self._serve(node, msg.REQUEST.dec(cbor.Reader(encoded)))
        if run.unserved:
            return False
        self._stopped = None
        self._drive(stack)
        return self._stopped is None

    # ---------- into the store ----------

    def freeze(self, root: NodeRef) -> None:
        """Put into the store what a new process needs to go on, so that a dump has it."""
        if self._stopped is None:
            return
        for nid in sorted(self._runs):
            if isinstance(self._runs[nid].session, int):
                self._save_session(self.store.node_ref(nid))
        frames = [[f.node, f.depth, _AFTER[f.after], list(f.queue)] for f in self._stopped]
        runs = []
        for nid in sorted(self._runs):
            run = self._runs[nid]
            if run.state in ("active", "waiting"):
                inbox: list = []
                for i in run.inbox:
                    if isinstance(i, self._window_cls):
                        if not inbox or inbox[-1] != [i.id, None]:
                            inbox.append([i.id, None])
                    else:
                        out = bytearray()
                        msg.REPLY_RESULT.enc(out, i.result)
                        inbox.append([i.id, cbor.decode(bytes(out))])
                runs.append([self.store.node_ref(nid), run.state == "waiting", run.session == "lost", run.restarted, list(run.open), inbox, list(run.unserved), run.output])
        links = [[NodeRef(nid, self.store.node_ref(nid).generation), k.parent, k.request, k.want_value] for nid, k in sorted(self._links.items())]
        waits = [[self.store.node_ref(nid), asker, rid] for nid in sorted(self._value_waiters) for asker, rid in self._value_waiters[nid]]
        waits += [[self.store.node_ref(nid), asker, req.id] for nid in sorted(self._deref_waiters) for asker, req in self._deref_waiters[nid]]
        used = {n.parser.id for n in map(self.store.node, self.store.alive())}
        used |= {self.store.thunk(self.store.node_ref(nid)).parser.id for nid in self.store.thunks}
        used |= {r.codec for r in self._derived.values()} | {m.key[0] for m in self._maps.of.values()}
        plugins = [[p, self.plugins.version(p)] for p in sorted(used) if self.plugins.version(p) is not None]
        found = []
        for sid, row in sorted(self.store.sources.items()):
            if row.kind == "file":
                there = self.sources.there(sid)
                there = row.end[1] if there is None else there
                found.append([sid, there, [hashlib.sha256(self.sources.read_up_to(Span(sid, o, n))).digest() for o, n in stretches(there)]])
        given = [[k, list(v)] for k, v in sorted(self._gifts.items())]
        config = [root, self.config.order, self.policy.depth, self.config.budget.substeps]
        self.store.stopped = cbor.encode([config, given, found, plugins, frames, runs, links, waits, list(self._ready)])

    # ---------- and out of it ----------

    def thaw(self) -> NodeRef:
        """Take from the store what ``freeze`` put there. The sources of its files are there already. The root of the parse is
        given back; ``go_on`` goes on."""
        root = settings(self.store)[0]
        try:
            self._thaw()
        except (CborError, StoreError, KeyError, ValueError, TypeError, IndexError):
            raise CannotGoOn(DAMAGED) from None
        self.store.stopped = None
        return root

    def _thaw(self) -> None:
        store = self.store
        _, given, _, plugins, frames, runs, links, waits, ready = _list(cbor.decode(store.stopped), 9)

        def ref(v) -> NodeRef:
            if not store.is_current(_is(v, NodeRef)):
                raise CannotGoOn(DAMAGED)
            return v

        for p in _list(plugins):
            name, version = (_is(x, str) for x in _list(p, 2))
            here = self.plugins.version(name)
            if here is None:
                raise CannotGoOn("the parse was made with the plugin %s, which is not here" % name)
            if here != version:
                raise CannotGoOn("the parse was made with the plugin %s %s, and here it is %s" % (name, version, here))
        for g in _list(given):
            name, spans = _list(g, 2)
            self._gifts[_is(name, str)] = [_is(s, Span) for s in _list(spans)]
        self._adopt_sources()
        for f in _list(runs):
            node, waiting, lost, restarted, opened, inbox, unserved, output = _list(f, 8)
            run = self._run(ref(node))
            run.state = "waiting" if _is(waiting, bool) else "active"
            run.session = "lost" if _is(lost, bool) else "stored"
            run.restarted = _is(restarted, bool)
            run.open = [ref(n) for n in _list(opened)]
            run.unserved = [_uint(i) for i in _list(unserved)]
            run.output = None if output is None else bytes(_is(output, bytes))
            rows = dict(store.requests(node))
            for i in _list(inbox):
                rid, result = _list(i, 2)
                if result is not None:
                    self._reply_in(run, _uint(rid), msg.REPLY_RESULT.dec(cbor.Reader(cbor.encode(result))))
                    continue
                req = msg.REQUEST.dec(cbor.Reader(rows[rid]))
                if not isinstance(req, msg.BytesReq):
                    raise CannotGoOn(DAMAGED)
                self._short = False
                if not self._serve_bytes(node, rid, [Span(r.source, r.offset, r.length) for r in req.ranges]) or self._short:
                    raise CannotGoOn(DAMAGED)
        stack = []
        for f in _list(frames):
            node, depth, after, queue = _list(f, 4)
            if self.run_state(ref(node)) != "active" or any(node == s.node for s in stack):
                raise CannotGoOn(DAMAGED)
            stack.append(self._frame(node, _uint(depth), deque(ref(n) for n in _list(queue)), _BEFORE[after]))
        if not stack or len(stack) != sum(r.state == "active" for r in self._runs.values()):
            raise CannotGoOn(DAMAGED)
        top = self._run(stack[-1].node)
        if (top.output is None) == (not top.unserved):  # it stopped at the one or at the other
            raise CannotGoOn(DAMAGED)
        stack[-1].step_pending = top.output is not None
        for k in _list(links):
            child, parent, request, want = _list(k, 4)
            self._link(ref(child), ref(parent), _uint(request), _is(want, bool))
        for w in _list(waits):
            target, asker, rid = _list(w, 3)
            req = msg.REQUEST.dec(cbor.Reader(dict(store.requests(ref(asker)))[rid]))
            if isinstance(req, msg.NodeValueReq):
                self._value_waiters.setdefault(ref(target).id, []).append((asker, rid))
            elif isinstance(req, msg.DerefReq):
                self._deref_waiters.setdefault(ref(target).id, []).append((asker, self._deref_owned(req)))
            else:
                raise CannotGoOn(DAMAGED)
        self._ready = deque(ref(n) for n in _list(ready))
        self._stopped = stack
