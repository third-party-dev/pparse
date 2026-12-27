"""Finds tags in bytes (spec/hunting.md, "sweep"). The twin of the crate ``pparse-hunt``, with the same hits and the same ends of replies.

Python can't look at each byte, so each pattern is searched by ``bytes.find``: all of it, or with a mask its longest piece whose bits all count. Only where that is
found the rest and the checks are tried."""

from __future__ import annotations

import re
import sys
from array import array
from typing import Callable, List, NamedTuple, Optional, Tuple

from . import msg

#: How much of a range one reply covers at most.
WORK = 67_108_864
#: How far from its pattern a check can read, before it and behind it; and the same behind the start of a shape.
NEAR = 4096
BEHIND = NEAR + 8
SHAPED = 65_532 + 2048
#: Bytes that are looked through at a time.
BLOCK = 1 << 18
#: If a block has more hits than this, it is tried again in smaller pieces, so that memory stays bounded.
MANY = 65_536

_FORMS = {"u8": (1, "little"), "u16le": (2, "little"), "u16be": (2, "big"), "u32le": (4, "little"), "u32be": (4, "big"), "u64le": (8, "little"), "u64be": (8, "big")}


class OwnTag(NamedTuple):
    name: str
    bytes: bytes  # empty for a shape
    mask: bytes  # as long as ``bytes``; empty is all bits
    at: Optional[int]
    align: int
    checks: tuple
    shape: Optional[str]
    before: bool  # of an entry that names others in ``supersedes``: its hits come first at an offset

    def begins(self, head: bytes, length: int) -> bool:
        """If a format that begins where ``head`` does has this tag. ``head`` are the first bytes of ``length``."""
        return _fits(self, head, 0, self.at or 0, (0, length), 1) is not None


class Hit(NamedTuple):
    offset: int  # of the first byte of the pattern
    tag: int  # which one: see ``Matcher.tag``
    passed: int  # a bit for each check that passed
    unknown: int  # and for each that could not be tried


def own(tags, before: bool = False) -> tuple:
    """Tags as they are in a message."""
    return tuple(OwnTag(t.name, bytes(t.bytes or b""), bytes(t.mask or b""), t.at, t.align or 1, tuple(t.checks or ()), t.shape, before) for t in tags)


def tags_of(i: msg.Identification) -> tuple:
    """The tags of an entry: its own, or else one for each signature of ``magic`` that is long enough to be one."""
    before = bool(i.supersedes)
    if i.tags is not None:
        return own(i.tags, before)
    if before:
        return ()
    return tuple(OwnTag("magic-%d" % n, bytes(b), b"", at, 1, (), None, False) for n, (at, b) in enumerate(i.magic) if len(b) >= 4 and len(b) - bytes(b).count(0) >= 3)


def _piece(t: OwnTag) -> Tuple[int, object]:
    """What to search for a tag: where it is in the pattern, and bytes, or a regular expression if no two bytes beside each other count in full."""
    if not t.mask or t.mask.count(255) == len(t.mask):
        return 0, t.bytes
    runs = [(m.start(), m.end()) for m in re.finditer(rb"\xff+", t.mask)]
    # Zeros are found everywhere.
    low, high = max(runs or [(0, 0)], key=lambda r: (r[1] - r[0] - t.bytes[r[0] : r[1]].count(0), r[1] - r[0]))
    if high - low >= 2 and any(t.bytes[low:high]):
        return low, t.bytes[low:high]
    fit = [[v for v in range(256) if (v ^ b) & m == 0] for b, m in zip(t.bytes, t.mask)]
    each = [b"[" + b"".join(b"\\x%02x" % v for v in f) + b"]" for f in fit]
    # The byte that fewest others are like and that is no zero, with those around it: a run of zeros has none, however long it is.
    k = min((n for n, f in enumerate(fit) if 0 not in f), key=lambda n: len(fit[n]), default=0)
    return k, re.compile(b"(?<=" + b"".join(each[:k]) + b")(?=" + b"".join(each[k:]) + b")" + each[k], re.S)


class _TooMany(Exception):
    pass


class Matcher:
    """A set of tags to look for: (entry, tag) pairs."""

    def __init__(self, tags: List[Tuple[str, OwnTag]]):
        # A pattern of one byte or a mask of another length can't come from a manifest. Such a tag finds nothing.
        good = [(e, t) for e, t in tags if (t.shape or 2 <= len(t.bytes) <= 255 and len(t.mask) in (0, len(t.bytes))) and t.align > 0 and len(t.checks) <= 64]
        self.tags = sorted(good, key=lambda x: (not x[1].before, x[0].encode(), x[1].name.encode()))
        self._shapes = [n for n, (_, t) in enumerate(self.tags) if t.shape]
        # Tags with the same piece are searched once.
        pieces: dict = {}
        for n, (_, t) in enumerate(self.tags):
            if not t.shape:
                k, what = _piece(t)
                pieces.setdefault(what, []).append((n, k, t))
        self._pieces = list(pieces.items())

    def tag(self, n: int) -> Tuple[str, str]:
        entry, t = self.tags[n]
        return entry, t.name

    def about(self, n: int) -> Tuple[str, str, int]:
        """The entry, the name and the number of checks of a tag."""
        entry, t = self.tags[n]
        return entry, t.name, len(t.checks)

    def _block(self, data: bytes, at: int, space: Tuple[int, int], low: int, high: int, align: int, most: int) -> List[Hit]:
        """The hits whose pattern starts in ``low`` to ``high``, sorted. ``data`` are the bytes from ``at`` on."""
        out: List[Hit] = []
        for what, tags in self._pieces:
            for k in sorted({k for _, k, _ in tags}):
                here = [(n, t) for n, k_, t in tags if k_ == k]
                first, last = low - at + k, high - at + k
                if isinstance(what, bytes):
                    i = data.find(what, first, last + len(what) - 1)
                    places = iter(lambda: i, -1)
                else:
                    places = _until(what, data, first, last)
                for i in places:
                    offset = at + i - k
                    for n, t in here:
                        bits = _fits(t, data, at, offset, space, align)
                        if bits is not None:
                            if len(out) >= most:
                                raise _TooMany
                            out.append(Hit(offset, n, *bits))
                    if isinstance(what, bytes):
                        i = data.find(what, i + 1, last + len(what) - 1)
        if self._shapes:
            offset = space[0] + -(-(low - space[0]) // 4) * 4
            first, last = offset - at, min(high - at + 3, len(data))
            if last - first >= 4:
                words = array("I", data[first : first + (last - first) // 4 * 4])
                if sys.byteorder != "little":
                    words.byteswap()
                for i in [i for i, w in enumerate(words) if 0 < w < 65536 and not w & 3]:
                    o = offset + 4 * i
                    if (o - space[0]) % align == 0 and _table(data, o - at, words[i], space[1] - o):
                        if len(out) + len(self._shapes) > most:
                            raise _TooMany
                        out.extend(Hit(o, n, 0, 0) for n in self._shapes)
        out.sort()
        return out

    def sweep(self, read: Callable[[int, int], bytes], space: Tuple[int, int], range_: Tuple[int, int], align: int, most: int, work: int = WORK) -> Tuple[List[Hit], Optional[int]]:
        """The hits in a range, sorted, and where to go on: after ``most`` hits, all of the last offset included, or after ``work`` bytes. Ranges are (from, to).
        ``read(offset, length)`` gives fewer bytes where the source ends."""
        hits: List[Hit] = []
        pos, size = range_[0], BLOCK
        end = min(range_[1], range_[0] + max(work, 1))
        behind = SHAPED if self._shapes else BEHIND
        many = max(MANY, len(self.tags))
        while pos < end:
            to = min(end, pos + BLOCK)
            low = min(max(pos - NEAR, space[0]), pos)
            data = bytes(read(low, min(to + behind, max(space[1], to)) - low))
            if len(data) <= pos - low:
                return hits, None
            while pos < to:
                part = min(to, pos + size)
                try:
                    hits += self._block(data, low, space, pos, part, align, many)
                except _TooMany:
                    size = max(size // 4, 1)
                    continue
                if most > 0 and len(hits) >= most:
                    last = hits[most - 1].offset
                    n = most
                    while n < len(hits) and hits[n].offset == last:
                        n += 1
                    following = last + 1
                    return hits[:n], following if following < range_[1] and following < low + len(data) else None
                pos, size = part, min(size * 2, BLOCK)
            if low + len(data) < to:
                return hits, None
        return hits, pos if pos < range_[1] else None


def _until(what, data: bytes, first: int, last: int):
    for m in what.finditer(data, first):
        if m.start() >= last:
            return
        yield m.start()


def _number(data: bytes, at: int, offset: int, space: Tuple[int, int], off: int, form: str) -> Optional[int]:
    """The number ``off`` bytes from ``offset``, if all of it is in the space and was read."""
    width, order = _FORMS[form]
    place = offset + off
    if place < space[0] or place + width > space[1] or place < at or place - at + width > len(data):
        return None
    return int.from_bytes(data[place - at : place - at + width], order)


def _passes(test, v: int, data: bytes, at: int, offset: int, space: Tuple[int, int], off: int) -> Optional[bool]:
    if isinstance(test, msg.RangeTest):
        return test.low <= v <= test.high
    if isinstance(test, msg.InTest):
        return v in test.numbers
    if isinstance(test, msg.MaskTest):
        return v & test.mask == test.value
    if isinstance(test, msg.MultipleTest):
        return v % test.of == 0
    if isinstance(test, msg.SameTest):
        other = _number(data, at, offset, space, test.at, test.type)
        return None if other is None else other == v
    return offset + off + v + test.extra <= space[1]


def _fits(t: OwnTag, data: bytes, at: int, offset: int, space: Tuple[int, int], align: int) -> Optional[Tuple[int, int]]:
    """If the tag is at ``offset``: the bits of the checks that passed, and of those that could not be tried."""
    i, n = offset - at, len(t.bytes)
    if i < 0 or offset < space[0] or offset + n > space[1] or i + n > len(data):
        return None
    if any((h ^ b) & m for h, b, m in zip(data[i : i + n], t.bytes, t.mask)) if t.mask else data[i : i + n] != t.bytes:
        return None
    if t.at is not None:
        start = offset - t.at - space[0]
        if start < 0 or start % align or start % t.align:
            return None
    passed = unknown = 0
    for n, c in enumerate(t.checks):
        v = _number(data, at, offset, space, c.at, c.type)
        good = None if v is None else _passes(c.test, v, data, at, offset, space, c.at)
        if good:
            passed |= 1 << n
        elif good is None:
            unknown |= 1 << n
        elif c.need == "required":
            return None
    return passed, unknown


def _table(b: bytes, s: int, root: int, end: int) -> bool:
    """The rest of the shape ``flatbuffer`` (spec/hunting.md, "Shapes"): the root table at ``root`` from ``s``, and its vtable. ``end`` is that of the space, from ``s``."""
    if s + root + 4 > len(b):
        return False
    back = int.from_bytes(b[s + root : s + root + 4], "little", signed=True)
    v = root - back
    if back == 0 or not 4 <= v <= 65_532 or v % 2 or s + v + 4 > len(b):
        return False
    size, length = int.from_bytes(b[s + v : s + v + 2], "little"), int.from_bytes(b[s + v + 2 : s + v + 4], "little")
    if not 6 <= size <= 2048 or size % 2 or length < 4 or (v < root + length and root < v + size) or max(v + size, root + length) > end or s + v + size > len(b):
        return False
    fields = [int.from_bytes(b[i : i + 2], "little") for i in range(s + v + 4, s + v + size, 2)]
    there = [f for f in fields if f]
    return fields[-1] != 0 and len(set(there)) == len(there) and all(4 <= f < length for f in there)
