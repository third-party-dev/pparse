"""What a hunt found in one file, as it is printed: a tree for people, a list with a line for each finding, or JSON records (spec/hunt-report.md). The twin of
``pparse-host``'s ``hunt/report.rs``, with the same bytes."""

from __future__ import annotations

import unicodedata
from bisect import bisect_right
from dataclasses import dataclass, field
from typing import Any, Callable, Dict, List, NamedTuple, Optional, Set, Tuple
from urllib.parse import quote_from_bytes

from . import cbor
from .catalog import Named, Names
from .cbor import NodeRef, PairMap, Span
from .contents import value_field
from .store import Store, StoreError

LEVELS = ("sure", "likely", "weak")
#: A shorter range of the map says nothing about what it resembles: it is less than the hunt counts.
RESEMBLES = 1 << 14
#: Containers with something behind a limit that are named, and findings of one place that the tree shows: there can be thousands.
NAMED = 10
SHOWN = 50
#: Findings that a part of the map names.
CLAIMS = 16
_TOP = (1 << 64) - 1
#: What turns the direction of text, or begins a line.
_MOVES = {*range(0x202A, 0x202F), *range(0x2066, 0x206A), 0x200E, 0x200F, 0x2028, 0x2029}


#: Why a search ended before the end of a content.
ENDED = "a limit is reached (--decoded)"
#: Missing volumes that are named.
GONE = 3


@dataclass
class Style:
    form: str = "tree"  # tree, list or json
    reasons: str = "auto"  # when a path says why something is a finding
    least: int = 1  # the place in LEVELS of the least that is shown
    map: bool = False
    all: bool = False
    paths: bool = False
    quiet: bool = False  # say nothing about a file in which nothing was found


@dataclass
class Counts:
    levels: List[int] = field(default_factory=lambda: [0, 0, 0])
    hidden: int = 0
    places: int = 0
    skipped: int = 0
    left: int = 0  # findings that were not kept, and contents that nobody looked at
    unseen: int = 0
    named: int = 0  # what the catalog has a name for, and what is more than it keeps
    named_more: int = 0

    def add(self, o: "Counts") -> None:
        self.levels = [a + b for a, b in zip(self.levels, o.levels)]
        for k in ("hidden", "places", "skipped", "left", "unseen", "named", "named_more"):
            setattr(self, k, getattr(self, k) + getattr(o, k))


class Region(NamedTuple):
    """A piece of memory that a source gives."""

    address: int
    locator: str  # what the unipaths begin with, without the slice
    label: Optional[bytes]
    parts: list  # the ranges of the map that it is made of: (start, length, state, label)
    state: int
    read: Optional[int]  # when it was read, in seconds since 1970, if the source is moving


class File(NamedTuple):
    """The file that a store is of."""

    id: str
    parent: Optional[str]
    name: bytes
    depth: int  # how far the tree is indented
    url: str  # what the unipaths begin with
    size: int
    late: bool = False  # the time was up before all of it was hunted
    region: Optional[Region] = None  # if it is memory
    volumes: tuple = ()  # if it is a logical volume: the unipaths of the other disks, which its own needs


class Disk(NamedTuple):
    """A disk that says which group it is in, and what it holds: for each name its unipath and what is wrong with it."""

    format: str
    id: str
    group: str
    url: str
    contents: Dict[bytes, Tuple[str, Optional[str]]]


class _Space(NamedTuple):
    """Where the walk is: a file or a content."""

    range: Span
    name: bytes
    url: str  # the unipath of its bytes
    way: str  # from the file, for the list
    id: str
    depth: int


class _First(NamedTuple):
    """The first of contents that are equal: its number, where it is, and if something was found in it."""

    number: int
    way: str
    found: bool


class Map:
    """Fields of a node's value."""

    def __init__(self, v: Any):
        self.v = v

    def get(self, name: str) -> Any:
        return value_field(self.v, name)

    def text(self, name: str) -> Optional[str]:
        v = self.get(name)
        return v if type(v) is str else None

    def int(self, name: str) -> Optional[int]:
        v = self.get(name)
        return v if type(v) is int and 0 <= v <= _TOP else None

    def yes(self, name: str) -> bool:
        return self.get(name) is True

    def list(self, name: str) -> list:
        v = self.get(name)
        return list(v) if isinstance(v, (list, tuple)) else []

    def words(self, name: str) -> List[str]:
        return [v for v in self.list(name) if type(v) is str]

    def ints(self, name: str) -> List[int]:
        v = self.get(name)
        if isinstance(v, Span):
            return []
        return [v for v in self.list(name) if type(v) is int and 0 <= v <= _TOP]

    def name(self) -> Optional[bytes]:
        v = self.get("name")
        return v.encode() if type(v) is str else v if isinstance(v, bytes) else None


def label_bytes(v) -> Optional[bytes]:
    """The label of a range of a map, which is text or bytes."""
    return v.encode() if isinstance(v, str) else v


def shown(name: bytes) -> str:
    """A name from a file, which must not move the cursor or look like more than one field."""
    out = []
    for c in name.decode("utf-8", "surrogateescape"):
        n = ord(c)
        if 0xDC80 <= n <= 0xDCFF:
            out.append("\\x%02x" % (n - 0xDC00))
        elif n in _MOVES or unicodedata.category(c) == "Cc":
            out.append({"\t": "\\t", "\r": "\\r", "\n": "\\n"}.get(c) or "\\u{%x}" % n)
        else:
            out.append(c)
    return "".join(out)


def place(start: int, to: int, label: Optional[bytes]) -> str:
    """The addresses of a region and its label, for people."""
    return "%#x-%#x%s" % (start, to, " " + shown(label) if label is not None else "")


def slice_url(locator: str, start: int, length: int) -> str:
    """The path of addresses that a source gives."""
    return "%s#dat+slice:/?offset=%d&length=%d" % (locator, start, length)


def named(scanner, name: bytes) -> List[str]:
    """The formats with an extension that a name has."""
    return [e.name for e in scanner.named(name)[:16]]


def _label(v: Map, own: Optional[int], disk: bool) -> str:
    """What a content is called: its name, with a number if others have it, too, or what it is and where."""
    name = v.name()
    if name is None:
        if v.text("kind") == "gap" and own is not None:
            return "(gap @%d)" % own
        kind = v.text("kind")
        if kind is None or kind == "entry":
            kind = "data"
        at = v.ints("at")
        if disk and kind == "data" and len(at) == 1:
            return "(part %d)" % at[0]
        return "(%s)" % kind if not any(at) else "(%s %s)" % (kind, ".".join(str(n + 1) for n in at))
    n = v.int("occurrence")
    return shown(name) if n is None else "%s (%d)" % (shown(name), n)


def _query(path: str, keys: str) -> str:
    """A path with more keys in its last query."""
    return path if not keys else path + ("&" if "?" in path.rsplit("#", 1)[-1] else "?") + keys


def _json(v: Any) -> str:
    from .cli import to_json

    return to_json(v)


class Record:
    """One line of JSON."""

    def __init__(self, kind: Optional[str], id: str = ""):
        self.parts: List[str] = []
        if kind is not None:
            self.text("record", kind)
        if id:
            self.text("id", id)

    def raw(self, key: str, v: str) -> None:
        self.parts.append('"%s":%s' % (key, v))

    def text(self, key: str, v: Optional[str]) -> None:
        if v is not None:
            self.raw(key, _json(v))

    def address(self, key: str, v: int) -> None:
        """Text, since not every reader of JSON has integers of 64 bits."""
        self.raw(key, '"%#x"' % v)

    def int(self, key: str, v: Optional[int]) -> None:
        if v is not None:
            self.raw(key, str(v))

    def yes(self, key: str) -> None:
        self.raw(key, "true")

    def all(self, key: str, v: list) -> None:
        if v:
            self.raw(key, _json(list(v)))

    def name(self, key: str, v: Optional[bytes]) -> None:
        """A name that isn't UTF-8 is an object with its bytes."""
        if v is not None:
            try:
                self.text(key, v.decode())
            except UnicodeDecodeError:
                self.raw(key, _json(PairMap([("base64url", v)])))

    def close(self) -> str:
        return "{" + ",".join(self.parts) + "}"

    def end(self) -> str:
        return self.close() + "\n"


class Report:
    def __init__(self, store: Store, scanner, version: Callable[[str], Optional[str]], style: Style, file: File):
        self.store, self.scanner, self.version, self.style, self.file = store, scanner, version, style, file
        self.out: List[str] = []
        self.counts = Counts()
        self.next = 0  # the number of a record in the file
        self.first: Dict[tuple, _First] = {}  # the first of contents that are equal, by where it is, if the walk was there
        self.wanted: Set[tuple] = set()
        self.missed = False  # one that is equal came before the first
        self.behind = [0, 0]
        self.related: dict = {}  # the groups in containers, by their findings, and the numbers of the contents
        self.ids: Dict[NodeRef, str] = {}
        self.urls: Dict[NodeRef, Dict[NodeRef, str]] = {}  # the unipaths of the contents in containers that disks of one group are in, by their findings
        self.names = Names()  # what the catalog calls something, by the file or content that it is in
        self.claims: List[tuple] = []  # findings of the file itself: offset, length, how sure, number, format

    def run(self, root: NodeRef) -> str:
        """The whole report about the file whose hunt is ``root``."""
        self._once(root)
        if self.missed:
            # Now the first of each is known.
            self.missed, self.next, self.behind, self.counts, self.out, self.claims = False, 0, [0, 0], Counts(), [], []
            self.urls = {}
            self._once(root)
        self.counts.named, self.counts.named_more = sum(map(len, self.names.of.values())), self.names.more
        if self.behind[1] > 0 and self.style.form != "json":
            self.out.append("# not examined: %d more in %d other containers: a limit is reached (--levels, --contents, --memory)\n" % (self.behind[1], self.behind[0] - NAMED))
        return "".join(self.out)

    def _map_of(self, n: NodeRef) -> Map:
        return Map(self.store.node(n).value)

    def _once(self, root: NodeRef) -> None:
        store, file, style = self.store, self.file, self.style

        def visit(n, _):
            v = store.node(n)
            same = Map(v.value).ints("same")
            if len(same) == 3:
                self.wanted.add(tuple(same))
            return n == root or v.kind in ("content", "finding")

        store.walk(root, visit)
        v = store.node(root)
        value = Map(v.value)
        range_ = Span(v.span.source, v.span.offset, file.size) if v.span is not None else Span(0, 0, file.size)
        self.counts.places = value.int("hits") or 0
        self.counts.skipped = value.int("skipped") or 0
        space = _Space(range_, file.name, file.url, "", file.id, file.depth)
        # What is behind the first finding that was not complete when the time was up was not reached.
        reached = value.int("searched") or 0
        if file.late:
            for f in self._all_below(root, "finding"):
                f = store.node(f)
                if f.span is not None and Map(f.value).get("confidence") is None:
                    reached = min(reached, max(f.span.offset - range_.offset, 0))
        if style.form == "json" and file.region is not None:
            region = file.region
            r = Record("region", file.id)
            r.text("parent", file.parent)
            r.name("name", region.label)
            r.address("address", region.address)
            r.int("size", file.size)
            if len(region.parts) > 1:
                parts = []
                for start, length, _, label in region.parts:
                    p = Record(None)
                    p.address("address", start)
                    p.int("size", length)
                    p.name("name", label_bytes(label))
                    parts.append(p.close())
                r.raw("parts", "[%s]" % ",".join(parts))
            r.int("state", region.state or None)
            r.int("read", region.read)
            r.text("path", space.url)
            self.out.append(r.end())
        elif style.form == "json":
            r = Record("volume" if file.volumes else "file", file.id)
            r.text("parent", file.parent)
            r.name("name", file.name)
            r.text("path", space.url)
            r.all("volumes", list(file.volumes))
            r.int("size", file.size)
            self.out.append(r.end())
        # A folder can have thousands of files with nothing in them. But the map can have a hint: weights without a header are no finding.
        if style.quiet and not file.late:
            hinted = style.map and any(self._hint(r) for r in self._below(root, "region"))
            if not hinted and root not in self.names.of and not any(self._level(f) <= style.least or any(map(self._speaks, self._below(f, "content"))) for f in self._below(root, "finding")):
                self._counts_only(root)
                return
        if file.region is not None:
            name = place(file.region.address, min(file.region.address + file.size, _TOP), file.region.label)
        else:
            name = shown(file.name)
        self._space(root, space, name)
        if style.form == "json" or style.map:
            self._map(root, reached, space.depth)
        if file.late:
            self._late(reached, space.depth)

    def _hint(self, r: NodeRef) -> bool:
        v = self.store.node(r)
        return v.span is not None and v.span.length >= RESEMBLES and Map(v.value).text("resembles") is not None

    def _late(self, reached: int, depth: int) -> None:
        """The time was up here."""
        file = self.file
        if self.style.form == "json":
            r = Record("skipped")
            r.text("parent", file.id)
            if file.region is not None:
                r.address("address", min(file.region.address + reached, _TOP))
            else:
                r.int("offset", reached)
            r.int("size", max(file.size - reached, 0))
            r.text("why", "time")
            self.out.append(r.end())
        elif self.style.form == "list":
            self.out.append("# not reached: all from %s on: the time was up (--time)\n" % self._at("", reached))
        else:
            self._line(depth + 1, "(from @%s on)" % self._at("", reached), "not reached: the time was up")

    def _at(self, way: str, offset: int) -> str:
        """An offset as people see it: in memory the address, if it is in the region itself and not in a content."""
        r = self.file.region
        return "%#x" % min(r.address + offset, _TOP) if r is not None and not way else str(offset)

    def _below(self, n: NodeRef, kind: str) -> List[NodeRef]:
        """The findings or contents below a node. When the time was up, the parsers of some findings had not said yet what they are."""
        all_ = self._all_below(n, kind)
        if self.file.late and kind == "finding":
            return [f for f in all_ if self._map_of(f).get("confidence") is not None]
        return all_

    def _all_below(self, n: NodeRef, kind: str) -> List[NodeRef]:
        return [c for c in self.store.children(n) if self.store.kind_of(c) == kind]

    def _speaks(self, c: NodeRef) -> bool:
        """Whether the tree has something to say about a content."""
        v = self._map_of(c)
        if self.style.all or c in self.names.of or self._ended(c) or any(v.get(k) is not None for k in ("not_examined", "error", "not_kept")):
            return True
        same = v.ints("same")
        if len(same) == 3:
            first = self.first.get(tuple(same))
            return first is not None and first.found
        return any(self._level(f) <= self.style.least or any(map(self._speaks, self._below(f, "content"))) for f in self._below(c, "finding"))

    def disks(self, n: NodeRef, url: str) -> List[Disk]:
        """The disks of groups in a file or content, and in the parts of a disk in it. What is weak, and an equal content, is in no group."""
        out = []
        space = self.store.node(n).span
        for f in self._below(n, "finding"):
            v = self.store.node(f)
            value = Map(v.value)
            if v.span is None or space is None or value.text("confidence") in (None, "weak"):
                continue
            format = value.text("format") or ""
            inner = url if v.span == space else slice_url(url, max(v.span.offset - space.offset, 0), v.span.length)
            disk = self._driver(format, "dev")
            e = self.scanner.entry(format)
            by = next((c.by_id for c in e.claims if c.by_id is not None), None) if e is not None else None
            own, contents = self._top(f), {}
            for c in self._below(f, "content") if disk is not None else ():
                w = self.store.node(c)
                about = Map(w.value)
                at = max(w.span.offset - v.span.offset, 0) if w.span is not None and w.span.source == v.span.source else None
                path = self._url(_Space(v.span, b"", inner, "", "", 0), format, about, at, w.span, False, disk)
                if about.name() is not None:
                    contents.setdefault(about.name(), (path, about.text("error")))
                if about.get("same") is None:
                    out += self.disks(c, path)
            if by is not None and own.text(by.id) is not None and own.text(by.group) is not None:
                out.append(Disk(e.name, own.text(by.id), own.text(by.group), inner, contents))
        return out

    def _top(self, f: NodeRef) -> Map:
        """What the parser of a finding says about all of it."""
        top = next(iter(self.store.children(f)), None)
        return self._map_of(top) if top is not None else Map(None)

    def _ended(self, c: NodeRef) -> bool:
        """Whether the search in a content ended at a limit before its end (hunting.md, "sweep", in a mapped source)."""
        return any(e.code == "limit" for _, e in self.store.errors(c))

    def _held(self, f: NodeRef, source: int, out: Set[tuple]) -> None:
        """The ranges of what this finding holds that the tree shows as something, if they are bytes of ``source``."""
        if self._level(f) > self.style.least:
            return
        for c in self._below(f, "content"):
            r = self.store.node(c).span
            if r is None or r.source != source:
                continue
            # A copy has a line that names the first one.
            if self._map_of(c).get("same") is not None or self._speaks(c):
                out.add((r.offset, r.length))
            for g in self._below(c, "finding"):
                self._held(g, source, out)

    def _level(self, f: NodeRef) -> int:
        said = self._map_of(f).text("confidence")
        return LEVELS.index(said) if said in LEVELS else 2

    def _line(self, depth: int, text: str, about: str = "") -> None:
        pad = 2 * depth
        self.out.append(" " * pad + (text.ljust(max(46 - pad, 0)) + "  " + about if about else text) + "\n")

    def _space(self, n: NodeRef, space: _Space, head: Optional[str]) -> None:
        """The findings of a file or a content. ``head``: the line of the tree for the space itself, which a finding for all of it joins."""
        store, style = self.store, self.style
        left = self._map_of(n).int("not_kept") or 0
        self.counts.left += left
        findings = self._below(n, "finding")
        tree = style.form == "tree"
        # One finding for all of it is on the line of the space.
        whole = next((f for f in findings if store.node(f).span == space.range and (self._level(f) <= style.least or style.all)), None)
        names = list(self.names.of.get(n, ()))
        if tree and head is not None:
            about = ""
            if whole is not None:
                about = self._about(whole, space, True)
            # Something else can begin there without being all of it.
            elif names and names[0].offset == 0 and (names[0].length == space.range.length or names[0].confidence is not None):
                about = names.pop(0).about(space.range.length)
            self._line(space.depth, head, about)
        held: Set[tuple] = set()
        if tree:
            # By place, but what is on the line of the space comes first. The other forms have the order in which they were found.
            def order(f):
                s = store.node(f).span
                return f != whole, (-1, 0) if s is None else (s.offset, -s.length)

            findings.sort(key=order)
            if not style.all:
                for f in findings:
                    self._held(f, space.range.source, held)
        said = more = 0
        for f in findings:
            v = store.node(f)
            span = v.span
            if span is None:
                continue
            value = Map(v.value)
            level = self._level(f)
            self.counts.levels[level] += 1
            self.next += 1
            number = self.next
            id = "%s.%d" % (self.file.id, number)
            offset = max(span.offset - space.range.offset, 0)
            format = value.text("format") or ""
            if not space.way:
                self.claims.append((offset, span.length, level, number, format))
            is_whole = f == whole
            # What the finding is in: its own bytes.
            if span == space.range:
                inner = space.url
            elif self.file.region is not None and not space.way:
                inner = slice_url(self.file.region.locator, min(self.file.region.address + offset, _TOP), span.length)
            else:
                inner = slice_url(space.url, offset, span.length)
            opened = "%s#%s" % (inner, self._opens(format))
            says = self._named(value, space) if span == space.range else []
            # A member that is not compressed can be found by its own mark, too, before the end of its archive is.
            again = not is_whole and (span.offset, span.length) in held and not self._below(f, "content")
            shown_too = level <= style.least and not again or style.all
            self.counts.hidden += not shown_too
            if style.form == "json":
                self.out.append(self._record(value, id, space, offset, span.length, says, _query(opened, self._reasons(value, level, says))))
            elif style.form == "list" and shown_too:
                on = value.text("on")
                fields = [self._at(space.way, offset), str(span.length), format + (" on " + on if on is not None else ""), value.text("confidence") or ""]
                fields += [(value.text("end") or "") + (", confirmed" if value.yes("confirmed") else ""), ",".join(value.words("evidence"))]
                self.out.append("\t".join(fields + ([space.way] if space.way else [])) + "\n")
            elif tree and shown_too and not is_whole:
                said += 1
                if said <= SHOWN or style.all:
                    self._line(space.depth + 1, "@" + self._at(space.way, offset), self._about(f, space, False))
                else:
                    more += 1
            quiet = tree and said > SHOWN and not style.all and not is_whole
            depth = space.depth + (1 if is_whole else 2)
            if style.paths and tree and shown_too and not quiet:
                self._line(depth, _query(opened, self._reasons(value, level, says)))
            self._contents(f, value, span, _Space(span, b"", inner, space.way, id, depth), offset, quiet)
        if more > 0:
            self._line(space.depth + 1, "(%d more here: --all shows them)" % more)
        self._catalogued(names, space)
        if left > 0 and style.form == "json":
            self._left(space.id, left, "memory")

    def _holds(self, f: Named, space: _Space, said: bool):
        """The findings of the file inside of something that has a frame: their ids, or how many there are."""
        inside = [] if space.way or f.confidence is None else [c for c in self.claims if c[2] < 2 and f.offset <= c[0] and c[0] + c[1] <= f.offset + f.length]
        if said:
            return "; holds %d finding%s" % (len(inside), "" if len(inside) == 1 else "s") if inside else ""
        return ["%s.%d" % (self.file.id, c[3]) for c in inside[:CLAIMS]]

    def _catalogued(self, names: List[Named], space: _Space) -> None:
        """What only the catalog knows, after all that a parser does."""
        region = self.file.region if not space.way else None
        for f in names:
            at = self._at(space.way, f.offset)
            if self.style.form == "tree":
                self._line(space.depth + 1, "@" + at, f.about(-1) + self._holds(f, space, True))
            elif self.style.form == "list":
                self.out.append("\t".join([at, str(f.length), f.format, "named" if f.confidence is None else "framed " + f.confidence, f.end, ",".join(f.evidence)] + ([space.way] if space.way else [])) + "\n")
            else:
                r = Record("named")
                r.text("parent", space.id)
                r.int("offset", f.offset)
                r.int("length", f.length)
                r.text("format", f.format)
                r.text("title", f.title)
                r.text("mime", f.mime)
                r.text("confidence", f.confidence)
                r.text("end", f.end if f.confidence is not None else None)
                r.all("evidence", f.evidence)
                r.all("also", f.also)
                r.text("by_name", f.by_name)
                r.all("holds", self._holds(f, space, False))
                if region is not None:
                    r.address("address", min(region.address + f.offset, _TOP))
                if (f.offset, f.length) == (0, space.range.length):
                    path = space.url
                elif region is not None:
                    path = slice_url(region.locator, min(region.address + f.offset, _TOP), f.length)
                else:
                    path = slice_url(space.url, f.offset, f.length)
                r.text("path", path)
                self.out.append(r.end())

    def _left(self, parent: str, count: int, why: str) -> None:
        r = Record("left")
        r.text("parent", parent)
        r.int("count", count)
        r.text("why", why)
        self.out.append(r.end())

    def _contents(self, f: NodeRef, value: Map, span: Span, inner: _Space, offset: int, quiet: bool) -> None:
        """What a container holds."""
        store, style = self.store, self.style

        # The nodes of equal contents are made before those that are searched. Gaps have no place and come last.
        def order(c):
            v = store.node(c)
            m = Map(v.value)
            return m.text("kind") == "gap", m.ints("at"), -1 if v.span is None else v.span.offset

        all_ = sorted(self._below(f, "content"), key=order)
        listed = sum(self._map_of(c).get("not_examined") is not None for c in all_)
        missing = max((value.int("not_examined") or 0) - listed, 0)
        self.counts.unseen += missing + listed
        at = self._at(inner.way, offset)
        before = inner.way + " > " if inner.way else ""
        if missing > 0:
            self.behind[0] += 1
            if style.form == "json":
                self._left(inner.id, missing, "limit")
            elif self.behind[0] > NAMED:
                self.behind[1] += missing
            elif style.form == "tree":
                self._line(inner.depth, "(%d more not examined)" % missing, "a limit is reached")
            else:
                self.out.append("# not examined: %d more in %s%s: a limit is reached (--levels, --contents, --memory)\n" % (missing, before, at))
        format = value.text("format") or ""
        single = len(all_) == 1 and missing == 0
        # What divides a disk: child number N is part N (spec/disks.md).
        disk = self._driver(format, "dev")
        # A disk of a group says which others are not here. Its own bytes can be cut, too, so nothing says that the rest is there.
        gone = self._top(f).words("missing") if disk is not None else []
        gone = "the rest can be on %s not here: %s%s" % ("a volume that is" if len(gone) == 1 else "volumes that are", ", ".join(gone[:GONE]), " and %d more" % (len(gone) - GONE) if len(gone) > GONE else "") if gone else None
        grouped = f in self.related and any(g.group is not None for g in self.related[f].groups)
        shown_ones = more = 0
        for c in all_:
            v = store.node(c)
            value = Map(v.value)
            self.next += 1
            number = self.next
            id = "%s.%d" % (self.file.id, number)
            if self.related:
                self.ids[c] = id
            r_ = v.span
            own = max(r_.offset - span.offset, 0) if r_ is not None and r_.source == span.source else None
            label = _label(value, own, disk is not None)
            way = "%s%s/%s" % (before, at, label)
            url = self._url(inner, format, value, own, r_, single, disk)
            if grouped:
                self.urls.setdefault(f, {})[c] = url
            same = None
            of = value.ints("same")
            if len(of) == 3:
                same = self.first.get(tuple(of))
                self.missed |= same is None
            if r_ is not None and value.get("same") is None and (key := (r_.source, r_.offset, r_.length)) in self.wanted:
                self.first[key] = _First(number, way, bool(self._below(c, "finding")))
            error = value.text("error")
            unseen = value.get("not_examined") is not None
            why = ENDED if error == "limit" else "nothing can be read" if error is None else error if unseen else gone if gone is not None and error == "truncated" else "the data is " + error
            ended = not unseen and self._ended(c)
            self.counts.unseen += ended
            cut = "only the first %d bytes: " % (r_.length if r_ is not None else 0)
            space = _Space(r_ or span, value.name() or b"", url, way, id, inner.depth)
            if style.form == "json":
                r = Record("content", id)
                r.text("parent", inner.id)
                r.name("name", value.name())
                r.text("kind", value.text("kind"))
                r.all("at", value.ints("at"))
                r.int("occurrence", value.int("occurrence"))
                r.int("offset", own)
                r.int("length", r_.length if r_ is not None else None)
                r.text("path", url)
                r.text("error", error)
                if same is not None:
                    r.text("same", "%s.%d" % (self.file.id, same.number))
                if unseen:
                    r.yes("not_examined")
                if ended:
                    r.text("stopped", "limit")
                self.out.append(r.end())
            elif style.form == "list":
                if unseen:
                    self.out.append("# not examined: %s: %s\n" % (way, why))
                elif same is not None and same.found:
                    self.out.append("# the same: %s as %s\n" % (way, same.way))
                elif error is not None:
                    self.out.append("# %s%s: %s\n" % (cut, way, why))
                if ended:
                    self.out.append("# searched only in part: %s: %s\n" % (way, ENDED))
            elif not quiet:
                if not self._speaks(c):
                    self._counts_only(c)
                    continue
                shown_ones += 1
                if shown_ones > SHOWN and not style.all:
                    more += 1
                    self._counts_only(c)
                    continue
                about = "not examined: " + why if unseen else "the same as " + same.way if same is not None else cut + why if error is not None else ""
                if ended:
                    about += ("; " if about else "") + "searched only in part: " + ENDED
                if about:
                    self._line(inner.depth, label, about)
                if not unseen and same is None:
                    self._space(c, space, None if about else label)
                continue
            if not unseen and value.get("same") is None:
                self._space(c, space, None)
        if more > 0:
            self._line(inner.depth, "(%d more in here: --all shows them)" % more)
        if f in self.related and not quiet:
            self.out.append(self.related[f].print(style.form, inner.depth, inner.id, lambda who: self.ids.get(who, "")))

    def _url(self, inner: _Space, format: str, value: Map, own: Optional[int], r: Optional[Span], single: bool, disk: Optional[str]) -> str:
        """The unipath of a content's bytes."""
        name, n = value.name(), value.int("occurrence")
        if name is not None and self._driver(format) is not None:
            return "%s#%s%s%s" % (inner.url, self._opens(format), quote_from_bytes(name, "/"), "" if n is None else "?id.occurrence=%d" % n)
        if value.text("kind") != "entry":
            return slice_url(inner.url, own or 0, r.length if r is not None else 0)
        parser = self.scanner.entry(format) if format else None
        if parser is None:
            return inner.url
        at = value.ints("at")
        if disk is not None and len(at) == 1:
            return "%s#dev+%s:/?id.index=%d" % (inner.url, disk, at[0])
        if self.scanner.driver("dat", format) is not None and len(at) == 1:
            return "%s#dat+%s:/%s" % (inner.url, format, "" if at == [0] and single else "?id.index=%d" % at[0])
        return "%s#%s" % (inner.url, self._by_place(parser, "/".join(map(str, at))))

    def _counts_only(self, c: NodeRef) -> None:
        """Findings that the tree leaves out are counted."""
        for f in self._below(c, "finding"):
            self.counts.levels[self._level(f)] += 1
            self.counts.hidden += 1
            for x in self._below(f, "content"):
                self._counts_only(x)

    def _about(self, f: NodeRef, space: _Space, whole: bool) -> str:
        """A finding in the words of the tree."""
        v = self.store.node(f)
        value = Map(v.value)
        get = lambda name: value.text(name) or ""
        out = get("format")
        if value.text("on") is not None:
            out += " on " + get("on")
        if value.text("variant") is not None:
            out += " (%s)" % get("variant")
        out += ", " + get("confidence")
        if not whole:
            out += ", %d bytes" % (v.span.length if v.span is not None else 0)
        if get("end") != "exact" and not value.yes("confirmed"):
            out += ", end " + get("end")
        evidence = value.words("evidence")
        if "cut" in evidence or "cut-contents" in evidence:
            out += ", cut"
        also = value.words("also")
        if len(also) > 1:
            out += "; could be " + " or ".join(also)
        says = self._named(value, space) if whole else []
        if says:
            out += "; the name says " + " or ".join(says)
        return out

    def _opens(self, format: str) -> str:
        """The part of a path that opens a format: its driver, or without one, its parser."""
        disk = self._driver(format, "dev")
        if disk is not None:
            return "dev+%s:/" % disk
        d, e = self._driver(format), self.scanner.entry(format)
        return self._by_place(e, "") if d is None and e is not None else "ns+%s:/" % (d or format)

    def _driver(self, format: str, type: str = "ns") -> Optional[str]:
        """The name that a format has in ``ns+NAME`` or ``dev+NAME``, if there is one. That of a plugin can be spelled in another way than its id."""
        if self.scanner.driver(type, format) is not None:
            return format
        e = self.scanner.entry(format)
        return next((d[len(type) + 1 :] for d in e.drivers if d.startswith(type + "+")), None) if e is not None else None

    def _by_place(self, e, steps: str) -> str:
        """A node by its place. A profile always has a driver of its own, so what comes here is parsed as its plugin does it without one."""
        return "ns+pparse:/%s?id.parser=%s&id.pversion=%s" % (steps, e.plugin, self.version(e.plugin) or "")

    def _named(self, v: Map, space: _Space) -> List[str]:
        """The formats that the name of a file or content stands for, if what was found in all of it is none of them."""
        says = named(self.scanner, space.name)
        found = [*v.words("also"), v.text("format"), v.text("on")]
        return [] if any(f in says for f in found) else says

    def _reasons(self, v: Map, level: int, says: List[str]) -> str:
        """The query of a path that says why."""
        when = self.style.reasons
        evidence = [w for w in v.words("evidence") if all(c.isascii() and c.isalnum() or c in "-." for c in w)]
        end = v.text("end")
        if end == "exact" or v.yes("confirmed"):
            end = None
        cut = any(w.startswith("cut") for w in evidence)
        several = v.words("also")
        if when == "never" or when == "auto" and end is None and not cut and not several and level < 2 and not says:
            return ""
        keys = []
        if v.text("variant") is not None:
            keys.append("is.variant=" + v.text("variant"))
        end = "cut" if cut else end
        for key, words in (("by", evidence), ("end", [end] if end is not None else []), ("also", several), ("name", says)):
            if words:
                keys.append("hint.%s=%s" % (key, ",".join(words)))
        return "&".join(keys)

    def _record(self, v: Map, id: str, space: _Space, offset: int, length: int, says: List[str], path: str) -> str:
        r = Record("finding", id)
        r.text("parent", space.id)
        r.int("offset", offset)
        r.int("length", length)
        for k in ("format", "on", "variant"):
            r.text(k, v.text(k))
        r.all("also", v.words("also"))
        e = self.scanner.entry(v.text("format")) if v.text("format") is not None else None
        if e is not None:
            r.raw("parser", _json(PairMap([("id", e.plugin), ("version", self.version(e.plugin))])))
        r.text("confidence", v.text("confidence"))
        r.text("end", v.text("end"))
        if v.yes("confirmed"):
            r.yes("confirmed")
        r.int("checked", v.int("checked"))
        r.all("evidence", v.words("evidence"))
        r.all("named", says)
        for k in ("parts", "skipped", "contents"):
            r.int(k, v.int(k))
        r.text("error", v.text("error"))
        if self.file.region is not None and not space.way:
            r.address("address", min(self.file.region.address + offset, _TOP))
        r.text("path", path)
        return r.end()

    def _map(self, root: NodeRef, searched: int, depth: int) -> None:
        """Which bytes of the file are explained."""
        size, form = self.file.size, self.style.form
        edges: Dict[int, List[Tuple[bool, int]]] = {}
        for n, (offset, length, *_) in enumerate(self.claims):
            if length > 0:
                edges.setdefault(offset, []).append((True, n))
                edges.setdefault(min(offset + length, size), []).append((False, n))
        # What the hunt says about bytes that belong to no finding whose end is right.
        regions = []
        for r in self._below(root, "region"):
            v = self.store.node(r)
            like = Map(v.value).text("resembles")
            if v.span is not None and like is not None:
                regions.append((v.span.offset, v.span.offset + v.span.length, like))
        for start, to, _ in regions:
            edges.setdefault(min(start, size), [])
            edges.setdefault(min(to, size), [])
        edges.setdefault(min(searched, size), [])
        edges.setdefault(size, [])
        at, open_, parts = 0, set(), []
        for to, changes in sorted(edges.items()):
            if to > at:
                level = min((self.claims[n][2] for n in open_), default=None)
                kind = ("not-examined" if at >= searched else "unexplained") if level is None else "explained" if level < 2 else "suspected"
                parts.append((at, to - at, kind, sorted(open_)[:CLAIMS]))
                at = to
            for begins, n in changes:
                open_.add(n) if begins else open_.discard(n)
        if form != "json":
            self._line(depth, "map: offset, length", "what is there")
        starts = [r[0] for r in regions]
        for offset, length, kind, by in parts:
            last = bisect_right(starts, offset)
            like = regions[last - 1][2] if last and kind != "explained" and length >= RESEMBLES and offset + length <= regions[last - 1][1] else None
            if form == "json":
                r = Record("range")
                r.text("parent", self.file.id)
                r.text("kind", kind)
                r.int("offset", offset)
                if self.file.region is not None:
                    r.address("address", min(self.file.region.address + offset, _TOP))
                r.int("length", length)
                r.all("by", ["%s.%d" % (self.file.id, self.claims[n][3]) for n in by])
                r.text("resembles", like)
                self.out.append(r.end())
            else:
                names = ", ".join("%s @%s" % (self.claims[n][4], self._at("", self.claims[n][0])) for n in by)
                about = "%s: %s" % (kind, names) if names else kind
                self._line(depth + 1, "%s, %d" % (self._at("", offset), length), about + (", resembles " + like if like is not None else ""))
