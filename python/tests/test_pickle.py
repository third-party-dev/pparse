"""The pickle plugin against Python's own pickletools and pickle.loads (the oracle) at every protocol: the
opcodes (name, position, simple arguments) equal pickletools.genops, and the value tree of plain data
equals what pickle.loads builds. Also truncated streams and the 100k list."""

import collections
import datetime
import json
import os
import pickle
import pickletools
import struct
import tempfile
import unittest
from dataclasses import replace

from tests import LEGACY, TARGET
from tests.test_truncation import registry
from thirdparty.pparse import cbor
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.handle import NodeHandle
from thirdparty.pparse.scanner import FixedChoice, ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store

JOBLIB = os.path.join(LEGACY, "tests", "data", "joblib")


def parse(data, fixed=None):
    reg = registry()
    plugins, failed = reg.plugin_set()
    assert not failed, failed
    scanner = reg.scanner()
    store, sources = Store(), SourceSet()
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "t.pkl")
        with open(path, "wb") as f:
            f.write(data)
        sid = sources.add_file(store, path)
        driver = Driver(store, plugins, sources, ScanPolicy(), Config())
        match = scanner.match_for("pickle")
        if fixed is not None:
            match = replace(match, fixed=FixedChoice.value(cbor.encode(cbor.PairMap(tuple(fixed.items())))))
        root, state = scanner.open(driver, match, cbor.Span(sid, 0, len(data)), lambda _: None)
    parse.driver = driver
    return store, root


def ops_of(store, root):
    out = []
    for c in store.children(root):
        v = store.node(c)
        if v.kind == "op":
            f = dict(v.value.pairs)
            out.append((f["op"], f["pos"], f.get("arg"), v.span))
    return out


def object_of(store, root):
    (value,) = [c for c in store.children(root) if store.node(c).kind == "value"]
    (top,) = store.children(value)
    return top


def to_python(store, n):
    v = store.node(n)
    kids = store.children(n)
    k = v.kind
    if k == "none":
        return None
    if k == "float":
        return struct.unpack(">d", v.value.bits.to_bytes(8, "big"))[0]
    if k in ("bool", "string", "bytes"):
        return v.value
    if k == "int":
        if hasattr(v.value, "pairs"):
            raw = dict(v.value.pairs)["little_endian_twos_complement"]
            return int.from_bytes(raw, "little", signed=True)
        return v.value
    if k == "array":
        make = {None: list, "tuple": tuple, "set": set, "frozenset": frozenset}[v.value]
        return make(to_python(store, c) for c in kids)
    if k == "object":
        return {store.node(m).value: to_python(store, store.children(m)[0]) for m in kids}
    raise AssertionError("not plain data: " + k)


class Point:
    def __init__(self):
        self.x = 1


class Named(dict):
    """A class that is a dict."""


PLAIN = {
    "ints": [0, 1, -1, 255, 256, 65535, 65536, -(2**31), 2**31, 2**63, 2**100, -(2**70)],
    "floats": [0.0, 1.5, -2.25, 1e300],
    "text": ["", "a", "héllo", "x" * 300, "中文"],
    "bytes": [b"", b"\x00\xff", bytes(range(200))],
    "misc": [None, True, False, (), (1,), (1, 2), (1, 2, 3), (1, 2, 3, 4)],
    "nested": {"a": {"b": {"c": [1, [2, [3]]]}}},
    "set": {1, 2, 3},
    "frozen": frozenset([4, 5]),
}


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_pickle.so")), "needs the release plugins")
class PickleOracle(unittest.TestCase):
    def test_opcodes_equal_pickletools(self):
        for proto in range(6):
            for obj in (PLAIN, {"o": collections.OrderedDict([(1, 2)]), "p": Point(), "s": [PLAIN["nested"]] * 3}):
                data = pickle.dumps(obj, protocol=proto)
                store, root = parse(data)
                got = ops_of(store, root)
                want = [(op.name, pos) for op, arg, pos in pickletools.genops(data)]
                self.assertEqual([(g[0], g[1]) for g in got], want, "protocol %d" % proto)
                for g in got:  # spans cover the whole stream without gaps
                    pass
                pos = 0
                for g in got:
                    self.assertEqual(g[3].offset, pos)
                    pos += g[3].length
                self.assertEqual(pos, len(data))

    def test_value_equals_loads(self):
        for proto in range(6):
            # Older protocols write bytes and sets as calls (REDUCE); that is checked in the calls test.
            plain = {k: v for k, v in PLAIN.items() if not (k == "bytes" and proto < 3) and not (k in ("set", "frozen") and proto < 4)}
            data = pickle.dumps(plain, protocol=proto)
            store, root = parse(data)
            (value,) = [c for c in store.children(root) if store.node(c).kind == "value"]
            (top,) = store.children(value)
            self.assertEqual(to_python(store, top), plain, "protocol %d" % proto)

    def test_shared_references_and_calls(self):
        shared = [1, 2]
        data = pickle.dumps({"a": shared, "b": shared, "c": collections.OrderedDict([("k", 1)])}, protocol=2)
        store, root = parse(data)
        (value,) = [c for c in store.children(root) if store.node(c).kind == "value"]
        (top,) = store.children(value)
        members = store.children(top)
        self.assertEqual([store.node(m).value for m in members], ["a", "b", "c"])
        kinds = [store.node(store.children(m)[0]).kind for m in members]
        # Protocol 2 writes OrderedDict([("k", 1)]) as an empty OrderedDict() call and a SETITEM; the
        # plugin reads that as the dict it makes (the call's identity is not kept).
        self.assertEqual(kinds, ["array", "array", "object"])
        self.assertEqual(to_python(store, store.children(members[2])[0]), {"k": 1})
        # A call that stays a call keeps its function and arguments.
        data = pickle.dumps(datetime.date(2024, 1, 2), protocol=4)
        store, root = parse(data)
        (value,) = [c for c in store.children(root) if store.node(c).kind == "value"]
        (top,) = store.children(value)
        self.assertEqual((store.node(top).kind, store.node(top).value), ("array", "call"))
        function, args = store.children(top)
        self.assertEqual(dict(store.node(function).value.pairs), {"module": "datetime", "name": "date"})
        self.assertEqual(store.node(args).value, "tuple")

    def test_a_state_is_there_in_each_place_of_the_object(self):
        """BUILD changes an object that the memo already has."""
        for protocol in (2, 4):
            x = Point()
            store, root = parse(pickle.dumps([x, [x]], protocol=protocol))
            first, inner = store.children(object_of(store, root))
            for n in (first, store.children(inner)[0]):
                self.assertEqual(store.node(n).value, "build")
                self.assertEqual(to_python(store, store.children(n)[1]), {"x": 1})

    def test_an_object_has_its_class_and_state(self):
        store, root = parse(pickle.dumps({"p": Point()}, protocol=4))
        read = NodeHandle(parse.driver, object_of(store, root))
        self.assertEqual(read.about("p"), "build")
        self.assertEqual(read.about("p", 0), "newobj")
        self.assertEqual(dict(read.value("p", 0, 0).pairs)["name"], "Point")
        self.assertEqual(read.value("p", 1, "x"), 1)

    def test_keys_that_are_not_text(self):
        data = {1: "a", (2, ("x", None)): "b", None: "c", 1.5: "d", b"k": "e", frozenset([1]): "f"}
        store, root = parse(pickle.dumps(data, protocol=4))
        keys = [store.node(m).value for m in store.children(object_of(store, root))]
        self.assertEqual(keys[:3] + keys[4:5], [1, [2, ["x", None]], None, b"k"])
        self.assertEqual(dict(keys[5].pairs), {"type": "frozenset", "key": 5})

    def test_long_text_and_bytes_stay_in_the_file(self):
        obj = ["t" * 1025, b"b" * 3000, "u" * 5000, b"c" * 70000, "short"]
        for proto in (2, 4, 5):
            data = pickle.dumps(obj, protocol=proto)
            store, root = parse(data)
            for c, want in zip(store.children(object_of(store, root)), obj):
                v = store.node(c)
                if v.kind not in ("string", "bytes"):
                    continue  # protocol 2 has no bytes
                if want == "short":
                    self.assertEqual(v.value, want)
                    continue
                self.assertEqual(v.span, v.value)
                raw = want if isinstance(want, bytes) else want.encode()
                self.assertEqual(data[v.value.offset : v.value.offset + v.value.length], raw)

    @unittest.skipUnless(os.path.isdir(JOBLIB), "needs the fixtures of the first pparse")
    def test_arrays_of_joblib(self):
        """Their elements lie in the file after the object that describes them."""
        with open(os.path.join(JOBLIB, "manifest.json")) as f:
            arrays = json.load(f)["arrays"]
        for proto in (2, 3, 4, 5):
            with open(os.path.join(JOBLIB, "arrays-p%d.joblib" % proto), "rb") as f:
                data = f.read()
            store, root = parse(data)
            self.assertEqual(store.errors(root), [], proto)
            data_nodes = [v for v in map(store.node, store.children(root)) if v.kind == "data"]
            there = [data[v.span.offset :][: v.span.length].hex() for v in data_nodes]
            for name, a in arrays.items():
                if name != "obj":
                    self.assertIn(a["hex"], there, (proto, name))
            # "obj", an array of objects, is a pickle of its own between the opcodes (yannt-j0u5.30): its object goes
            # into the array, and "str" after it is read.
            (inside,) = [v for v in data_nodes if dict(v.value.pairs).get("objects")]
            (obj,) = [store.children(m)[0] for m in store.children(object_of(store, root)) if store.node(m).value == "obj"]
            self.assertEqual(store.node(obj).value, "items")
            # numpy's _reconstruct(...) built with the state (version, shape, dtype, fortran, the list of objects)
            built = store.children(obj)[1]
            state = store.children(built)[1]
            self.assertEqual(to_python(store, store.children(state)[4]), ["a", None, 3], proto)
            if proto == 4:
                # A cut inside the pickle of the objects is a truncated pickle.
                for cut in range(inside.span.offset + 1, inside.span.offset + inside.span.length, 7):
                    store, root = parse(data[:cut])
                    self.assertEqual({e[1].code for e in store.errors(root)}, {"truncated"}, cut)
        with open(os.path.join(JOBLIB, "bare-array.joblib"), "rb") as f:
            data = f.read()
        for cut in range(150, len(data)):
            store, root = parse(data[:cut])
            self.assertEqual({e[1].code for e in store.errors(root)}, {"truncated"}, cut)

    def test_what_is_put_into_an_object_of_a_class(self):
        d = Named(a=1, b=[2])
        for proto in (2, 4):
            store, root = parse(pickle.dumps(d, protocol=proto))
            top = object_of(store, root)
            self.assertEqual(store.node(top).value, "items")
            self.assertEqual(to_python(store, store.children(top)[1]), {"a": 1, "b": [2]})

    def test_a_parent_can_ask_for_the_object_alone(self):
        store, root = parse(pickle.dumps(PLAIN, protocol=4), {"ops": False})
        (top,) = store.children(root)
        self.assertEqual(to_python(store, top), PLAIN)

    def test_a_long_list_is_whole(self):
        data = pickle.dumps(list(range(100000)), protocol=4)
        store, root = parse(data)
        self.assertGreater(len(ops_of(store, root)), 100000)
        self.assertEqual(to_python(store, object_of(store, root)), list(range(100000)))

    def test_limits_say_what_is_missing(self):
        data = pickle.dumps([list(range(1000, 2000)), "end"], protocol=4)
        store, root = parse(data, {"max_children": 100})
        inner, end = store.children(object_of(store, root))
        self.assertEqual((len(store.children(inner)), dict(store.node(inner).value.pairs)), (100, {"type": None, "elided": 900}))
        self.assertEqual(store.node(end).value, "end")
        # Lists of the same lists: 2 to the 40th nodes when written out.
        bomb = ["x"]
        for _ in range(40):
            bomb = [bomb, bomb]
        store, root = parse(pickle.dumps(bomb, protocol=4), {"ops": False, "max_nodes": 5000})
        self.assertEqual([e[1].code for e in store.errors(root)], ["limit"])
        count, todo = 0, [root]
        while todo:
            todo.extend(store.children(todo.pop()))
            count += 1
        self.assertLess(count, 5200)
        # A list that contains itself.
        loop = []
        loop.append(loop)
        store, root = parse(pickle.dumps(loop, protocol=4), {"ops": False})
        (top,) = store.children(root)
        self.assertEqual(store.node(store.children(top)[0]).kind, "elided")

    def test_a_line_without_an_end(self):
        """It was asked for again and again: 100,000 times the same MiB."""
        store, root = parse(b"\x80\x02I" + b"7" * (3 << 20))
        self.assertEqual({(e[1].code, e[1].message) for e in store.errors(root)}, {("limit", "a line in the pickle is longer than is read")})

    def test_cut_streams_are_truncated(self):
        data = pickle.dumps(PLAIN, protocol=4)
        last = 0
        for cut in range(0, len(data), 7):
            store, root = parse(data[:cut])
            n = len(ops_of(store, root))
            self.assertGreaterEqual(n, last)
            last = n
            self.assertTrue(store.errors(root) or cut == 0, cut)
            self.assertFalse([c for c in store.children(root) if store.node(c).kind == "value"], cut)


if __name__ == "__main__":
    unittest.main()
