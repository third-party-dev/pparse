"""Unipaths: the paths a user writes to say which object they mean (spec/unipath.md), the twin of
``pparse-core``'s ``unipath.rs`` and ``driver/resolve.rs``.

A unipath is a chain of URLs, each one a dereference of what the one before it gave::

    file:///data/weights.tar.gz#dat+gzip:/#ns+tar:/model.safetensors#ns+safetensors:/layer1.weight

``Resolver`` follows it over a driver and loads only what the chain goes through. Nodes do not know their
unipaths: nothing here is kept in the store.
"""

from __future__ import annotations

import hashlib
import zlib
from dataclasses import dataclass, replace
from typing import Callable, Dict, List, Optional, Tuple, Union

from . import cbor
from .cbor import NodeRef, Span
from .derive import JOIN
from .driver import DriverError
from .store import fixed_digest

#: How many references to other files one path may go through.
MAX_REFS = 8
#: Links inside a file that one name may go through.
MAX_LINKS = 32
MAX_DEPTH = 64  #: files that the names of a tree of files may go through
#: How much is read at a time to check or copy an object's bytes.
CHUNK = 1 << 20
_U64 = (1 << 64) - 1
#: The driver of a first part that a source gives. Its name is the locator, with the slice behind it if there is one.
SOURCE = "source"


class UnipathError(Exception):
    """The path is not well formed, or does not lead to anything. ``part`` is the URL it failed at."""

    def __init__(self, part: str, message: str):
        super().__init__("%s: %s" % (part, message) if part else message)
        self.part, self.message = part, message


@dataclass(frozen=True)
class Part:
    """One URL of a chain. ``type`` is "file", "dat", "dev" or "ns"; ``driver`` is empty for a file and a bare ``dat``."""

    type: str
    driver: str
    name: bytes
    native: tuple = ()  # ((key, value), ...) as written
    filters: tuple = ()  # the id., is., hint. and cred. keys
    text: str = ""

    def ids(self) -> List[Tuple[str, str]]:
        return [(k[3:], v) for k, v in self.filters if k.startswith("id.")]

    def id(self, key: str) -> Optional[str]:
        return next((v for k, v in self.ids() if k == key), None)


@dataclass(frozen=True)
class Reference:
    """Made for a reference to another file: open what is there with the parser that identifies it, and
    select ``name`` in it."""

    name: bytes
    text: str


def _unquote(s: str, part: str) -> bytes:
    raw, out, i = s.encode("utf-8", "surrogateescape"), bytearray(), 0
    while i < len(raw):
        if raw[i] == 0x25:
            pair = raw[i + 1 : i + 3]
            if len(pair) != 2 or any(c not in b"0123456789abcdefABCDEF" for c in pair):
                raise UnipathError(part, "a % needs two hex digits after it")
            out.append(int(pair, 16))
            i += 3
        else:
            out.append(raw[i])
            i += 1
    return bytes(out)


def _text(s: str, part: str) -> str:
    try:
        return _unquote(s, part).decode("utf-8")
    except UnicodeDecodeError:
        raise UnipathError(part, "a query is UTF-8 text") from None


def parse_part(text: str) -> Part:
    scheme, colon, rest = text.partition(":")
    if not colon:
        raise UnipathError(text, "not a URL: it has no scheme")
    path, mark, query = rest.partition("?")
    native, filters = [], []
    for item in query.split("&") if mark and query else []:
        key, _, value = item.partition("=")
        key, value = _text(key, text), _text(value, text)
        if key.startswith(("id.", "is.", "hint.", "cred.")):
            filters.append((key, value))
        else:
            native.append((key[1:] if key.startswith("~") else key, value))
    kind, plus, driver = scheme.partition("+")
    if scheme == "file":
        for host in ("//localhost/", "///"):
            if path.startswith(host):
                path = path[len(host) - 1 :]
                break
        if not path.startswith("/") or path.startswith("//"):
            raise UnipathError(text, "a file URL holds an absolute path: file:///dir/name")
        if native:
            raise UnipathError(text, "a file URL has no key %s" % native[0][0])
        return Part("file", "", _unquote(path, text), (), tuple(filters), text)
    if scheme == "dat":
        kind, driver = "dat", ""
    elif not plus or kind not in ("dat", "dev", "ns") or not driver:
        raise UnipathError(text, "pparse opens file:, dat+CODEC:, dev+FORMAT: and ns+FORMAT: parts, not %s:" % scheme)
    if path and not path.startswith("/"):
        raise UnipathError(text, "the path of a part begins with /")
    name = _unquote(path[1:], text)
    if kind != "ns" and name:
        raise UnipathError(text, "a %s part has no name: its path is /" % kind)
    if native and (kind, driver) != ("dat", "slice"):
        raise UnipathError(text, "%s+%s has no key %s" % (kind, driver, native[0][0]) if driver else "dat has no key %s" % native[0][0])
    return Part(kind, driver, name, tuple(native), tuple(filters), text)


def parse(chain: Union[str, List[str], Tuple[str, ...]]) -> List[Part]:
    """The parts of a unipath, given as one string or as a list of URLs. A first part without a scheme is a
    path as the file system spells it; an ``http:`` or ``https:`` URL is read from its server in byte ranges."""
    texts = [t for c in ([chain] if isinstance(chain, str) else chain) for t in c.split("#")]
    if texts and not _has_scheme(texts[0]):
        parts = [Part("file", "", texts[0].encode("utf-8", "surrogateescape"), (), (), texts[0])]
    elif texts and is_source(texts[0]):
        parts = [Part("file", SOURCE, texts[0].encode("utf-8", "surrogateescape"), (), (), texts[0])]
    elif texts and texts[0].startswith(("http://", "https://")):
        # A resource on a web server, read in byte ranges: the URL as it is written, query and all.
        parts = [Part("file", "", texts[0].encode("utf-8"), (), (), texts[0])]
    else:
        parts = [parse_part(texts[0])] if texts else []
    if not parts or parts[0].type != "file" or not parts[0].name:
        raise UnipathError(texts[0] if texts else "", "a unipath starts at a file")
    parts += [parse_part(t) for t in texts[1:]]
    for p in parts[1:]:
        if p.type == "file":
            raise UnipathError(p.text, "a file can only be the first part")
    if parts[0].driver == SOURCE and len(parts) > 1 and parts[1].driver == "slice":
        # An address means nothing without its memory: they are one part.
        found = slice_of(parts[1])
        if found is None:
            raise UnipathError(parts[1].text, "a slice has one offset and one length, both decimal")
        name = parts[0].name + b"#dat+slice:/?offset=%d&length=%d" % found
        parts[:2] = [Part("file", SOURCE, name, (), parts[1].filters, parts[0].text + "#" + parts[1].text)]
    return parts


def is_source(text: str) -> bool:
    """Whether the first part is for a source (spec/source.md): it has a scheme that pparse doesn't open by itself."""
    return _has_scheme(text) and text.partition(":")[0].partition("+")[0] not in ("file", "http", "https", "dat", "ns")


def slice_of(p: Part) -> Optional[Tuple[int, int]]:
    """The range of ``dat+slice:/?offset=N&length=N``, whatever other keys it has."""
    keys = dict(reversed(p.native))
    offset, length = _decimal(keys.get("offset")), _decimal(keys.get("length"))
    return None if p.driver != "slice" or p.type != "dat" or len(p.native) != 2 or offset is None or length is None else (offset, length)


def _has_scheme(s: str) -> bool:
    head, colon, _ = s.partition(":")
    return bool(colon) and head[:1].isascii() and head[:1].isalpha() and all(c.isascii() and (c.isalnum() or c in "+.-") for c in head)


def _decimal(s: Optional[str]) -> Optional[int]:
    if not s or not s.isascii() or not s.isdigit() or (len(s) > 1 and s[0] == "0") or int(s) > _U64:
        return None
    return int(s)


def _field(value, key: str):
    if isinstance(value, cbor.PairMap):
        return next((v for k, v in value.pairs if k == key), None)
    return None


def _spelled(v) -> Optional[bytes]:
    """How a path writes a value: names, keys and what ``id.*`` compares with."""
    if v is True or v is False:
        return b"true" if v else b"false"
    if isinstance(v, int):
        return b"%d" % v
    if isinstance(v, str):
        return v.encode("utf-8")
    if isinstance(v, cbor.EncodedText):
        return bytes(v.raw)
    return None


def _shown(name: bytes) -> str:
    return '"%s"' % name.decode("utf-8", "replace")


@dataclass
class At:
    """Where a path has led: a node, or a range of a source that nothing has opened."""

    node: Optional[NodeRef]
    span: Optional[Span]
    name: str
    base: tuple = ()  #: for an object whose bytes are in another file: the place of the file it is in


class Resolver:
    """Follows unipaths over one driver, whose policy must be a ``ScanPolicy``. ``open_file`` adds a file to
    the driver's store and sources and returns the source id and length; it is called once per path."""

    def __init__(self, driver, open_file: Callable[[str], Tuple[int, int]]):
        self.driver, self.store, self._open_file = driver, driver.store, open_file
        self._files: Dict[str, Span] = {}
        self._digests: Dict[Span, bytes] = {}
        #: the bytes of objects in pieces, and the objects whose pieces are being found
        self._joins: Dict[NodeRef, Span] = {}
        self._within: List[NodeRef] = []
        #: the ``is.*`` keys of the last path that pparse has no way to check
        self.unchecked: List[str] = []

    # ---------- what a caller asks for ----------

    def resolve(self, *chain) -> At:
        """Follow the chain. Nothing but what it goes through is loaded."""
        parts: list = parse(list(chain))
        self.unchecked = []
        policy = self.driver.policy
        depth, policy.depth = policy.depth, 0
        try:
            return self._follow_all(parts)
        finally:
            policy.depth = depth

    def _follow_all(self, parts: list) -> At:
        for _ in range(MAX_REFS + 1):
            at = self._follow(parts)
            if isinstance(at, At):
                return at
            parts = at
        raise UnipathError(parts[-1].text, "it leads through more than %d references to other files" % MAX_REFS)

    def give(self, name: str, *paths) -> None:
        """Give the bytes of these objects to parsers that take them (``Driver.give``)."""
        self.driver.give(name, [self.data(self.resolve(path)) for path in paths])

    def node(self, *chain) -> NodeRef:
        """The node a chain leads to. One that ends at bytes (a file, a slice) gives the root of what they
        are identified as."""
        at = self.resolve(*chain)
        if at.node is not None:
            return at.node
        policy = self.driver.policy
        depth, policy.depth = policy.depth, 0
        try:
            return self._open_identified(at, parse(list(chain))[-1].text)
        finally:
            policy.depth = depth

    def get(self, *chain):
        """A handle on the object a chain leads to: it loads the rest on access."""
        return self.driver.handle(self.node(*chain))

    def data(self, at: At) -> Span:
        """The bytes of the object: decoded for an archive's entry, the elements for a tensor."""
        return self._data(at, "")[1]

    def why_short(self, span: Span):
        """Why the bytes of ``span`` end early, when a codec under them failed: its error message."""
        e = self.driver.why_short(span)
        return e[1] if e is not None else None

    def digest(self, span: Span) -> Optional[bytes]:
        """The SHA-256 of a range of bytes, for ``identity.data_id``. It is worked out once and remembered. None if the
        bytes are not all there."""
        if span not in self._digests:
            h, done = hashlib.sha256(), 0
            for b in self.pieces(span):
                h.update(b)
                done += len(b)
            if done != span.length:
                return None
            self._digests[span] = h.digest()
        return self._digests[span]

    def pieces(self, span: Span):
        """The bytes of a range, a piece at a time; it ends early where the source does."""
        done = 0
        while done < span.length:
            b = self.driver.read_range(Span(span.source, span.offset + done, min(CHUNK, span.length - done)))
            if not b:
                return
            yield b
            done += len(b)

    # ---------- the walk ----------

    def _follow(self, parts: list):
        """Where the parts lead, or the parts to follow instead when they reach a reference."""
        at = None
        for i, p in enumerate(parts):
            if isinstance(p, Reference):
                root, name, ids = self._open_identified(at, p.text), p.name, []
                at = self._select(root, name, ids, p.text, at, parts[:i])
            elif p.type == "file":
                at = self._file(p)
            elif p.type == "dat" and p.driver in ("", "slice"):
                self._no_ids(p)
                if p.driver:
                    at = At(None, self._slice(p, self._data(at, p.text)[1]), at.name)
            elif p.driver == "pparse":
                at = self._indexes(p, at)
            else:
                root = self._open(at, self._entry(p), p.text)
                if p.type == "dat":
                    at = self._decoded(root, p, at)
                elif p.type == "dev" and p.ids():
                    at = self._part_of_disk(root, p, at)
                elif p.name or (p.ids() and (self._entry(p).parts is not None or self._entry(p).tree is not None)):
                    at = self._select(root, p.name, p.ids(), p.text, at, parts[:i])
                else:
                    self._no_ids(p)
                    at = At(root, None, at.name)
            if isinstance(at, list):
                return at + parts[i + 1 :]
            if isinstance(p, Part):
                self._check(p, at)
        return at

    def _no_ids(self, p: Part) -> None:
        for k, _ in p.ids():
            raise UnipathError(p.text, "id.%s has nothing to choose here" % k)

    def _file(self, p: Part) -> At:
        self._no_ids(p)
        path = p.name.decode("utf-8", "surrogateescape")
        if path not in self._files:
            try:
                sid, length = self._open_file(path)
            except OSError as e:
                raise UnipathError(p.text, e.strerror or str(e)) from None
            self._files[path] = Span(sid, 0, length)
        return At(None, self._files[path], (path.partition("#")[0] if p.driver == SOURCE else path).rsplit("/", 1)[-1])

    @staticmethod
    def _slice(p: Part, span: Span) -> Span:
        keys = dict(p.native)
        offset, length = _decimal(keys.get("offset")), _decimal(keys.get("length"))
        if len(p.native) != 2 or offset is None or length is None:
            raise UnipathError(p.text, "a slice has one offset and one length, both decimal")
        if offset > span.length or length > span.length - offset:
            raise UnipathError(p.text, "the slice reaches past the end: there are %d bytes" % span.length)
        return Span(span.source, span.offset + offset, length)

    def _entry(self, p: Part):
        table = self.driver._table()
        e = table.driver(p.type, p.driver) if table is not None else None
        if e is None:
            raise UnipathError(p.text, "no plugin provides %s+%s" % (p.type, p.driver))
        return e

    def _settle(self, n: NodeRef) -> None:
        """Run the node, if it has not: its children are there after it."""
        if self.store.thunk(n) is not None and self.driver.run_state(n) == "idle":
            self.driver.load(n)

    def _data(self, at: At, part: str) -> Tuple[Optional[NodeRef], Span]:
        """The bytes an object stands for, with the ``data`` node that holds them if there is one."""
        if at.node is None:
            return None, at.span
        n = self.driver._value_node(at.node) or at.node
        self._settle(n)
        if self.store.kind_of(n) != "data":
            for c in self.store.children(n):
                if self.store.kind_of(c) == "data":
                    self._settle(c)
                    n = c
                    break
        span = self.store.node(n).span
        if span is None:
            span = self._piece(n, list(at.base), part)
            if span is None:
                span = self._joined(n, list(at.base), part)
            if span is None:
                raise UnipathError(part, "it has no bytes of its own")
            return None, span
        return n, span

    def _entry_of(self, n: NodeRef):
        """The table's entry for the parser of a node."""
        return self.driver._table().entry(self.store.node(n).parser.id)

    def _companions(self, n: NodeRef) -> tuple:
        """The fields of a node's value that name a companion of the file it is in."""
        entry = self._entry_of(n)
        return entry.companions if entry is not None else ()

    def _elsewhere(self, n: NodeRef, base: list, part: str) -> Optional[Span]:
        """The bytes of an object that says in which file beside its own they are, from ``offset`` on."""
        value = self.store.node(n).value
        offset, length = _whole(value, "offset"), _whole(value, "length")
        named = next(((c, f) for c, f in ((c, _field(value, c.field)) for c in self._companions(n)) if isinstance(f, str)), None)
        if offset is None or named is None:
            return None
        file = _companion(*named, base, part)
        at = self._follow(_beside(base, file))
        if not isinstance(at, At):
            return None
        whole = self._data(at, part)[1]
        if length is None:
            length = max(whole.length - offset, 0)
        if offset + length > whole.length:
            raise UnipathError(part, "its bytes reach past the end of %s: there are %d bytes" % (_shown(file), whole.length))
        return Span(whole.source, whole.offset + offset, length)

    def _names_piece(self, n: NodeRef) -> bool:
        """Whether a node's value says where its bytes are: a companion and an ``offset`` in it, or elements of an ``object``, or
        that they are all the value ``fill``."""
        value = self.store.node(n).value
        if _field(value, "length") is not None and (_field(value, "object") is not None or _field(value, "fill") is not None):
            return True
        return _whole(value, "offset") is not None and any(isinstance(_field(value, c.field), str) for c in self._companions(n))

    def _piece(self, n: NodeRef, base: list, part: str) -> Optional[Span]:
        """The bytes that a node's value names."""
        if not self._names_piece(n):
            return None
        value = self.store.node(n).value
        length, fill, name = _whole(value, "length") or 0, _field(value, "fill"), _spelled(_field(value, "object"))
        named = next(((c, f) for c, f in ((c, _field(value, c.field)) for c in self._companions(n)) if isinstance(f, str)), None)
        file = None if named is None else _companion(*named, base, part)
        if isinstance(fill, bytes):
            sid, err = self.driver._derive_create("fill", [fill, length], [])
            if sid is None:
                raise UnipathError(part, err)
            return Span(sid, 0, length)
        if name is None:
            return self._elsewhere(n, base, part)
        owner = self.store.parent(n)
        if owner is None:
            return None
        if file is not None:
            found = _beside(base, file) + [Reference(name, part)]
        else:
            root, parser = owner, self.store.node(owner).parser.id
            while (up := self.store.parent(root)) is not None and self.store.node(up).parser.id == parser:
                root = up
            found = self._find(root, name, [], part, base)
            if found is None:
                raise UnipathError(part, "nothing is named %s%s" % (_shown(name), self._problem(root)))
        if isinstance(found, list):
            found = self._follow_all(found)
        if found.node is None:
            raise UnipathError(part, "%s is no object" % _shown(name))
        whole = self._data(found, part)[1]
        ours, theirs = self.store.node(owner).value, self.store.node(found.node).value
        for k in ("dtype", "itemsize", "byte_order", "type"):
            if _field(ours, k) != _field(theirs, k):
                raise UnipathError(part, "a part of it is of %s, whose elements are stored in another way" % _shown(name))
        # One number is a place in the order of the elements, several are one for each dimension.
        at, shape = list(_field(value, "at") or []), list(_field(theirs, "shape") or [])
        element = at[0] if len(at) == 1 else None
        if len(at) != 1 and len(at) == len(shape) and all(i < d for i, d in zip(at, shape)):
            element = 0
            for i, d in zip(at, shape):
                element = element * d + i
        size = _whole(theirs, "itemsize")
        if element is None or size is None or element * size + length > whole.length:
            raise UnipathError(part, "a part of it is not inside %s" % _shown(name))
        return Span(whole.source, whole.offset + element * size, length)

    def _joined(self, n: NodeRef, base: list, part: str) -> Optional[Span]:
        """The bytes of an object in several pieces: those of its children of one kind that each say where theirs are, joined in
        their order (spec/unipath.md, "References to other files")."""
        if _whole(self.store.node(n).value, "offset") is not None:
            return None
        if n in self._joins:
            return self._joins[n]
        children = self.store.children(n)
        kind = next((self.store.kind_of(c) for c in children if self._names_piece(c)), None)
        if kind is None:
            return None
        pieces = [c for c in children if self.store.kind_of(c) == kind]
        if not all(self._names_piece(c) for c in pieces):
            return None
        if n in self._within or len(self._within) >= MAX_REFS:
            raise UnipathError(part, "it is made of itself, or leads through more than %d objects" % MAX_REFS)
        self._within.append(n)
        try:
            spans = []
            for c in pieces:
                spans.append(self._piece(c, base, part))
                if spans[-1] is None:
                    return None
        finally:
            self._within.pop()
        sid, err = self.driver._derive_create(JOIN, None, spans)
        if sid is None:
            raise UnipathError(part, "its pieces cannot be joined: %s" % err)
        self._joins[n] = Span(sid, 0, sum(s.length for s in spans))
        return self._joins[n]

    def _opened(self, at: At, part: str, plugin: Optional[str], digest: Optional[bytes]) -> Tuple[Optional[NodeRef], Span]:
        """The node that already holds the object's bytes opened with a parser (any, for None)."""
        data, span = self._data(at, part)
        around = list(self.store.roots())
        if data is not None:
            around = self.store.children(data) + (self.store.children(at.node) if at.node != data else []) + around
        for c in around:
            t = self.store.thunk(c)
            # The range it was opened with: a parser may have set the node's own span to less.
            if t is None or self.store.kind_of(c) == "data" or t.span != span:
                continue
            if plugin is None or (t.parser.id == plugin and t.parser.fixed == digest):
                return c, span
        return None, span

    def _open(self, at: At, entry, part: str) -> NodeRef:
        """The object's bytes read as one format: what the tree has of it, or else a new root."""
        raw = self.driver._profile_fixed(entry.plugin, entry.name)
        if raw is None:
            raise UnipathError(part, "the schema bundle of %s is not there" % entry.name)
        fixed = cbor.decode(raw)
        found, span = self._opened(at, part, entry.plugin, fixed_digest(fixed))
        try:
            if found is None:
                found = self.driver.add_root(entry.plugin, fixed, None, span)
            self._settle(found)
        except DriverError:
            raise UnipathError(part, "it cannot be loaded") from None
        return found

    def _open_identified(self, at: At, part: str) -> NodeRef:
        found, span = self._opened(at, part, None, None)
        if found is not None:
            self._settle(found)
            return found
        kinds = self.driver.identify(at.name, span)
        if len(kinds) != 1:
            names = ", ".join(profile or plugin for plugin, profile in kinds)
            raise UnipathError(part, "several parsers fit it (%s): name one with an ns+ part" % names if kinds else "no plugin identifies it")
        plugin, profile = kinds[0]
        return self._open(at, self.driver._entry(plugin, profile or plugin), part)

    def _problem(self, n: NodeRef) -> str:
        """What went wrong while reading a format, to add to a message."""
        errs = self.store.errors(n)
        return " (reading it failed: %s)" % errs[0][1].message if errs else ""

    def _fits(self, n: NodeRef, ids, base: list, companions) -> bool:
        value = self.store.node(n).value
        for key, want in ids:
            have = _spelled(_field(value, key))
            if have is None:
                return False
            if have != want.encode("utf-8") and not any(self._same_file(base, c, have, want) for c in companions if c.field == key):
                return False
        return True

    @staticmethod
    def _same_file(base: list, companion, field: bytes, url: str) -> bool:
        """Is an absolute reference the file that the relative one means?"""
        try:
            there, name = parse_part(url), companion.file(_own_name(base), field.decode("utf-8"))
        except (UnipathError, UnicodeDecodeError):
            return False
        if name is None:
            return False
        beside = _beside(base, name)
        return there.type == "file" and len(beside) == 1 and beside[0].name == there.name

    def _decoded(self, root: NodeRef, p: Part, at: At) -> At:
        """The bytes a codec gives: those of its only stream, or of the one ``id.*`` chooses."""
        streams = [c for c in self.store.children(root) if self._fits(c, p.ids(), [], ())]
        if len(streams) != 1:
            if streams:
                raise UnipathError(p.text, "it holds %d streams: choose one with id.index" % len(streams))
            raise UnipathError(p.text, "there is no such stream" + self._problem(root))
        data, span = self._data(At(streams[0], None, ""), p.text)
        if self.store.kind_of(data) != "data":
            raise UnipathError(p.text, "the stream could not be decoded" + self._problem(streams[0]))
        return At(data, None, at.name)

    def _part_of_disk(self, root: NodeRef, p: Part, at: At) -> At:
        """The entry of a partition table, a volume group or a disk image that ``id.*`` chooses."""
        self._settle(root)
        fit = [c for c in self.store.children(root) if self.store.kind_of(c) == "entry" and self._fits(c, p.ids(), [], ())]
        if len(fit) != 1:
            if fit:
                raise UnipathError(p.text, "%d parts fit the id. keys" % len(fit))
            raise UnipathError(p.text, "nothing in it fits the id. keys" + self._problem(root))
        return At(fit[0], None, at.name)

    def _select(self, root: NodeRef, name: bytes, ids, part: str, at: At, before: list):
        """The object called ``name`` in a format, or the parts to follow if it is a reference. If the file is one of
        several numbered parts, the others are searched too, or only the one that ``id.part`` says."""
        entry = self._entry_of(root)
        if entry is not None and entry.tree is not None:
            return self._in_tree(entry, root, name, ids, part, before)
        parts = entry.parts if entry is not None else None
        asked = next((v for k, v in ids if k == "part"), None) if parts is not None else None
        if asked is not None:
            ids = [(k, v) for k, v in ids if k != "part"]
        if not name and ids:
            raise UnipathError(part, "id.%s has nothing to choose here" % ids[0][0])
        if asked is None:
            found = self._find(root, name, ids, part, before)
            if found is not None:
                return found
        # What the file is called has to be about the bytes that were opened, not about an archive around them.
        place = _place(before)
        family = parts.split(_own_name(place)) if parts is not None and len(place) == len(before) else None
        if family is not None and not self._is_part(root, parts, family[1], family[2], part):
            family = None
        missing = "nothing is named %s%s" % (_shown(name), self._problem(root))
        if family is None:
            raise UnipathError(part, missing if asked is None else "id.part has nothing to choose here: the file is not one of several parts")
        base, own, count = family

        def open_part(no: int):
            if no == own:
                return root, before
            file = parts.name(base, no, count)
            there = _beside(place, file)
            try:
                at = self._follow(there)
                if not isinstance(at, At):
                    raise UnipathError(part, "it is a reference")
                node = self._open(at, entry, part)
                if not self._is_part(node, parts, no, count, part):
                    raise UnipathError(part, "%s does not say that it is this part%s" % (_shown(file), self._problem(node)))
            except UnipathError as e:
                raise UnipathError(part, "part %d of %d cannot be read: %s" % (no, count, e.message)) from None
            return node, there

        if asked is not None:
            no = _decimal(asked)
            if no is None or not 1 <= no <= count:
                raise UnipathError(part, "id.part is a number from 1 to %d here" % count)
            node, there = open_part(no)
            found = self._find(node, name, ids, part, there)
            if found is None:
                raise UnipathError(part, "nothing is named %s in part %d%s" % (_shown(name), no, self._problem(node)))
            return found
        first, more = None, 0
        for no in range(1, count + 1):
            if no == own:
                continue
            try:
                node, there = open_part(no)
            except UnipathError as e:
                first, more = (e.message, 0) if first is None else (first, more + 1)
                continue
            found = self._find(node, name, ids, part, there)
            if found is not None:
                return found
        if first is None:
            raise UnipathError(part, "%s in any of the %d parts" % (missing, count))
        raise UnipathError(part, "%s; %s%s" % (missing, first, " (and %d more)" % more if more else ""))

    def _in_tree(self, entry, root: NodeRef, name: bytes, ids, part: str, before: list):
        """The object called ``name`` in a tree of files (spec/unipath.md, "Names in a tree of files")."""
        node, rest, there = root, name, _place(before)
        if not name:
            for k, v in ids:
                if k != "tree":
                    raise UnipathError(part, "id.%s has nothing to choose here" % k)
                for step in v.split("/"):  # positions: the object that a tree leads to
                    self._settle(node)
                    i = _decimal(step)
                    n = self.store.child_at(node, i) if i is not None else None
                    below = self._below(entry, self.store.node(n).value, there, part) if n is not None and self.store.kind_of(n) == entry.tree else None
                    if below is None:
                        raise UnipathError(part, "there is no tree at id.tree%s" % self._problem(node))
                    node, there = below
            return At(node, None, "")
        for _ in range(MAX_DEPTH):
            self._settle(node)
            count, problem = self.store.child_count(node), self._problem(node)
            if ids and node == root:  # which of several trees
                fit = [c for c in self.store.children(node) if self.store.kind_of(c) == entry.tree and self._fits(c, ids, there, ())]
                if not fit:
                    raise UnipathError(part, "nothing in it fits the id. keys" + problem)
                n = fit[-1]
            else:
                low, high = 0, count  # the last one whose name is not after this one
                while low < high:
                    mid = (low + high) // 2
                    if (_spelled(_field(self.store.node(self.store.child_at(node, mid)).value, "name")) or b"") <= rest:
                        low = mid + 1
                    else:
                        high = mid
                n = self.store.child_at(node, low - 1) if low else None
            value = self.store.node(n).value if n is not None else None
            own = _spelled(_field(value, "name")) or b""
            if n is None or problem or self.store.kind_of(n) != entry.tree:
                if n is not None and own == rest:
                    return self._reached(n, name, entry.companions, part, there)
                break
            prefix = _whole(value, "prefix")
            if prefix is None or not rest.startswith(own[:prefix]) or prefix > len(own):
                break
            rest = rest[prefix:]
            below = self._below(entry, value, there, part)
            if below is None:
                break
            node, there = below
        else:
            raise UnipathError(part, "the tree is deeper than %d files" % MAX_DEPTH)
        raise UnipathError(part, "nothing is named %s%s" % (_shown(name), problem))

    def _below(self, entry, value, there: list, part: str):
        """The object that a tree leads to, and the place its files are named from; None if the tree is empty."""
        base, offset, length = (_whole(value, k) for k in ("base", "offset", "length"))
        file = _spelled(_field(value, "file"))
        if file is None:
            return None
        at = self._follow(_beside(there, _inside(file, part)))
        whole = self._data(at, part)[1]
        if offset is None or length is None or offset + length > whole.length:
            raise UnipathError(part, "a part of the tree reaches past the end of %s: there are %d bytes" % (_shown(file), whole.length))
        node = self._open(At(None, Span(whole.source, whole.offset + offset, length), at.name), entry, part)
        return node, _beside(there, file[: base or 0] + _own_name(there))

    def _is_part(self, root: NodeRef, parts, no: int, count: int, part: str) -> bool:
        """Does what is in a file say that it is part ``no`` of ``count``?"""
        for name, want in ((parts.number, parts.first + no - 1), (parts.count, count)):
            at = self._find(root, name.encode("utf-8"), [], part, [])
            if not isinstance(at, At) or at.node is None or _whole(self.store.node(at.node).value, "value") != want:
                return False
        return True

    def _find(self, root: NodeRef, name: bytes, ids, part: str, before: list):
        """The object called ``name`` in one file; None if there is no such object."""
        companions = self._companions(root)
        ordinal = next((v for k, v in ids if k == "occurrence"), "last")
        ids = [(k, v) for k, v in ids if k != "occurrence"]
        if not name:  # a link in another file led to all of this one
            return At(root, None, "")
        top = root
        links = 0
        while True:
            self._settle(top)
            children = self.store.children(top)
            named = self._named(children, name)
            if not named:
                # A list beside the named things: an archive's entries in a format built on it, the tensors of
                # a model whose tree is that of its messages.
                for c in children:
                    if self.store.kind_of(c) == "array":
                        self._settle(c)
                        named += self._named(self.store.children(c), name)
            if named:
                found = [c for c in named if self._fits(c, ids, _place(before), companions)]
                if not found:
                    raise UnipathError(part, "none of the %d named %s fits the id. keys" % (len(named), _shown(name)))
                nth = len(found) if ordinal == "last" else _decimal(ordinal)
                if nth is None or not 1 <= nth <= len(found):
                    raise UnipathError(part, 'id.occurrence is "last" or a number from 1 to %d here' % len(found))
                node, rest, stay = found[nth - 1], b"", any(k == "link" for k, _ in ids)
            else:
                node, rest = self._linked_group(children, name)
                stay = False
            to = None if node is None or stay else self._link(node, rest)
            if to is not None:
                file, name = to
                links += 1
                if links > MAX_LINKS:
                    raise UnipathError(part, "it leads through more than %d links" % MAX_LINKS)
                if file is not None:
                    return _beside(_place(before), _inside(file.encode("utf-8"), part)) + [Reference(name, part)]
                if not name:
                    return At(root, None, "")
                top, ids, ordinal = root, [], "last"
                continue
            if named:
                return self._reached(node, name, companions, part, before)
            if self.driver._role(top) in ("object", "array"):
                node = self._pointer(top, name)
                if node is not None:
                    if ids or ordinal != "last":
                        raise UnipathError(part, "id.%s has nothing to choose here" % (ids[0][0] if ids else "occurrence"))
                    return At(node, None, _last_name(name))
                break
            # A format whose objects have no names goes on in the one part that holds something: a document's
            # root, an archive's list of entries, the value of a pickle beside its opcodes.
            if any(_field(self.store.node(c).value, "name") is not None for c in children):
                break
            inner = [c for c in children if self.store.thunk(c) is not None or self.store.child_count(c)]
            if any(self.store.kind_of(c) == "object" for c in inner):
                inner = [c for c in inner if self.store.kind_of(c) != "array"]
            if len(inner) != 1 or self.store.kind_of(inner[0]) == "data":
                # Several top values (a BSON file of two documents, a Java object stream): the first step is the
                # position of one among the root's children, as in an array.
                head, _, rest = name.partition(b"/")
                k = _decimal(head.decode("ascii", "replace"))
                if top != root or k is None or k >= len(children):
                    break
                if ids or ordinal != "last":
                    raise UnipathError(part, "id.%s has nothing to choose here" % (ids[0][0] if ids else "occurrence"))
                node = children[k]
                if rest:  # a leaf goes on in what was parsed from it, as everywhere in a pointer
                    node = self._pointer(node, rest)
                if node is None:
                    break
                return At(node, None, _last_name(name))
            top = inner[0]
        if links:
            raise UnipathError(part, "nothing is named %s%s" % (_shown(name), self._problem(root)))
        return None

    def _link(self, n: NodeRef, rest: bytes):
        """Where a link leads, as a file (``None`` is this one) and a name; ``None`` if the node is not a link."""
        value = self.store.node(n).value
        kind, target, name = _field(value, "link"), _spelled(_field(value, "target")), _spelled(_field(value, "name"))
        if kind not in ("hard", "soft", "external") or target is None or name is None:
            return None
        file = _field(value, "file") if kind == "external" else None
        if kind == "external" and not isinstance(file, str):
            return None
        if kind == "soft" and not target.startswith(b"/"):
            target = name[: name.rfind(b"/") + 1] + target
        return file, b"/".join(s for s in (target + rest).split(b"/") if s not in (b"", b"."))

    def _linked_group(self, children, name: bytes):
        """The link that the longest beginning of a name is, and the rest of the name."""
        lists = [c for c in children if self.store.kind_of(c) == "array"]
        cut = name.rfind(b"/")
        while cut > 0:
            for c in lists:
                for n in reversed(self._named(self.store.children(c), name[:cut])):
                    if _field(self.store.node(n).value, "link") is not None:
                        return n, name[cut:]
            cut = name.rfind(b"/", 0, cut)
        return None, b""

    def _named(self, nodes, name: bytes) -> list:
        return [c for c in nodes if _spelled(_field(self.store.node(c).value, "name")) == name]

    def _reached(self, n: NodeRef, name: bytes, companions, part: str, before: list):
        value = self.store.node(n).value
        for c in companions:
            file = _field(value, c.field)
            if isinstance(file, str):
                if _whole(value, "offset") is not None:  # only its bytes are there, read when they are asked for
                    return At(n, None, _last_name(name), tuple(_place(before)))
                return _beside(_place(before), _companion(c, file, _place(before), part)) + [Reference(name, part)]
        # The place of its file, for children that say in which file beside it their bytes are.
        return At(n, None, _last_name(name), tuple(_place(before)))

    def _pointer(self, top: NodeRef, name: bytes) -> Optional[NodeRef]:
        """Walk keys and positions, separated by ``/`` as in a JSON pointer (``~1`` is a ``/`` in a key and
        ``~0`` a ``~``)."""
        cur = top
        for step in name.split(b"/"):
            step = step.replace(b"~1", b"/").replace(b"~0", b"~")
            cur = self.driver._value_node(cur)
            if cur is None:
                return None
            self._settle(cur)
            while self.driver._role(cur) == "leaf":  # what was parsed from a value goes on inside it
                kids = self.store.children(cur)
                if len(kids) != 1:
                    return None
                cur = kids[0]
                self._settle(cur)
            number = _decimal(step.decode("ascii", "replace"))
            if self.driver._role(cur) == "array":
                cur = self.store.child_at(cur, number) if number is not None else None
            else:
                view = self.driver._view(cur)
                try:
                    hit = view.get(cbor.encode(step.decode("utf-8")))
                except UnicodeDecodeError:
                    hit = None
                if hit is None and number is not None:
                    hit = view.get(cbor.encode(number))
                cur = hit[1] if hit is not None else None
            if cur is None:
                return None
        return cur

    def _indexes(self, p: Part, at: At) -> At:
        """``ns+pparse:/I0/I1``: positions in the tree of a parser."""
        plugin, version, fixed = p.id("parser"), p.id("pversion"), p.id("fixed")
        if not plugin or not version or any(k not in ("parser", "pversion", "fixed") for k, _ in p.ids()):
            raise UnipathError(p.text, "ns+pparse takes id.parser, id.pversion and perhaps id.fixed")
        if self.driver.plugins.version(plugin) != version:
            raise UnipathError(p.text, "there is no plugin %s of version %s" % (plugin, version))
        for e in self.driver._table().entries:
            raw = self.driver._profile_fixed(plugin, e.name) if e.plugin == plugin else None
            if raw is not None and (hashlib.sha256(raw).hexdigest() == fixed if fixed else raw in (cbor.encode(None), self.driver._given(plugin))):
                node = self._open(at, e, p.text)
                break
        else:
            raise UnipathError(p.text, "no profile of %s has this fixed state" % plugin)
        for step in p.name.split(b"/") if p.name else []:
            index = _decimal(step.decode("ascii", "replace"))
            if index is None:
                raise UnipathError(p.text, "the path of ns+pparse is child positions")
            self._settle(node)
            child = self.store.child_at(node, index)
            if child is None:
                raise UnipathError(p.text, "there is no child %d%s" % (index, self._problem(node)))
            node = child
        return At(node, None, at.name)

    # ---------- is.* ----------

    def _check(self, p: Part, at: At) -> None:
        for key, want in p.filters:
            if key == "is.size":
                have = self._data(at, p.text)[1].length
                if _decimal(want) != have:
                    raise UnipathError(p.text, "is.size is %s, but it has %d bytes" % (want, have))
            elif key == "is.hash":
                for one in want.split(","):
                    self._check_hash(p, at, one)
            elif key == "is.variant" and self._check_variant(p, at, want):
                pass
            elif key.startswith("is.") and key not in self.unchecked:
                self.unchecked.append(key)

    def _check_variant(self, p: Part, at: At, want: str) -> bool:
        """The word that a hunt gives for the version or kind of a format; False if nothing there says it."""
        if at.node is None:
            return False
        self._settle(at.node)
        value = self.store.node(at.node).value

        def text(key):
            v = _field(value, key)
            return v if isinstance(v, str) else str(v) if isinstance(v, int) and not isinstance(v, bool) else None

        key, _, rest = want.partition("-")
        have, right = text("variant"), want
        if have is None:
            have, right = text(key), rest
            if have is None:
                return False
        if have != right:
            raise UnipathError(p.text, "is.variant is %s, but it is %s" % (want, have if right is want else key + "-" + have))
        return True

    def _check_hash(self, p: Part, at: At, one: str) -> None:
        fields = one.split(":")
        algo, length, offset, want = fields if len(fields) == 4 else (fields[0], "", "", fields[1]) if len(fields) == 2 else ("", "", "", "")
        if not algo or (length and _decimal(length) is None) or (offset and _decimal(offset) is None):
            raise UnipathError(p.text, "is.hash is algorithm:length:offset:value")
        if algo not in ("sha256", "crc32"):
            if "is.hash=" + algo not in self.unchecked:
                self.unchecked.append("is.hash=" + algo)
            return
        span = self._data(at, p.text)[1]
        start = _decimal(offset) if offset else 0
        size = _decimal(length) if length else max(span.length - start, 0)
        if start + size > span.length:
            raise UnipathError(p.text, "is.hash covers more than the %d bytes there are" % span.length)
        sha, crc, got = hashlib.sha256(), 0, 0
        for b in self.pieces(Span(span.source, span.offset + start, size)):
            got += len(b)
            if algo == "sha256":
                sha.update(b)
            else:
                crc = zlib.crc32(b, crc)
        have = sha.hexdigest() if algo == "sha256" else "%08x" % crc
        if got != size or have != want:
            raise UnipathError(p.text, "is.hash does not match: the %s is %s" % (algo, have))


def _last_name(name: bytes) -> str:
    return name.rsplit(b"/", 1)[-1].decode("utf-8", "replace")


def _whole(value, key: str) -> Optional[int]:
    """A field that is a whole number."""
    n = _field(value, key)
    return n if isinstance(n, int) and not isinstance(n, bool) and 0 <= n <= _U64 else None


def _own_name(place: list) -> bytes:
    """The name of the file or entry at a place, without its folders."""
    return place[-1].name.rsplit(b"/", 1)[-1] if place else b""


def _companion(c, field: str, base: list, part: str) -> bytes:
    """The name of the companion that a field gives, relative to the file at ``base``."""
    own = _own_name(base)
    file = c.file(own, field)
    if file is None:
        raise UnipathError(part, "it refers to a file named after this one, and %s is not a name for that" % _shown(own))
    return _inside(file, part)


def _inside(raw: bytes, part: str) -> bytes:
    """A file names its companions: it must not lead out of its own directory."""
    if not raw or raw.startswith(b"/") or b".." in raw.replace(b"\\", b"/").split(b"/") or b"\0" in raw:
        raise UnipathError(part, "it refers to %s, which is not a file beside this one" % _shown(raw))
    return raw


def _place(before: list) -> list:
    """The parts up to the last one that names something among others: a file, or an entry of an archive."""
    for i in range(len(before) - 1, -1, -1):
        p = before[i]
        if isinstance(p, Part) and (p.type == "file" or (p.type == "ns" and p.driver != "pparse" and p.name)):
            return before[: i + 1]
    return []


def _beside(place: list, file: bytes) -> list:
    """The place of a file named relative to the one at ``place``."""
    if not place:
        return []
    last = place[-1]
    if last.driver == SOURCE:
        # What opens it sees that this is no slice, and says that memory has no files.
        return place[:-1] + [replace(last, name=last.name + b"#" + file)]
    head, slash, _ = last.name.rpartition(b"/")
    name = head + slash + file
    # An error about a file has to say which one.
    return place[:-1] + [replace(last, name=name, filters=(), text=name.decode("utf-8", "replace") if last.type == "file" else last.text)]
