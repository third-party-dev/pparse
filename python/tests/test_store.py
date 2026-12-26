"""The Python graph store: behavior (a port of the Rust store tests) and the byte-for-byte dump
equality with the Rust store on the shared cases (``fixtures/store/*.dump``)."""

import os
import unittest

from tests import FIXTURES
from thirdparty.pparse import cbor
from thirdparty.pparse import store as st
from thirdparty.pparse.cbor import EncodedText, Float, NodeRef, PairMap, Span
from thirdparty.pparse.store import (
    Checkpoint, Derivation, Hole, ParserIdentity, Store, StoreError, StoredError, Verification, final, null_digest, pending,
)

DUMPS = os.path.join(FIXTURES, "store")


def ex(offset, length):
    return Span(1, offset, length)


def tar():
    return ParserIdentity("tar", "1.0", null_digest())


def sample():
    s = Store()
    src = s.source_add("file:///data/a.tar", "file", final(5120))
    root = s.node_add(None, "tar", Span(src, 0, 5120), tar(), None)
    return s, root, src


def pm(*pairs):
    return PairMap(pairs)


# ---------- the shared scenarios (same operations as pparse-core/tests/shared.rs) ----------


def spec_example():
    s = Store()
    src = s.source_add("file:///data/appended.tar", "file", final(5120))
    root = s.node_add(None, "tar", Span(src, 0, 5120), tar(), None)
    s.set_value(root, [], pm(("members", 4)))

    def member(name, off, data, ln):
        n = s.node_add(root, "member", ex(off, ln), tar(), None)
        s.set_value(n, [], pm(("name", name), ("data", Span(1, data, 3))))
        return n

    a = member("a", 0, 512, 1024)
    b = member("b", 1024, 1536, 1024)
    a2 = member("a", 3072, 3584, 1024)
    s.overlay_add("supersedes", a, a2, None, src, None)
    d = s.node_add(root, "deletion", ex(4096, 512), tar(), None)
    s.set_value(d, [], pm(("name", "b")))
    s.overlay_add("masks", b, d, None, src, None)
    return s


def full_store():
    s, root, src = sample()
    d = s.fixed_put(pm(("endian", "le")))
    p = ParserIdentity("gguf", "3", d)
    th = s.thunk_add(root, p, 4, ex(100, 50), True)
    c = s.node_add(root, "c", ex(0, 4), p, Float.from_float(1.5, 64))
    s.set_state(c, [-1, b"\x01\x02"])
    s.set_failed(c, True)
    s.set_truncated(c, True)
    s.overlay_add("patches", c, th, "resolver", src, 3)
    s.error_add(c, "truncated", "ran out")
    s.request_add(th, ["scan", 8, b"PK", None])
    x = s.source_add("dat+gzip:/a", "derived", st.UNKNOWN)
    s.source_add_checkpoint(x, Checkpoint(0, 0, b""))
    s.node_add(root, "gone", None, p, None)
    g = s.thunk_add(root, p, None, ex(0, 1), False)
    s.node_add(g, "kid", None, p, None)
    s.unload(g)
    return s


def source_rows():
    s = Store()
    sid = s.source_add("dat+gzip:/x", "derived", pending(10))
    s.source_set_end(sid, final(20))
    s.source_set_derivation(sid, Derivation("gzip", pm(("level", 6)), [ex(0, 20), ex(30, 5)]))
    s.source_set_verification(sid, Verification(20, "crc32c", [(0, 4, b"\x01\x02\x03\x04"), (8, 4, b"\x05\x06\x07\x08")]))
    s.source_add_hole(sid, Hole(5, 3, StoredError("malformed", "m")))
    s.source_add_hole(sid, Hole(9, 1, StoredError("truncated", "")))
    s.source_add_checkpoint(sid, Checkpoint(1, 2, b"\x09"))
    s.source_add("https://example.org/a.bin", "http", st.UNKNOWN)
    s.source_add("splice:/a+b", "spliced", final(7))
    s.source_add("slice:/a[0:4]", "slice", final(4))
    return s


def overlays_errors_requests():
    s, root, src = sample()
    a = s.node_add(root, "a", None, tar(), None)
    b = s.node_add(root, "b", None, tar(), None)
    src2 = s.source_add("file:///other", "file", st.UNKNOWN)
    s.overlay_add("supersedes", a, b, None, src, None)
    s.overlay_add("masks", b, a, None, src, None)
    s.overlay_add("patches", a, b, "resolver", src2, 0)
    s.error_add(a, "truncated", "x")
    s.error_add(a, "limit", "y")
    s.error_add(b, "malformed", "z")

    def r(i):
        return ["skip", i]

    s.request_add(b, r(5))
    s.request_add(a, r(9))
    s.request_add(a, r(5))
    s.request_add(a, r(7))
    s.request_remove(a, 7)
    return s


def unload_reload():
    s, root, src = sample()
    th = s.thunk_add(root, tar(), pm(("depth", 2)), ex(512, 100), True)
    s.set_loaded(th, True)
    s.set_state(th, 99)
    c1 = s.node_add(th, "c", None, tar(), 1)
    c2 = s.node_add(th, "c", None, tar(), 2)
    s.node_add(c1, "g", None, tar(), None)
    s.overlay_add("supersedes", c1, c2, None, src, None)
    s.error_add(c2, "malformed", "bad")
    s.request_add(c2, ["bytes", 4, []])
    s.request_add(root, ["child", 1])
    s.unload(th)
    s.set_loaded(th, True)
    s.node_add(th, "c", None, tar(), 1)
    return s


def replace_node():
    s, root, src = sample()
    a = s.node_add(root, "a", None, tar(), 1)
    b = s.node_add(root, "b", None, tar(), 2)
    s.node_add(a, "c", None, tar(), 3)
    s.overlay_add("masks", b, a, None, src, 0)
    s.error_add(b, "limit", "kept")
    s.replace_node(a, "a2", ex(1, 2), tar(), 10)
    s.node_add(root, "d", None, tar(), None)
    return s


def refined_values():
    s, root, _ = sample()
    n = s.node_add(root, "m", None, tar(), pm(("a", 1)))
    s.set_value(n, ["b"], 2)
    s.set_value(n, ["a"], 9)
    s.set_value(n, ["l"], [])
    s.set_value(n, ["l", 0], "x")
    s.set_value(n, ["l", 0], "y")
    k = s.node_add(root, "k", None, tar(), None)
    s.set_value(k, ["count"], 3)
    e = s.node_add(root, "e", ex(0, 1), tar(), True)
    s.set_state(e, 7)
    s.set_kind(e, "member")
    s.set_truncated(e, True)
    s.set_span(e, None)
    v = [
        None, False, -70000, 1 << 64, Float(16, 0x3C00), Float(32, 0x3FC00000), Float.from_float(-0.5, 64), "héllo",
        EncodedText("latin-1", b"\xe9"), b"\x00\xff", Span(1, 2, 3), NodeRef(1, 0),
        pm((1, "one"), ("a", 1), ("a", 2)),
    ]
    s.node_add(root, "all", None, tar(), v)
    return s


def renumbered():
    """Numbers after rows are deleted, and after a dump is loaded: one more than the highest left."""
    s, root, src = sample()
    src2 = s.source_add("file:///other", "file", st.UNKNOWN)
    keep = s.node_add(root, "keep", None, tar(), None)
    for round in range(3):
        th = s.thunk_add(root, tar(), None, ex(512, 100), False)
        kids = [s.node_add(th, "c", None, tar(), i) for i in range(4)]
        for i, k in enumerate(kids):
            s.overlay_add("supersedes", keep, k, None, src, None)
            s.overlay_add("masks", k, keep, None, src2 if i % 2 else src, None)
            s.error_add(keep, "limit", "e")
            s.error_add(k, "limit", "e")
        s.overlay_add("masks", keep, root, None, src, None)
        if round != 1:
            s.unload(th)
        s = Store.import_dump(s.dump())
    s.overlay_add("masks", keep, root, None, src2, None)
    s.request_add(keep, ["skip", 3])
    return s


SCENARIOS = {
    "spec-example": spec_example,
    "full-store": full_store,
    "source-rows": source_rows,
    "overlays-errors-requests": overlays_errors_requests,
    "unload-reload": unload_reload,
    "replace-node": replace_node,
    "renumbered": renumbered,
    "refined-values": refined_values,
}


class SharedDumps(unittest.TestCase):
    def test_dumps_equal_the_rust_dumps_byte_for_byte(self):
        for name, build in SCENARIOS.items():
            with open(os.path.join(DUMPS, name + ".dump"), "rb") as f:
                want = f.read()
            self.assertEqual(build().dump(), want, name)

    def test_import_then_dump_is_the_identity_on_the_rust_dumps(self):
        for name in SCENARIOS:
            with open(os.path.join(DUMPS, name + ".dump"), "rb") as f:
                want = f.read()
            self.assertEqual(Store.import_dump(want).dump(), want, name)

    def test_imported_stores_behave_like_the_original(self):
        s = Store.import_dump(full_store().dump())
        c = s.node_ref(3)
        s.node_add(c, "later", None, ParserIdentity("gguf", "3", next(iter(s.fixed))), None)
        self.assertEqual(len(s.children(c)), 1)


class Behavior(unittest.TestCase):
    def test_add_children_and_walk(self):
        s, root, _ = sample()
        a = s.node_add(root, "member", ex(0, 10), tar(), "a")
        b = s.node_add(root, "member", ex(10, 10), tar(), "b")
        a1 = s.node_add(a, "leaf", None, tar(), 1)
        self.assertEqual(s.children(root), [a, b])
        self.assertEqual(s.node(b).ordinal, 1)
        self.assertEqual(s.parent(a1), a)
        seen = []
        s.walk(root, lambda n, d: seen.append((n.id, d)) or True)
        self.assertEqual(seen, [(1, 0), (2, 1), (4, 2), (3, 1)])
        self.assertEqual(s.lookup(root, [0, 0]), a1)
        self.assertIsNone(s.lookup(root, [5]))
        self.assertEqual(s.roots(), [root])
        seen = []
        s.walk(root, lambda n, d: seen.append(n.id) or n.id != a.id)
        self.assertEqual(seen, [1, 2, 3])

    def test_set_refines_values(self):
        s, root, _ = sample()
        n = s.node_add(root, "m", None, tar(), pm(("a", 1)))
        s.set_value(n, ["b"], 2)
        s.set_value(n, ["a"], 9)
        s.set_value(n, ["l"], [])
        s.set_value(n, ["l", 0], "x")
        s.set_value(n, ["l", 0], "y")
        self.assertEqual(s.node(n).value, pm(("a", 9), ("b", 2), ("l", ["y"])))
        for path in (["zz", "q"], ["l", 5]):
            with self.assertRaises(StoreError) as cm:
                s.set_value(n, path, None)
            self.assertEqual(cm.exception.code, st.BAD_PATH)
        s.set_value(n, [], True)
        self.assertIs(s.node(n).value, True)
        s.set_state(n, 7)
        s.set_kind(n, "member")
        s.set_truncated(n, True)
        v = s.node(n)
        self.assertEqual((v.state, v.kind, v.truncated, v.failed, v.loaded), (7, "member", True, False, True))

    def test_a_key_step_into_null_starts_a_map(self):
        self.assertEqual(st.edit_value(None, ["count"], 3), pm(("count", 3)))
        for cur, path in ((None, ["a", "b"]), (None, [0]), (1, ["a"]), (True, [0])):
            with self.assertRaises(StoreError):
                st.edit_value(cur, path, 3)
        # bool is not an integer step, and 1 is not True as a key
        s, root, _ = sample()
        n = s.node_add(root, "m", None, tar(), pm((1, "one")))
        s.set_value(n, [True], "yes")
        self.assertEqual(s.node(n).value, pm((1, "one"), (True, "yes")))

    def test_fixed_states_are_stored_once(self):
        s, _, _ = sample()
        v = pm(("order", "le"))
        d1, d2 = s.fixed_put(v), s.fixed_put(v)
        self.assertEqual(d1, d2)
        self.assertEqual(len(s.fixed_states()), 1)
        self.assertEqual(s.fixed_get(d1), v)
        self.assertEqual(s.fixed_put(None), null_digest())
        self.assertEqual(len(s.fixed_states()), 1)
        self.assertIsNone(s.fixed_get(null_digest()))
        with self.assertRaises(StoreError) as cm:
            s.node_add(None, "n", None, ParserIdentity("p", "1", b"\x07" * 32), None)
        self.assertEqual(cm.exception.code, st.NO_SUCH_FIXED)

    def test_thunk_unload_reload_and_generations(self):
        s, root, src = sample()
        init = pm(("depth", 2))
        th = s.thunk_add(root, tar(), init, ex(512, 100), True)
        v = s.node(th)
        self.assertEqual((v.loaded, v.required, v.state, v.kind), (False, True, init, "node"))
        self.assertEqual(s.thunk(th).init_state, init)
        s.set_loaded(th, True)
        s.set_state(th, 99)
        c1 = s.node_add(th, "c", None, tar(), 1)
        c2 = s.node_add(th, "c", None, tar(), 2)
        g1 = s.node_add(c1, "g", None, tar(), None)
        s.overlay_add("supersedes", c1, c2, None, src, None)
        s.error_add(c2, "malformed", "bad")
        s.request_add(c2, ["bytes", 4, []])
        s.request_add(th, ["skip", 1])
        s.request_add(root, ["child", 1])
        nodes = s.node_count()
        s.unload(th)
        for gone in (c1, c2, g1):
            with self.assertRaises(StoreError) as cm:
                s.node(gone)
            self.assertEqual(cm.exception.code, st.STALE)
        self.assertEqual(s.node_count(), nodes - 3)
        v = s.node(th)
        self.assertEqual((v.loaded, v.required, v.state, v.value), (False, True, init, None))
        self.assertEqual(s.children(th), [])
        self.assertEqual(s.overlay_rows(), [])
        self.assertEqual(s.requests(th), [])
        self.assertEqual(len(s.requests(root)), 1, "ancestor requests survive")
        s.set_loaded(th, True)
        c1b = s.node_add(th, "c", None, tar(), 1)
        self.assertNotEqual(c1b.id, c1.id)
        self.assertEqual(s.node(c1b).ordinal, 0)
        self.assertFalse(s.is_current(c1))
        with self.assertRaises(StoreError) as cm:
            s.node_ref(c1.id)
        self.assertEqual(cm.exception.code, st.STALE)
        with self.assertRaises(StoreError) as cm:
            s.unload(root)
        self.assertEqual(cm.exception.code, st.NO_THUNK)

    def test_replace_bumps_generation(self):
        s, root, src = sample()
        a = s.node_add(root, "a", None, tar(), 1)
        b = s.node_add(root, "b", None, tar(), 2)
        c = s.node_add(a, "c", None, tar(), 3)
        s.overlay_add("masks", b, a, None, src, 0)
        a2 = s.replace_node(a, "a2", None, tar(), 10)
        self.assertEqual((a2.id, a2.generation), (a.id, 1))
        for stale in (a, c):
            with self.assertRaises(StoreError) as cm:
                s.node(stale)
            self.assertEqual(cm.exception.code, st.STALE)
        self.assertEqual(s.node(a2).value, 10)
        self.assertEqual(s.node(a2).parent, root)
        self.assertEqual(s.overlay_rows(), [])
        self.assertEqual(s.children(root), [a2, b])
        with self.assertRaises(StoreError):
            s.set_value(a, [], None)
        with self.assertRaises(StoreError):
            s.node_add(a, "x", None, tar(), None)
        with self.assertRaises(StoreError) as cm:
            s.node_ref(999)
        self.assertEqual(cm.exception.code, st.NO_SUCH_NODE)

    def test_overlays_errors_and_requests_are_ordered(self):
        s, root, src = sample()
        a = s.node_add(root, "a", None, tar(), None)
        b = s.node_add(root, "b", None, tar(), None)
        src2 = s.source_add("file:///other", "file", st.UNKNOWN)
        self.assertEqual(s.overlay_add("supersedes", a, b, None, src, None), 0)
        self.assertEqual(s.overlay_add("masks", b, a, None, src, None), 1)
        self.assertEqual(s.overlay_add("patches", a, b, "resolver", src2, 0), 0)
        self.assertEqual([(o.source, o.emission_order) for o in s.overlay_rows()], [(src, 0), (src, 1), (src2, 0)])
        with self.assertRaises(StoreError) as cm:
            s.overlay_add("masks", a, b, None, 99, None)
        self.assertEqual(cm.exception.code, st.NO_SUCH_SOURCE)
        self.assertEqual(s.error_add(a, "truncated", "x"), 0)
        self.assertEqual(s.error_add(a, "limit", "y"), 1)
        self.assertEqual(len(s.errors(a)), 2)
        s.request_add(a, ["skip", 5])
        with self.assertRaises(StoreError) as cm:
            s.request_add(a, ["skip", 5])
        self.assertEqual(cm.exception.code, st.DUPLICATE)
        s.request_add(b, ["skip", 5])
        self.assertTrue(s.request_remove(a, 5))
        self.assertFalse(s.request_remove(a, 5))
        with self.assertRaises(StoreError) as cm:
            s.request_add(a, None)
        self.assertEqual(cm.exception.code, st.DUMP)

    def test_source_rows(self):
        s = source_rows()
        row = s.source(1)
        self.assertEqual(row.end, final(20))
        self.assertEqual((len(row.holes), len(row.checkpoints)), (2, 1))
        with self.assertRaises(StoreError) as cm:
            s.source_set_end(99, st.UNKNOWN)
        self.assertEqual(cm.exception.code, st.NO_SUCH_SOURCE)
        d = s.dump()
        self.assertEqual(Store.import_dump(d).dump(), d)

    def test_values_cannot_be_changed_through_what_was_put_in(self):
        s, root, _ = sample()
        v = ["a", ["b"]]
        n = s.node_add(root, "m", None, tar(), v)
        v[1].append("changed")
        self.assertEqual(s.node(n).value, ["a", ["b"]])

    def test_snapshot_is_independent(self):
        s, root, _ = sample()
        snap = s.snapshot()
        s.node_add(root, "m", None, tar(), None)
        self.assertEqual((snap.node_count(), s.node_count()), (1, 2))
        self.assertNotEqual(snap.dump(), s.dump())
        self.assertEqual(snap.dump(), snap.snapshot().dump())

    def test_unencodable_values_are_refused(self):
        s, root, _ = sample()
        with self.assertRaises(StoreError) as cm:
            s.node_add(root, "m", None, tar(), {"a": 1})  # a native dict is not a Value
        self.assertEqual(cm.exception.code, st.CBOR)


class Import(unittest.TestCase):
    def setUp(self):
        with open(os.path.join(DUMPS, "spec-example.dump"), "rb") as f:
            self.good = f.read()

    def records(self):
        out, pos = [], 0
        while pos < len(self.good):
            r = cbor.Reader(self.good[pos:])
            r.value()
            out.append(self.good[pos : pos + r.pos])
            pos += r.pos
        return out

    def rejects(self, data):
        with self.assertRaises(StoreError):
            Store.import_dump(data)

    def test_good_and_bad_dumps(self):
        Store.import_dump(self.good)
        self.rejects(b"")
        recs = self.records()
        self.rejects(b"".join(recs[:-1]))  # no end record
        swapped = list(recs)
        swapped[2], swapped[3] = swapped[3], swapped[2]
        self.rejects(b"".join(swapped))  # out of order
        dup = list(recs)
        dup.insert(3, recs[2])
        self.rejects(b"".join(dup))  # duplicate key
        self.rejects(self.good + b"\xff")  # trailing garbage
        self.rejects(b"".join(recs[1:]))  # no header

    def test_a_reference_with_another_generation_is_rejected(self):
        bad = self.good.replace(cbor.encode(NodeRef(2, 0)), cbor.encode(NodeRef(2, 5)))
        self.assertNotEqual(bad, self.good)
        self.rejects(bad)

    def test_a_parser_digest_without_a_fixed_row_is_rejected(self):
        bad = self.good.replace(null_digest(), b"\x01" * 32)
        self.assertNotEqual(bad, self.good)
        self.rejects(bad)

    def test_the_spec_example_imports_as_expected(self):
        s = Store.import_dump(self.good)
        self.assertEqual(s.node_count(), 5)
        self.assertEqual(len(s.overlay_rows()), 2)
        self.assertEqual(s.node(s.node_ref(2)).kind, "member")
        self.assertEqual(len(s.children(s.node_ref(1))), 4)


class Memory(unittest.TestCase):
    def test_unload_gives_memory_back(self):
        """Parse and unload the same node again and again: what the store holds does not grow with it (yannt-29nr)."""
        s = Store()
        src = s.source_add("file:///a", "file", final(100))
        p = ParserIdentity("tar", "1.0", null_digest())
        root = s.node_add(None, "tar", Span(src, 0, 100), p, None)
        th = s.thunk_add(root, p, None, Span(src, 0, 100), False)
        made = []
        for i in range(3):
            made.append([s.node_add(th, "c", None, p, "value %d %d" % (i, k)) for k in range(100)])
            s.unload(th)
            self.assertEqual((s.node_count(), sum(n is not None for n in s._nodes)), (2, 2))
        self.assertEqual(made[-1][-1].id, 302)  # ids are not used again
        for r in made[0]:
            with self.assertRaises(StoreError) as e:
                s.node(r)
            self.assertEqual(e.exception.code, "stale")
        self.assertEqual(Store.import_dump(s.dump()).dump(), s.dump())


if __name__ == "__main__":
    unittest.main()
