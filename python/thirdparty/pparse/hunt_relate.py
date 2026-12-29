"""Which files belong together (spec/hunting.md, "Relating findings"). The host makes the list of what is in a folder or a container and reads the fields that name files;
the plugin ``hunt`` does the rest. The twin of ``pparse-host``'s ``hunt/relate.rs``."""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Callable, List, NamedTuple, Optional, Tuple

from . import cbor
from .cbor import Span
from .contents import value_field
from .driver import Driver, DriverError
from .hunt_report import Record, shown
from .scanner import ScanPolicy
from .sources import SourceSet
from .store import Store, final

MAX_FILES = 65_536
MAX_LIST = 16 << 20
#: What is read to get the names in a file.
MAX_FILE = 64 << 20
MAX_NODES = 100_000
MAX_NAMES = 10_000
#: What can be behind a format in its own file: GGUF fills its last tensor up, and says nowhere that it does.
PADDING = 4096
#: Names of a group that people get to see.
SHOWN = 10


@dataclass
class Row:
    """A file in a list."""

    who: Any  # who it is about: the number of a record that was written, or the node of a content that gets its number later
    path: bytes
    formats: List[str] = field(default_factory=list)
    names: Optional[List[Tuple[str, str]]] = field(default_factory=list)
    ids: List[list] = field(default_factory=list)  # what is in it that says itself which group it belongs to


class Group(NamedTuple):
    """Files that belong together, by their rows."""

    format: str
    anchor: int
    by: List[str]
    members: List[int]
    missing: List[str]
    outside: List[str]
    left: List[int]
    group: Optional[str] = None  # what all of them have in common, if they say so themselves
    copies: List[int] = []  # files with an id that another has, too


class Bytes:
    """Bytes in memory as a file of a ``SourceSet``."""

    growing = sealed = False

    def __init__(self, data: bytes):
        self.data = data

    def size(self) -> int:
        return len(self.data)

    def end(self) -> tuple:
        return final(len(self.data))

    def read_at(self, offset: int, length: int) -> bytes:
        return self.data[offset : offset + length]

    def close(self) -> None:
        pass


def _text(v: Any, name: str) -> Optional[str]:
    t = value_field(v, name)
    return t if type(t) is str else None


def _below(store: Store, n, kind: str) -> list:
    return [c for c in store.children(n) if store.kind_of(c) == kind]


def _covers(driver: Driver, part: Span, space: Span) -> bool:
    """Is ``part`` all of ``space``, but for some zeros at the end?"""
    left = space.length - part.length
    if (part.source, part.offset) != (space.source, space.offset) or not 0 <= left < PADDING:
        return False
    return not left or not any(driver.read_range(Span(part.source, part.offset + part.length, left)))


def _row(driver: Driver, scanner, who, path: bytes, space, range_: Optional[Span]) -> Row:
    """The formats of a finding for all of ``space``, and the names in it."""
    out = Row(who, path)
    for f in _below(driver.store, space, "finding"):
        v = driver.store.node(f)
        if v.span is None or range_ is None or not _covers(driver, v.span, range_) or _text(v.value, "confidence") in (None, "weak"):
            continue
        formats = [t for t in (_text(v.value, "format"), _text(v.value, "on")) if t is not None]
        entries = [e for e in map(scanner.entry, formats) if e is not None]
        roles = {role for e in entries for c in e.claims if not c.by_name for role, _ in c.members}
        out.formats += formats
        if roles:
            more = _names(driver, f, roles) if v.span.length <= MAX_FILE else None
            out.names = None if out.names is None or more is None else out.names + more
    return out


def _names(driver: Driver, finding, roles) -> Optional[List[Tuple[str, str]]]:
    """The distinct texts in these fields, from all nodes that the parser of a finding made."""
    store = driver.store
    top = next(iter(store.children(finding)), None)
    if top is None:
        return None
    driver.policy.depth = None
    # What can be read of a damaged file says something, too.
    try:
        driver.load_all(top)
    except DriverError:
        pass
    seen, nodes = set(), 0

    def visit(n, _):
        nonlocal nodes
        nodes += 1
        value = store.node(n).value
        for role in roles:
            name = _text(value, role)
            if name is not None and len(seen) <= MAX_NAMES:
                seen.add((role, name))
        return nodes <= MAX_NODES and len(seen) <= MAX_NAMES

    store.walk(top, visit)
    return sorted(seen, key=_bytes) if nodes <= MAX_NODES and len(seen) <= MAX_NAMES else None


def _ids(driver: Driver, scanner, firsts: dict, space, inside: bool) -> List[list]:
    """What the findings in a space say of themselves and of the group that they are in, and also those in the parts of a disk."""
    store, out = driver.store, []
    for f in _below(store, space, "finding"):
        value = store.node(f).value
        if _text(value, "confidence") in (None, "weak"):
            continue
        format = _text(value, "format")
        e = scanner.entry(format) if format is not None else None
        by = next((c.by_id for c in e.claims if c.by_id is not None), None) if e is not None else None
        if by is not None:
            out += _id(store, f, e.name, by, inside)
        if format is not None and scanner.driver("dev", format) is not None:
            for c in _below(store, f, "content"):
                out += _ids(driver, scanner, firsts, _like(store, firsts, c)[0], True)
    return out


def _id(store: Store, finding, format: str, by, inside: bool) -> List[list]:
    top = next(iter(store.children(finding)), None)
    value = store.node(top).value if top is not None else None
    id, group, needs = _text(value, by.id), _text(value, by.group), value_field(value, by.needs)
    if id is None or group is None:
        return []
    age = value_field(value, by.age) if by.age is not None else 0
    needs = [n for n in needs if type(n) is str] if isinstance(needs, (list, tuple)) else []
    return [[format, id, group, age if type(age) is int and age >= 0 else 0, needs, inside]]


def _like(store: Store, firsts: dict, c) -> tuple:
    """The content that was looked at for this one, and its range."""
    v = store.node(c)
    same = value_field(v.value, "same")
    same = Span(*same) if isinstance(same, (list, tuple)) and len(same) == 3 and all(type(n) is int for n in same) else None
    like = firsts.get((same.source, same.offset, same.length)) if same is not None else None
    return (like, same) if like is not None else (c, v.span)


def _bytes(pair) -> tuple:
    return tuple(t.encode() for t in pair)


class List_(NamedTuple):
    """What a container holds. ``left``: how much of that is behind a limit."""

    of: Any
    rows: List[Row]
    left: int


def gather(driver: Driver, scanner, root, id: int, path: bytes) -> Tuple[Row, List[List_]]:
    """The row of a file, and for each container in it the rows of what it holds."""
    store = driver.store
    own = _row(driver, scanner, id, path, root, store.node(root).span)
    lists = []
    # What an equal content is was found at the first one.
    firsts = {}

    def visit(n, _):
        v = store.node(n)
        if v.kind == "content" and v.span is not None and value_field(v.value, "same") is None:
            firsts[(v.span.source, v.span.offset, v.span.length)] = n
        return n == root or v.kind in ("content", "finding")

    store.walk(root, visit)
    own.ids = _ids(driver, scanner, firsts, root, False)
    spaces = [root]
    while spaces:
        space = spaces.pop()
        for f in _below(store, space, "finding"):
            contents = _below(store, f, "content")
            format = _text(store.node(f).value, "format")
            disk = format is not None and scanner.driver("dev", format) is not None
            rows = []
            for c in contents:
                v = store.node(c)
                name = value_field(v.value, "name")
                like, range_ = _like(store, firsts, c)
                ids = _ids(driver, scanner, firsts, like, False)
                if not isinstance(name, (str, bytes)):
                    at = value_field(v.value, "at")
                    if not disk or not ids or not isinstance(at, (list, tuple)):
                        continue
                    name = "(part %s)" % ".".join(map(str, at))
                rows.append(_row(driver, scanner, c, name.encode() if isinstance(name, str) else name, like, range_))
                rows[-1].ids = ids
            if len(rows) > 1 or any(r.ids for r in rows):
                missing = value_field(store.node(f).value, "not_examined")
                unread = sum(value_field(store.node(c).value, "not_examined") is not None for c in contents)
                lists.append(List_(f, rows, max((missing if type(missing) is int else 0) - unread, 0)))
            spaces += contents
    return own, lists


def _encode(rows: List[Row], scanner) -> Tuple[bytes, int]:
    """The list as the plugin reads it, and how many files are in it."""
    out = bytearray()
    for f in sorted({f for r in rows for f in r.formats}, key=str.encode):
        e = scanner.entry(f)
        if e is not None and e.claims:
            claims = [[c.anchor, [list(m) for m in c.members], list(c.required), bool(c.by_name), c.parts.name if c.parts is not None else None] for c in e.claims]
            out += cbor.encode(["claims", e.name, claims])
    if not out and not any(r.ids for r in rows):
        return b"", 0
    for n, r in enumerate(rows):
        try:
            path: Any = r.path.decode()
        except UnicodeDecodeError:
            path = r.path
        one = cbor.encode(["file", path, r.formats, None if r.names is None else [list(p) for p in r.names]] + ([r.ids] if r.ids else []))
        if n == MAX_FILES or len(out) + len(one) > MAX_LIST:
            return bytes(out), n
        out += one
    return bytes(out), len(rows)


def relate(reg, scanner, plugins, rows: List[Row], more: int) -> "Related":
    """Relate the files of one folder or container."""
    by_path = {}
    for r in rows:
        while r.path.startswith(b"./"):
            r.path = r.path[2:]
        if r.path and not r.path.endswith(b"/"):
            by_path.setdefault(r.path, r)
    rows = [by_path[p] for p in sorted(by_path)]
    data, files = _encode(rows, scanner)
    chosen = scanner.match_for("relate") if data else None
    if chosen is None:
        return Related([], [], 0)
    store, sources = Store(), SourceSet()
    source = sources.add_reader(store, "", Bytes(data))
    driver = Driver(store, plugins, sources, ScanPolicy())
    profile = reg.profile(chosen.name)
    groups = []
    try:
        root = scanner.open(driver, chosen, Span(source, 0, len(data)), lambda _: profile.data() if profile is not None else None)[0]
        driver.load_all(root)
        nodes = _below(store, root, "group")
    except DriverError:
        nodes = []
    number = lambda v: v if type(v) is int and v >= 0 else None
    for n in nodes:
        v = store.node(n).value
        items = lambda k: x if isinstance(x := value_field(v, k), (list, tuple)) else []
        names = lambda k: [p[1] for p in items(k) if isinstance(p, (list, tuple)) and len(p) > 1 and type(p[1]) is str]
        left = value_field(v, "left")
        groups.append(
            Group(
                _text(v, "format") or "",
                number(value_field(v, "anchor")) or 0,
                [b for b in items("by") if type(b) is str],
                [m for m in items("members") if number(m) is not None],
                names("missing"),
                names("outside"),
                [number(value_field(left, k)) or 0 for k in ("members", "missing", "outside", "copies")],
                _text(v, "group"),
                [m for m in items("copies") if number(m) is not None],
            )
        )
    return Related(rows, groups, more + len(rows) - files)


class Related(NamedTuple):
    """The groups of a folder or a container, and how many files did not fit into its list."""

    rows: List[Row]
    groups: List[Group]
    left: int

    def print(self, form: str, depth: int, parent: str, id: Callable[[Any], str]) -> str:
        """The groups as they are printed. ``id``: the number of the record that a row is about."""
        out = []
        row = lambda i: id(self.rows[i].who) if i < len(self.rows) else ""
        for g in self.groups:
            if form == "json":
                r = Record("group")
                r.text("parent", parent)
                r.text("format", g.format)
                r.text("anchor", row(g.anchor))
                r.all("by", g.by)
                r.all("members", [row(i) for i in g.members])
                r.all("missing", g.missing)
                r.all("outside", g.outside)
                r.text("group", g.group)
                r.all("copies", [row(i) for i in g.copies])
                for k, n in zip(("members_left", "missing_left", "outside_left", "copies_left"), g.left):
                    r.int(k, n or None)
                out.append(r.end())
                continue
            # The first part is one of them.
            parts = "parts" in g.by
            there = len(g.members) + g.left[0] + parts
            missing = len(g.missing) + g.left[1]
            word = "parts" if parts else "file" if there + missing == 1 else "files"
            how = "" if parts else "with "
            count = "%s%d of %d %s" % (how, there, there + missing, word) if missing else "%s%d %s" % (how, there, word)
            anchor = shown(self.rows[g.anchor].path) if g.anchor < len(self.rows) else ""
            copies = [self.rows[i].path.decode("utf-8", "surrogateescape") for i in g.copies if i < len(self.rows)]
            if form == "list":
                line = "# group: %s: %s, %s" % (anchor, g.format, count)
                for word, names in (("missing", g.missing), ("not followed", g.outside), ("copies", copies)):
                    if names:
                        line += "; %s: %s" % (word, ", ".join(shown(n.encode("utf-8", "surrogateescape")) for n in names))
                out.append(line + "\n")
                continue
            pad = " " * (2 * depth)
            out.append("%sgroup: %s: %s, %s\n" % (pad, anchor, g.format, count))
            for word, names, left in (("missing", g.missing, g.left[1]), ("leads out of here, and is not followed", g.outside, g.left[2]), ("has the same id as another, so neither is used", copies, g.left[3])):
                out += ["%s  %s: %s\n" % (pad, shown(n.encode("utf-8", "surrogateescape")), word) for n in names[:SHOWN]]
                more = max(len(names) - SHOWN, 0) + left
                if more > 0:
                    out.append("%s  %d more: %s\n" % (pad, more, word))
        if self.left > 0:
            if form == "json":
                r = Record("left")
                r.text("parent", parent)
                r.int("count", self.left)
                r.text("why", "list")
                out.append(r.end())
            else:
                out.append("# %d more files were not related: the list of files is full\n" % self.left)
        return "".join(out)
