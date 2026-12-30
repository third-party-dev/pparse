"""Derived sources: a codec plugin run as steps over an input span (spec/step-contract.md "Codecs";
host-semantics rules 28 and 29), the Python twin of ``pparse-core``'s ``driver/derive.rs``.

Decoding is lazy. A read decodes until the output covers the end of the range, and the part behind the
read offset is dropped when it exceeds ``Config.derived_keep``. A read behind the window resumes from the
checkpoint with the greatest output offset at or before it (or from the start).

The state of a codec can be live, as that of a node (rule 45). The host keeps few such sessions, since each can hold
a window of many megabytes: a further one makes it save the one that was used the longest ago.
"""

from __future__ import annotations

import bisect
import hashlib
import itertools
import zlib
from dataclasses import dataclass, replace
from typing import Any, Optional, Tuple

from . import cbor, msg
from .cbor import CborError, NodeRef, Span
from .contents import SMALL_STATE
from .mapped import Mapped, MapMixin, length_of
from .store import Checkpoint, Derivation, Hole, StoreError, StoredError

Extent = Span
#: How many derived sources may have their state in a plugin at once.
SESSIONS = 4


@dataclass
class DerivedEnd:
    length: int
    consumed: Optional[int]  # None if the codec did not finish cleanly
    error: Optional[Tuple[str, str]] = None


@dataclass
class DerivedStats:
    decoded: int = 0  # output bytes produced by every pass together
    resumes: int = 0  # restarts behind the window
    steps: int = 0


#: The codec that the host has itself: its output is its inputs, one after the other.
JOIN = "join"
#: The other one: a value over and over.
FILL = "fill"


class _Joined:
    def __init__(self, inputs, depth):
        self.inputs, self.depth = inputs, depth
        self.starts = [0, *itertools.accumulate(i.length for i in inputs[:-1])]
        self.length = self.starts[-1] + inputs[-1].length


@dataclass
class _Filled:
    """A source that is one value over and over, made for each read."""

    value: bytes
    length: int
    depth: int = 1


class _DerivedRun:
    def __init__(self, codec, version, fixed_digest, params, source_input: Extent):
        self.codec = codec
        self.version = version
        self.fixed = fixed_digest
        self.params = params
        self.input = source_input
        self.state: Any = None
        self.live: Optional[int] = None  # the context that holds the state, by its serial number
        self.restarted = False  # after the state was lost with its context
        self.reading = False
        self.more: list = []  # the inputs after the first
        self.in_off = source_input.offset
        self.cache_start = 0
        self.cache = bytearray()
        self.out_pos = 0
        self.inbox: list = []
        self.pass_done = False
        self.end: Optional[DerivedEnd] = None
        # Why a read of the codec's input came back short, when that input is itself a source that failed: the
        # codec's own end is only a consequence, so this is the error the run ends with.
        self.input_error: Optional[Tuple[str, str]] = None
        self.stats = DerivedStats()
        self.unserved: Any = None  # an output whose requests need bytes that are not there yet
        # The CRC-32 of the output from its start to crc_upto, made while it is decoded for the first time. gzip and ZIP have it at
        # the end, and most of what is large would be decoded once for its length and once more for this.
        self.crc = 0
        self.crc_upto = 0
        # For a hunt (contents.py): the most of the output that was decoded in any pass; what was in ``inbox`` until it was let go, as the request, its
        # range and how much of it there was; and which of two places in one source this is, for the plugin.
        self.furthest = 0
        self.again: list = []
        self.second = False
        self._size: tuple = (None, 0)

    def held(self) -> int:
        return len(self.cache) + self._state_size() + sum(len(w.data) for w in self.inbox)

    def _state_size(self) -> int:
        if self.state is None:
            return 0
        if self._size[0] is not self.state:
            self._size = (self.state, len(cbor.encode(self.state)))
        return self._size[1]

    def forget(self) -> None:
        """The state is gone."""
        self.state = None
        if not self.pass_done:
            self.cache, self.inbox, self.again, self.unserved = bytearray(), [], [], None
            self.in_off, self.out_pos, self.cache_start = self.input.offset, 0, 0

    def let_go(self) -> None:
        """Let go of the output that is kept, of the input that is there for the next step, and of a large state."""
        self.cache, self.cache_start = bytearray(), self.out_pos
        self.again += [(w.id, w.range, len(w.data)) for w in self.inbox]
        self.inbox = []
        # A saved state has the codec's window, which can be many megabytes. Without it, decoding begins at the start or a checkpoint.
        if self.live is None and self._state_size() > SMALL_STATE:
            self.forget()

    def another(self) -> "_DerivedRun":
        """Another one of the same source, that has to begin somewhere yet."""
        o = _DerivedRun(self.codec, self.version, self.fixed, self.params, self.input)
        o.depth, o.more, o.second, o.pass_done = self.depth, self.more, not self.second, self.pass_done
        o.in_off, o.cache_start, o.out_pos = self.in_off, self.out_pos, self.out_pos
        return o


def _key(codec: str, params: Any, inputs: list) -> tuple:
    """What a derived source is known by: those with the same codec, params and inputs are one."""
    return codec, hashlib.sha256(cbor.encode(params)).digest(), tuple((i.source, i.offset, i.length) for i in inputs)


class DeriveMixin(MapMixin):
    """Mixed into ``Driver``; needs ``store``, ``plugins``, ``sources``, ``config``, ``_call``,
    ``_window_cls`` and ``_derived`` (a dict set up by ``Driver.__init__``)."""

    def _derived_depth(self, source: int) -> int:
        """How many derived sources lead to ``source``, itself included. An archive can decode to itself, so
        without a limit on this the sources would never end."""
        run = self._derived.get(source) or self._joined.get(source) or self._filled.get(source) or self._maps.of.get(source)
        return run.depth if run is not None else 0

    def _derive_create(self, codec: str, params: Any, inputs: list):
        """The id of the derived source for a derive request (made or found), or an error message."""
        if codec == FILL:
            return self._fill(params, inputs)
        join = codec == JOIN
        if not inputs:
            return None, "%s takes at least one input span" % codec
        inputs = [Extent(i.source, i.offset, i.length) for i in inputs]
        inp = inputs[0]
        version = "" if join else self.plugins.version(codec)
        if version is None:
            return None, "unknown codec"
        if not join and len(inputs) > self.plugins.inputs(codec):
            return None, "the codec takes no more input spans than %d" % self.plugins.inputs(codec)
        if join and params is not None:
            return None, "join takes no parameters"
        try:
            parent = self.store.source(inp.source)
        except StoreError:
            return None, "unknown input source"
        whole = parent.end[0] == "final" and parent.end[1] == inp.length and inp.offset == 0
        unipath = parent.unipath
        if not whole:
            unipath += f"#dat+slice:/?offset={inp.offset}&length={inp.length}"
        name = codec
        if isinstance(params, cbor.PairMap):
            name = next((v for k, v in params.pairs if k == "name" and isinstance(v, str)), codec)
        unipath += f"#dat+{name}:/"
        key = _key(codec, params, inputs)
        if key in self._derived_from:
            return self._derived_from[key], None
        depth = 1 + max(self._derived_depth(i.source) for i in inputs)
        if join:
            length = sum(i.length for i in inputs)
            if length >= 1 << 64:
                return None, "the inputs are too long"
            sid = self.store.source_add(unipath, "derived", ("final", length))
            self.store.source_set_derivation(sid, Derivation(codec, params, inputs))
            self._derived_from[key] = sid
            self._joined[sid] = _Joined(inputs, depth)
            return sid, None
        digest = self.store.fixed_put(params)
        mapped = length_of(params)
        sid = self.store.source_add(unipath, "derived", ("unknown",) if mapped is None else ("final", mapped))
        self.store.source_set_derivation(sid, Derivation(codec, params, inputs))
        self._derived_from[key] = sid
        self._derived_add(sid, codec, version, digest, params, inputs, depth)
        return sid, None

    def _derived_add(self, sid: int, codec: str, version: str, digest: bytes, params: Any, inputs: list, depth: int) -> None:
        mapped = length_of(params)
        if mapped is not None:
            self._maps.of[sid] = Mapped((codec, version, digest), params, inputs, mapped, depth)
            return
        run = self._derived[sid] = _DerivedRun(codec, version, digest, params, inputs[0])
        run.depth, run.more = depth, inputs[1:]

    def _adopt_sources(self) -> None:
        """Know the derived sources of a store that comes from a dump. What was decoded of them is decoded again when it is read,
        from the nearest checkpoint. A ``ValueError`` if one cannot be right."""
        for sid, row in sorted(self.store.sources.items()):
            d = row.derivation
            if row.kind == "file" and d is None:
                continue
            if row.kind != "derived" or d is None or any(i.source >= sid or i.source not in self.store.sources for i in d.inputs):
                raise ValueError("source")
            inputs = [Extent(i.source, i.offset, i.length) for i in d.inputs]
            if d.codec == FILL:
                value, length = d.params
                if inputs or type(value) is not bytes or not value or row.end != ("final", length):
                    raise ValueError("fill")
                self._filled[sid] = _Filled(value, length)
                self._derived_from.setdefault(_key(FILL, d.params, inputs), sid)
                continue
            depth = 1 + max(self._derived_depth(i.source) for i in inputs)
            if depth > self.config.derived_depth:
                raise ValueError("depth")
            self._derived_from.setdefault(_key(d.codec, d.params, inputs), sid)
            if d.codec == JOIN:
                self._joined[sid] = _Joined(inputs, depth)
                if row.end != ("final", self._joined[sid].length):
                    raise ValueError("join")
                continue
            version = self.plugins.version(d.codec)
            if version is None:
                raise ValueError("codec")
            self._derived_add(sid, d.codec, version, self.store.fixed_put(d.params), d.params, inputs, depth)
            if sid in self._maps.of and row.end != ("final", self._maps.of[sid].length):
                raise ValueError("map")

    def _fill(self, params: Any, inputs: list):
        """``params`` is ``[value, length]``."""
        value, length = params if isinstance(params, (list, tuple)) and len(params) == 2 else (None, None)
        good = isinstance(value, bytes) and type(length) is int and not inputs and 1 <= len(value) <= 1 << 16 and 0 <= length < 1 << 64
        if not good or length % len(value):
            return None, "fill takes a value of 1 to 65536 bytes and a length that is a multiple of that, and no input"
        key = _key(FILL, [value, length], [])
        if key in self._derived_from:
            return self._derived_from[key], None
        sid = self.store.source_add("dat+fill:/", "derived", ("final", length))
        self.store.source_set_derivation(sid, Derivation(FILL, [value, length], []))
        self._derived_from[key] = sid
        self._filled[sid] = _Filled(value, length)
        return sid, None

    def derived_stats(self, source: int) -> Optional[DerivedStats]:
        r = self._derived.get(source)
        return r.stats if r is not None else None

    def derived_end(self, source: int) -> Optional[DerivedEnd]:
        j = self._joined.get(source)
        if j is not None:
            return DerivedEnd(j.length, j.length, None)
        if source in self._filled:
            return DerivedEnd(self._filled[source].length, 0, None)
        m = self._maps.of.get(source)
        if m is not None:
            return DerivedEnd(m.length, m.inputs[0].length, None)
        r = self._derived.get(source)
        return r.end if r is not None else None

    def why_short(self, r: Extent) -> Optional[Tuple[str, str]]:
        """Why a read of ``r`` comes back short: the error of the derived source that failed under it, if one did.
        None for a source that only ends (a cut file) or that has not been read that far."""
        if r.source in self._joined:
            for piece in self._pieces(r):
                e = self.why_short(piece)
                if e is not None:
                    return e
            return None
        if r.source in self._maps.of:
            return self._map_why(r)
        run = self._derived.get(r.source)
        return run.end.error if run is not None and run.end is not None else None

    def derived_finish(self, source: int) -> Optional[DerivedEnd]:
        """Decode a derived source to its end if it has not been, and say how it ended."""
        self._derived_fill(source, 1 << 64, 1 << 64)  # only the last part is kept: it can be a bomb
        return self.derived_end(source)

    def read_range(self, r: Extent) -> bytes:
        """Bytes of a range of any source, derived ones decoded on demand. Short at the end of the source
        and at a hole; empty inside a hole."""
        if r.source in self._joined:
            out = bytearray()
            for piece in self._pieces(r):
                b = self.read_range(piece)
                out += b
                if len(b) != piece.length:
                    break
            return bytes(out)
        filled = self._filled.get(r.source)
        if filled is not None:
            n, skip = max(min(filled.length - r.offset, r.length), 0), r.offset % len(filled.value)
            return (filled.value * (-(-(skip + n) // len(filled.value))))[skip : skip + n]
        if r.source in self._maps.of:
            return self._map_read(r)
        if r.source not in self._derived:
            self._look(r)
            return bytes(self.sources.read_up_to(r))
        want = self._derived_available(r)
        run = self._derived[r.source]  # a hunt may have changed to its other place
        if want == 0 or r.offset < run.cache_start:
            return b""
        i = r.offset - run.cache_start
        return bytes(run.cache[i : i + want])

    def _pieces(self, r: Extent):
        """The parts of a joined source that a range of it is made of, in order."""
        j = self._joined[r.source]
        end = r.offset + r.length
        for k in range(max(bisect.bisect_right(j.starts, r.offset) - 1, 0), len(j.starts)):
            at, p = j.starts[k], j.inputs[k]
            if at >= end:
                return
            first = max(r.offset, at) - at
            if min(end - at, p.length) > first:
                yield Extent(p.source, p.offset + first, min(end - at, p.length) - first)

    def _derived_available(self, r: Extent) -> int:
        self._derived_fill(r.source, r.offset, r.offset + r.length)
        run = self._derived.get(r.source)
        return 0 if run is None or r.offset < run.cache_start else self._derived_there(r, run)

    def _derived_crc(self, r: Extent) -> Optional[int]:
        """The CRC-32 of ``r`` if that is all of a derived source."""
        if r.offset or r.source not in self._derived or self._derived_reach(r) < r.length:
            return None
        run = self._derived[r.source]
        return run.crc if run.crc_upto == r.length else None

    def _derived_reach(self, r: Extent) -> int:
        """The same without keeping them."""
        self._derived_fill(r.source, r.offset + r.length, r.offset + r.length)
        run = self._derived.get(r.source)
        return 0 if run is None else self._derived_there(r, run)

    def _derived_there(self, r: Extent, run: _DerivedRun) -> int:
        """How many bytes of ``r`` are behind neither what was decoded nor a hole."""
        have = min(max(run.out_pos - r.offset, 0), r.length)
        try:
            holes = self.store.source(r.source).holes
        except StoreError:
            holes = []
        for h in holes:
            if h.offset <= r.offset < h.offset + h.length:
                return 0
            if h.offset > r.offset:
                have = min(have, h.offset - r.offset)
        return have

    def _derived_fill(self, source: int, offset: int, upto: int) -> None:
        run = self._derived.get(source)
        if run is None:
            return
        hunt = self.config.hunt
        if hunt:
            if run.end is not None:
                upto = min(upto, run.end.length)
            run = self._derived_other(source, run, offset)
        if offset < run.cache_start:
            self._derived_restart(source, run, offset)
        elif not run.pass_done and offset > run.out_pos and any(
            run.out_pos < c.output_offset <= offset for c in self.store.source(source).checkpoints
        ):
            # A read ahead of the output that a checkpoint nearer to it can reach: start there, not decode all between.
            self._derived_restart(source, run, offset)
        idle = 0
        run.reading = True
        while not run.pass_done and run.out_pos < upto:
            before = run.out_pos
            self._derived_step(source, run)
            if run.unserved is not None:  # its input is not all there yet
                break
            if hunt:
                self._derived_count(source, run, before)
            idle = idle + 1 if run.out_pos == before else 0
            if idle > 100_000:
                self._derived_finish_pass(source, run, None, ("internal", "codec makes no progress"))
            self._derived_trim(run, offset)
        run.reading = False
        self._derived_trim(run, offset)
        if hunt:
            self._derived_keep_less(source)
        else:
            self._derived_keep_some(source, run)

    def _derived_keep_some(self, source: int, run: _DerivedRun) -> None:
        """A derived source was read: of all that are, those read the longest ago let go of their output if together they have
        more than four times what one may keep."""
        self._kept_bytes += len(run.cache) - self._kept.pop(source, 0)
        self._kept[source] = len(run.cache)
        while self._kept_bytes > 4 * self.config.derived_keep:
            other = next(iter(self._kept))
            if other == source:
                break
            self._kept_bytes -= self._kept.pop(other)
            old = self._derived[other]
            if not old.reading:
                old.cache, old.cache_start = bytearray(), old.out_pos

    def _derived_trim(self, run: _DerivedRun, offset: int) -> None:
        keep = self.config.derived_keep
        if len(run.cache) > keep and run.cache_start < offset:
            drop = min(len(run.cache) - keep, offset - run.cache_start)
            del run.cache[:drop]
            run.cache_start += drop

    def _derived_restart(self, source: int, run: _DerivedRun, offset: int) -> None:
        cps = [c for c in self.store.source(source).checkpoints if c.output_offset <= offset]
        if cps:
            c = max(cps, key=lambda c: c.output_offset)
            run.state = cbor.decode(c.state)
            run.in_off = c.input_offset
            run.out_pos = c.output_offset
            run.cache_start = c.output_offset
        else:
            run.state = None
            run.in_off = run.input.offset
            run.out_pos = 0
            run.cache_start = 0
        self._derived_session(source, run, None)
        run.cache = bytearray()
        run.inbox, run.again = [], []
        run.unserved = None
        run.pass_done = False
        run.stats.resumes += 1

    def _derived_finish_pass(self, source: int, run: _DerivedRun, consumed: Optional[int], error) -> None:
        run.pass_done = True
        # It was the host that stopped if the plugin still has the state.
        self._derived_free(source, run)
        self._derived_session(source, run, None)
        run.state, run.inbox = None, []
        if run.end is None:
            run.end = DerivedEnd(run.out_pos, consumed, error)
            self.store.source_set_end(source, ("final", run.out_pos))

    def _derived_session(self, source: int, run: _DerivedRun, serial: Optional[int]) -> None:
        """Note where the state is now, and save another one if too many are in plugins."""
        run.live = serial
        if source in self._codec_sessions:
            self._codec_sessions.remove(source)
        if serial is None:
            return
        self._codec_sessions.append(source)
        if self.config.hunt:
            self._derived_few_large(run.out_pos)
        while len(self._codec_sessions) > SESSIONS:
            old = next((s for s in self._codec_sessions if not self._derived[s].reading), None)
            if old is None:
                return
            self._derived_save(old, self._derived[old])

    def _derived_free(self, source: int, run: _DerivedRun) -> None:
        """Have the plugin let go of a state that nobody needs any more."""
        if run.live is None:
            return
        try:
            self._derived_call(source, run, save=True, budget=replace(self.config.budget, bytes=0))
        except Exception:
            pass
        run.live = None

    def _derived_call(self, source: int, run: _DerivedRun, save: bool = False, budget: Optional[msg.Budget] = None):
        """A step of a codec; the node of its input stands for the derived source."""
        input_end = run.input.offset + run.input.length
        span = Extent(run.input.source, run.in_off, max(input_end - run.in_off, 0))
        try:
            ends = [msg.SourceEnd(span.source, self._msg_end_of(self.store.source(span.source).end))]
        except StoreError:
            ends = [msg.SourceEnd(span.source, msg.Unknown())]
        key = (run.codec, run.version, run.fixed)
        node = NodeRef((1 << 64) - 1 if run.second else source, (1 << 64) - 1)
        state = run.state if run.live is None else None
        return self._call(key, node, span, run.fixed, run.params, state, [] if save else run.inbox, ends, budget or self.config.budget, live=run.live, save=save, inputs=run.more)

    def _derived_save(self, source: int, run: _DerivedRun) -> None:
        """Get the live state out of the plugin. If that fails, decoding starts again when the source is read."""
        try:
            out = msg.decode_output(self._derived_call(source, run, save=True)[0], self.config.limits)
        except Exception:
            out = None
        if out is None or out.live or out.ops or out.requests or not isinstance(out.status, msg.Again):
            return self._derived_restart(source, run, run.cache_start)
        run.state = out.state
        self._derived_session(source, run, None)

    def _derived_step(self, source: int, run: _DerivedRun) -> None:
        if run.unserved is not None:
            out, run.unserved = run.unserved, None
            return self._derived_requests(source, run, out)
        again, run.again = run.again, []
        for rid, r, length in again:
            data = self.read_range(replace(r, length=length))
            if len(data) != length:
                # It was there before. What reads the input decides what that means, from the place before it.
                return self._derived_restart(source, run, run.cache_start)
            run.inbox.append(self._window_cls(rid, r, data))
        live = run.live
        try:
            out_bytes, serial = self._derived_call(source, run)
        except Exception:
            if live is not None and not run.restarted:
                run.restarted = True
                run.stats.steps += 1
                return self._derived_restart(source, run, run.cache_start)
            return self._derived_finish_pass(source, run, None, ("internal", "codec trapped"))
        run.inbox = []
        run.stats.steps += 1
        try:
            out = msg.decode_output(out_bytes, self.config.limits)
        except CborError:
            return self._derived_finish_pass(source, run, None, ("internal", "malformed codec output"))
        if out.live and (out.state is not None or isinstance(out.status, (msg.Done, msg.Failed))):
            return self._derived_finish_pass(source, run, None, ("internal", "live output with a state or an end"))
        for op in out.ops:
            if isinstance(op, msg.EmitOp):
                if run.out_pos <= run.crc_upto <= run.out_pos + len(op.data):
                    run.crc = zlib.crc32(memoryview(op.data)[run.crc_upto - run.out_pos:], run.crc)
                    run.crc_upto = run.out_pos + len(op.data)
                run.cache += op.data
                run.out_pos += len(op.data)
                run.stats.decoded += len(op.data)
                if op.checkpoint is not None:
                    row = self.store.source(source)
                    if not any(c.output_offset == run.out_pos for c in row.checkpoints):
                        self.store.source_add_checkpoint(source, Checkpoint(op.checkpoint.input_offset, run.out_pos, cbor.encode(op.checkpoint.state)))
            elif isinstance(op, msg.HoleOp):
                row = self.store.source(source)
                if not any(h.offset == run.out_pos for h in row.holes):
                    self.store.source_add_hole(source, Hole(run.out_pos, op.length, StoredError(op.error.code, op.error.message)))
                zeros = min(op.length, 1 << 26)
                run.cache += bytes(zeros)
                run.out_pos += zeros
            else:
                return self._derived_finish_pass(source, run, None, ("internal", "a codec may only emit and hole"))
        run.state = out.state
        if out.live or live is not None:
            self._derived_session(source, run, serial if out.live else None)
        self._derived_requests(source, run, out)

    def _derived_requests(self, source: int, run: _DerivedRun, out: msg.Output) -> None:
        """The rest of a codec's step: its requests and its status."""
        served = False
        room = self.config.budget.bytes
        cause = run.input_error
        for req in out.requests:
            if isinstance(req, msg.BytesReq):
                for r in req.ranges:
                    # A codec reads its inputs and nothing else.
                    of = next((i for i in (run.input, *run.more) if i.source == r.source and i.offset <= r.offset <= i.offset + i.length), None)
                    end = min(of.offset + of.length if of else 0, r.offset + r.length)
                    want = Extent(r.source, r.offset, min(max(end - r.offset, 0), room))
                    data = self.read_range(want)
                    if len(data) < want.length and run.input_error is None:
                        run.input_error = self.why_short(Extent(want.source, want.offset + len(data), want.length - len(data)))
                    room = max(room - len(data), 0)
                    run.inbox.append(self._window_cls(req.id, Extent(r.source, r.offset, r.length), data))
                    served = True
        if self._short and served:
            run.unserved, run.inbox, run.input_error = out, [], cause
            return
        st = out.status
        if isinstance(st, msg.Again):
            pass
        elif isinstance(st, msg.Wait):
            if not served:
                self._derived_finish_pass(source, run, None, ("internal", "codec waits without a request"))
        elif isinstance(st, msg.Done) and run.input_error is not None:
            self._derived_finish_pass(source, run, None, run.input_error)
        elif isinstance(st, msg.Done):
            self._derived_finish_pass(source, run, run.in_off - run.input.offset + st.consumed, None)
        else:
            self._derived_finish_pass(source, run, None, run.input_error or (st.error.code, st.error.message))
        if not self.config.reuse_contexts and run.live is not None:
            inbox, run.inbox = run.inbox, []
            self._derived_save(source, run)
            run.inbox = inbox
