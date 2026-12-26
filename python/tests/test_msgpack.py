"""MessagePack against an encoder here, and the arrays Flax puts into it (also a file that Flax wrote, read only)."""

import math
import os
import random
import struct
import tempfile
import unittest

from tests import LEGACY
from tests.test_formats import both, errors, nodes, opened, read
from tests.test_truncation import registry
from thirdparty.pparse import cbor, scanner

FLAX = os.path.join(LEGACY, "tests", "data", "flax")


class Ext:
    def __init__(self, type, data):
        self.type, self.data = type, data


class Raw(bytes):
    """An element that is encoded already."""


def pack(x, wide=0):
    """``wide`` picks longer forms than needed: 0 the shortest, 3 the longest."""

    def sized(n, short, forms):
        if short is not None and n < short[1] and not wide:
            return bytes([short[0] | n])
        for i, (code, fmt) in enumerate(forms):
            if n < 1 << 8 * struct.calcsize(fmt) and i >= wide - (4 - len(forms)) - 1 or i == len(forms) - 1:
                return bytes([code]) + struct.pack(fmt, n)

    if isinstance(x, Raw):
        return bytes(x)
    if x is None or isinstance(x, bool):
        return {None: b"\xc0", False: b"\xc2", True: b"\xc3"}[x]
    if isinstance(x, int):
        if -32 <= x < 128 and not wide:
            return struct.pack("b", x)
        if x >= 0:
            return sized(x, None, [(0xCC, ">B"), (0xCD, ">H"), (0xCE, ">I"), (0xCF, ">Q")])
        for code, fmt in ((0xD0, ">b"), (0xD1, ">h"), (0xD2, ">i"), (0xD3, ">q")):
            if -(1 << 8 * struct.calcsize(fmt) - 1) <= x:
                return bytes([code]) + struct.pack(fmt, x)
    if isinstance(x, float):
        return b"\xcb" + struct.pack(">d", x)
    if isinstance(x, str):
        x = x.encode()
        return sized(len(x), (0xA0, 32), [(0xD9, ">B"), (0xDA, ">H"), (0xDB, ">I")]) + x
    if isinstance(x, bytes):
        return sized(len(x), None, [(0xC4, ">B"), (0xC5, ">H"), (0xC6, ">I")]) + x
    if isinstance(x, Ext):
        if len(x.data) in (1, 2, 4, 8, 16) and not wide:
            return bytes([0xD4 + (1, 2, 4, 8, 16).index(len(x.data))]) + struct.pack("b", x.type) + x.data
        return sized(len(x.data), None, [(0xC7, ">B"), (0xC8, ">H"), (0xC9, ">I")]) + struct.pack("b", x.type) + x.data
    if isinstance(x, (list, tuple)):
        return sized(len(x), (0x90, 16), [(0xDC, ">H"), (0xDD, ">I")]) + b"".join(pack(i, wide) for i in x)
    return sized(len(x), (0x80, 16), [(0xDE, ">H"), (0xDF, ">I")]) + b"".join(pack(k, wide) + pack(v, wide) for k, v in x.items())


def array(shape, dtype, data, type=1):
    return Ext(type, pack([shape, dtype, data]))


def random_value(rnd, depth=0):
    pick = rnd.randrange(12 if depth < 5 else 8)
    if pick == 0:
        return rnd.choice([None, True, False])
    if pick in (1, 2):
        return rnd.choice([1, -1]) * rnd.randrange(1 << rnd.choice([3, 5, 7, 8, 15, 16, 31, 32, 63]))
    if pick == 3:
        return rnd.choice([0.5, -1e300, math.inf, 0.0])
    if pick in (4, 5):
        return "aé€😀"[: rnd.randrange(5)] * rnd.choice([1, 3, 20, 300, 20000])
    if pick == 6:
        return rnd.randbytes(rnd.choice([0, 1, 40, 255, 256, 1024, 1025, 70000]))
    if pick == 7:
        return Ext(rnd.randrange(-128, 128) or 5, b"\0" * rnd.choice([1, 2, 3, 4, 8, 16, 17, 300]))
    if pick < 10:
        return [random_value(rnd, depth + 1) for _ in range(rnd.choice([0, 1, 2, 5, 17]))]
    return {rnd.choice([str, int, lambda i: i % 2 == 0, lambda i: b"%d" % i])(i): random_value(rnd, depth + 1) for i in range(rnd.choice([0, 1, 3, 20]))}


class Msgpack(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.dir, self.count = d.name, 0

    def write(self, data, name=None):
        self.count += 1
        path = os.path.join(self.dir, name or "%d.msgpack" % self.count)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def value(self, r, n):
        """What a node stands for, as Python data."""
        node = r.store.node(n)
        kind, v = r.store.kind_of(n), node.value
        kids = r.store.children(n)
        whole = r.driver.read_range
        if kind == "object":
            return [(self.plain(r, r.store.node(m).value), self.value(r, *r.store.children(m))) for m in kids]
        if kind == "array":
            return [self.value(r, c) for c in kids]
        if kind == "ext":
            return ("ext", dict(v.pairs)["type"], whole(node.span))
        v = self.plain(r, v)
        return v.decode() if kind == "string" and isinstance(v, bytes) else v

    @staticmethod
    def plain(r, v):
        if isinstance(v, cbor.Span):
            return r.driver.read_range(v)
        return v.value if isinstance(v, cbor.Float) else v

    @classmethod
    def told(cls, x):
        if isinstance(x, dict):
            return [(k, cls.told(v)) for k, v in x.items()]
        if isinstance(x, list):
            return [cls.told(v) for v in x]
        return ("ext", x.type, x.data) if isinstance(x, Ext) else x

    def test_every_form(self):
        ints = [0, 1, 127, 128, 255, 256, 65535, 65536, 2**32 - 1, 2**32, 2**64 - 1, -1, -32, -33, -128, -129, -32768, -32769, -(2**31), -(2**31) - 1, -(2**63)]
        doc = {"ints": ints, "text": ["", "x", "é" * 15, "y" * 31, "z" * 32, "w" * 1025, "v" * 70000], "bin": [b"", b"1", b"2" * 300], "none": [None, True, False, 1.5], "empty": [{}, [], {"a": {}}],
               "ext": [Ext(5, b"x" * n) for n in (0, 1, 2, 4, 8, 16, 17, 300)], "long": list(range(20)), "map": {i: str(i) for i in range(20)}, True: b"key"}
        for wide in range(4):
            data = pack(doc, wide)
            r, root = opened(self.write(data), "ns+msgpack:/")
            self.assertEqual([self.value(r, n) for n in r.store.children(root)], [self.told(doc)], wide)
            self.assertEqual(errors(r, root), [])

    def test_random_documents(self):
        rnd = random.Random(7)
        paths = []
        for i in range(40):
            docs = [random_value(rnd) for _ in range(rnd.choice([1, 1, 2, 5]))]
            paths.append(self.write(b"".join(pack(d, rnd.randrange(4)) for d in docs)))
            r, root = opened(paths[-1], "ns+msgpack:/")
            self.assertEqual([self.value(r, n) for n in r.store.children(root)], [self.told(d) for d in docs], i)
        both(self, ["ns+msgpack:/"], paths[:12])

    def test_keys_that_are_not_scalars(self):
        keys = [pack([1, {"a": [2]}]), pack({}), pack(Ext(3, b"abc")), pack([])]
        data = b"\x85" + b"".join(k + pack(i) for i, k in enumerate(keys)) + pack("x") + pack([1])
        path = self.write(data)
        r, root = opened(path, "ns+msgpack:/")
        self.assertEqual([self.value(r, n) for n in r.store.children(root)], [[(k, i) for i, k in enumerate(keys)] + [("x", [1])]])
        both(self, ["ns+msgpack:/"], [path], whole=True)

    def test_paths(self):
        path = self.write(pack({"a": [{"b/c": 5}], 3: "x"}))
        r, _ = opened(path, "ns+msgpack:/")
        for name, want in (("a/0/b~1c", 5), ("3", "x")):
            n = r.node(path, "ns+msgpack:/" + name)
            self.assertEqual(self.value(r, r.driver._value_node(n) or n), want)

    def test_tensors(self):
        f4 = struct.pack("<6f", *range(6))
        big = {"__msgpack_chunked_array__": True, "shape": {"0": 2, "1": 5}, "chunks": {str(i): array([n], "int32", bytes(range(4 * n))) for i, n in enumerate((4, 4, 2))}}
        doc = {"params": {"dense": {"kernel": array([2, 3], "float32", f4), "bias": array([3], "bfloat16", b"abcdef")}, "list": [1, {"w": array([1], "int8", b"x")}], "big": big},
               "step": array([], "int32", b"\7\0\0\0", 3), "odd": array([2], "float128", b"zz"), "short": array([4], "float32", b"1234"), "c": Ext(2, pack([1.0, 2.0])), "other": Ext(1, b"no array")}
        for wide in (0, 3):
            path = self.write(pack(doc, wide))
            r, root = opened(path, "ns+msgpack:/")
            (tree, rows) = r.store.children(root)
            got = {v["name"]: (v["dtype"], v["type"], v["shape"], v.get("chunks"), e) for v, e in nodes(r, rows, "tensor")}
            wrong = [("malformed", "the length of the data does not fit the shape and the type")]
            pieces = ["params/big/chunks/%d" % i for i in range(3)]
            self.assertEqual(got, {
                "params/dense/kernel": ("F32", "float32", [2, 3], None, []), "params/dense/bias": ("BF16", "bfloat16", [3], None, []), "params/list/1/w": ("I8", "int8", [1], None, []),
                "params/big": ("I32", "int32", [2, 5], pieces, []), "step": ("I32", "int32", [], None, []), "odd": (None, "float128", [2], None, []), "short": ("F32", "float32", [4], None, wrong)})
            self.assertEqual([v["name"] for v, _ in nodes(r, rows, "chunk")], pieces)
            self.assertEqual(read(r, path, "ns+msgpack:/params/dense/kernel"), f4)
            self.assertEqual(b"".join(read(r, path, "ns+msgpack:/" + p) for p in pieces), bytes(range(16)) * 2 + bytes(range(8)))
            both(self, ["ns+msgpack:/"], [path], whole=True)
            both(self, ["ns+msgpack:/params%2Fdense%2Fkernel"], [path])

    def test_many(self):
        """More nodes than one step adds, and more tensors."""
        doc = {"t%d" % i: array([1], "uint8", bytes([i % 256])) for i in range(9000)}
        r, root = opened(self.write(pack(doc)), "ns+msgpack:/")
        rows = r.store.children(root)[1]
        self.assertEqual([v["name"] for v, _ in nodes(r, rows, "tensor")], list(doc))

    def test_damaged(self):
        deep = b"\x91" * 1500 + b"\x01"
        cases = [(b"\x92\x01", "ends inside"), (b"\x81\xa1a", "ends inside"), (b"\x91\xc1", "does not use"), (deep, "nested"), (b"", "nothing in it"), (b"\xdf\xff\xff\xff\xff\x01", "ends inside"),
                 (b"\xdb\xff\xff\xff\xffabc", "ends inside"), (pack({"a": array([1], "uint8", b"x"), "b": "text"})[:-2], "ends inside")]
        paths = []
        for data, message in cases:
            paths.append(self.write(data))
            r, root = opened(paths[-1], "ns+msgpack:/")
            self.assertIn(message, " ".join(m for _, m in errors(r, root)))
        self.assertEqual([v["name"] for v, _ in nodes(r, r.store.children(root)[-1], "tensor")], ["a"])
        both(self, ["ns+msgpack:/"], paths, whole=True)

    def test_identification(self):
        flax = pack({"params": {"w": array([2], "float32", bytes(8)), "x": "y" * 9000}})
        for data, name, want in ((flax, "checkpoint_10", ["msgpack"]), (pack({"a": 1}), "x.bin", ["msgpack"]), (pack({"a": "b" * 9000, "c": 1}), "x.bin", []), (pack({"a": "b" * 9000, "c": 1}), "x.msgpack", ["msgpack"]),
                                 (b"\x80\x02}q\x00.", "x.pkl", ["pickle"]), (b'{"a": 1}', "x.json", ["json"]), (b"\x05", "x", [])):
            path = self.write(data, name)
            self.assertEqual(self.kinds(path), want, name)

    def kinds(self, path):
        from thirdparty.pparse.driver import Config, Driver
        from thirdparty.pparse.sources import SourceSet
        from thirdparty.pparse.store import Store
        from thirdparty.pparse.cbor import Span

        plugins, _ = registry().plugin_set()
        store, sources = Store(), SourceSet()
        driver = Driver(store, plugins, sources, scanner.ScanPolicy(), Config())
        sid = sources.add_file(store, path)
        return [plugin for plugin, _ in driver.identify(os.path.basename(path), Span(sid, 0, sources.length(sid)))]

    @unittest.skipUnless(os.path.isdir(FLAX), "needs the current pparse's fixtures")
    def test_what_flax_wrote(self):
        path = os.path.join(FLAX, "state.msgpack")
        r, root = opened(path, "ns+msgpack:/")
        got = {v["name"]: (v["dtype"], v["shape"]) for v, _ in nodes(r, r.store.children(root)[1], "tensor")}
        self.assertEqual(got["params/dense/kernel"], ("F32", [2, 3]))
        self.assertEqual(struct.unpack("<6f", read(r, path, "ns+msgpack:/params/dense/kernel")), tuple(range(6)))
        both(self, ["ns+msgpack:/"], [path, os.path.join(FLAX, "chunked.msgpack")], whole=True)


if __name__ == "__main__":
    unittest.main()
