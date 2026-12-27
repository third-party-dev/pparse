"""What a source gives as ranges of addresses (spec/source.md): regions that can be read, and what is between them. A read never goes over a gap. The twin of
``pparse-platform``'s memory.rs."""

from __future__ import annotations

import copy
import os
import re
import tempfile
import time
from typing import Any, Callable, List, NamedTuple, Optional, Tuple
from urllib.parse import quote_from_bytes

from .source import Found, Session, Trouble, TOP
from .store import final
from .unipath import UnipathError, parse_part, slice_of

#: What is said when something in memory refers to another file.
NO_FILES = "memory has no files beside it"
#: How often what changes while it is read is begun again.
AGAIN = 3


class Region(NamedTuple):
    """Addresses without a gap, ``to`` not included, and the ranges of the map that it is made of: those that touch are one region."""

    start: int
    to: int
    parts: List[tuple]


Addresses = Tuple[int, int]  # ``to`` not included


def addresses(text: str) -> Optional[Addresses]:
    """``FROM-TO`` or ``FROM+LENGTH``, each decimal or hexadecimal with ``0x``."""
    m = re.fullmatch(r"(0x[0-9a-fA-F]+|[0-9]+)([-+])(0x[0-9a-fA-F]+|[0-9]+)", text)
    if m is None:
        return None
    start, to = (int(n[2:], 16) if n.startswith("0x") else int(n) for n in (m[1], m[3]))
    to += start if m[2] == "+" else 0
    return (start, to) if start < to <= TOP else None


def _within(start: int, to: int, ranges: List[Addresses]) -> List[Addresses]:
    """What of ``start`` to ``to`` is in one of the ranges, in order."""
    out: List[Addresses] = []
    for a, b in sorted((max(a, start), min(b, to)) for a, b in ranges):
        if a >= b:
            continue
        if out and out[-1][1] >= a:
            out[-1] = (out[-1][0], max(out[-1][1], b))
        else:
            out.append((a, b))
    return out


def _between(start: int, to: int, inside: List[Addresses]) -> List[Addresses]:
    """What is between those that ``_within`` gave."""
    out, at = [], start
    for a, b in [*inside, (to, to)]:
        if at < a:
            out.append((at, a))
        at = b
    return out


class Piece(NamedTuple):
    """A piece of the map for a hunt: a region to be read, or addresses that are not, and why: ``unreadable``, ``unsafe``, or ``range`` if the user asked for others."""

    start: int
    to: int
    label: Any
    region: Optional[Region] = None
    allowed: bool = False  # the map calls it unsafe, and the user named it
    why: Optional[str] = None


#: A copy that is larger is in a file without a name.
IN_MEMORY = 64 << 20
#: Bytes that are copied at once.
STEP = 1 << 20
#: Reads that may fail one after the other before the host goes on in steps of a block (spec/source.md), those that may fail in one region, and the most that is copied.
NEAR = 16
FAILED = 65_536
LONGEST_COPY = 16 << 30


class NoByte(Exception):
    """Why a source has no byte at an address: ``reason`` is one of the specification, or None if there was trouble."""

    def __init__(self, reason: Optional[str], trouble: Optional[Trouble] = None):
        super().__init__("the source has no byte there: " + reason if reason is not None else str(trouble))
        self.reason, self.trouble = reason, trouble


class Copied:
    """Bytes that were copied, without a hole, as a file of a ``SourceSet``."""

    growing = sealed = False

    def __init__(self, start: int, to: int, kept: Any, at: int):
        self.start, self.to, self.kept, self.at = start, to, kept, at

    def size(self) -> int:
        return self.to - self.start

    def end(self) -> tuple:
        return final(self.size())

    def read_at(self, offset: int, length: int) -> bytes:
        length, at = min(length, max(0, self.size() - offset)), self.at + offset
        if isinstance(self.kept, bytearray):
            return bytes(self.kept[at : at + length])
        out = b""
        while len(out) < length:
            more = os.pread(self.kept.fileno(), length - len(out), at + len(out))
            if not more:
                break
            out += more
        return out

    def close(self) -> None:
        pass


class Window:
    """Some bytes of a memory as a file of a ``SourceSet``. Its offsets begin at 0."""

    growing = sealed = False

    def __init__(self, session: Session, handle: int, start: int, to: int):
        self.session, self.handle, self.start, self.to = session, handle, start, to

    def size(self) -> int:
        return self.to - self.start

    def end(self) -> tuple:
        return final(self.size())

    def read_at(self, offset: int, length: int) -> bytes:
        length = min(length, max(0, self.size() - offset))
        try:
            return self.session.read(self.handle, self.start + offset, length)[0]
        except Trouble as t:
            raise OSError(0, str(t)) from None

    def close(self) -> None:
        pass


class Watched(Window):
    """The same for a hunt, which goes on where a byte is missing: ``missed`` is the first read that failed, which a parser takes for the end."""

    def __init__(self, session: Session, handle: int, start: int, to: int, allowed: bool = False):
        super().__init__(session, handle, start, to)
        self.allowed = allowed  # the user allowed this range, though the map calls it unsafe
        self.missed: Optional[NoByte] = None

    def bytes(self, offset: int, length: int) -> bytes:
        """Bytes from ``offset`` on, which is inside: at least one, or ``NoByte``."""
        try:
            data, reason = self.session.read(self.handle, self.start + offset, length, self.allowed)
        except Trouble as t:
            raise NoByte(None, t) from None
        if not data:
            raise NoByte(reason)
        return data

    def read_at(self, offset: int, length: int) -> bytes:
        length = min(length, max(0, self.size() - offset))
        out = b""
        while len(out) < length:
            try:
                out += self.bytes(offset + len(out), length - len(out))
            except NoByte as why:
                self.missed = self.missed or why
                break
        return out


def scheme(locator: str) -> str:
    return locator.partition(":")[0]


def inside(locator: str, name: bytes) -> str:
    """The locator of what has a name in a namespace (spec/source.md, "list")."""
    end = "%2F" if name.endswith(b"/") else ""
    return locator + ("" if locator.endswith("/") else "/") + quote_from_bytes(name[:-1] if end else name, "/") + end


def credentials(locator: str) -> Optional[list]:
    """What the user has for a source: the lines NAME=VALUE of the file that PPARSE_CREDENTIALS_SCHEME names. ``OSError`` if it can't be read."""
    path = os.environ.get("PPARSE_CREDENTIALS_" + re.sub("[^A-Z0-9]", "_", scheme(locator).upper()))
    if not path:
        return None
    try:
        with open(path, "rb") as f:
            lines = f.read(1 << 20).split(b"\n")
    except OSError:
        raise OSError(0, "the file with its credentials can't be read") from None
    out = []
    for n, line in enumerate(lines, 1):
        line = line.strip(b" \t\r")
        if line and not line.startswith(b"#"):
            name, is_, value = line.partition(b"=")
            try:
                text = name.strip(b" \t").decode("ascii") if is_ else ""
            except UnicodeDecodeError:
                text = ""
            # The line itself could be a password.
            if not text:
                raise OSError(0, "line %d of its credentials is not NAME=VALUE" % n)
            out.append([text, value.strip(b" \t")])
    return out or None


def unknown(locator: str) -> str:
    """What a host says that has no source for a scheme."""
    return "pparse opens file:, dat+CODEC: and ns+FORMAT: parts, not %s:" % scheme(locator)


def cut(parts: List[tuple], start: int, to: int) -> List[tuple]:
    """What of the ranges of a map is in ``start`` to ``to``."""
    return [(max(a, start), min(a + n, to) - max(a, start), state, label) for a, n, state, label in parts if a < to and a + n > start]


def joined(parts: List[tuple]) -> List[Region]:
    out: List[Region] = []
    for p in parts:
        to = p[0] + p[1]
        if out and out[-1].to == p[0]:
            out[-1] = Region(out[-1].start, to, out[-1].parts)
            out[-1].parts.append(p)
        else:
            out.append(Region(p[0], to, [p]))
    return out


class Memory:
    """``exchange`` is what a ``Session`` talks to. ``OSError`` says why it can't be opened."""

    def __init__(self, exchange: Callable[[bytes], bytes], locator: str, credentials: Optional[list] = None):
        self._exchange = exchange
        self.names: Optional[Found] = None  # if it holds names and no bytes
        self.state = 0  # how often the source has changed since it was opened
        try:
            self.session = s = Session(exchange)
            try:
                if scheme(locator) not in s.hello.schemes:
                    raise OSError(0, "the source %s does not open %s:" % (s.hello.name, scheme(locator)))
                self.handle, kind = s.open(["locator", locator], (), credentials)
                self.about = s.about(self.handle)
                if kind == "namespace":
                    self.names = s.list(self.handle)
                found = Found([], self.names.whole) if self.names is not None else s.map(self.handle)
            except BaseException:
                s.end()
                raise
        except Trouble as t:
            raise OSError(0, str(t)) from None
        self._has(found)

    def _has(self, found: Found) -> None:
        self.regions = joined([r for r in found.items if r[2] == "readable"])
        self.closed = [r for r in found.items if r[2] != "readable"]
        self.whole = found.whole

    def entry(self, name: bytes) -> "Memory":
        """What has this name in it, in the same session. ``finish`` it. ``OSError`` says why it can't be opened."""
        m = copy.copy(self)
        m.names, m.state = None, 0
        try:
            m.handle, kind = self.session.open(["entry", self.handle, name])
            try:
                m.about = self.session.about(m.handle)
                if kind == "namespace":
                    raise OSError(0, "it holds names and no bytes")
                m._has(self.session.map(m.handle))
            except BaseException:
                m.finish()
                raise
        except Trouble as t:
            raise OSError(0, str(t)) from None
        return m

    def finish(self) -> None:
        """Close what ``entry`` opened, and not the session."""
        try:
            self.session.close(self.handle)
        except Trouble:
            pass  # whoever asks next hears of it

    def object(self, name: bytes, until: Optional[float]) -> Copied:
        """A copy of all that has this name. ``OSError`` says why there is none: a file with a hole would not be that file."""
        for _ in range(AGAIN + 1):
            m = self.entry(name)
            try:
                length = m.about.length
                if length == 0:
                    return Copied(0, 0, bytearray(), 0)
                if length is None or [(r.start, r.to) for r in m.regions] != [(0, length)]:
                    raise OSError(0, "not all of its bytes are there")
                got = m.copy(0, length, False, until)
            finally:
                m.finish()
            if got is not None:
                for _, _, why in got[1][:1]:
                    raise OSError(0, "the time was up" if why is None else why)
                return got[0][0]
        raise OSError(0, "it changed %d times while it was read" % (AGAIN + 1))

    def leaves(self) -> bool:
        """Whether the target stays as the source leaves it, such as halted. The user has to know."""
        return self.session.hello.at_exit == "left"

    def until(self, time: Optional[float]) -> None:
        """Nothing is read after this time of ``time.monotonic``."""
        stop = getattr(self._exchange, "stop", None)
        if stop is not None:
            stop.by = time

    def renew(self) -> None:
        """A read said that the source changed: ask what it is now. ``OSError`` if it doesn't say."""
        try:
            self.session.about(self.handle)
        except Trouble as t:
            raise OSError(0, str(t)) from None
        self.state += 1

    def copied(self) -> bool:
        """Whether a hunt has to copy it first: it moves, or each read takes long."""
        return self.about.stability == "moving" or self.about.speed != "fast"

    def pieces(self, ranges: List[Addresses], allowed: List[Addresses]) -> List[Piece]:
        """The map in the order of its addresses, cut to ``ranges`` if there are any. Of what is unsafe only what ``allowed`` names is read."""
        ranges = ranges or [(0, TOP)]
        out = []
        for r in self.regions:
            inside = _within(r.start, r.to, ranges)
            for a, b in inside:
                out.append(Piece(a, b, None, Region(a, b, cut(r.parts, a, b))))
            out += [Piece(a, b, r.parts[0][3], why="range") for a, b in _between(r.start, r.to, inside)]
        for start, length, state, label in self.closed:
            inside = [x for a, b in _within(start, start + length, allowed) for x in _within(a, b, ranges)] if state == "unsafe" else []
            out += [Piece(a, b, None, Region(a, b, [(a, b - a, state, label)]), True) for a, b in inside]
            out += [Piece(a, b, label, why=state) for a, b in _between(start, start + length, inside)]
        return sorted(out, key=lambda p: p.start)

    def copy(self, start: int, to: int, allowed: bool, until: Optional[float]) -> Optional[Tuple[List[Copied], List[tuple]]]:
        """Copy what can be read of a range until the time is up: the copies, and the holes as (start, to, why), where None is the time. None if the source changed."""
        window = Watched(self.session, self.handle, start, to, allowed)
        there: List[list] = []
        holes: List[tuple] = []
        at, length, failed, all_ = start, 0, 0, 0
        no_room = "there is no room for a copy: "
        try:
            kept: Any = tempfile.TemporaryFile(prefix="pparse-", buffering=0) if to - start > IN_MEMORY else bytearray()
        except OSError as e:
            return [], [(start, to, no_room + str(e.strerror))]
        while at < to:
            if length >= LONGEST_COPY or all_ == FAILED:
                holes.append((at, to, "%d reads before it failed" % FAILED if all_ == FAILED else "a copy has at most 16 GiB: choose addresses with --range"))
                break
            if until is not None and time.monotonic() >= until:
                holes.append((at, to, None))
                break
            try:
                data = window.bytes(at - start, min(to - at, STEP))
            except NoByte as e:
                why = e
            else:
                try:
                    if isinstance(kept, bytearray):
                        kept += data
                    else:
                        left = memoryview(data)
                        while left:
                            left = left[kept.write(left) :]
                except OSError as e:
                    holes.append((at, to, no_room + str(e.strerror)))
                    break
                if there and there[-1][1] == at:
                    there[-1][1] += len(data)
                else:
                    there.append([at, at + len(data), length])
                at, length, failed = at + len(data), length + len(data), 0
                continue
            if why.reason == "changed":
                return None
            if why.reason == "cancelled":
                holes.append((at, to, None))
                break
            # The next place that may be there; nothing more if the source is gone or says that this is the end.
            failed, all_ = failed + 1, all_ + 1
            step = max(self.about.block, self.about.align) if failed > NEAR else self.about.align
            following = min((at // step + 1) * step, to) if why.reason not in (None, "end") else to
            if holes and holes[-1][1:] == (at, str(why)):
                holes[-1] = (holes[-1][0], following, str(why))
            else:
                holes.append((at, following, str(why)))
            at = following
        return [Copied(a, b, kept, n) for a, b, n in there], holes

    def _region(self, address: int) -> Optional[Region]:
        low, high = 0, len(self.regions)
        while low < high:
            mid = (low + high) // 2
            if self.regions[mid].start <= address:
                low = mid + 1
            else:
                high = mid
        return self.regions[low - 1] if low else None

    def named(self, part: str) -> Window:
        """The bytes that a first part names: ``LOCATOR``, or ``LOCATOR#dat+slice:/?offset=N&length=N``."""
        if self.names is not None:
            raise OSError(0, "it holds names and no bytes")
        _, mark, text = part.partition("#")
        if not mark:
            if len(self.regions) != 1:
                raise OSError(0, "it has %d readable regions: choose a range with #dat+slice:/?offset=ADDRESS&length=N" % len(self.regions))
            return Window(self.session, self.handle, self.regions[0].start, self.regions[0].to)
        try:
            found = slice_of(parse_part(text))
        except UnipathError:
            found = None
        if found is None:
            raise OSError(0, NO_FILES)
        start, to = found[0], sum(found)
        if to > TOP:
            raise OSError(0, "the slice reaches past the last address")
        region = self._region(start)
        # The first address that isn't there.
        gap = max(region.to, start) if region else start
        if to > start and gap < to:
            raise OSError(0, "there is no readable memory at %#x" % gap)
        return Window(self.session, self.handle, start, to)

    def close(self) -> None:
        self.session.end()
