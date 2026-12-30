"""``pparse hunt PATH...``: what begins where in files, in all that is in folders, and in memory (spec/hunting.md, spec/hunt-report.md). The twin of ``pparse-host``'s
``hunt.rs`` and ``hunt/search.rs``: the same options, and the same bytes come out.

Each file has a store of its own, which is dropped when its report is written. ``--jobs N`` hunts files in N processes, each with its own plugins; memory is hunted in
the first one, which has the source. The report has all in the order of the walk."""

from __future__ import annotations

import copy
import multiprocessing
import os
import stat
import sys
import time
from collections import deque
from concurrent.futures import ProcessPoolExecutor
from dataclasses import dataclass, field, replace
from typing import Any, Iterator, List, NamedTuple, Optional, Tuple

from . import __version__, cbor, msg
from .catalog import Catalog, CatalogError
from .cbor import PairMap, Span
from .driver import IDLE, Driver, DriverError
from .help import hint
from .hunt_relate import Row, gather, relate
from .hunt_report import LEVELS, Counts, Disk, File, Record, Region, Report, Style, label_bytes, named, place, shown, slice_url
from .memory import AGAIN, Watched, addresses, cut, inside, scheme, unknown
from .scanner import FixedChoice, ScanPolicy
from .sources import SourceSet, is_url
from .store import Store
from .unipath import Resolver, UnipathError, is_source

PLUGIN = "hunt"
#: What a parser takes that needs the other disks of its group (spec/step-contract.md, "What the user gives beside the file").
VOLUMES = "volumes"
#: Disks of a group that its title names, beside the first.
NAMED = 10
#: Files that may be ahead of the one whose report is next, for each that is worked on.
AHEAD = 4

@dataclass
class Choices:
    on: bool = False  # the command is ``hunt``
    raw: bool = False
    judge: bool = False
    everything: bool = False
    batch: Optional[int] = None
    memory: Optional[int] = None
    decoded: Optional[int] = None
    contents: Optional[int] = None
    levels: Optional[int] = None
    least: int = 1
    form: str = "tree"
    reasons: str = "auto"
    map: bool = False
    all: bool = False
    paths: bool = False
    ranges: List[tuple] = field(default_factory=list)
    allowed: List[tuple] = field(default_factory=list)
    time: Optional[int] = None
    catalogs: List[str] = field(default_factory=list)  # files with more formats without a parser
    no_catalog: bool = False  # pparse's own are left out


def option(h: Choices, a: str, value) -> bool:
    """Take an option of the command if it is one of these. ``value`` gets what comes behind it."""
    from .cli import CliError

    def number(top: int = (1 << 64) - 1) -> int:
        text = value(a)
        if not (text.isascii() and text.isdigit() and int(text) <= top):
            raise CliError("%s takes a number, not %s" % (a, text))
        return int(text)

    def size() -> int:
        text = value(a)
        if not (text.isascii() and text.isdigit() and 0 < int(text) < 1 << 44):
            raise CliError("%s takes a number of MiB, not %s" % (a, text))
        return int(text) << 20

    def one(names: Tuple[str, ...], said: str) -> str:
        text = value(a)
        if text not in names:
            raise CliError("%s takes %s, not %s" % (a, said, text))
        return text

    def between() -> tuple:
        text = value(a)
        found = addresses(text)
        if found is None:
            raise CliError("%s takes FROM-TO or FROM+LENGTH, such as 0x7f0000000000+0x1000, not %s" % (a, text))
        return found

    if a in ("--raw", "--judge", "--everything", "--map", "--all", "--paths"):
        setattr(h, a[2:], True)
    elif a in ("--memory", "--decoded"):
        setattr(h, a[2:], size())
    elif a in ("--contents", "--levels", "--time"):
        setattr(h, a[2:], number())
    elif a == "--batch":
        text = value(a)
        if not (text.isascii() and text.isdigit()):
            raise CliError("--batch takes a number")
        h.batch = int(text)
    elif a == "--least":
        h.least = LEVELS.index(one(LEVELS, "sure, likely or weak"))
    elif a == "--as":
        h.form = one(("tree", "list", "json"), "tree, list or json")
    elif a == "--reasons":
        h.reasons = one(("auto", "always", "never"), "auto, always or never")
    elif a == "--no-catalog":
        h.no_catalog = True
    elif a == "--catalog":
        h.catalogs.append(value(a))
    elif a == "--range":
        h.ranges.append(between())
    elif a == "--unsafe":
        h.allowed.append(between())
    else:
        return False
    return True


def settings(config, h: Choices):
    """The settings of the driver for a hunt."""
    levels = config.hunt_levels if h.levels is None else h.levels
    more = {k: v for k, v in (("hunt_memory", h.memory), ("hunt_contents", h.contents)) if v is not None}
    # The innermost one may be packed, too.
    return replace(config, hunt=h.on, hunt_decoded=h.decoded, hunt_levels=levels, derived_depth=max(config.derived_depth, levels + 1), **more)


def choose(o, chosen, name: bytes, scanner):
    """The options of a hunt, on top of those of the profile."""
    from .cli import CliError

    if not o.hunt.on:
        return chosen
    if chosen.plugin != PLUGIN:
        raise CliError("%s does not hunt; --parser takes hunt, hunt-disk or hunt-memory" % chosen.name)
    fixed = cbor.decode(chosen.fixed.data) if chosen.fixed.kind == "value" else None
    pairs = list(fixed.pairs) if isinstance(fixed, PairMap) else []
    if o.hunt.everything:
        pairs.append(("everything", True))
    if o.hunt.batch is not None:
        pairs.append(("batch", o.hunt.batch))
    pairs += [("name", _text(name)), ("formats", named(scanner, name))]
    return replace(chosen, fixed=FixedChoice.value(cbor.encode(PairMap(pairs))))


def _text(b: bytes) -> Any:
    try:
        return b.decode()
    except UnicodeDecodeError:
        return b


def style(o) -> Style:
    h = o.hunt
    return Style(h.form, h.reasons, h.least, h.map, h.all, h.paths)


def hunt(o, out) -> int:
    from . import cli

    one = o.hunt.raw or o.hunt.judge or any(x is not None for x in (o.dump, o.depth, o.record, o.size, o.resume))
    for p in o.positional:
        if one and is_source(p) and not os.path.exists(p):
            raise cli.CliError("%s: --raw, --judge, --dump, --depth, --record, --size and --resume are for one file: save the range with get --bytes first" % p)
    if o.hunt.raw or o.hunt.judge:
        return _raw(o, out)
    o.hunt.on = True
    o.parser = o.parser or PLUGIN
    # These are about one parse, and those of ``parse``.
    if one:
        return cli._parse(o, out)
    return search(o, out)


def _raw(o, out) -> int:
    from .cli import CliError, _config, _discover, print_stats

    if len(o.positional) != 1:
        raise CliError("hunt takes one FILE; " + hint("hunt"))
    file = o.positional[0]
    plugins, _ = _discover(o).plugin_set()
    store, sources = Store(), SourceSet()
    try:
        source = sources.add_file(store, file)
    except OSError as e:
        raise CliError("%s: %s" % (file, e.strerror)) from None
    space = Span(source, 0, sources.length(source))
    driver = Driver(store, plugins, sources, ScanPolicy(), _config(o))
    print("# judged hits: offset, format, tag, checks, verdict" if o.hunt.judge else "# raw hits, not judged: offset, format, tag, checks", file=out)
    count, at = 0, 0 if space.length else None
    while at is not None:
        found = driver.sweep_range(space, Span(source, at, space.length - at), None, 1, 65_536)
        for h in found.hits:
            entry, tag, checks = found.matcher.about(h.tag)
            line = "%d\t%s\t%s\t%s" % (h.offset, entry, tag, "".join("+" if h.passed >> n & 1 else "?" if h.unknown >> n & 1 else "-" for n in range(checks)))
            print(line + ("\t" + told(driver.judge_hit(space, entry, tag, h.offset)) if o.hunt.judge else ""), file=out)
        count += len(found.hits)
        at = found.next
    print("# %d hits in %d bytes" % (count, space.length), file=out)
    print_stats(o)
    return 0


def told(v) -> str:
    """A verdict in words."""
    if isinstance(v, msg.Candidate):
        return "candidate %d %d %s %d%s %s%s" % (v.start, v.length, v.end, v.checked, " part" if v.part else "", ",".join(v.evidence), " " + v.variant if v.variant is not None else "")
    return "undecided " + v.reason if isinstance(v, msg.Undecided) else "no"


def show(o, out, store: Store, root, reg) -> None:
    """The report about a parse of one file."""
    given = o.positional[0] if o.positional else ""
    name = os.fsencode(given)
    size = store.source(min(store.sources)).end
    file = File("1", None, name, 0, _url(given), size[1] if size[0] in ("final", "pending") else 0)
    r = Report(store, reg.scanner(), _versions(reg), style(o), file)
    text = r.run(root)
    out.write(_head(o, []) + text + _foot(o, r.counts, Walked(files=1)))


def _versions(reg):
    return lambda id: p.version if (p := reg.plugin(id)) is not None else None


# ---------- the walk ----------


@dataclass
class Walked:
    """What the walk came by."""

    files: int = 0
    folders: int = 0
    others: int = 0  # links, devices, pipes and sockets
    failed: int = 0
    # What gives memory, its regions, and ranges and files that were not read.
    sources: int = 0
    regions: int = 0
    not_read: int = 0


class Item(NamedTuple):
    id: int  # its place in the walk, from 1
    parent: Optional[int]
    path: bytes
    name: bytes  # as it was given, or its name in the folder
    depth: int
    kind: str  # which count of ``Walked`` it is in
    what: Any = None  # for others (what it is, where a link leads); why it failed; the memory; or the memory and a piece of its map
    way: Optional[bytes] = None  # from the folder that was named, if one was


def _url(given: str) -> str:
    """The unipath of a file or a URL."""
    from urllib.parse import quote_from_bytes

    if is_url(given):
        return given
    path = os.fsencode(given)
    whole = path if path.startswith(b"/") else os.getcwdb() + b"/" + path
    clean = b"/" + b"/".join(s for s in whole.split(b"/") if s not in (b"", b"."))
    return "file://" + quote_from_bytes(clean + (b"/" if whole.endswith(b"/") and clean != b"/" else b""), "/:")


def _special(mode: int) -> str:
    return "pipe" if stat.S_ISFIFO(mode) else "socket" if stat.S_ISSOCK(mode) else "device"


def _walk(o, opened, until) -> Iterator[Item]:
    from .cli import _open_source

    count = 0

    def folder(top: bytes, path: bytes, parent: Optional[int], depth: int) -> Iterator[Item]:
        """Goes through folders one entry at a time. Of a folder that it is in, it keeps the names that are to come."""
        nonlocal count
        count += 1
        id, is_named = count, parent is None
        name = path if is_named else os.path.basename(path)
        way = None if is_named else path[len(top) :].lstrip(b"/")
        item = lambda kind, what=None: Item(id, parent, path, name, depth, kind, what, way)
        names = None
        try:
            # What the user names is followed and opened, whatever it is.
            mode = (os.stat if is_named else os.lstat)(path).st_mode
            if stat.S_ISDIR(mode):
                names = sorted(os.listdir(path))
        except OSError as e:
            yield item("failed", e.strerror)
            return
        if names is not None:
            yield item("folders")
            for n in names:
                yield from folder(top, os.path.join(path, n), id, depth + 1)
        elif is_named and _special(mode) != "device":
            yield item("failed", "it can only be read once: save it in a file first")
        elif is_named or stat.S_ISREG(mode):
            yield item("files")
        elif stat.S_ISLNK(mode):
            yield item("others", ("link", os.readlink(path)))
        else:
            yield item("others", (_special(mode), None))

    for given in o.positional:
        path = os.fsencode(given)
        if _known(o, given):
            count += 1
            id = count
            try:
                memory = opened or _open_source(o, given)
            except OSError as e:
                yield Item(id, None, path, path, 0, "failed", e.strerror)
                continue
            opened = None
            memory.until(until)
            yield Item(id, None, path, path, 0, "sources", memory)
            for name, kind, _, _ in memory.names.items if memory.names is not None else ():
                count += 1
                item = Item(count, id, os.fsencode(inside(given, name)), name, 1, "files", (memory, name), name)
                if kind == "namespace":
                    item = item._replace(kind="failed", what="names in names are not opened")
                yield item._replace(kind="others", what=(kind, None)) if kind in ("link", "special") else item
            for p in memory.pieces(o.hunt.ranges, o.hunt.allowed):
                count += 1
                # Its name, for what belongs together: a file that is mapped can name others that are.
                name = label_bytes(p.region.parts[0][3] if p.region is not None else p.label) or b""
                at = 0 if name.startswith(b"/") else name.find(b" /") + 1
                way = name[at + 1 :] if name.startswith(b"/") or at else b"%#x" % p.start
                yield Item(count, id, path, name, 1, "regions" if p.region is not None else "not_read", (memory, p), way)
        elif is_url(given):
            count += 1
            yield Item(count, None, path, path, 0, "files")
        else:
            yield from folder(path, path, None, 0)


def _known(o, given: str) -> bool:
    """Whether this host has a source for what a user names. Everything else is a path."""
    return is_source(given) and scheme(given) in o.programs


# ---------- the hunt of one thing ----------


class Failed(Exception):
    """Something that can't be read. That is said, and the hunt goes on."""


class Hunter:
    """What a process needs to hunt files."""

    def __init__(self, o, reg):
        from .cli import _config

        self.o, self.reg, self.config = o, reg, _config(o)
        self.scanner = reg.scanner()
        self.plugins, _ = reg.plugin_set()
        self.catalog = Catalog.load(o.hunt.catalogs, not o.hunt.no_catalog, o.plugins + reg.folders, self.scanner)

    def one(self, item: Item, until: Optional[float], reader=None, region: Optional[Region] = None, more: str = "") -> Tuple[str, Counts, Row, bool, List[Disk]]:
        """Hunt one file, or bytes of memory: the report, what was counted, its row, whether the time was up, and the disks in it that are in a group."""
        o, scanner = self.o, self.scanner
        given = os.fsdecode(item.path)
        store, sources = Store(), SourceSet(forgiving=True)
        try:
            source = sources.add_reader(store, given, reader) if reader is not None else sources.add_file(store, given)
            size = sources.length(source)
            return self._hunted(item, until, store, sources, Span(source, 0, size), region, more)
        except OSError as e:
            raise Failed(e.strerror) from None
        finally:
            sources.close()

    def _hunted(self, item, until, store, sources, span, region, more):
        driver = self._driver(store, sources, until)
        base = item.name.rsplit(b"/", 1)[-1]
        root = self._begun(driver, base, span)
        given = os.fsdecode(item.path)
        url = slice_url(region.locator, region.address, span.length) if region is not None else given if _object(item) else _url(given)
        file = File("%d%s" % (item.id, more), None if item.parent is None else str(item.parent), item.name, item.depth, url, span.length, driver.stopped, region)
        how = style(self.o)
        how.quiet = item.parent is not None and not how.all and how.form == "tree"
        r, row, lists = self._reported(driver, root, file, how, base if region is None else None, item)
        text = r.run(root)
        if how.form == "list" and item.parent is not None and text:
            where = shown(item.path)
            if region is not None:
                where = "%s %s" % (shown(region.locator.encode("utf-8", "surrogateescape")), place(region.address, region.address + span.length, region.label))
            text = "# %s\n%s" % (where, text)
        # A disk in memory, or that a source has a name for, can't be opened once more by its path.
        disks, late = [], driver.stopped
        if region is None and not _object(item) and not late:
            disks, done = r.disks(root, url), 0
            for l in lists:
                there = {c: r.disks(c, path) for c, path in r.urls.get(l.of, {}).items()}
                volumes, counts, done, cut = self.together(r.related[l.of], there, file.id, done, item.depth + 1, until)
                text += volumes
                r.counts.add(counts)
                late |= cut
        return text, r.counts, row, late, disks

    def _driver(self, store, sources, until) -> Driver:
        # Of a finding, only the root of its format.
        driver = Driver(store, self.plugins, sources, ScanPolicy(2), self.config)
        if until is not None:
            driver.halt = lambda: time.monotonic() >= until
        return driver

    def _begun(self, driver: Driver, name: bytes, span: Span):
        """The root of a hunt that went as far as it could. ``name``: what its bytes are called."""
        o, scanner = self.o, self.scanner
        chosen = choose(o, scanner.match_for(o.parser), name, scanner)
        profile = self.reg.profile(chosen.name)
        try:
            root, state = scanner.open(driver, chosen, span, lambda _: profile.data() if profile is not None else None)
        except DriverError as e:
            raise Failed("the hunt can't begin: %s" % e) from None
        if state == IDLE:
            driver.policy.depth = 2
            try:
                driver.load_all(root)
            except DriverError as e:
                raise Failed("the hunt failed: %s" % e) from None
        # Nothing found and nothing looked for are not the same.
        for _, e in driver.store.errors(root)[:1]:
            raise Failed("the hunt failed: " + e.message)
        return root

    def _reported(self, driver: Driver, root, file: File, how: Style, name: Optional[bytes], item: Optional[Item]) -> tuple:
        """A report that is ready to run, the row of the file, and the lists of what is in its containers."""
        late = driver.stopped
        # What belongs together is only known of what was read.
        row, lists = (_empty(item) if item is not None else None, []) if late else gather(driver, self.scanner, root, item.id if item is not None else 0, (item.way if item is not None else None) or b"")
        r = Report(driver.store, self.scanner, _versions(self.reg), how, file)
        if self.catalog is not None and not late:
            r.names = self.catalog.names(driver, root, name)
        r.related = {l.of: relate(self.reg, self.scanner, self.plugins, l.rows, l.left) for l in lists}
        return r, row, lists

    def together(self, related, disks: dict, parent: str, done: int, depth: int, until: Optional[float]) -> Tuple[str, Counts, int, bool]:
        """Open each group of disks that is complete once more, with all of its disks, and hunt in the volumes that none of them has alone. ``disks``: those of each row,
        by what it is about. ``done``: how many volumes have a number already. Also said is whether the time was up."""
        out, counts, late = "", Counts(), False
        for g in related.groups:
            e = self.scanner.entry(g.format)
            if g.group is None or g.missing or g.copies or any(g.left) or e is None or VOLUMES not in self.plugins.takes(e.plugin):
                continue
            rows = [related.rows[i] for i in [g.anchor, *g.members] if i < len(related.rows)]
            all_: dict = {}
            for d in (d for r in rows for d in disks.get(r.who, ()) if (d.format, d.group) == (g.format, g.group)):
                all_.setdefault(d.id, d)
            first = next((d for d in all_.values() if d.contents), None)
            if first is None or len(all_) < 2:
                continue
            wanted = [(name, url) for name, (url, _) in first.contents.items() if all(d.contents.get(name, ("", ""))[1] is not None for d in all_.values())]
            if not wanted:
                continue
            names = [shown(r.path) for r in rows]
            title = "%s with %s" % (names[0], ", ".join(names[1 : NAMED + 1])) + (" and %d more" % (len(names) - NAMED - 1) if len(names) > NAMED + 1 else "")
            form = self.o.hunt.form
            if form != "json":
                out += ("# " if form == "list" else " " * (2 * depth)) + title + ": opened together, and pparse get needs --volumes for what follows\n"
            text, some, cut = self._volumes([d.url for d in all_.values() if d is not first], wanted, parent, done, depth + 1, until)
            out += text
            counts.add(some)
            done += len(wanted)
            late |= cut
        return out, counts, done, late

    def _volumes(self, others: List[str], wanted: list, parent: str, done: int, depth: int, until: Optional[float]) -> Tuple[str, Counts, bool]:
        """Hunt in volumes of one group. All limits are for the group."""
        store, sources = Store(), SourceSet(forgiving=True)
        driver = self._driver(store, sources, until)

        def open_file(path):
            sid = sources.add_file(store, path)
            return sid, sources.length(sid)

        out, counts, spans, whole = "", Counts(), [], None
        how = style(self.o)
        try:
            resolver = Resolver(driver, open_file)
            try:
                resolver.give(VOLUMES, *others)
            except UnipathError as e:
                whole = str(e)
            except OSError as e:
                whole = e.strerror or str(e)
            for _, url in wanted:
                try:
                    spans.append(resolver.data(resolver.resolve(url)) if whole is None else whole)
                except UnipathError as e:
                    spans.append(str(e))
                except OSError as e:
                    spans.append(e.strerror or str(e))
            # What is in a volume is no disk of this group.
            driver.give(VOLUMES, [])
            for n, ((name, url), span) in enumerate(zip(wanted, spans), done + 1):
                id, why = "%s:%d" % (parent, n), span
                if isinstance(span, Span):
                    try:
                        if driver.stopped or until is not None and time.monotonic() >= until:
                            raise Failed("the time was up")
                        root = self._begun(driver, b"", span)
                        r, _, _ = self._reported(driver, root, File(id, parent, name, depth, url, span.length, driver.stopped, None, tuple(others)), how, None, None)
                        text = r.run(root)
                        out += "# %s\n%s" % (shown(name), text) if how.form == "list" else text
                        counts.add(r.counts)
                        continue
                    except Failed as e:
                        why = str(e)
                if how.form == "json":
                    r = Record("volume", id)
                    r.text("parent", parent)
                    r.name("name", name)
                    r.text("path", url)
                    r.all("volumes", others)
                    r.text("error", why)
                    out += r.end()
                else:
                    out += "# not read: %s: %s\n" % (shown(name), why) if how.form == "list" else "%s%s  not read: %s\n" % (" " * (2 * depth), shown(name), why)
            return out, counts, driver.stopped
        finally:
            sources.close()

    def region(self, item: Item, until: Optional[float]) -> Tuple[str, Counts, Row, int, int]:
        """Hunt a region of memory. First as it is; if a read fails or the source is slow or moving, a copy of what can be read. The last two: the regions that were
        read beside the first, and the ranges that were not."""
        memory, piece = item.what
        r = piece.region
        locator = os.fsdecode(item.path)
        label = item.name or None
        copied, tries = memory.copied(), 0

        def changed() -> None:
            nonlocal tries
            tries += 1
            if tries > AGAIN:
                raise Failed("it changed %d times while it was read" % tries)
            try:
                memory.renew()
            except OSError as e:
                raise Failed(e.strerror) from None

        while not copied:
            w = Watched(memory.session, memory.handle, r.start, r.to, piece.allowed)
            why: Optional[Failed] = None
            try:
                made = self.one(item, until, w, Region(r.start, locator, label, r.parts, memory.state, None))
            except Failed as e:
                why = e
            if w.missed is not None and w.missed.reason == "changed":
                changed()
                continue
            # After its time a source gives nothing.
            if w.missed is not None and not (until is not None and time.monotonic() >= until):
                copied = True
                continue
            if why is not None:
                raise why
            text, counts, row, late, _ = made
            return text, counts, row, 0, int(late)
        while True:
            read = int(time.time())
            got = memory.copy(r.start, r.to, piece.allowed, until)
            if got is not None:
                break
            changed()
        pieces, holes = got
        text, counts, row = "", Counts(), None
        for n, c in enumerate(pieces):
            parts = cut(r.parts, c.start, c.to)
            own = label_bytes(parts[0][3]) if parts else None
            region = Region(c.start, locator, own, parts, memory.state, read if memory.about.stability == "moving" else None)
            # What was copied in time is judged, however long that takes: nothing is read for it.
            made = self.one(item, None, c, region, ":%d" % (n + 1) if n else "")
            text += made[0]
            counts.add(made[1])
            row = row or made[2]
        for start, to, why in holes:
            text += _skipped(self.o, None, item, start, to, "unreadable" if why is not None else "time", why)
        # The region is counted already.
        return text, counts, row, len(pieces) - 1, len(holes)


def _object(item: Item) -> bool:
    """Whether it is a file that a source has a name for."""
    return item.kind == "files" and item.what is not None


def _empty(item: Item) -> Row:
    """A file that nobody looked at, but which is there."""
    return Row(item.id, item.way or b"")


# ---------- all of it ----------


class Made(NamedTuple):
    text: str
    counts: Counts
    row: Optional[Row]
    regions: int = 0
    not_read: int = 0
    failed: Optional[str] = None
    disks: List[Disk] = []


def _file(hunter: Hunter, item: Item, until: Optional[float]) -> Made:
    try:
        if item.kind == "regions":
            return Made(*hunter.region(item, until))
        reader = None
        if _object(item):
            memory, name = item.what
            try:
                reader = memory.object(name, until)
            except OSError as e:
                raise Failed(e.strerror) from None
        # What was copied in time is judged, however long that takes.
        text, counts, row, late, disks = hunter.one(item, until if reader is None else None, reader)
        return Made(text, counts, row, 0, int(late), None, disks)
    except Failed as e:
        return Made("", Counts(), None, failed=str(e))


_hunter: Optional[Hunter] = None


def _start(o) -> None:
    from .cli import _discover

    global _hunter
    _hunter = Hunter(o, _discover(o))


def _there(item: Item, until: Optional[float]) -> Made:
    return _file(_hunter, item, until)


def search(o, out) -> int:
    from .cli import CliError, _discover, _open_source, print_stats

    if not o.positional:
        raise CliError("hunt takes one or more PATHs; " + hint("hunt"))

    def there(one: str) -> None:
        try:
            os.stat(one)
        except OSError as e:
            raise CliError("%s: %s" % (one, unknown(one) if is_source(one) else e.strerror)) from None

    one = o.positional[0] if len(o.positional) == 1 else None
    # A single thing that isn't there is a mistake and not a finding.
    if one is not None and not is_url(one) and not is_source(one):
        there(one)
    reg = _discover(o)
    opened = None
    if one is not None and _known(o, one):
        try:
            opened = _open_source(o, one)
        except OSError as e:
            raise CliError("%s: %s" % (one, e.strerror)) from None
    elif one is not None and not is_url(one):
        there(one)
    if not any(_known(o, p) for p in o.positional) and (o.hunt.ranges or o.hunt.allowed):
        raise CliError("--range and --unsafe are for memory that a source gives, such as dump:/tmp/core")
    until = None if o.hunt.time is None else time.monotonic() + o.hunt.time
    late = lambda: until is not None and time.monotonic() >= until
    # What is wrong for all files is said once.
    try:
        hunter = Hunter(o, reg)
    except CatalogError as e:
        raise CliError(str(e)) from None
    chosen = hunter.scanner.match_for(o.parser)
    if chosen is None:
        raise CliError("no plugin provides %s" % o.parser)
    choose(o, chosen, b"", hunter.scanner)
    catalogs = hunter.catalog.about if hunter.catalog is not None else ()
    out.write(_head(o, reg.plugins(), catalogs))
    counts, walked, rows, named_one, disks = Counts(), Walked(), [], 0, {}
    jobs = min(max(o.jobs or 1, 1), 64)
    pool = None
    if jobs > 1:
        # The sources that are open stay with this process.
        theirs = copy.copy(o)
        theirs.memories = []
        pool = ProcessPoolExecutor(jobs, multiprocessing.get_context("spawn"), _start, (theirs,))

    def groups() -> str:
        """What belongs together in the folder that is complete."""
        if not rows:
            return ""
        related = relate(reg, hunter.scanner, hunter.plugins, rows, 0)
        text, some, _, cut = hunter.together(related, disks, str(named_one), 0, 1, until)
        counts.add(some)
        walked.not_read += cut
        return related.print(o.hunt.form, 1, str(named_one), str) + text

    def write(item: Item, made: Made) -> None:
        nonlocal rows, named_one, disks
        inside = item.way is not None
        text, row = made.text, made.row
        if made.failed is not None:
            # A file that can't be read is said, and the hunt goes on.
            setattr(walked, item.kind, getattr(walked, item.kind) - 1)
            walked.failed += 1
            text, row = _other(o, item._replace(kind="failed", what=made.failed)), _empty(item)
        walked.regions += made.regions
        walked.not_read += made.not_read
        counts.add(made.counts)
        if item.parent is None:
            text = groups() + text
            rows, named_one, disks = [], item.id, {}
        if inside and row is not None:
            rows.append(row)
            if made.disks:
                disks[row.who] = made.disks
        out.write(text)

    try:
        waiting: deque = deque()
        for item in _walk(o, opened, until):
            if late():
                if item.kind == "files":
                    item = item._replace(kind="not_read", what="late")
                elif item.kind == "regions":
                    memory, p = item.what
                    item = item._replace(kind="not_read", what=(memory, p._replace(label=p.region.parts[0][3], region=None, why="time")))
            setattr(walked, item.kind, getattr(walked, item.kind) + 1)
            if item.kind == "files" and item.what is None and pool is not None:
                waiting.append((item, pool.submit(_there, item, until)))
            elif item.kind in ("files", "regions"):
                waiting.append((item, None))
            else:
                # It is there, whatever it leads to.
                link = item.kind == "others" and item.what[0] == "link"
                waiting.append((item, Made(_other(o, item), Counts(), _empty(item) if link else None)))
            while waiting and (pool is None or len(waiting) >= jobs * AHEAD):
                write(*_take(hunter, until, *waiting.popleft()))
        while waiting:
            write(*_take(hunter, until, *waiting.popleft()))
    finally:
        if pool is not None:
            pool.shutdown(cancel_futures=True)
    out.write(groups())
    out.write(_foot(o, counts, walked, catalogs))
    print_stats(o)
    return 1 if walked.failed else 0


def _take(hunter: Hunter, until, item: Item, made) -> Tuple[Item, Made]:
    return item, _file(hunter, item, until) if made is None else made if isinstance(made, Made) else made.result()


# ---------- what is said beside the findings ----------


def _other(o, item: Item) -> str:
    """What is said about something that isn't hunted."""
    form, kind = o.hunt.form, item.kind
    name, late = shown(item.name), item.what == "late"
    if kind == "not_read" and not late:
        p = item.what[1]
        return _skipped(o, item.id, item, p.start, p.to, p.why, None)
    if form == "json":
        r = Record({"folders": "folder", "failed": "unreadable", "sources": "source", "not_read": "skipped"}.get(kind, "other"), str(item.id))
        r.text("parent", None if item.parent is None else str(item.parent))
        r.name("name", item.name)
        if kind == "failed":
            r.text("error", item.what)
        elif late:
            r.text("why", "time")
        elif kind == "sources":
            r.text("path", item.name.decode("utf-8", "replace"))
            r.text("stability", item.what.about.stability)
            if not item.what.whole:
                r.yes("partial")
        elif kind == "others":
            r.text("kind", item.what[0])
            r.name("target", item.what[1])
        else:
            r.text("path", _url(os.fsdecode(item.path)))
        return r.end()
    is_list, pad = form == "list", " " * (2 * item.depth)
    whole = shown(item.path)
    if kind == "failed":
        return "# not read: %s: %s\n" % (whole, item.what) if is_list else "%s%s  not read: %s\n" % (pad, name, item.what)
    if kind == "folders":
        return "" if is_list else "%s%s/\n" % (pad, name.rstrip("/"))
    if kind == "others":
        if not o.hunt.all:
            return ""
        return "# not followed: %s: a %s\n" % (whole, item.what[0]) if is_list else "%s%s  a %s, not followed\n" % (pad, name, item.what[0])
    if late:
        return "# not reached: %s: the time was up (--time)\n" % whole if is_list else "%s%s  not reached: the time was up\n" % (pad, name)
    return ("" if is_list else "%s%s\n" % (pad, name)) + ("" if item.what.whole else "# the map has more ranges than are read\n" if item.what.names is None else "# it has more names than are read\n")


def _skipped(o, id: Optional[int], item: Item, start: int, to: int, why: str, error: Optional[str]) -> str:
    """Memory that was not read."""
    label = item.name or None
    if o.hunt.form == "json":
        r = Record("skipped", "" if id is None else str(id))
        r.text("parent", None if item.parent is None else str(item.parent))
        r.name("name", label)
        r.address("address", start)
        r.int("size", to - start)
        r.text("why", why)
        r.text("error", error)
        return r.end()
    # What the user didn't ask for, and what nobody can read, is only counted: a program has many of these.
    if not o.hunt.all and (why == "range" or why == "unreadable" and error is None):
        return ""
    said = "not read: " + error if error is not None else {"time": "not reached: the time was up", "unsafe": "not read: unsafe (--unsafe)"}.get(why, "not read: " + why)
    where = place(start, to, label)
    return "# %s: %s\n" % (where, said) if o.hunt.form == "list" else "%s%s  %s\n" % (" " * (2 * item.depth), where, said)


def _head(o, plugins, catalogs=()) -> str:
    """``catalogs``: the id and version of those that give names."""
    if o.hunt.form != "json":
        return "# offset, length, format, confidence, end, evidence, in\n" if o.hunt.form == "list" else ""
    r = Record("hunt")
    r.int("version", 1)
    r.text("pparse", __version__)
    r.raw("plugins", "[%s]" % ",".join(_about(p.id, p.version) for p in plugins))
    if catalogs:
        r.raw("catalogs", "[%s]" % ",".join(_about(*c) for c in catalogs))
    return r.end()


def _about(id: str, version: str) -> str:
    r = Record(None)
    r.text("id", id)
    r.text("version", version)
    return r.close()


def _foot(o, c: Counts, w: Walked, catalogs=()) -> str:
    sure, likely, weak = c.levels
    if o.hunt.form == "json":
        r = Record("end")
        numbers = [("files", w.files), ("folders", w.folders), ("others", w.others), ("unreadable", w.failed), ("sure", sure), ("likely", likely), ("weak", weak)]
        for k, n in numbers + [("places", c.places), ("skipped", c.skipped), ("not_kept", c.left), ("not_examined", c.unseen)]:
            r.int(k, n)
        if catalogs:
            r.int("named", c.named)
            r.int("named_more", c.named_more)
        if w.sources + w.not_read > 0 or o.hunt.time is not None:
            r.int("regions", w.regions)
            r.int("not_read", w.not_read)
        return r.end()
    s = lambda n: "" if n == 1 else "s"
    out = ""
    if w.sources + w.not_read > 0:
        out += "# %d region%s of memory in %d source%s, %d not read\n" % (w.regions, s(w.regions), w.sources, s(w.sources), w.not_read)
    if (w.sources == 0 or w.files + w.failed + w.folders > 0) and (w.files + w.failed != 1 or w.folders > 0):
        out += "# %d file%s in %d folder%s" % (w.files, s(w.files), w.folders, s(w.folders))
        out += ", %d links, devices and the like not followed" % w.others if w.others else ""
        out += ", %d not read" % w.failed if w.failed else ""
        out += "\n"
    out += "# %d sure, %d likely, %d weak; %d places looked at, %d bytes skipped\n" % (sure, likely, weak, c.places, c.skipped)
    if c.named > 0:
        out += "# %d named by a catalog and not opened%s\n" % (c.named, "; %d more were not kept" % c.named_more if c.named_more else "")
    if c.hidden > 0:
        out += "# %d are not shown: %s shows all\n" % (c.hidden, "--least weak" if o.hunt.form == "list" else "--all")
    if c.left > 0:
        out += "# %d more were found and not kept: the memory for findings is used up (--memory)\n" % c.left
    return out
