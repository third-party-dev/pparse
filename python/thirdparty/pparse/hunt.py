"""What the host does for a hunt (spec/hunting.md): ``sweep`` finds tags in a range, ``judge`` asks the plugins about them, ``stats`` counts bytes. The twin of the Rust
driver's ``hunt.rs``."""

from __future__ import annotations

from collections import Counter
from struct import pack
from typing import Callable, List, NamedTuple, Optional

from . import cbor, msg
from .cbor import CborError, Span
from .contents import CONTENT, FINDING, ContentsMixin, Inside
from .matcher import WORK, Hit, Matcher
from .store import StoreError

#: Blocks in one reply to ``stats``, and what is read at once for it.
MAX_BLOCKS = 256
PIECE = 1 << 18


class Swept(NamedTuple):
    matcher: Matcher
    hits: List[Hit]
    next: Optional[int]


class _Undecided(Exception):
    """The host answers for the plugin, with this word."""


def inside(span, r) -> bool:
    return r.source == span.source and r.offset >= span.offset and r.offset + r.length <= span.offset + span.length


class HuntMixin(ContentsMixin):
    def _init_hunt(self) -> None:
        self._all_tags: Optional[Matcher] = None
        self._inside = Inside()
        #: Findings that have ended and may still have a tree below them, and what is held when those trees are unloaded.
        self._ended: list = []
        self._next_room = self.config.hunt_memory // 2
        #: The trees that went. A walk that loads what is not loaded yet (``load_all``) must not bring them back: only who names one does.
        self._gone: set = set()
        #: Not even the findings alone fit.
        self._full = False
        #: Asked before each step of a hunt, which ends there if it says yes: the store keeps what was found, and ``stopped`` says that it is not all.
        self.halt: Optional[Callable[[], bool]] = None

    # ---------- memory ----------

    def _make_room(self, node) -> None:
        """A node has ended. If the store of a hunt gets too large, the trees below the findings go: each can be loaded again."""
        if self.store.kind_of(node) != FINDING:
            return
        self._ended.append(node)
        if self.store.held < self._next_room:
            return
        self._unload_ended()
        # The next time is when half of what is left is used, so this does not happen after each finding.
        most, held = self.config.hunt_memory, self.store.held
        self._next_room = held + max(most - held, 0) // 2
        self._full = held > most // 2

    def _crowded(self, node) -> bool:
        """The parse of one finding would take more than there is for the hunt: it has to end. Its finding says so, and the hunt goes on."""
        most = self.config.hunt_memory
        if self.store.held <= most or self.store.parent(node) is None or self.store.kind_of(node) in (FINDING, CONTENT):
            return False
        self._unload_ended()
        self._next_room = 0  # when the finding has ended, this is looked at again in any case
        return self.store.held > most

    def _unload_ended(self) -> None:
        from .driver import DriverError

        ended, self._ended = self._ended, []
        for f in ended:
            for c in self._below(f):
                # What was found in a content is nowhere else.
                if self.store.kind_of(c) != CONTENT:
                    try:
                        self.unload(c)
                    except (StoreError, DriverError):
                        continue
                    self._gone.add(c.id)

    # ---------- tags ----------

    def _matcher(self, only: Optional[list]) -> Matcher:
        """The tags to look for: all of the table, or the pairs of an entry and a tag that are there."""
        if only is None and self._all_tags is not None:
            return self._all_tags
        table = self._table()
        wanted = None if only is None else {tuple(o) for o in only}
        m = Matcher([(e.name, t) for e in (table.entries if table is not None else ()) for t in e.tags if wanted is None or (e.name, t.name) in wanted])
        if only is None:
            self._all_tags = m
        return m

    def sweep_range(self, space, r, tags: Optional[list], align: int, most: int) -> Swept:
        """Tags in ``r``, which is inside of ``space``, without a node: what a ``sweep`` request gives a hunt plugin."""
        matcher = self._matcher(tags)
        return Swept(matcher, *self.sweep_with(matcher, space, r, align, most))

    def sweep_with(self, matcher: Matcher, space, r, align: int, most: int):
        """The same with tags of the caller: the hits, and where to go on."""
        if r.source in self._maps.of:
            hits, following, whole = self._map_sweep(matcher, space, r, max(align, 1), most)
            self._maps.cut |= not whole
            return hits, following
        end = self.store.source(r.source).end
        there = end[1] if end[0] in ("final", "pending") else (1 << 64) - 1
        # The hits are judged next, and what they read of a source that is decoded should still be there.
        work = min(WORK, self.config.derived_keep // 2) if r.source in self._derived else WORK
        read = lambda offset, length: self.read_range(Span(r.source, offset, min(length, max(there - offset, 0))))
        return matcher.sweep(read, (space.offset, space.offset + space.length), (r.offset, r.offset + r.length), max(align, 1), most, work)

    def _sweep(self, node, req) -> msg.SweepReply:
        span = self.store.node(node).span or req.range
        self._maps.cut = False
        m, hits, following = self.sweep_range(span, req.range, req.tags, req.align, req.max)
        if self._maps.cut:
            self.store.error_add(node, "limit", "the hunt may not read more")
        return msg.SweepReply([msg.SweepHit(*m.tag(h.tag), h.offset, h.passed, h.unknown) for h in hits], following)

    def judge_hit(self, space, entry: str, tag: str, offset: int):
        """What the plugin of an entry says to one hit in ``space``. It depends on nothing else, so hits can be judged in any order."""
        try:
            return self._verdict(space, entry, tag, offset)
        except _Undecided as why:
            return msg.Undecided(str(why))

    def _verdict(self, space, entry: str, tag: str, offset: int):
        from .probe import Ended, exchange, run

        nobody = _Undecided("unavailable")
        end = space.offset + space.length
        table = self._table()
        e = table.entry(entry) if table is not None else None
        t = next((t for t in e.tags if t.name == tag), None) if e is not None and e.judge is not None else None
        if t is None:
            raise nobody
        start = offset - (t.at or 0)
        if start < space.offset or offset >= end:
            raise nobody
        fixed = self._entry_fixed(e)
        if fixed is None:
            raise nobody
        fixed = cbor.decode(fixed)
        ctx = self.plugins.probe_context(e.plugin) if e.judge == "probe" else self.plugins.judge_context(e.plugin)
        if ctx is None:
            raise nobody
        try:
            if e.judge == "probe":
                if t.at is None:
                    raise nobody
                said = run(ctx, self.read_range, Span(space.source, start, end - start), fixed, "")
                if said is None:
                    raise _Undecided("probe")
                return msg.Candidate(start, end - start, "open", 0, False, ["probe"], None) if said else msg.No()
            try:
                said = exchange(ctx, self.read_range, Span(space.source, space.offset, space.length), fixed, ["judge", tag, offset])
                v = msg.verdict(said)
            except Ended as why:
                raise _Undecided(str(why)) from None
            except CborError:
                raise _Undecided("invalid") from None
            if isinstance(v, msg.Candidate) and (v.length == 0 or v.start < space.offset or v.start + v.length > end):
                raise _Undecided("invalid")
            return v
        finally:
            if hasattr(ctx, "close"):
                ctx.close()

    def _judge(self, req) -> msg.JudgeReply:
        return msg.JudgeReply([self.judge_hit(req.range, h.entry, h.tag, h.offset) for h in req.hits])

    def _stats(self, req) -> msg.StatsReply:
        """How often each value is in each block of the range."""
        r, block = req.range, req.block
        blocks = min(-(-r.length // block), min(max(WORK // block, 1), MAX_BLOCKS))
        end = r.offset + min(r.length, blocks * block)
        counts = bytearray()
        for n in range(blocks):
            at, to = r.offset + n * block, min(end, r.offset + (n + 1) * block)
            here: Counter = Counter()
            while at < to:
                data = self.read_range(Span(r.source, at, min(to - at, PIECE)))
                if not data:
                    break
                here.update(data)
                at += len(data)
            counts += pack("<256I", *map(here.__getitem__, range(256)))
        return msg.StatsReply(bytes(counts), end if end < r.offset + r.length else None)

    def _answer_hunt(self, node, req):
        if isinstance(req, msg.SweepReq):
            return self._sweep(node, req)
        if isinstance(req, msg.JudgeReq):
            return self._judge(req)
        if isinstance(req, msg.ContentsReq):
            return self._contents(node, req)
        return self._stats(req)
