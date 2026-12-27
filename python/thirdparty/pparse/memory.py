"""What a source gives as ranges of addresses (spec/source.md): regions that can be read, and what is between them. A read never goes over a gap. The twin of
``pparse-platform``'s memory.rs."""

from __future__ import annotations

from typing import Callable, List, NamedTuple, Optional

from .source import Session, Trouble, TOP
from .store import final
from .unipath import UnipathError, parse_part, slice_of

#: What is said when something in memory refers to another file.
NO_FILES = "memory has no files beside it"


class Region(NamedTuple):
    """Addresses without a gap, ``to`` not included, and the ranges of the map that it is made of: those that touch are one region."""

    start: int
    to: int
    parts: List[tuple]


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


def scheme(locator: str) -> str:
    return locator.partition(":")[0]


def unknown(locator: str) -> str:
    """What a host says that has no source for a scheme."""
    return "pparse opens file:, dat+CODEC: and ns+FORMAT: parts, not %s:" % scheme(locator)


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

    def __init__(self, exchange: Callable[[bytes], bytes], locator: str):
        try:
            self.session = s = Session(exchange)
            try:
                if scheme(locator) not in s.hello.schemes:
                    raise OSError(0, "the source %s does not open %s:" % (s.hello.name, scheme(locator)))
                self.handle, kind = s.open(["locator", locator])
                if kind == "namespace":
                    raise OSError(0, "it holds names and no bytes")
                self.about = s.about(self.handle)
                found = s.map(self.handle)
            except BaseException:
                s.end()
                raise
        except Trouble as t:
            raise OSError(0, str(t)) from None
        self.regions = joined([r for r in found.items if r[2] == "readable"])
        self.closed = [r for r in found.items if r[2] != "readable"]
        self.whole = found.whole

    def leaves(self) -> bool:
        """Whether the target stays as the source leaves it, such as halted. The user has to know."""
        return self.session.hello.at_exit == "left"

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
