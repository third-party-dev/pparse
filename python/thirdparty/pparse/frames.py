"""Where a format ends, and what can be tested without a parser: the recipes of a catalog (spec/hunting.md, "Frames"). The twin of ``pparse-host``'s
``hunt/frames.rs``."""

from __future__ import annotations

import zlib
from typing import Any, Callable, List, NamedTuple, Optional, Tuple

from . import msg
from .driver import _crc32c as crc32c

_TOP = 1 << 64
_FORMS = {"u8": (1, "little"), "u16le": (2, "little"), "u16be": (2, "big"), "u24be": (3, "big"), "u32le": (4, "little"), "u32be": (4, "big"), "u64le": (8, "little"), "u64be": (8, "big")}
_OPS = ("add", "sub", "mul", "shl", "align")
_KINDS = ("crc32", "crc32c", "adler32")
#: How deep nums can be in one another.
DEPTH = 6
ENTRIES = 4096
#: Bytes that are looked through at a time, and what a read of a few numbers gets.
BLOCK, NEAR = 1 << 20, 4096
#: How much is looked through for the last of a mark.
MARKS = 64 << 20


# ---------- a recipe from a message ----------


def _need(ok, why: str) -> None:
    if not ok:
        raise msg.MessageError("a frame: " + why)


def _u64(v: Any, least: int = 0) -> int:
    _need(type(v) is int and least <= v < _TOP, "a number is not one")
    return v


def _items(v: Any, n: int) -> list:
    _need(isinstance(v, list) and len(v) == n, "a list has another length")
    return v


def _bytes(v: Any, least: int, most: int) -> bytes:
    _need(isinstance(v, bytes) and least <= len(v) <= most, "bytes are too few or too many")
    return v


def _place(v: Any) -> Tuple[int, str]:
    at, form = _items(v, 2)
    _need(type(form) is str and form in _FORMS, "an unknown type")
    return _u64(at), form


def _num(v: Any, depth: int = 1) -> Any:
    """A number, or a tuple whose first member says what it is."""
    if type(v) is int:
        return _u64(v)
    _need(depth <= DEPTH and isinstance(v, list) and v and type(v[0]) is str, "a num is none")
    if v[0] == "field":
        return ("field", *_place(v[1:]))
    if v[0] == "swap":
        _, n, a, b = _items(v, 4)
        return "swap", _num(n, depth + 1), _u64(a), _u64(b)
    _need(v[0] in _OPS, "an unknown operation")
    op, a, b = _items(v, 3)
    return op, _num(a, depth + 1), _num(b, depth + 1)


def _map(v: Any, need: Tuple[str, ...], can: Tuple[str, ...] = ()) -> dict:
    _need(isinstance(v, dict) and set(need) <= set(v) <= {*need, *can}, "the fields are others")
    return v


def _kind(v: Any) -> str:
    _need(type(v) is str and v in _KINDS, "an unknown sum")
    return v


class Chunks(NamedTuple):
    at: int
    add: int
    align: int
    length: tuple  # (place, type), or ("bytes", place of their count, place of the first)
    long: Optional[tuple]  # (length, place, type)
    sum: Optional[tuple]  # (kind, from, type)
    last: Optional[tuple]  # (place, bytes)
    only: Optional[tuple]  # (place, [bytes])
    mark: Optional[bytes]
    count: Any
    within: Optional[tuple]  # (least, most)


class Table(NamedTuple):
    at: Any
    count: Any
    each: int
    offset: tuple
    length: tuple
    align: int
    add: int


class Sum(NamedTuple):
    kind: str
    start: Any
    length: Any
    at: tuple
    zero: Optional[Tuple[int, int]]


class Frame(NamedTuple):
    size: tuple  # ("number", num), ("chunks", Chunks), ("table", Table), ("mark", bytes, extra, which), ("cases", [(place, bytes, size)])
    sums: List[Sum]


def _chunks(v: Any) -> Chunks:
    m = _map(v, ("at", "add", "align", "length"), ("long", "sum", "last", "only", "mark", "count", "within"))
    length = m["length"]
    if isinstance(length, list) and length[:1] == ["bytes"]:
        _, count, first = _items(length, 3)
        length = "bytes", _u64(count), _u64(first)
    else:
        length = _place(length)
    long = sum_ = last = only = mark = count = within = None
    if "long" in m:
        value, at, form = _items(m["long"], 3)
        long = (_u64(value), *_place([at, form]))
    if "sum" in m:
        kind, start, form = _items(m["sum"], 3)
        sum_ = (_kind(kind), *_place([start, form]))
    if "last" in m:
        at, b = _items(m["last"], 2)
        last = _u64(at), _bytes(b, 1, 8)
    if "only" in m:
        at, some = _items(m["only"], 2)
        _need(isinstance(some, list) and 1 <= len(some) <= 32, "the chunks that there can be are none or too many")
        only = _u64(at), [_bytes(b, 1, 8) for b in some]
    if "mark" in m:
        _need(last is not None, "a mark comes behind a last chunk")
        mark = _bytes(m["mark"], 2, 16)
    if "count" in m:
        _need(last is None, "chunks end by one thing")
        count = _num(m["count"])
    if "within" in m:
        least, most = _items(m["within"], 2)
        within = _u64(least), _num(most)
    return Chunks(_u64(m["at"]), _u64(m["add"]), _u64(m["align"], 1), length, long, sum_, last, only, mark, count, within)


def _size(size: Any, inside: bool = False) -> tuple:
    _need(isinstance(size, list) and size, "a size is none")
    if size[0] == "number":
        return "number", _num(_items(size, 2)[1])
    if size[0] == "chunks":
        return "chunks", _chunks(_items(size, 2)[1])
    if size[0] == "table":
        t = _map(_items(size, 2)[1], ("at", "count", "each", "offset", "length", "align"), ("add",))
        return "table", Table(_num(t["at"]), _num(t["count"]), _u64(t["each"], 1), _place(t["offset"]), _place(t["length"]), _u64(t["align"], 1), _u64(t.get("add", 0)))
    if size[0] == "cases" and not inside:
        some = _items(size, 2)[1]
        _need(isinstance(some, list) and 1 <= len(some) <= 8, "cases are none or too many")
        return "cases", [(_u64(at), _bytes(b, 1, 16), _size(one, True)) for at, b, one in (_items(c, 3) for c in some)]
    kind, mark, extra, which = _items(size, 4)
    _need(kind == "mark" and which in ("first", "last"), "an unknown size")
    return "mark", _bytes(mark, 2, 16), _u64(extra), which


def read(v: Any) -> Frame:
    """A frame from its value. ``MessageError`` if it is none."""
    m = _map(v, ("size",), ("sums",))
    size = _size(m["size"])
    sums = m.get("sums", [])
    _need(isinstance(sums, list) and ("sums" not in m or 1 <= len(sums) <= 8), "sums are none or too many")
    out = []
    for s in sums:
        s = _map(s, ("kind", "from", "length", "at"), ("zero",))
        zero = tuple(_u64(n) for n in _items(s["zero"], 2)) if "zero" in s else None
        out.append(Sum(_kind(s["kind"]), _num(s["from"]), _num(s["length"]), _place(s["at"]), zero))
    return Frame(size, out)


# ---------- what it says about bytes ----------


class Budget:
    """What all frames of a file can take."""

    def __init__(self):
        self.steps = 1 << 20
        self.bytes = 256 << 20


class Framed(NamedTuple):
    length: Optional[int]  # None: the end was not found
    end: str
    confidence: str
    evidence: List[str]


class _None(Exception):
    """This is no frame."""


class _Cut(Exception):
    pass


class _Look:
    """The bytes from the start of the format on."""

    def __init__(self, get: Callable[[int, int], bytes], room: int, budget: Budget):
        self.get, self.room, self.budget = get, room, budget
        self.at, self.near = 0, b""

    def few(self, at: int, n: int) -> Optional[bytes]:
        """``n`` bytes, NEAR at most, if they are there."""
        if at + n > self.room:
            return None
        if not self.at <= at or at + n > self.at + len(self.near):
            self.at, self.near = at, bytes(self.get(at, min(NEAR, self.room - at)))
        got = self.near[at - self.at : at - self.at + n]
        return got if len(got) == n else None

    def field(self, at: int, form: str) -> Optional[int]:
        width, order = _FORMS[form]
        got = self.few(at, width)
        return None if got is None else int.from_bytes(got, order)

    def num(self, n: Any) -> Optional[int]:
        if type(n) is int:
            return n
        if n[0] == "field":
            return self.field(n[1], n[2])
        a = self.num(n[1])
        if n[0] == "swap":
            return n[3] if a == n[2] else a
        b = self.num(n[2])
        if a is None or b is None:
            return None
        if n[0] == "add":
            v = a + b
        elif n[0] == "sub":
            if b > a:
                return None
            v = a - b
        elif n[0] == "mul":
            v = a * b
        elif n[0] == "shl":
            if b > 63:
                return None
            v = a << b
        else:
            if b == 0:
                return None
            v = _up(a, b)
        return v if v < _TOP else None

    def must(self, n: Any) -> int:
        v = self.num(n)
        if v is None:
            raise _None
        return v

    def step(self) -> None:
        if self.budget.steps == 0:
            raise _None
        self.budget.steps -= 1

    def find(self, mark: bytes, start: int, last: bool) -> int:
        """Where a mark is, from ``start`` on."""
        if last and self.room - start > MARKS:
            raise _None
        at, found = start, None
        while at < self.room:
            n = min(BLOCK, self.room - at)
            if n > self.budget.bytes:
                raise _None
            self.budget.bytes -= n
            data = bytes(self.get(at, min(n + len(mark) - 1, self.room - at)))
            i = data.rfind(mark) if last else data.find(mark)
            if i >= 0:
                found = at + i
                if not last:
                    break
            at += n
        if found is None:
            raise _Cut
        return found

    def sum(self, kind: str, start: int, to: int, zero: Optional[Tuple[int, int]] = None) -> Optional[int]:
        """``None`` if the limit is reached."""
        if to - start > self.budget.bytes:
            return None
        self.budget.bytes -= to - start
        v = 1 if kind == "adler32" else 0
        for at in range(start, to, BLOCK):
            data = bytes(self.get(at, min(BLOCK, to - at)))
            if zero is not None:
                low, high = max(zero[0], at), min(zero[0] + zero[1], at + len(data))
                if low < high:
                    data = data[: low - at] + bytes(high - low) + data[high - at :]
            v = zlib.adler32(data, v) if kind == "adler32" else zlib.crc32(data, v) if kind == "crc32" else crc32c(data, v)
        return v


def _up(a: int, b: int) -> int:
    return -(-a // b) * b


def _walk(look: _Look, c: Chunks, tested: list) -> Tuple[int, str]:
    """The end of chunks, and what it is. ``tested`` gets for each sum if it was right."""
    at, n = c.at, 0
    count = None if c.count is None else look.must(c.count)
    most = None if c.within is None else look.must(c.within[1])
    ends = c.last is not None or count is not None
    while True:
        if count is not None and n == count:
            return at, "exact"
        if not ends and at == look.room and n:
            return at, "claimed"
        look.step()
        if c.only is not None:
            got = [look.few(at + c.only[0], len(b)) for b in c.only[1]]
            if not any(g == b for g, b in zip(got, c.only[1])):
                if ends and any(g is None for g in got):
                    raise _Cut
                if ends or not n:
                    raise _None
                return at, "claimed"
        if c.length[0] == "bytes":
            many = look.few(at + c.length[1], 1)
            each = None if many is None else look.few(at + c.length[2], many[0])
            length = None if each is None else many[0] + sum(each)
        else:
            length = look.field(at + c.length[0], c.length[1])
        if c.long is not None and length == c.long[0]:
            length = look.field(at + c.long[1], c.long[2])
        if length is None:
            raise _Cut
        if most is not None and not c.within[0] <= length <= most:
            if ends or not n:
                raise _None
            return at, "claimed"
        size = _up(c.add + length, c.align)
        if size == 0:
            raise _None
        last = False
        if c.last is not None:
            got = look.few(at + c.last[0], len(c.last[1]))
            if got is None:
                raise _Cut
            last = got == c.last[1]
        if last and c.mark is not None:
            return look.find(c.mark, at, False) + len(c.mark), "exact"
        if at + size > look.room:
            raise _Cut
        if c.sum is not None:
            kind, start, form = c.sum
            to = size - _FORMS[form][0]
            if to < start:
                tested.append(False)
            else:
                v = look.sum(kind, at + start, at + to)
                tested.append(None if v is None else v == look.field(at + to, form))
        at, n = at + size, n + 1
        if last:
            return at, "exact"


def _table(look: _Look, t: Table) -> int:
    at, count = look.must(t.at), look.must(t.count)
    if count > ENTRIES:
        raise _None
    end = at + count * t.each
    if end > look.room:
        raise _Cut
    for n in range(count):
        look.step()
        offset, length = (look.field(at + n * t.each + p, form) for p, form in (t.offset, t.length))
        if offset is None or length is None:
            raise _Cut
        end = max(end, offset + length + t.add)
    return _up(end, t.align)


def _covered(ranges: List[Tuple[int, int]], end: int) -> bool:
    to = 64
    for start, stop in sorted(ranges):
        if start <= to:
            to = max(to, stop)
    return to >= end


def look(f: Frame, get: Callable[[int, int], bytes], room: int, budget: Budget) -> Optional[Framed]:
    """What a frame says about the bytes that ``get`` gives, of which there are ``room``. ``None``: it is no frame."""
    b, size, tested = _Look(get, room, budget), f.size, []  # type: _Look, Optional[tuple], List[Optional[bool]]
    if size[0] == "cases":
        size = next((s for at, want, s in size[1] if b.few(at, len(want)) == want), None)
        if size is None:
            return None
    kind = size[0]
    ends = "claimed"
    try:
        if kind == "number":
            end = b.must(size[1])
        elif kind == "chunks":
            end, ends = _walk(b, size[1], tested)
        elif kind == "table":
            end = _table(b, size[1])
        else:
            end = b.find(size[1], 0, size[3] == "last") + len(size[1]) + size[2]
        if end > room:
            raise _Cut
    except _None:
        return None
    except _Cut:
        good = any(tested) and False not in tested
        return Framed(None, "open", "likely" if good else "weak", ["cut"] + (["sum-wrong"] if False in tested else []))
    if end == 0:
        return None
    all_chunks = bool(tested) and all(tested)
    ranges = []
    for s in f.sums:
        start, length, value = b.num(s.start), b.num(s.length), b.field(*s.at)
        if start is None or length is None or value is None or start + length > room:
            tested.append(False)
            continue
        v = b.sum(s.kind, start, start + length, s.zero)
        tested.append(None if v is None else v == value)
        ranges.append((start, start + length))
    evidence, confidence = ["size" if kind == "number" else kind], "weak" if kind == "mark" else "likely"
    if False in tested:
        return Framed(end, ends, "weak", evidence + ["sum-wrong"])
    if None in tested:
        return Framed(end, ends, confidence, evidence + ["sum-not-tested"])
    if tested:
        if all_chunks or _covered(ranges, end):
            return Framed(end, ends, "sure", evidence + ["sum"])
        return Framed(end, ends, "likely", evidence + ["sum-of-header"])
    return Framed(end, ends, confidence, evidence)
