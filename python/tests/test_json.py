"""The json plugin's tree through the Python host and ``deref``: scalars, containers, incomplete
containers, unloaded parts in shallow mode, missing keys and walking up. The plugin is the native
build (and the WASM build where wasmtime-py is installed)."""

import os
import tempfile
import unittest

from tests import TARGET
from tests.test_loaders import HAVE_WASMTIME
from thirdparty.pparse import cbor
from thirdparty.pparse.driver import BREADTH, DEPTH, DONE, FAILED, WAITING, Config, Driver, Sources
from thirdparty.pparse.handle import Missing, Unloaded
from thirdparty.pparse.loaders import PluginSet
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import ParserIdentity, Store, final, pending

SO = os.path.join(TARGET, "release", "libpparse_plugin_json.so")
WASM = os.path.join(TARGET, "wasm32v1-none", "release", "pparse_plugin_json.wasm")

DOC = (
    b'{"a": 1, "list": [10, 20, {"deep": "x"}], "o": {"p": {"q": [true, null]}}, '
    b'"s": "h\\u00e9llo", "dup": 1, "dup": 2, "big": 123456789012345678901234567890}'
)


def make(data, mode="object", shallow=False, order=BREADTH, plugin="native", kind="object", growing=False, span_len=None):
    """A driver over `data` with a json root of the given mode; returns (driver, root)."""
    plugins = PluginSet()
    if plugin == "native":
        plugins.add_native(SO)
    else:
        plugins.add_wasm(WASM)
    store, sources = Store(), SourceSet()
    f = tempfile.NamedTemporaryFile(delete=False)
    f.write(data)
    f.close()
    sid = sources.add_file(store, f.name, growing)
    os.unlink(f.name)
    driver = Driver(store, plugins, sources, ScanPolicy(), Config(order=order))
    ident = ParserIdentity("json", plugins.version("json"), store.fixed_put(None))
    root = store.thunk_add(None, ident, ["init", mode, shallow], cbor.Span(sid, 0, span_len or len(data)), True, kind)
    return driver, root


class JsonDeref(unittest.TestCase):
    def check(self, plugin):
        d, root = make(DOC, plugin=plugin)
        h = d.handle(root)
        self.assertEqual(h.value("a"), 1)
        self.assertEqual(h.value("s"), "héllo")
        self.assertEqual(h.value("list", 0), 10)
        self.assertEqual(h.value("list", 2, "deep"), "x")
        self.assertEqual(h.value("o", "p", "q", 0), True)
        self.assertEqual(h.value("o", "p", "q", 1), None)
        self.assertEqual(h.value("big"), 123456789012345678901234567890)
        # The last of two equal keys wins; the earlier one stays in the tree.
        self.assertEqual(h.value("dup"), 2)
        self.assertEqual(h.keys(), ["a", "list", "o", "s", "dup", "big"])
        self.assertEqual(h.len("list"), 3)
        self.assertTrue(h.complete("list"))
        self.assertEqual(h.keys("o"), ["p"])
        # Walk up: None goes to the parent container.
        self.assertEqual(h.value("list", 2, None, 1), 20)
        self.assertEqual(h.value("o", "p", None, None, "a"), 1)
        with self.assertRaises(Missing):
            h.value("nope")
        with self.assertRaises(Missing):
            h.value("list", 3)

    def test_native(self):
        self.check("native")

    @unittest.skipUnless(HAVE_WASMTIME and os.path.exists(WASM), "needs wasmtime-py and the WASM build")
    def test_wasm(self):
        self.check("wasm")

    def test_shallow_leaves_nested_containers_unloaded(self):
        d, root = make(DOC, shallow=True)
        self.assertEqual(d.load(root), DONE)
        peek = d.handle(root, load=False)
        self.assertEqual(peek.value("a"), 1)
        # Scalars of the top level are there; nested containers are unloaded until asked for.
        self.assertIsInstance(peek.value("list"), Unloaded)
        self.assertEqual(peek.value("list").kind, "array")
        self.assertIsInstance(peek.value("o"), Unloaded)
        # A loading handle opens them on access, and the answers do not depend on what was loaded
        # before (stable answers).
        h = d.handle(root)
        self.assertEqual(h.value("list", 1), 20)
        self.assertEqual(h.value("o", "p", "q", 0), True)
        self.assertEqual(h.len("list"), 3)

    def test_shallow_and_deep_trees_read_the_same(self):
        for order in (BREADTH, DEPTH):
            d1, r1 = make(DOC, order=order)
            d2, r2 = make(DOC, shallow=True, order=order)
            a, b = d1.handle(r1), d2.handle(r2)
            for path in (["a"], ["list", 0], ["list", 2, "deep"], ["o", "p", "q", 1], ["s"], ["dup"], ["big"]):
                self.assertEqual(a.value(*path), b.value(*path), (order, path))
            self.assertEqual(a.keys(), b.keys())

    def test_incomplete_container(self):
        # A source that has not ended, cut inside a member: the object waits for more bytes, what is
        # committed is readable, and `complete` is false.
        cut = DOC[: DOC.index(b'"dup"') + 6]
        d, root = make(cut, growing=True, span_len=len(DOC))
        self.assertEqual(d.load(root), WAITING)
        h = d.handle(root, load=False)
        self.assertEqual(h.value("a"), 1)
        self.assertFalse(h.complete())
        with self.assertRaises(Missing):
            h.value("big")

    def tree(self, d, n):
        v = d.store.node(n)
        return (v.kind, v.span, v.value, v.loaded, v.failed, v.truncated, [self.tree(d, c) for c in d.store.children(n)])

    def grow(self, data, step):
        """Parse `data` from a source that shows `step` more bytes at a time."""

        class Growing(Sources):
            def read_up_to(self, r):
                return data[: self.have][r.offset : r.offset + r.length]

            def read(self, r):
                got = self.read_up_to(r)
                return got if len(got) == r.length else None

        plugins, sources, store = PluginSet(), Growing(), Store()
        plugins.add_native(SO)
        sources.have = 0
        sid = store.source_add("file:///grows", "file", pending(0))
        d = Driver(store, plugins, sources, ScanPolicy(), Config())
        root = d.add_root("json", None, None, cbor.Span(sid, 0, len(data)))
        d.load(root)
        while sources.have < len(data):
            self.assertEqual(d.run_state(root), WAITING)
            sources.have = min(sources.have + step, len(data))
            store.source_set_end(sid, final(len(data)) if sources.have == len(data) else pending(sources.have))
            d.source_changed(sid)
            d.resume()
        self.assertEqual(d.run_state(root), DONE)
        return d, root

    def test_a_growing_source_gives_the_same_tree(self):
        # The node waits at every byte, so its live state is saved and read back in the middle of
        # every token, key, container and duplicate.
        doc = b'{"o": {"k": [1, {"d": 1, "d": [2]}, "x\\u00e9\\ud83d\\ude00"], "k": {}, "k": -1.5e3}, "o": [true, null, []]} \n'
        whole, wroot = self.grow(doc, len(doc))
        want = self.tree(whole, wroot)
        overlays = [(o.target.id, o.by.id) for o in whole.store.overlay_rows()]
        self.assertEqual(len(overlays), 4)
        for step in (1, 2, 7):
            d, root = self.grow(doc, step)
            self.assertEqual(self.tree(d, root), want, step)
            self.assertEqual([(o.target.id, o.by.id) for o in d.store.overlay_rows()], overlays, step)

    def test_duplicates_and_containers_across_windows(self):
        # Every key twice, far apart: more than one 64 KiB window lies between the two.
        n = 6000
        items = ['"k%d": {"v": [%d]}' % (i % n, i) for i in range(2 * n)]
        d, root = make(("{" + ", ".join(items) + "}").encode())
        self.assertEqual(d.load(root), DONE)
        self.assertEqual(len(d.store.children(root)), 2 * n)
        self.assertEqual(len(d.store.overlay_rows()), n)
        h = d.handle(root)
        self.assertEqual(h.len(), n)
        self.assertEqual([h.value("k%d" % i, "v", 0) for i in (0, 1, n - 1)], [n, n + 1, 2 * n - 1])
        self.assertTrue(all(d.store.node(c).loaded for c in d.store.children(root)))

    def test_nesting_limit(self):
        for depth, state in ((10_000, DONE), (10_001, FAILED)):
            d, root = make(b"[" * depth + b"]" * depth, mode="doc", kind="node")
            self.assertEqual(d.load(root), state)
        self.assertEqual(d.store.errors(root)[0][1].code, "limit")
        self.assertEqual(d.store.node_count(), 10_001, "what was read before the limit stays")

    def test_scalar_root(self):
        d, root = make(b'  "text"  ', mode="doc", kind="string")
        self.assertEqual(d.load(root), DONE)

    def test_order_does_not_change_answers(self):
        for order in (BREADTH, DEPTH):
            for shallow in (False, True):
                d, root = make(DOC, shallow=shallow, order=order)
                self.assertEqual(d.load_all(root), DONE)
                h = d.handle(root)
                self.assertEqual(h.value("a"), 1)
                self.assertEqual(h.value("list", 2, "deep"), "x")
                self.assertEqual(h.keys(), ["a", "list", "o", "s", "dup", "big"])


if __name__ == "__main__":
    unittest.main()
