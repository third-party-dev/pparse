"""``contents`` requests: what a container in a hunt holds, and the limits for all of a hunt's containers together (spec/hunting.md, "Inside of findings"). The twin of the
Rust driver's ``contents.rs``, with what ``derive.rs`` does for a hunt only."""

from __future__ import annotations

from dataclasses import dataclass, field, replace
from typing import Any, Dict, List, Optional, Tuple

from . import cbor, msg
from .cbor import PairMap, Span
from .store import StoreError

FINDING, CONTENT = "finding", "content"
#: The kinds of nodes that have a node of the kind ``data`` below them, or, for an entry, a span that is its data.
HOLDERS = ("entry", "stream", "block", "section")
#: A gap that is shorter is not looked at.
GAP = 256
#: Marks of its own that a container may have in a gap: the header of the next entry, and one more for what describes it.
OWN = 2
MAX_FORMATS = 16
#: Contents of up to this size are compared, and how many of them are remembered.
SMALL = 16 << 20
REMEMBERED = 1 << 16
#: Decoded output that all sources of a hunt keep together.
KEPT = 64 << 20
KEEPERS = 256
#: How often a hunt may decode as much as ``hunt_decoded`` says, with what it decodes again.
AGAIN = 16
#: Output so far of a stream whose state can be large, and how many of these may be in plugins. A saved state that is not larger is kept in any case.
LARGE = 1 << 24
LARGE_SESSIONS = 2
SMALL_STATE = 1 << 12
_END = 1 << 64


@dataclass
class Inside:
    """What a hunt knows of contents."""

    #: Of containers whose contents are being asked for: what is listed, and how many are left out.
    lists: Dict[int, Tuple[list, int]] = field(default_factory=dict)
    listed: int = 0
    #: Contents that are remembered, by what is cheap to compare. A digest is only made for a second one.
    seen: Dict[tuple, list] = field(default_factory=dict)
    remembered: int = 0
    #: Bytes that were decoded for the first time, and the same with what was decoded again.
    decoded: int = 0
    work: int = 0
    may_decode: Optional[int] = None
    #: Digests that were asked for. A directory can name one member again and again.
    digests: Dict[tuple, bytes] = field(default_factory=dict)
    #: Derived sources that keep output, the one used last at the end.
    kept: List[int] = field(default_factory=list)
    #: Another place in a derived source: (source, its run).
    other: Optional[tuple] = None


def value_field(v: Any, name: str) -> Any:
    """A field of a node's value, or None."""
    return next((x for k, x in v.pairs if k == name), None) if isinstance(v, PairMap) else None


def _end(r: Span) -> int:
    return r.offset + r.length


def gaps(whole: Span, taken: list) -> List[Span]:
    """What of ``whole`` is in none of ``taken``, if it is long enough."""
    end, at, out = _end(whole), whole.offset, []
    for t in [*sorted(taken, key=lambda t: t.offset), Span(whole.source, end, 0)]:
        to = min(t.offset, end)
        if to >= at + GAP:
            out.append(Span(whole.source, at, to - at))
        at = max(at, _end(t))
    return out


class ContentsMixin:
    def _node_or_none(self, n):
        try:
            return self.store.node(n)
        except StoreError:
            return None

    def _below(self, n) -> list:
        try:
            return self.store.children(n)
        except StoreError:
            return []

    def _contents(self, asker, req):
        node = req.node
        if asker == node or not self._in_subtree(node, asker):
            return msg.ErrorReply(msg.StepError("scope", "contents of a node that is not below the one that asks"))
        made = self._inside.lists.get(node.id)
        if made is None:
            made = self._inside.lists[node.id] = self._list(asker, node)
        items, left = made
        start = min(req.after, len(items))
        to = min(start + req.max, len(items))
        following = to if to < len(items) else None
        if following is None:
            del self._inside.lists[node.id]
        return msg.ContentsReply(items[start:to], following, left)

    def _list(self, asker, node) -> Tuple[list, int]:
        items: list = []
        taken: list = []
        below = self._below(node)
        whole = self._node_or_none(node).span
        between = lambda kind, r: msg.ContentItem(kind, r, None, [], None, None, [], None, None)
        for c in below:
            if self.store.kind_of(c) == "trailing":
                r = self._node_or_none(c).span
                if r is not None and r.length > 0:
                    items.append(between("rest", r))
                    taken.append(r)
        rests = len(items)
        names = [self._name(c) for c in below]
        all_: Dict[Any, int] = {}
        for n in names:
            all_[n] = all_.get(n, 0) + 1
        before: Dict[Any, int] = {}
        for at, (c, name) in enumerate(zip(below, names)):
            before[name] = before.get(name, 0) + 1
            self._holder(c, whole, [at], name, before[name] if name is not None and all_[name] > 1 else None, items, taken)
        if not items and not taken:
            return items, 0
        if whole is not None:
            own = self._own_formats(node, whole)
            for r in gaps(whole, taken):
                if r.offset == whole.offset:
                    # The container begins there: it would be found in itself, and again in that.
                    r = Span(r.source, r.offset + 1, r.length - 1)
                if self._more_than_own(own, r):
                    items.append(between("gap", r))
        # How many contents this one is in.
        level, at = 0, asker
        while at is not None:
            level += self.store.kind_of(at) == CONTENT
            at = self.store.parent(at)
        room = 0 if level >= self.config.hunt_levels else max(self.config.hunt_contents - self._inside.listed, 0)
        # A rest says where the format ends. Without it, a finding would take all that is behind it.
        room += rests
        left = max(len(items) - room, 0)
        del items[room:]
        self._inside.listed += len(items) - rests
        for i, x in enumerate(items):
            if x.kind == "entry" and x.range is not None:
                items[i] = replace(x, same=self._same(x.range, tuple(x.formats)))
        return items, left

    def _name(self, n) -> Optional[bytes]:
        view = self._node_or_none(n)
        v = value_field(view.value, "name") if view is not None else None
        return v.encode() if isinstance(v, str) else v.raw if isinstance(v, cbor.EncodedText) else v if isinstance(v, bytes) else None

    def _holder(self, n, whole, at: list, name: Optional[bytes], occurrence: Optional[int], items: list, taken: list) -> None:
        """One entry of a container, and which part of the container it takes."""
        v = self._node_or_none(n)
        if v is None or v.kind not in HOLDERS:
            return
        entry = v.kind == "entry"
        number = lambda name: x if type(x := value_field(v.value, name)) is int and 0 <= x < _END else None
        packed = number("data_offset"), number("compressed_size")
        below = self._below(n)
        kinds = [self.store.kind_of(c) for c in below]
        data = below[kinds.index("data")] if "data" in kinds else None
        errors = [e for x in (data, n) if x is not None for _, e in self.store.errors(x)[:1]]
        error = errors[0].code if errors else None
        r = self._node_or_none(data).span if data is not None else None
        if r is None and entry:
            r = v.span
        if r is not None:
            r = self._there(r)
        # Bytes that nobody can read say nothing.
        if error == "unsupported":
            r = None
        before = len(taken)
        if whole is None:
            pass
        elif r is not None and r.source == whole.source:
            taken.append(r)
        elif r is not None:
            end = self.derived_end(r.source)
            used = end.consumed if end is not None else None
            derivation = self.store.source(r.source).derivation
            inputs = derivation.inputs if derivation is not None else []
            for i in inputs:
                if i.source == whole.source:
                    taken.append(Span(i.source, i.offset, min(i.length, used) if len(inputs) == 1 and used is not None else i.length))
        elif None not in packed:
            # What could not be read is no gap.
            taken.append(Span(whole.source, min(whole.offset + packed[0], _END - 1), packed[1]))
        if r is not None and r.length > 0 or error is not None:
            r = r if r is not None and r.length > 0 else None
            own = whole.source if whole is not None else None
            known = error is None or r is not None and r.source == own
            # What was read of it, and its node, which may have something behind the data.
            ends = [*taken[before:], *([v.span] if v.span is not None and error is None else [])]
            to = max((min(_end(e), _END - 1) for e in ends if known and e.source == own), default=None)
            text = name
            if name is not None:
                try:
                    text = name.decode()
                except UnicodeDecodeError:
                    pass
            items.append(msg.ContentItem("entry", r, text, self._formats(name), error, None, at, occurrence, to))
        if data is None:
            for place, (b, kind) in enumerate(zip(below, kinds)):
                if kind == "block":
                    self._holder(b, whole, [*at, place], self._name(b), None, items, taken)

    def _there(self, r: Span) -> Span:
        """The part of a range that its source has, if that is known."""
        end = self.store.source(r.source).end
        return Span(r.source, r.offset, min(r.length, max(end[1] - r.offset, 0))) if end[0] == "final" else r

    def _formats(self, name: Optional[bytes]) -> List[str]:
        table = self._table()
        return [e.name for e in table.named(name)[:MAX_FORMATS]] if name is not None and table is not None else []

    def _own_formats(self, node, whole: Span) -> set:
        """The format of a container, and those that it is built on: its parser names them in ``supersedes``, and the container begins with their magic. A pickle in
        a gap of a PyTorch file that is a ZIP is not one of these."""
        id, table = self._node_or_none(node).parser.id, self._table()
        entries = table.entries if table is not None else ()
        names = {s for e in entries if e.plugin == id for s in e.supersedes}
        begins = lambda e: any(o + len(b) <= whole.length and self.read_range(Span(whole.source, whole.offset + o, len(b))) == b for o, b in e.magic)
        return {id} | {e.name for e in entries if e.name in names and begins(e)}

    def _more_than_own(self, own: set, gap: Span) -> bool:
        """If a gap has tags that are not only the marks of the container itself, whose formats are ``own``."""
        count, at = 0, gap.offset
        while at is not None:
            found = self.sweep_range(gap, Span(gap.source, at, _end(gap) - at), None, 1, 64)
            for h in found.hits:
                count += 1
                if found.matcher.tag(h.tag)[0] not in own or count > OWN:
                    return True
            at = found.next
        return False

    def _same(self, r: Span, formats: tuple) -> Optional[Span]:
        """The range of an earlier content with equal bytes and formats. This one is remembered if there is none."""
        if r.length > SMALL:
            return None
        inside = self._inside
        others = inside.seen.get((r.length, formats), [])
        mine = None
        if any(e == r for e, _ in others):
            return r
        if others:
            mine = self._digest("sha256", r)
            for o in others:
                if o[1] is None:
                    o[1] = self._digest("sha256", o[0])
                if o[1] is not None and o[1] == mine:
                    return o[0]
        if inside.remembered < REMEMBERED:
            inside.seen.setdefault((r.length, formats), []).append([r, mine])
            inside.remembered += 1
        return None

    def _digest_once(self, algorithm: str, r: Span) -> Optional[bytes]:
        """``_digest``, once for each range."""
        digests = self._inside.digests
        d = digests.get((algorithm, r))
        if d is None:
            d = self._digest(algorithm, r)
            if d is not None and len(digests) < REMEMBERED:
                digests[(algorithm, r)] = d
        return d

    # ---------- decoding ----------

    def _may_decode(self) -> int:
        """How many bytes a hunt may decode."""
        if self.config.hunt_decoded is not None:
            return self.config.hunt_decoded
        if self._inside.may_decode is None:
            files = sum(s.end[1] for s in self.store.sources.values() if s.kind != "derived" and s.end[0] in ("final", "pending"))
            self._inside.may_decode = (256 << 20) + 20 * files
        return self._inside.may_decode

    def _derived_count(self, source: int, run, before: int) -> None:
        """A step has decoded something. What is decoded once more counts by itself: places far from one another can make each read begin at the start."""
        inside = self._inside
        inside.work += max(run.out_pos - before, 0)
        inside.decoded += max(run.out_pos - run.furthest, 0)
        run.furthest = max(run.furthest, run.out_pos)
        most = self._may_decode()
        if inside.decoded > most and run.end is None or inside.work > most * AGAIN:
            self._derived_finish_pass(source, run, None, ("limit", "the hunt may not decode more"))

    def _derived_other(self, source: int, run, offset: int):
        """A hunt reads a source in two places: where it searches, and where what it found says that something is, which can be far ahead. If only one place were kept, each
        time would begin at the start again. So the one that ``run`` is not at is put aside, for one source. The run to go on with."""
        # Before anything was read there is no place to keep.
        far = not run.pass_done and run.out_pos > 0 and offset > run.out_pos + self.config.derived_keep
        if offset >= run.cache_start and not far:
            return run
        inside = self._inside
        o = None
        if inside.other is not None and inside.other[0] == source:
            (_, o), inside.other = inside.other, None
            # The one further on is nearer to what is far ahead. Both keep their state in the plugin, since a large one can't be saved.
            if not (o.cache_start <= offset and (not far or o.out_pos > run.out_pos)):
                self._derived_free(source, o)
                o = None
        if o is None:
            o = run.another()
            self._derived_restart(source, o, offset)
        o.end, o.furthest, o.stats, o.input_error = run.end, run.furthest, run.stats, run.input_error
        if run.crc_upto > o.crc_upto:
            o.crc, o.crc_upto = run.crc, run.crc_upto
        sessions = self._codec_sessions
        if source in sessions:
            sessions.remove(source)
        if o.live is not None:
            sessions.append(source)
        old, inside.other = inside.other, (source, run)
        self._derived[source] = o
        # That of another source is not needed any more.
        if old is not None and old[1].live is not None:
            s = old[0]
            self._derived_free(s, old[1])
            if s in sessions:
                sessions.remove(s)
            if self._derived[s].live is not None and not self._derived[s].reading:
                sessions.append(s)
        return o

    def _derived_keep_less(self, source: int) -> None:
        """A derived source was read: of all that are, those read the longest ago let go of their output if it is too much. It is decoded again if it is needed again."""
        kept = self._inside.kept
        if kept and kept[-1] == source:
            return
        if source in kept:
            kept.remove(source)
        kept.append(source)
        total, gone = 0, set()
        for n, s in enumerate(reversed(kept)):
            size = 0 if self._derived[s].reading else self._derived[s].held()
            total += size
            if (size == 0 or total > KEPT or n >= KEEPERS) and s != source:
                gone.add(s)
        kept[:] = [s for s in kept if s not in gone]
        for s in gone:
            if not self._derived[s].reading:
                self._derived[s].let_go()

    def _derived_few_large(self, now: int) -> None:
        """A hunt can have two places in one source, and memory for few large ones. No window is larger than the output so far."""
        large = [s for s in self._codec_sessions if not self._derived[s].reading and max(self._derived[s].furthest, self._derived[s].out_pos) > LARGE]
        if len(large) + (now > LARGE) > LARGE_SESSIONS and large:
            # Saving it would take four copies of its window for a moment, and one for as long as nobody reads it.
            run = self._derived[large[0]]
            self._derived_free(large[0], run)
            self._codec_sessions.remove(large[0])
            run.forget()
