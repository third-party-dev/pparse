"""The truncation suite on the Python host (see rust/pparse-host/tests/truncation.rs for the rules):
every parser on every prefix of every fixture (a sample plus every structure boundary for big ones),
prefix stable, exactly positioned, monotone, and free of crashes. Native plugins from the release build.

Adding a fixture is one line in ``CASES``: (parser, fixture, every-prefix limit, boundary step).
"""

import os
import unittest

import shutil
import tempfile

from tests import BUNDLES, fixture_path
from tests.cases import CASES, MAY_BE_EMPTY, MESSAGES, PADDED, PLUGINS, RANDOM_ACCESS, TABLES, ends_in_json
from tests.test_loaders import TARGET
from thirdparty.pparse import cbor
from thirdparty.pparse.discovery import Discovery
from thirdparty.pparse.driver import DONE, Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store




_REG = {}


def registry():
    """The plugins of the release build, in one directory (copied: discovery wants ``<id>.so``)."""
    if "r" not in _REG:
        _REG["tmp"] = tempfile.TemporaryDirectory(prefix="trunc-plugins-")  # deleted when the process ends
        d = _REG["tmp"].name
        for p in PLUGINS:
            shutil.copy(os.path.join(TARGET, "release", "libpparse_plugin_%s.so" % p), os.path.join(d, p + ".so"))
        for name in os.listdir(BUNDLES):
            shutil.copy(os.path.join(BUNDLES, name), os.path.join(d, name))
        _REG["d"] = d
        _REG["r"] = Discovery().add_directory(d).scan()
    return _REG["r"]


class N:
    __slots__ = ("kind", "span", "value", "items", "cut", "loaded", "children")


def count(n):
    return 1 + sum(map(count, n.children))


def tree(store, n):
    v = store.node(n)
    t = N()
    t.kind, t.span, t.value = v.kind, v.span, repr(v.value)
    # The items of a vector: the numbers of a repeated field.
    t.items = [repr(x) for x in v.value] if v.kind == "vector" and isinstance(v.value, list) else None
    t.cut = v.failed or v.truncated or bool(store.errors(n))
    t.loaded = v.loaded
    t.children = [tree(store, c) for c in store.children(n)]
    return t


def parse(parser, data):
    reg = registry()
    plugins, failed = reg.plugin_set()
    assert not failed, failed
    scanner = reg.scanner()
    store = Store()
    sources = SourceSet()
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "t")
        with open(path, "wb") as f:
            f.write(data)
        src = sources.add_file(store, path)
        driver = Driver(store, plugins, sources, ScanPolicy(), Config())
        m = scanner.match_for(parser)
        profile = reg.profile(m.name)
        data_file = profile.data_file if profile else None

        def bundle_file(_name):
            with open(data_file, "rb") as bf:
                return bf.read()

        root, state = scanner.open(driver, m, cbor.Span(src, 0, len(data)), bundle_file)
        return tree(store, root), state


def is_prefix(p, f, path, nested=False):
    """``nested``: the root of a document in another one. It owns what fills it up behind its value, such as the zeros of a TAR's last record."""
    # What an HDF5 object is, is not known before its header is there.
    if p.loaded and f.loaded and p.kind != f.kind and not (p.cut and p.kind == "unread"):
        return "%s: kind %s vs %s" % (path, p.kind, f.kind)
    if not p.loaded and f.loaded:
        if p.span != f.span and not p.cut:
            return "%s: unloaded node span" % path
        return None
    if not p.cut:
        grows = (path == "root" or nested) and p.span and f.span and p.span.offset == f.span.offset and p.span.length <= f.span.length
        # Sources have numbers in the order in which they were made, and a cut file can lack one of the first.
        shifts = p.span and f.span and p.span.source > 1 < f.span.source and (p.span.offset, p.span.length) == (f.span.offset, f.span.length)
        if p.span != f.span and not grows and not shifts:
            return "%s: span %s vs %s" % (path, p.span, f.span)
        # A name in a cpio archive whose bytes come later, with another name of the file.
        waits = p.kind == f.kind == "entry" and "'hardlink'" in str(f.value) and "'hardlink'" not in str(p.value) and "'nlink'" in str(p.value)
        if p.value != f.value and not waits and not (path == "root" and len(p.children) < len(f.children)):
            return "%s: value differs" % path
    if len(p.children) > len(f.children):
        return "%s: %d children vs %d" % (path, len(p.children), len(f.children))
    for i, (a, b) in enumerate(zip(p.children, f.children)):
        e = is_prefix(a, b, "%s/%d" % (path, i), a.kind == "node")
        if e:
            return e
    return None


def fewer_numbers(p, f):
    """A vector of ``p`` whose numbers are the first of those of the same vector in ``f`` is taken as that one."""
    if p.items is not None and f.items is not None and p.kind == f.kind and f.items[: len(p.items)] == p.items:
        p.value, p.items = f.value, f.items
    for a, b in zip(p.children, f.children):
        fewer_numbers(a, b)


def max_end(n, source):
    ends = [n.span.offset + n.span.length] if n.span is not None and n.span.source == source else [0]
    return max(ends + [max_end(c, source) for c in n.children])


def any_cut(n):
    """A random access format cannot know it is whole from its root: it is whole when no node is cut."""
    return n.cut or any(any_cut(c) for c in n.children)


def spans_inside(n, source, limit, path):
    if n.kind not in ("tensor", "chunk") and n.span is not None and n.span.source == source and n.span.offset + n.span.length > limit:
        return "%s: span reaches past %d" % (path, limit)
    for i, c in enumerate(n.children):
        e = spans_inside(c, source, limit, "%s/%d" % (path, i))
        if e:
            return e
    return None


PAGE = 4096


def cuts(n, every, step):
    """The prefixes a case runs (the same in truncation.rs): every one up to ``every`` bytes. Beyond that about 400
    spread over the file, each page boundary (4096 bytes, where hosts read in blocks) and a byte either side of it, and
    the boundaries of the case's own structures (multiples of ``step``) with a byte either side."""
    v = set(range(n + 1)) if n <= every else set(range(0, n + 1, max(n // 400, 1)))
    if n > every:
        for k in range(PAGE, n + 1, PAGE):
            v |= {k - 1, k, min(k + 1, n)}
    if step:
        for k in range(0, n + 1, step):
            v |= {max(k - 1, 0), k, min(k + 1, n)}
    v.add(n)
    return sorted(v)


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_tar.so")), "needs the release builds of the plugins")
class Truncation(unittest.TestCase):
    def check(self, parser, fixture, every, step):
        with open(fixture_path(fixture), "rb") as f:
            data = f.read()
        whole, _ = parse(parser, data)
        used = whole.span.length if whole.span else len(data)
        if parser == "tar" and whole.children and whole.children[-1].span:
            # The end-of-archive blocks are optional: the archive is whole after its last entry's padding.
            sp = whole.children[-1].span
            used = -(-(sp.offset + sp.length) // 512) * 512
        if parser == "cpio" and b"\x1f\x8b" not in data:
            # So are the zeros behind the last header.
            used = data.rindex(b"TRAILER!!!\0") + 11
        if parser in (*TABLES, *PADDED):
            # Alignment padding may follow the last thing the tree names.
            used = max(max_end(c, 1) for c in whole.children)
        if ends_in_json(parser, data):
            used = len(data[:used].rstrip())
        last = None
        for cut in cuts(len(data), every, step):
            ctx = "%s %s prefix %d/%d" % (parser, fixture, cut, len(data))
            p, state = parse(parser, data[:cut])
            if parser == "stream" and state == DONE and not p.cut:
                self.assertIn(cut, (10, len(data)), ctx)  # a file may end between two chunks
                continue
            e = spans_inside(p, 1, cut, "root")
            self.assertIsNone(e, "%s: %s" % (ctx, e))
            if parser in MESSAGES:  # a message may end after any of its fields: its span is what there is
                for a, b in zip(p.children, whole.children):
                    a.span = b.span if a.span.offset == 0 and a.span.length == cut else a.span
                # And after any of the numbers of a repeated field stored one by one: their vector may have fewer (yannt-zhem).
                fewer_numbers(p, whole)
            for a, b in zip(p.children, whole.children):
                if a.kind == b.kind == "trailing" and not a.cut:  # it goes to the end of the file, wherever that is
                    a.span, a.cut = b.span, not a.children
            e = is_prefix(p, whole, "root")
            self.assertIsNone(e, "%s: not a prefix of the whole tree: %s" % (ctx, e))
            if cut < used:
                clean = (not p.cut) and p.span is not None and p.span.length <= cut and len(p.children) < len(whole.children)
                random_access_cut = parser in (*TABLES, *RANDOM_ACCESS, *MESSAGES, "cpio") and any_cut(p)  # cpio: in what is behind the archives
                if parser in MESSAGES and p.children or parser == "cpio" and p.children and p.children[-1].kind == "trailing":
                    # A message can end after any of its fields, and what is behind an archive has an end of its own.
                    clean = count(p) < count(whole)
                self.assertTrue(p.cut or state != DONE or clean or random_access_cut, "%s: the root looks complete" % ctx)
            else:
                self.assertEqual(p.value, whole.value, ctx)
                self.assertEqual(len(p.children), len(whole.children), ctx)
            if last is not None:
                e = is_prefix(last[1], p, "root")
                self.assertIsNone(e, "%s: the tree of prefix %d is not a prefix of this one: %s" % (ctx, last[0], e))
            last = (cut, p)

    def test_empty_prefix_is_never_a_complete_file(self):
        for parser, fixture, _, _ in CASES:
            if parser in MAY_BE_EMPTY:
                continue
            p, state = parse(parser, b"")
            self.assertTrue(p.cut or state != DONE, "%s: an empty file cannot be a complete %s" % (parser, fixture))


def _add(case):
    def test(self):
        self.check(*case)

    setattr(Truncation, "test_%s_%s" % (case[0], case[1].replace(".", "_").replace("-", "_")), test)


for _c in CASES:
    _add(_c)

if __name__ == "__main__":
    unittest.main()
