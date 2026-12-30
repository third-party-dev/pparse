"""Mapped sources: a plugin says where the bytes at an offset are, and the host reads them there (spec/step-contract.md, "Maps"). The twin of ``pparse-core``'s
``driver/map.rs``.

Only pieces that were asked for lately and a few decoded blocks are kept, so a disk of a terabyte takes no more than a small one."""

from __future__ import annotations

import bisect
import hashlib
from collections import OrderedDict, deque
from dataclasses import replace
from typing import Any, List, Optional, Tuple

from . import cbor, msg
from .cbor import CborError, NodeRef, PairMap, Span

#: The most pieces of one answer, and the furthest that a piece goes into what a codec makes.
MOST_PIECES, MOST_DECODED = 4096, 16 << 20
#: How many steps a question may take, and how many bytes it may ask for in all of them.
STEPS, ASKED = 8, 1 << 20
#: The pieces of all answers that are kept, and the decoded blocks: how many, and their bytes.
KEPT_PIECES, BLOCKS, BLOCK_BYTES = 65_536, 1024, 32 << 20
#: How often a codec may make nothing.
IDLE = 1000
#: A run of one value is stepped over if it is longer than this, but for its last bytes: a tag of the longest kind could begin there.
LONG, MARGIN = 65_536, 255
#: How many pieces one reply to a sweep looks at. In a hunt each one counts as so many bytes, since a small file can name one table again and again.
WALK, PIECE_COUNTS = 1 << 20, 16

SPAN, FILL, CODEC, MISSING = "span", "fill", "codec", "missing"
_MALFORMED = ("internal", "malformed map output")
_MUCH = ("limit", "the map asks for too much")
_LATER = ("truncated", "not there yet")
_END = 1 << 64


class _Failed(Exception):
    """Nobody can say where the bytes are. ``why`` is a code and a message."""

    def __init__(self, why: Tuple[str, str]):
        self.why = why


def length_of(params: Any) -> Optional[int]:
    """The length of the source that a ``derive`` with these params makes, if it is a mapped one."""
    if not isinstance(params, PairMap):
        return None
    n = next((v for k, v in params.pairs if type(k) is str and k == "map"), None)
    return n if type(n) is int and 0 <= n < _END else None


class Mapped:
    def __init__(self, key, params, inputs, length: int, depth: int):
        self.key, self.params, self.inputs, self.length, self.depth = key, params, inputs, length, depth
        #: Where the answers begin, and for each: where its pieces begin, the pieces, and where the last one ends.
        self.starts: List[int] = []
        self.answers: List[tuple] = []
        self.failed: Optional[tuple] = None  # the last place that has no answer
        self.decoded = self.passed = 0  # bytes that a hunt decoded, and that its sweeps went through

    def has(self, s) -> bool:
        return any(i.source == s.source and i.offset <= s.offset and s.offset + s.length <= i.offset + i.length for i in self.inputs)

    def piece(self, v) -> tuple:
        """A piece of an answer: its length, and what it is."""
        uint = lambda n: type(n) is int and 0 <= n < _END
        if type(v) is not list or len(v) != 2 or not uint(v[0]) or v[0] == 0 or type(v[1]) is not list or not v[1]:
            raise _Failed(_MALFORMED)
        (n, (kind, *rest)), good = v, False
        if kind == SPAN and len(rest) == 1:
            good = isinstance(rest[0], Span) and rest[0].length == n and self.has(rest[0])
        elif kind == FILL and len(rest) == 1:
            good = uint(rest[0]) and rest[0] < 256
        elif kind == CODEC and len(rest) == 4:
            codec, params, span, skip = rest
            good = type(codec) is str and uint(skip) and skip + n <= MOST_DECODED and isinstance(span, Span) and self.has(span)
            rest = [(codec, cbor.encode(params), span), params, skip]
        elif kind == MISSING and len(rest) == 1 and type(rest[0]) is list and len(rest[0]) == 2:
            good = rest[0][0] in msg.ERROR_CODES and type(rest[0][1]) is str
            rest = [tuple(rest[0])]
        if not good:
            raise _Failed(_MALFORMED)
        return (n, (kind, *rest))


class Maps:
    """All mapped sources, and what is kept for them."""

    def __init__(self):
        self.of: dict = {}
        self.order: deque = deque()  # the answers that are kept, the oldest first: the source, and where they begin
        self.pieces = 0
        self.blocks: OrderedDict = OrderedDict()  # the one used last at the end
        self.block_bytes = 0
        self.cut = False  # a sweep ended since too much was read


def _moved(place: tuple, by: int) -> tuple:
    if place[0] == SPAN:
        s = place[1]
        return (SPAN, Span(s.source, s.offset + by, s.length - by))
    return (*place[:3], place[3] + by) if place[0] == CODEC else place


def _clamped(inputs, r, room: int) -> Span:
    """What of ``r`` is in one of the inputs: the one that goes on the furthest, since another can end where ``r`` begins."""
    ends = (i.offset + i.length for i in inputs if i.source == r.source and i.offset <= r.offset)
    end = min(max(ends, default=0), r.offset + r.length)
    return Span(r.source, r.offset, min(max(end - r.offset, 0), room))


class MapMixin:
    """Mixed into ``Driver``, with ``DeriveMixin``. ``_maps`` is set up by ``Driver.__init__``."""

    def _map_serve(self, inputs, requests, room: int, cause) -> tuple:
        """Windows for the requests of a step, which may only be for bytes, and why the first short one is short; ``None`` for another request."""
        inbox, total = [], 0
        for q in requests:
            if not isinstance(q, msg.BytesReq):
                return None, cause
            for r in q.ranges:
                want = _clamped(inputs, r, room - total)
                data = self.read_range(want)
                if len(data) < want.length and cause is None:
                    cause = self.why_short(Span(want.source, want.offset + len(data), want.length - len(data)))
                total += want.length
                inbox.append(self._window_cls(q.id, Span(r.source, r.offset, r.length), data))
        return inbox, cause

    def _map_ends(self, span) -> list:
        return [msg.SourceEnd(span.source, self._msg_end_of(self.store.source(span.source).end))]

    def _map_question(self, source: int, m: Mapped, offset: int, wanted: int) -> list:
        """Ask the plugin where the bytes from ``offset`` on are."""
        first = m.inputs[0]
        state: Any = ["map", offset, wanted]
        inbox: list = []
        asked, cause = 0, None
        for _ in range(STEPS):
            try:
                data = self._call(m.key, NodeRef(source, _END - 1), first, m.key[2], m.params, state, inbox, self._map_ends(first), self.config.budget, inputs=m.inputs[1:])[0]
            except Exception:
                raise _Failed(("internal", "map trapped")) from None
            try:
                out = msg.decode_output(data, self.config.limits)
            except CborError:
                raise _Failed(_MALFORMED) from None
            if out.live or out.ops:
                raise _Failed(_MALFORMED)
            if isinstance(out.status, msg.Done) and not out.requests:
                if type(out.state) is not list or not 1 <= len(out.state) <= MOST_PIECES:
                    raise _Failed(_MALFORMED)
                return [m.piece(v) for v in out.state]
            if isinstance(out.status, msg.Failed):
                raise _Failed(cause or (out.status.error.code, out.status.error.message))
            if not isinstance(out.status, msg.Wait) or not out.requests:
                raise _Failed(_MALFORMED)
            asked += sum(_clamped(m.inputs, r, _END).length for q in out.requests if isinstance(q, msg.BytesReq) for r in q.ranges)
            if asked > ASKED:
                raise _Failed(_MUCH)
            inbox, cause = self._map_serve(m.inputs, out.requests, ASKED, cause)
            if inbox is None:
                raise _Failed(_MALFORMED)
            state = out.state
        raise _Failed(_MUCH)

    def _map_at(self, source: int, offset: int, wanted: int) -> tuple:
        """Where the byte at ``offset`` is, which is in the source, and up to where the same holds. ``wanted`` is for the question."""
        maps = self._maps
        m = maps.of[source]
        k = bisect.bisect_right(m.starts, offset) - 1
        if k < 0 or m.answers[k][2] <= offset:
            if m.failed is not None and m.failed[0] == offset:
                raise _Failed(m.failed[1])
            before, self._short = self._short, False
            why, said = None, []
            try:
                said = self._map_question(source, m, offset, wanted)
            except _Failed as e:
                why = e.why
            short = self._short
            self._short = short or before
            if short:
                raise _Failed(_LATER)
            if why is not None:
                m.failed = (offset, why)
                raise _Failed(why)
            # It ends where the source does, or where another answer goes on.
            k += 1
            end = m.starts[k] if k < len(m.starts) else m.length
            at, begins, places = offset, [], []
            for n, place in said:
                if at >= end:
                    break
                begins.append(at)
                places.append(place)
                at += n
            m.starts.insert(k, offset)
            m.answers.insert(k, (begins, places, min(at, end)))
            maps.pieces += len(places)
            maps.order.append((source, offset))
            begins, places, end = m.answers[k]
            while maps.pieces > KEPT_PIECES and len(maps.order) > 1:
                s, at = maps.order.popleft()
                o = maps.of[s]
                i = bisect.bisect_left(o.starts, at)
                del o.starts[i]
                maps.pieces -= len(o.answers.pop(i)[1])
        else:
            begins, places, end = m.answers[k]
        i = bisect.bisect_right(begins, offset) - 1
        return (begins[i + 1] if i + 1 < len(begins) else end), _moved(places[i], offset - begins[i])

    def _map_block(self, source: int, place: tuple, need: int) -> tuple:
        """The first ``need`` bytes or more of what the codec makes of a block, or what there is of it, and then why there is no more."""
        maps, key = self._maps, place[1]
        kept = maps.blocks.pop(key, None)
        if kept is not None:
            if kept[1] is not None or len(kept[0]) >= need:
                maps.blocks[key] = kept
                return kept
            maps.block_bytes -= len(kept[0])
        # Whoever reads on in small steps would have it decoded from the beginning each time.
        more = need if kept is None else max(need, min(4 * len(kept[0]), MOST_DECODED))
        inside = self._inside
        if self.config.hunt:
            from .contents import AGAIN

            most = self._may_decode()
            if inside.decoded > most or inside.work > most * AGAIN:
                return b"", ("limit", "the hunt may not decode more")
        before, self._short = self._short, False
        data, why = self._map_decode(source, place, more)
        short = self._short and len(data) < need
        self._short = short or before
        if short:
            return b"", _LATER
        if self.config.hunt:
            # What is decoded once more counts by itself (contents.py).
            m = maps.of[source]
            first = min(len(data), m.length - m.decoded)
            m.decoded += first
            inside.decoded += first
            inside.work += len(data)
        maps.blocks[key] = data, why
        maps.block_bytes += len(data)
        while len(maps.blocks) > 1 and (len(maps.blocks) > BLOCKS or maps.block_bytes > BLOCK_BYTES):
            maps.block_bytes -= len(maps.blocks.popitem(last=False)[1][0])
        return data, why

    def _map_decode(self, source: int, place: tuple, need: int) -> tuple:
        (codec, encoded, span), params = place[1], place[2]
        version = self.plugins.version(codec)
        if version is None:
            return b"", ("unsupported", "no plugin for the codec %s" % codec)
        digest = hashlib.sha256(encoded).digest()
        key, node, ends = (codec, version, digest), NodeRef(source, _END - 1), self._map_ends(span)
        made = bytearray()
        state, live, idle, cause = None, None, 0, None
        inbox: list = []
        while True:
            try:
                data, serial = self._call(key, node, span, digest, params, None if live is not None else state, inbox, ends, self.config.budget, live=live)
            except Exception:
                live, why = None, ("internal", "codec trapped")
                break
            try:
                out = msg.decode_output(data, self.config.limits)
            except CborError:
                why = ("internal", "malformed codec output")
                break
            if out.live and (out.state is not None or isinstance(out.status, (msg.Done, msg.Failed))):
                why = ("internal", "live output with a state or an end")
                break
            live, state, before, why = serial if out.live else None, out.state, len(made), None
            for op in out.ops:
                if isinstance(op, msg.EmitOp):
                    made += op.data
                    continue
                why = (op.error.code, op.error.message) if isinstance(op, msg.HoleOp) else ("internal", "a codec may only emit and hole")
                break
            if why is not None or len(made) >= need:
                break
            idle = idle + 1 if len(made) == before else 0
            if idle > IDLE:
                why = ("internal", "codec makes no progress")
                break
            inbox, cause = self._map_serve([span], out.requests, self.config.budget.bytes, cause)
            if inbox is None:
                why = ("internal", "malformed codec output")
                break
            if self._short:
                break
            if isinstance(out.status, msg.Again):
                continue
            if isinstance(out.status, msg.Wait):
                if inbox:
                    continue
                why = ("internal", "codec waits without a request")
            elif isinstance(out.status, msg.Done):
                why = cause or ("truncated", "the data of a block ends too early")
            else:
                why = cause or (out.status.error.code, out.status.error.message)
            break
        if live is not None:
            # Have the plugin let go of a state that nobody needs any more.
            try:
                self._call(key, node, span, digest, params, None, [], ends, replace(self.config.budget, bytes=0), live=live, save=True)
            except Exception:
                pass
        return bytes(made), why

    def _map_each(self, r):
        """What a range has, piece by piece: where the bytes are, and how many are wanted. It ends where nobody knows."""
        at, end = r.offset, min(r.offset + r.length, self._maps.of[r.source].length)
        while at < end:
            try:
                stop, place = self._map_at(r.source, at, end - at)
            except _Failed:
                return
            n = min(stop, end) - at
            yield place, n
            at += n

    def _map_read(self, r) -> bytes:
        out = bytearray()
        for place, n in self._map_each(r):
            kind, before = place[0], len(out)
            if kind == SPAN:
                out += self.read_range(Span(place[1].source, place[1].offset, n))
            elif kind == FILL:
                out += bytes([place[1]]) * n
            elif kind == CODEC:
                out += self._map_block(r.source, place, place[3] + n)[0][place[3] : place[3] + n]
            if len(out) - before < n:
                break
        return bytes(out)

    def _map_there(self, r) -> int:
        """How many bytes of a range exist."""
        have = 0
        for place, n in self._map_each(r):
            kind = place[0]
            here = n if kind == FILL else 0
            if kind == SPAN:
                here = self._available(Span(place[1].source, place[1].offset, n))
            elif kind == CODEC:
                here = min(max(len(self._map_block(r.source, place, place[3] + n)[0]) - place[3], 0), n)
            have += here
            if here < n:
                break
        return have

    def _map_why(self, r) -> Optional[Tuple[str, str]]:
        """Why nothing can be read at the start of a range."""
        if r.offset >= self._maps.of[r.source].length or r.length == 0:
            return None
        try:
            stop, place = self._map_at(r.source, r.offset, r.length)
        except _Failed as e:
            return e.why
        kind = place[0]
        if kind == SPAN:
            return self.why_short(Span(place[1].source, place[1].offset, min(r.length, stop - r.offset)))
        if kind == CODEC:
            return self._map_block(r.source, place, place[3] + 1)[1]
        return place[1] if kind == MISSING else None

    def _map_run(self, source: int, at: int, end: int, most: int) -> Optional[tuple]:
        """If one value is at ``at`` and on, or nothing: the piece, and up to where, but at most ``end`` and so many pieces. Otherwise ``None`` for the piece, and up to
        where it goes. With how many pieces that were; ``None`` alone if nobody knows."""
        try:
            stop, place = self._map_at(source, at, end - at)
        except _Failed:
            return None
        # What is missing for another reason is missing, too.
        of = lambda p: p[:2] if p[0] == FILL else (MISSING, None) if p[0] == MISSING else None
        value, n = of(place), 1
        while value is not None and stop < end and n < most:
            try:
                following, place = self._map_at(source, stop, end - stop)
            except _Failed:
                break
            if of(place) != value:
                break
            stop, n = following, n + 1
        return value, min(stop, end), n

    def _map_over(self, source: int, at: int, end: int, pattern: bytes) -> int:
        """Where a search for ``pattern`` may go on instead of at ``at``: behind a run of a value that has none."""
        end = min(end, self._maps.of[source].length)
        run = self._map_run(source, at, end, _END) if at < end else None
        if run is None or run[0] is None or run[0][0] != FILL or pattern.count(run[0][1]) == len(pattern):
            return at
        return max(at, run[1] - len(pattern) + 1)

    def _map_read_over(self, r) -> bytes:
        """The bytes of a range, with zeros for those that can't be read."""
        at, end = r.offset, min(r.offset + r.length, self._maps.of[r.source].length)
        out = bytearray()
        while at < end:
            data = self._map_read(Span(r.source, at, end - at))
            at += len(data)
            out += data
            if at < end:
                try:
                    stop = min(self._map_at(r.source, at, end - at)[0], end)
                except _Failed:
                    break
                out += bytes(stop - at)
                at = stop
        return bytes(out)

    def _map_sweep(self, matcher, space, r, align: int, most: int) -> tuple:
        """A sweep through a mapped source (spec/hunting.md, "sweep"): the hits, and where to go on. The last one is false if the hunt may not go on in it."""
        from .matcher import WORK

        fits = lambda v: any(not t.shape and all(not (b ^ v) & m for b, m in zip(t.bytes, t.mask or b"\xff" * len(t.bytes))) for _, t in matcher.tags)
        last = r.offset + r.length
        end = min(last, self._maps.of[r.source].length)
        bounds = (space.offset, space.offset + space.length)
        read = lambda offset, length: self._map_read_over(Span(r.source, offset, length))
        hits: list = []
        pos, work, walked = r.offset, WORK, 0
        while pos < end:
            to, over, lost, before = pos, None, False, walked
            while to < end and to - pos < work and walked < WALK:
                run = self._map_run(r.source, to, end, WALK - walked)
                if run is None:
                    lost = True
                    break
                value, stop, n = run
                walked += n
                if value is not None and stop - to > LONG + MARGIN and (value[0] == MISSING or not fits(value[1])):
                    over = stop - MARGIN
                    break
                to = stop
            to = min(to, pos + work)
            if to > pos:
                new, following = matcher.sweep(read, bounds, (pos, to), align, most - len(hits) if most > 0 else 0, to - pos)
                hits += new
                if following is not None or 0 < most <= len(hits):
                    return hits, following if following is not None else to if to < last else None, True
                work -= to - pos
            if not self._map_passed(r.source, to - pos + PIECE_COUNTS * (walked - before)):
                return hits, None, False
            if lost:
                return hits, None, True
            pos = to if over is None else over
            if pos < end and (work == 0 or walked >= WALK):
                return hits, pos, True
        return hits, None, True

    def _map_passed(self, source: int, n: int) -> bool:
        """A hunt went through so many bytes of a mapped source. A small image can have one block a million times: what is much more than the image counts as decoded."""
        if not self.config.hunt:
            return True
        m = self._maps.of[source]
        free = 4 * ((1 << 22) + sum(i.length for i in m.inputs))
        before = max(m.passed, free)
        m.passed += n
        self._inside.decoded += max(m.passed - before, 0)
        return self._inside.decoded <= self._may_decode()
