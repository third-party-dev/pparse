"""Sources of bytes that are not files (spec/source.md): the memory of a program, a debugger, a store of objects. The twin of ``pparse-msg``'s and
``pparse-platform``'s source.rs.

Messages are lists, as they are written in the specification. A ``Session`` is the host's side. It trusts no answer: each one is checked by the rules of "What
the host checks", and the first one that breaks a rule ends the session."""

from __future__ import annotations

import hashlib
import re
from typing import Any, Callable, Dict, List, NamedTuple, Optional, Set, Tuple

from . import cbor
from .cbor import CborError

VERSION = 1
MOST_ITEMS = 4096
MOST_BYTES = 16 << 20
LONGEST = 4096
#: Most ranges of a map and entries of a list, the pages of one, the bytes of names and labels in it, and the handles that are open.
MOST_PARTS = 1_000_000
MOST_PAGES = 65_536
MOST_NAMES = 64 << 20
MOST_HANDLES = 4096
TOP = (1 << 64) - 1
#: What the host opens by itself. No source can take these over.
OWN = ("file", "http", "https", "data")

CAPABILITIES = ("read", "map", "list")
AT_EXIT = ("untouched", "resumed", "left")
OPENED = ("bytes", "namespace", "both")
STABILITIES = ("still", "watched", "moving")
SPEEDS = ("fast", "network", "slow")
STATES = ("readable", "unreadable", "unsafe")
REASONS = ("complete", "end", "unreadable", "unsafe", "changed", "cancelled", "failed")
CODES = ("unsupported", "invalid", "not-found", "denied", "credentials", "changed", "unavailable", "cancelled", "limit", "internal")

# ----- the messages: each function says whether an item is one of the schema -----

Check = Callable[[Any], bool]


def _int(low: int, high: int) -> Check:
    return lambda v: type(v) is int and low <= v <= high


def _text(low: int, high: int = 1 << 62) -> Check:
    return lambda v: type(v) is str and low <= len(v.encode()) <= high


def _bytes(low: int, high: int = 1 << 62) -> Check:
    return lambda v: type(v) is bytes and low <= len(v) <= high


def _one(names) -> Check:
    return lambda v: type(v) is str and v in names


def _opt(f: Check) -> Check:
    return lambda v: v is None or f(v)


def _list(f: Check, low: int = 0, high: int = 1 << 62) -> Check:
    return lambda v: type(v) is list and low <= len(v) <= high and all(map(f, v))


def _all(*fs: Check) -> Check:
    return lambda v: type(v) is list and len(v) == len(fs) and all(f(x) for f, x in zip(fs, v))


_u64, _version, _snapshot, _name = _int(0, TOP), _int(VERSION, VERSION), _opt(_bytes(1, 256)), _bytes(1, LONGEST)
_bool = lambda v: type(v) is bool  # noqa: E731
_word = lambda v: type(v) is str and re.fullmatch(r"[a-z][a-z0-9+.-]{0,63}", v) is not None  # noqa: E731
_message = _text(0, LONGEST)
_label = _opt(lambda v: _text(0, LONGEST)(v) or _bytes(0, LONGEST)(v))
_locator, _entry = _all(_one(("locator",)), _text(1, 65_536)), _all(_one(("entry",)), _u64, _name)

ASKS: Dict[str, Check] = {
    "hello": _all(_version),
    "open": _all(lambda v: _locator(v) or _entry(v), _list(_all(_text(0), _text(0))), _opt(_list(_all(_text(0), _bytes(0)), 1))),
    "about": _all(_u64),
    "map": _all(_u64, _snapshot, _u64, _int(1, MOST_ITEMS)),
    "read": _all(_u64, _snapshot, _u64, _int(1, MOST_BYTES), _bool),
    "list": _all(_u64, _opt(_name), _int(1, MOST_ITEMS)),
    "cancel": _all(),
    "close": _all(_opt(_u64)),
}
SAYS: Dict[str, Check] = {
    "hello": _all(_version, _word, _text(1, 64), _list(_one(CAPABILITIES), 1, 3), _list(_word, 1, 16), _one(AT_EXIT)),
    "open": _all(_u64, _one(OPENED)),
    "about": _all(_opt(_u64), _one(STABILITIES), _snapshot, _int(1, MOST_BYTES), _int(1, MOST_BYTES), _one(SPEEDS)),
    "map": _all(_list(_all(_u64, _u64, _one(STATES), _label), 0, MOST_ITEMS), _opt(_u64)),
    "read": _all(_bytes(0), _one(REASONS), _opt(_message)),
    "list": _all(_list(_all(_name, _one(OPENED + ("link", "special")), _opt(_u64), _opt(_int(-(1 << 63), (1 << 63) - 1))), 0, MOST_ITEMS), _opt(_name)),
    "close": _all(),
    "error": _all(_one(CODES), _message),
}


def decode(kinds: Dict[str, Check], data: bytes) -> list:
    """One message, of ``ASKS`` or ``SAYS``; ``CborError`` if it is none."""
    v = cbor.decode(data)
    if not (type(v) is list and len(v) >= 2 and type(v[0]) is str and _u64(v[1]) and v[0] in kinds and kinds[v[0]](v[2:])):
        raise CborError("not a message of the schema")
    return v


encode = cbor.encode


# ----- the host's side -----


class Trouble(Exception):
    """Why a request came to nothing: ``kind`` is ``error`` (the source says so, and the session goes on), ``refused`` (the answer breaks the rule ``detail``, and the
    session is over), ``gone`` (there was no answer: ``time`` or ``ended``, and the session is over), ``over`` or ``host`` (the host doesn't ask for this)."""

    RULES = (
        "no message, or not for this request",
        "what it can do, or the names of its schemes",
        "a handle that it gave before",
        "facts about the target that don't fit together",
        "more or fewer bytes than its reason allows",
        "ranges of a map that overlap, or go backwards or too far",
        "more entries than asked for, or the same page again",
    )

    def __init__(self, kind: str, detail: Any = None, message: str = ""):
        super().__init__(kind, detail, message)
        self.kind, self.detail, self.message = kind, detail, message

    def __str__(self) -> str:
        if self.kind == "error":
            # Of the source's own words nothing can be trusted, not even that they are for a terminal.
            return "the source says: " + self.detail + (" (%s)" % ascii(self.message)[1:-1] if self.message else "")
        if self.kind == "refused":
            return "the source gave a wrong answer (%s), and is not asked again" % self.RULES[self.detail - 1]
        if self.kind == "gone":
            return "the source ended by itself" if self.detail == "ended" else "the source did not answer in time, and is not asked again"
        return "the source is closed" if self.kind == "over" else self.detail


class Hello(NamedTuple):
    name: str
    release: str
    capabilities: List[str]
    schemes: List[str]
    at_exit: str


class About(NamedTuple):
    length: Optional[int]
    stability: str
    snapshot: Optional[bytes]
    block: int
    align: int
    speed: str


class Found(NamedTuple):
    """What a map or a list gave: ranges as (start, length, state, label), or entries as (name, kind, size, modified). ``whole`` is false if there was more than the
    host takes."""

    items: List[tuple]
    whole: bool


class _Handle:
    def __init__(self, parent: Optional[int]):
        self.parent = parent  # the handle that it was opened through
        self.about: Optional[About] = None
        self.cursors: Set[bytes] = set()


def _has_password(locator: str) -> bool:
    if "//" not in locator:
        return False
    who, at, _ = re.split("[/?#]", locator.split("//", 1)[1], maxsplit=1)[0].rpartition("@")
    return bool(at) and ":" in who


class Session:
    """``exchange`` takes the bytes of a request and gives those of its answer. If there is none it raises ``TimeoutError`` or ``EOFError``, and is asked for nothing but
    to close after that; what comes of closing doesn't matter."""

    def __init__(self, exchange: Callable[[bytes], bytes]):
        self._exchange = exchange
        self._id = 0
        self._handles: Dict[int, _Handle] = {}
        self._given: Set[int] = set()
        self._over = False
        self.hello = Hello("", "", [], [], "untouched")
        try:
            self.hello = Hello(*self.ask("hello", VERSION)[1:])
        except Trouble:
            self.end()
            raise

    def can(self, what: str) -> bool:
        return what in self.hello.capabilities

    def ask(self, name: str, *args: Any) -> list:
        """What the answer has behind its name and number."""
        if self._over:
            raise Trouble("over")
        why = self._senseless(name, args)
        if why:
            raise Trouble("host", why)
        self._id += 1
        try:
            data = self._exchange(encode([name, self._id, *args]))
        except (EOFError, TimeoutError) as e:
            self.end()
            raise Trouble("gone", "time" if isinstance(e, TimeoutError) else "ended") from None
        try:
            say: Optional[list] = decode(SAYS, data)
        except CborError:
            say = None
        if say is not None and say[1] == self._id and say[0] == "error":
            raise Trouble("error", say[2], say[3])
        rule = getattr(self, "_" + name)(args, *say[2:]) if say is not None and say[:2] == [name, self._id] else 1
        if rule:
            self.end()
            raise Trouble("refused", rule)
        return say[2:]

    def _senseless(self, name: str, args: tuple) -> Optional[str]:
        """What no request of a host may be."""
        if name == "hello" or name == "close" and args[0] is None:
            return None
        if name not in ASKS or name == "cancel":
            return "a host doesn't ask for this"
        if name in CAPABILITIES and not self.can(name):
            return "the source has no " + {"read": "bytes"}.get(name, name)
        handle = args[0]
        if name == "open":
            if len(self._handles) >= MOST_HANDLES:
                return "too many handles are open"
            if args[0][0] == "locator":
                return "a locator can't have a password: give it as a credential" if _has_password(args[0][1]) else None
            handle = args[0][1]
        if name == "read" and args[2] + args[3] > TOP:
            return "a read of bytes that can't be"
        if handle not in self._handles:
            return "the handle isn't open"
        if name in ("map", "read") and self._handles[handle].about is None:
            return "nothing is known about the handle yet"
        return None

    # Each gives the number of the first rule that an answer breaks, or None.

    def _hello(self, ask, version, name, release, capabilities, schemes, at_exit) -> Optional[int]:
        once = len(set(capabilities)) == len(capabilities) and len(set(schemes)) == len(schemes)
        good = once and ("read" in capabilities or "list" in capabilities and "map" not in capabilities) and not set(schemes) & set(OWN)
        return None if good else 2

    def _open(self, ask, handle, kind) -> Optional[int]:
        if handle in self._given:
            return 3
        self._given.add(handle)
        self._handles[handle] = _Handle(ask[0][1] if ask[0][0] == "entry" else None)
        return None

    def _about(self, ask, *say) -> Optional[int]:
        a = About(*say)
        if a.length is None and not self.can("map") or (a.snapshot is None) != (a.stability == "moving") or a.align & (a.align - 1) or a.align > a.block:
            return 4
        self._handles[ask[0]].about = a
        return None

    def _read(self, ask, data, reason, message) -> Optional[int]:
        handle, _, offset, length, _ = ask
        a = self._handles[handle].about
        if len(data) > length or (reason == "complete") != (len(data) == length) or reason == "changed" and (data or a.stability == "moving"):
            return 5
        to = offset + len(data)
        if a.length is not None and (to != max(a.length, offset) if reason == "end" else data and to > a.length):
            return 5
        return None

    def _map(self, ask, ranges, following) -> Optional[int]:
        handle, _, start, most = ask
        top = self._handles[handle].about.length
        top, at = TOP if top is None else top, start
        if len(ranges) > most:
            return 6
        for begin, length, _, _ in ranges:
            if begin < at or not length or begin + length > top:
                return 6
            at = begin + length
        return 6 if following is not None and (following < at or following <= start) else None

    def _list(self, ask, entries, cursor) -> Optional[int]:
        before = self._handles[ask[0]].cursors
        if ask[1] is None:
            before.clear()
        if cursor is not None:
            digest = hashlib.sha256(cursor).digest()
            if digest in before:
                return 7
            before.add(digest)
        return 7 if len(entries) > ask[2] else None

    def _close(self, ask) -> Optional[int]:
        if ask[0] is None:
            self._handles.clear()
            self._over = True
            return None
        gone = [ask[0]]
        while gone:
            h = gone.pop()
            self._handles.pop(h, None)
            gone += [n for n, x in self._handles.items() if x.parent == h]
        return None

    def end(self) -> None:
        """The source leaves its target as it promised. What it answers doesn't matter any more."""
        if not self._over:
            self._close((None,))
            self._id += 1
            self._exchange(encode(["close", self._id, None]))

    def __enter__(self) -> "Session":
        return self

    def __exit__(self, *_: Any) -> None:
        self.end()

    # What a host does with it.

    def open(self, target: list, options: Tuple = (), credentials: Optional[list] = None) -> Tuple[int, str]:
        handle, kind = self.ask("open", target, [list(o) for o in options], credentials)
        return handle, kind

    def about(self, handle: int) -> About:
        return About(*self.ask("about", handle))

    def _known(self, handle: int) -> About:
        h = self._handles.get(handle)
        return h.about if h and h.about else self.about(handle)

    def map(self, handle: int) -> Found:
        """The whole map of a handle. A source without one is readable from 0 to its length."""
        about = self._known(handle)
        if not self.can("map"):
            return Found([(0, about.length, "readable", None)] if about.length else [], True)
        return self._pages(0, lambda start: self.ask("map", handle, about.snapshot, start, MOST_ITEMS), lambda r: len(r[3].encode() if isinstance(r[3], str) else r[3] or b""))

    def list(self, handle: int) -> Found:
        """All names in a namespace."""
        return self._pages(None, lambda cursor: self.ask("list", handle, cursor, MOST_ITEMS), lambda e: len(e[0]))

    @staticmethod
    def _pages(at: Any, page: Callable[[Any], list], size: Callable[[list], int]) -> Found:
        items: List[tuple] = []
        names = 0
        for _ in range(MOST_PAGES):
            more, at = page(at)
            for item in more:
                names += size(item)
                if len(items) == MOST_PARTS or names > MOST_NAMES:
                    return Found(items, False)
                items.append(tuple(item))
            if at is None:
                return Found(items, True)
        return Found(items, False)

    def read(self, handle: int, offset: int, length: int, allowed: bool = False) -> Tuple[bytes, str]:
        """The bytes from ``offset`` on, and why there are no more: ``complete`` if it's all of them."""
        if self._over:
            raise Trouble("over")
        a = self._handles[handle].about if handle in self._handles else None
        if a is None:
            raise Trouble("host", "nothing is known about the handle yet")
        # A block of a few bytes would be a request for each few bytes.
        block = (a.block if a.speed == "slow" else max(a.block, 64 << 10)) // a.align * a.align
        out = bytearray()
        while len(out) < length:
            at = offset + len(out)
            start = at // a.align * a.align
            want = min(-(-(at - start + length - len(out)) // a.align) * a.align, block, (TOP - start) // a.align * a.align)
            if want <= 0:
                return bytes(out), "end"
            data, reason, _ = self.ask("read", handle, a.snapshot, start, want, allowed)
            out += data[at - start : at - start + length - len(out)]
            if reason != "complete" and len(out) < length:
                return bytes(out), reason
        return bytes(out), "complete"

    def close(self, handle: int) -> None:
        self.ask("close", handle)
