"""Names for what no plugin reads (spec/hunting.md, "The catalog"). This comes when the hunt of a file is over, and changes nothing that it found. The twin of
``pparse-host``'s ``hunt/catalog.rs``."""

from __future__ import annotations

import os
from pathlib import Path
from typing import Dict, List, NamedTuple, Optional, Set, Tuple

from . import frames, msg
from .cbor import NodeRef, Span
from .matcher import Matcher, OwnTag, own

#: Pparse's own, if the installation has it.
FORMATS = Path(__file__).with_name("formats.pparse-catalog")
#: The furthest mark, its bytes, and what a check can read behind it.
HEAD = 65_536 + 64 + 4096 + 8
#: Of one format in a file. The others are counted.
MANY = 100
#: Other formats that fit, too.
ALSO = 8


class _Format:
    def __init__(self, name: str, title: str):
        self.name, self.title = name, title
        self.mime: Optional[str] = None
        self.extensions: List[bytes] = []
        self.tags: List[OwnTag] = []
        self.frame: Optional[frames.Frame] = None


class Named(NamedTuple):
    """What the catalog calls something."""

    offset: int
    length: int
    format: str
    title: str
    mime: Optional[str]
    evidence: List[str]
    also: List[str]
    by_name: Optional[str]
    end: str = "open"
    confidence: Optional[str] = None  # with a frame

    def about(self, whole: int) -> str:
        """In the words of the tree. ``whole``: the length of what it is in, if the line is about that, or -1."""
        out = "%s, %s" % (self.format, "named" if self.confidence is None else "framed")
        if self.confidence is not None:
            out += ", " + self.confidence
            out += ", %d bytes" % self.length if self.length != whole else ""
            out += "".join(says for word, says in (("cut", ", cut"), ("sum-wrong", ", a sum is wrong")) if word in self.evidence)
        out += " (%s)" % self.title
        if self.also:
            out += "; could be " + " or ".join(self.also)
        if self.by_name is not None:
            out += "; the name says " + self.by_name
        if self.evidence == ["extension"]:
            out += "; only by its extension"
        return out


class Names:
    """What has a name in a file: by the node of the file or content."""

    def __init__(self):
        self.of: Dict[NodeRef, List[Named]] = {}
        self.more = 0  # more than are kept of a format


class CatalogError(Exception):
    pass


def _is_known(t: OwnTag, known: List[OwnTag]) -> bool:
    for k in known:
        n = min(len(k.bytes), len(t.bytes))
        if n and k.at == t.at and not k.mask and not t.mask and k.bytes[:n] == t.bytes[:n]:
            return True
    return False


class Catalog:
    @staticmethod
    def load(files: List[str], own: bool, folders: List[str], scanner) -> Optional["Catalog"]:
        """``None`` without any. ``folders``: those of the plugins, whose catalogs count as pparse's own."""
        data = [("formats", FORMATS.read_bytes())] if own and FORMATS.exists() else []
        paths: List[str] = []
        for folder in folders if own else ():
            try:
                paths += [os.path.join(folder, n) for n in sorted(os.listdir(folder), key=os.fsencode) if n.endswith(".pparse-catalog")]
            except OSError:
                continue
        for name in paths + files:
            try:
                data.append((name, Path(name).read_bytes()))
            except OSError as e:
                raise CatalogError("%s: %s" % (name, e.strerror)) from None
        return Catalog(data, scanner) if data else None

    def __init__(self, files: List[Tuple[str, bytes]], scanner):
        self.about: List[Tuple[str, str]] = []  # (id, version) of each file
        # What the plugins know has nothing to gain here.
        known = [t for e in scanner.entries for t in e.tags]
        formats: Dict[str, _Format] = {}
        sweep = []
        for name, data in files:
            try:
                c = msg.decode_catalog(data)
            except ValueError:
                raise CatalogError("%s: this is not a catalog" % name) from None
            self.about.append((c.id, c.version))
            for r in c.rows:
                if scanner.entry(r.name) is not None:
                    continue
                tags = [t for t in own(r.tags) if not _is_known(t, known)]
                if r.tags and not tags:
                    continue
                if r.sweep:
                    sweep += [(r.name, t) for t in tags]
                f = formats.setdefault(r.name, _Format(r.name, r.title))
                f.mime = f.mime if f.mime is not None else r.mime
                f.extensions += [b"." + x.encode().lower() for x in r.extensions or ()]
                f.tags += tags
                if f.frame is None and r.frame is not None:
                    f.frame = frames.read(r.frame)
        self.formats = [formats[n] for n in sorted(formats)]
        self._by_name = formats
        self.matcher = Matcher(sweep)

    def _whole(self, head: bytes, length: int, name: bytes) -> Optional[Named]:
        """What begins with ``head`` and has this name and length."""
        name = name.rsplit(b"/", 1)[-1].lower()
        fit: List[Tuple[bool, bool, int, _Format]] = []  # (not by its bytes, not by its extension, how long the mark is, which one)
        for f in self.formats:
            mark = max((len(t.bytes) for t in f.tags if t.begins(head, length)), default=None)
            by_name = any(len(name) > len(x) and name.endswith(x) for x in f.extensions)
            if mark is not None or by_name:
                fit.append((mark is None, not by_name, -(mark or 0), f))
        # The names are in order already.
        fit.sort(key=lambda f: f[:3])
        # An extension alone says nothing about a format whose marks are known and are not there.
        fit = [f for f in fit if not fit[0][0] or not f[3].tags]
        if not fit:
            return None
        no_mark, no_name, _, f = fit[0]
        by_name = next((o[3].name for o in fit if not o[1]), None) if not no_mark and no_name else None
        evidence = [word for word, there in (("bytes", not no_mark), ("extension", not no_name), ("name-disagrees", by_name is not None)) if there]
        also = [o[3].name for o in fit[1:] if o[0] == no_mark][:ALSO]
        return Named(0, length, f.name, f.title, f.mime, evidence, also, by_name)

    def names(self, driver, root: NodeRef, name: Optional[bytes]) -> Names:
        """Names for a file whose hunt is ``root``. ``name``: of the file; memory has none, and does not begin anywhere."""
        out = self._names(driver, root, name)
        budget = frames.Budget()
        for n in sorted(out.of, key=lambda n: (n != root, n.id)):
            span = driver.store.node(n).span
            out.of[n] = [self._framed(driver, span, f, budget) for f in out.of[n]]
        return out

    def _framed(self, driver, space: Span, f: Named, budget: frames.Budget) -> Named:
        """The same, with its end if there is a frame for it."""
        frame = self._by_name[f.format].frame
        if frame is None:
            return f
        start = space.offset + f.offset
        said = frames.look(frame, lambda at, n: driver.read_range(Span(space.source, start + at, n)), space.length - f.offset, budget)
        if said is None:
            return f
        return f._replace(length=f.length if said.length is None else said.length, end=said.end, confidence=said.confidence, evidence=f.evidence + said.evidence)

    def _names(self, driver, root: NodeRef, name: Optional[bytes]) -> Names:
        from .hunt_report import Map

        out, store = Names(), driver.store
        # What nobody could say anything about: a node, its range, and its name.
        open_: List[Tuple[NodeRef, Span, bytes]] = []
        explained: List[Tuple[int, int]] = []
        spaces: List[Tuple[NodeRef, Optional[bytes]]] = [(root, name)]
        below = lambda n, kind: [c for c in store.children(n) if store.kind_of(c) == kind]
        while spaces:
            n, name = spaces.pop()
            span, begins = store.node(n).span, False
            for f in below(n, "finding"):
                found = store.node(f)
                if span is not None and found.span is not None:
                    begins = begins or found.span.offset == span.offset
                    if n == root and Map(found.value).text("confidence") in ("sure", "likely"):
                        explained.append((found.span.offset, found.span.offset + found.span.length))
                for c in below(f, "content"):
                    v = Map(store.node(c).value)
                    if v.get("same") is None and v.get("not_examined") is None:
                        spaces.append((c, (v.name() or b"") if v.text("kind") == "entry" else None))
            if not begins and span is not None and span.length > 0 and name is not None:
                open_.append((n, span, name))
        span = store.node(root).span
        for n, s, name in open_:
            head = bytes(driver.read_range(Span(s.source, s.offset, min(s.length, HEAD))))
            f = self._whole(head, s.length, name)
            if f is not None:
                out.of[n] = [f]
        if span is None or not self.matcher.tags:
            return out
        end = span.offset + span.length
        explained.append((end, end))
        explained.sort()
        first = out.of[root][0].format if root in out.of else None
        at, found = span.offset, []  # type: int, List[Named]
        places: Dict[str, Set[int]] = {}
        last: Dict[str, int] = {}  # the place that was counted last
        for start, to in explained:
            gap = Span(span.source, at, max(start - at, 0))
            following = at if gap.length > 0 else None
            while following is not None:
                hits, following = driver.sweep_with(self.matcher, gap, Span(span.source, following, start - following), 1, 65_536)
                for h in hits:
                    format, tag = self.matcher.tags[h.tag]
                    f, place = self._by_name[format], h.offset - (tag.at or 0)
                    if place < 0 or (place == span.offset and first == format):
                        continue
                    kept = places.setdefault(format, set())
                    if place in kept:
                        continue
                    if len(kept) == MANY:
                        # The tags of a format can be at one place.
                        out.more += last.get(format) != place
                        last[format] = place
                        continue
                    kept.add(place)
                    found.append(Named(place - span.offset, start - place, f.name, f.title, f.mime, ["bytes"], [], None))
            at = max(at, to)
        found.sort(key=lambda f: (f.offset, f.format))
        if found:
            out.of.setdefault(root, []).extend(found)
        return out
