"""The protobuf plugin and its onnx profile: the fixture's whole tree against what the onnx package reads in it,
damaged and unusual messages made here, protobuf without a schema, and the tensors by name, with their bytes, also
from another file. With the onnx package: the package's own test models, and tensor bytes as it gives them."""

import json
import os
import struct
import subprocess
import sys
import tempfile
import unittest

from tests import BUNDLES, FIXTURES, PYPATH, TARGET
from tests.test_truncation import registry
from thirdparty.pparse import cbor
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store
from thirdparty.pparse.unipath import Resolver, UnipathError

try:
    import onnx
except ImportError:
    onnx = None

with open(os.path.join(BUNDLES, "onnx.pb"), "rb") as _f:
    ONNX = _f.read()


class Tree:
    """A file's bytes, parsed; with the onnx schema, another one, or none."""

    def __init__(self, data, schema=ONNX, config=Config()):
        plugins, failed = registry().plugin_set()
        assert not failed, failed
        self.data, self.store, sources = data, Store(), SourceSet()
        with tempfile.NamedTemporaryFile() as fh:
            fh.write(data)
            fh.flush()
            sid = sources.add_file(self.store, fh.name)
        driver = Driver(self.store, plugins, sources, ScanPolicy(), config)
        self.root = driver.add_root("protobuf", schema, None, cbor.Span(sid, 0, len(data)))
        driver.load_all(self.root)

    def kids(self, n):
        return self.store.children(n)

    def bytes(self, span):
        return self.data[span.offset : span.offset + span.length]

    def plain(self, n):
        """A message as ``generators/onnx_models.py`` has it."""
        v, kind = self.store.node(n), self.store.kind_of(n)
        if kind == "object":
            return {self.store.node(m).value: self.plain(self.kids(m)[0]) for m in self.kids(n)}
        if kind == "array":
            return [self.plain(c) for c in self.kids(n)]
        if kind == "vector":
            if v.value is None:
                return self.bytes(v.span)
            return [number(x) for x in v.value]
        if kind == "bytes":
            return {"hex": (self.bytes(v.value) if isinstance(v.value, cbor.Span) else v.value).hex()}
        return number(v.value)

    def message(self):
        return self.plain(self.kids(self.root)[0])

    def tensors(self):
        return [dict(self.store.node(n).value.pairs, span=self.store.node(n).span) for n in self.kids(self.kids(self.root)[1])]

    def errors(self):
        """(kind, code, message) of every node with an error, in tree order."""
        out, todo = [], [self.root]
        while todo:
            n = todo.pop()
            out += [(self.store.kind_of(n), e.code, e.message) for _, e in self.store.errors(n)]
            todo += reversed(self.kids(n))
        return out


def number(v):
    if isinstance(v, cbor.Float):
        return struct.unpack("<f" if v.width == 32 else "<d", v.bits.to_bytes(v.width // 8, "little"))[0]
    return v


def varint(n):
    out = b""
    n &= (1 << 64) - 1
    while n > 127:
        out, n = out + bytes([n & 127 | 128]), n >> 7
    return out + bytes([n])


def f(field, v):
    """A field: an int, bytes, or a (wire type, bytes) as it is."""
    if isinstance(v, int):
        return varint(field << 3) + varint(v)
    if isinstance(v, tuple):
        return varint(field << 3 | v[0]) + v[1]
    v = v.encode() if isinstance(v, str) else v
    return varint(field << 3 | 2) + varint(len(v)) + v


TYPES = "double float int64 uint64 int32 fixed64 fixed32 bool string group message bytes uint32 enum sfixed32 sfixed64 sint32 sint64".split()


def schema(**messages):
    """A descriptor set, of messages with fields ``name=(number, type)``; ``*`` before a type repeats it, and a type
    that is none of protobuf's is a message, or with ``group:`` before it a group. The first one is the root."""
    out = b""
    for name, fields in messages.items():
        m = f(1, name)
        for fname, (number, t) in fields.items():
            label, t = 3 if t[0] == "*" else 1, t.lstrip("*")
            group, t = t.startswith("group:"), t.replace("group:", "")
            code = 10 if group else TYPES.index(t) + 1 if t in TYPES else 11
            m += f(2, f(1, fname) + f(3, number) + f(4, label) + f(5, code) + (b"" if t in TYPES else f(6, ".t." + t)))
        out += f(4, m)
    return f(1, f(1, "t.proto") + f(2, "t") + out) + f((1 << 29) - 1, ".t." + next(iter(messages)))


def fixture(name):
    with open(os.path.join(FIXTURES, name), "rb") as fh:
        return fh.read()


def same(test, have, want, where=""):
    """Equal, with text that is not UTF-8 and floats compared as they should be."""
    if isinstance(want, dict) and "hex" not in want:
        test.assertEqual(list(have), list(want), where)
        for k in want:
            same(test, have[k], want[k], where + "/" + k)
    elif isinstance(want, list):
        if isinstance(have, bytes):  # packed numbers that stay in the file
            have = [x for x, in struct.iter_unpack("<f" if len(have) == 4 * len(want) else "<d", have)]
        test.assertEqual(len(have), len(want), where)
        for i, (a, b) in enumerate(zip(have, want)):
            same(test, a, b, "%s/%d" % (where, i))
    elif isinstance(want, float):
        test.assertEqual(struct.pack("<d", have), struct.pack("<d", want), where)
    else:
        test.assertEqual(have, want, where)


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_protobuf.so")), "needs the release plugins")
class Messages(unittest.TestCase):
    def test_the_whole_fixture(self):
        t = Tree(fixture("plain.onnx"))
        want = json.loads(fixture("plain.onnx.json"))
        same(self, t.message(), want)
        self.assertEqual(t.errors(), [])

    def test_every_type(self):
        types = {t: (i + 1, t) for i, t in enumerate(TYPES) if t not in ("group", "message")}
        many = {"r_" + t: (i + 101, "*" + t) for i, t in enumerate(TYPES) if t not in ("group", "message")}
        s = schema(M=dict(types, **many))
        wire = {1: (1, struct.pack("<d", -1.5)), 2: (5, struct.pack("<f", 0.25)), 3: -3, 4: (1 << 64) - 1, 5: -5, 6: (1, b"\xff" * 8), 7: (5, b"\xff" * 4), 8: 1,
                9: "é", 12: b"\0\1", 13: 1 << 31, 14: -2, 15: (5, b"\xfe\xff\xff\xff"), 16: (1, b"\xfe" + b"\xff" * 7), 17: 5, 18: (1 << 64) - 1}
        want = dict(double=-1.5, float=0.25, int64=-3, uint64=(1 << 64) - 1, int32=-5, fixed64=(1 << 64) - 1, fixed32=(1 << 32) - 1, bool=True, string="é", bytes={"hex": "0001"},
                    uint32=1 << 31, enum=-2, sfixed32=-2, sfixed64=-2, sint32=-3, sint64=-(1 << 63))
        self.assertEqual(Tree(b"".join(f(k, v) for k, v in wire.items()), s).message(), want)
        # Repeated: one by one, and packed where that can be.
        body = lambda v: varint(v) if isinstance(v, int) else v[1]
        singles = b"".join(f(k + 100, v) * 2 for k, v in wire.items())
        packs = b"".join(f(k + 100, v) * 2 if k in (9, 12) else f(k + 100, body(v) * 2) for k, v in wire.items())
        for data in (singles, packs):
            self.assertEqual(Tree(data, s).message(), {"r_" + k: [v, v] for k, v in want.items()})

    def test_repeated_fields_are_gathered(self):
        s = schema(M={"n": (1, "*int32"), "s": (2, "*string"), "m": (3, "*M"), "x": (4, "int32")})
        data = f(1, 1) + f(2, "a") + f(1, 2) + f(1, 3) + f(3, f(4, 9)) + f(1, b"\4\5") + f(2, "b") + f(3, b"") + f(4, 1) + f(4, 2)
        t = Tree(data, s)
        self.assertEqual(t.message(), {"n": [1, 2, 3, 4, 5], "s": ["a", "b"], "m": [{"x": 9}, {}], "x": 2})
        # The one that counts is the last, and both are there.
        self.assertEqual([t.store.node(m).value for m in t.kids(t.kids(t.root)[0])], ["n", "s", "m", "x", "x"])

    def test_many_numbers(self):
        s = schema(M={"v": (1, "*int64"), "f": (2, "*float"), "e": (3, "*int64")})
        few, more = list(range(256)), list(range(257))
        pack = lambda v: b"".join(map(varint, v))
        t = Tree(f(1, pack(few)) + f(2, struct.pack("<257f", *more)), s)
        self.assertEqual(t.message(), {"v": few, "f": struct.pack("<257f", *more)})
        self.assertEqual(Tree(f(1, pack(more)), s).message(), {"v": pack(more)})
        # One by one there is no other way to read them.
        self.assertEqual(Tree(b"".join(f(1, i) for i in range(3000)), s).message(), {"v": list(range(3000))})
        many = Tree(b"".join(f(1, i) for i in range(65537)) + f(3, 1), s)
        self.assertEqual(many.errors(), [("vector", "limit", "more than 65536 numbers are stored one by one; they are not shown")])
        self.assertEqual(Tree(f(1, pack(more)) + f(1, 5) + f(3, 1), s).errors(), [("vector", "limit", "more of the numbers are elsewhere in the message, too many to show")])

    def test_groups(self):
        s = schema(M={"g": (1, "*group:G"), "x": (3, "int32")}, G={"y": (2, "int32")})
        group = lambda n, b: (3, b + varint(n << 3 | 4))
        t = Tree(f(1, group(1, f(2, 5))) + f(1, group(1, b"")) + f(9, group(9, f(1, 7))) + f(3, 1), s)
        self.assertEqual(t.message(), {"g": [{"y": 5}, {}], 9: {1: 7}, "x": 1})
        self.assertEqual(t.errors(), [])
        first = t.kids(t.kids(t.kids(t.kids(t.root)[0])[0])[0])[0]
        self.assertEqual(t.bytes(t.store.node(first).span), f(2, 5))
        for bad, message in ((f(1, (3, f(2, 5))), "the file ends inside a message"), (f(3, 1) + b"\x0c", "a group ends that did not begin"), (f(1, group(2, b"")), "a group ends that did not begin")):
            self.assertEqual(Tree(bad, s).errors()[-1][2] if len(Tree(bad, s).errors()) == 1 else Tree(bad, s).errors()[0][2], message)

    def test_fields_the_schema_does_not_have(self):
        s = schema(M={"x": (1, "int32"), "m": (2, "M")})
        data = f(7, 300) + f(8, (5, b"\1\0\0\0")) + f(9, (1, b"\2" + bytes(7))) + f(10, b"hello") + f(1, "text") + f(2, 4)
        self.assertEqual(Tree(data, s).message(), {7: 300, 8: 1, 9: 2, 10: {"hex": b"hello".hex()}, 1: {"hex": b"text".hex()}, 2: 4})

    def test_without_a_schema(self):
        inner = f(1, "name") + f(2, -1)
        long = f(3, "y" * 5000) + f(1, 1)
        t = Tree(f(1, "hello") + f(2, inner) + f(3, b"\xff\0\1") + f(4, "") + f(5, long) + f(6, (3, f(1, 2) + b"\x34")), None)
        self.assertEqual(t.message(), {1: "hello", 2: {1: "name", 2: (1 << 64) - 1}, 3: {"hex": "ff0001"}, 4: {"hex": ""}, 5: {3: "y" * 5000, 1: 1}, 6: {1: 2}})
        self.assertEqual(len(t.kids(t.root)), 1)

    def test_a_damaged_message_does_not_stop_the_rest(self):
        s = schema(M={"m": (1, "*M"), "x": (2, "int32"), "p": (3, "*fixed32"), "b": (4, "bytes")})
        for size in (1, 5000):  # with the message around it, and as a node of its own
            pad = f(4, bytes(size))
            for damage, message in ((b"\x10", "a field goes past the end of its message"), (b"\x22\x7f", "a field goes past the end of its message"), (b"\0", "a field number is 0 or too large"),
                                    (b"\x17", "a field has an unknown wire type"), (b"\x10" + b"\xff" * 10 + b"\1", "a varint is longer than 10 bytes")):
                with self.subTest(size=size, damage=damage):
                    t = Tree(f(1, f(2, 1) + pad + damage) + f(1, f(2, 2)) + f(2, 3), s)
                    self.assertEqual(t.errors(), [("object", "malformed", message)])
                    self.assertEqual(t.message(), {"m": [{"x": 1, "b": {"hex": bytes(size).hex()}}, {"x": 2}], "x": 3})
        t = Tree(f(3, b"12345") + f(2, 1), s)
        self.assertEqual(t.errors(), [("member", "malformed", "the packed numbers do not fit their length")])

    def test_nesting_ends(self):
        s = schema(M={"m": (1, "M"), "x": (2, "int32")})
        deep = lambda n, pad=b"": deep_(n, pad)
        def deep_(n, pad):
            b = f(2, 1)
            for _ in range(n):
                b = f(1, b) + pad
            return b
        self.assertEqual(Tree(deep(99), s).errors(), [])
        for pad in (b"", f(9, bytes(100))):
            self.assertEqual(Tree(deep(100, pad) + f(2, 1), s).errors(), [("object", "limit", "messages are nested more than 100 deep")])

    def test_text_that_is_long_or_not_text(self):
        s = schema(M={"s": (1, "string"), "b": (2, "bytes"), "t": (3, "string")})
        t = Tree(f(1, "a" * 65536) + f(2, bytes(1025)) + f(3, b"\xff"), s)
        m = t.message()
        self.assertEqual((m["s"], m["b"]), ("a" * 65536, {"hex": bytes(1025).hex()}))
        self.assertEqual(bytes(m["t"].raw), b"\xff")
        t = Tree(f(1, "a" * 65537), s)
        node = t.store.node(t.kids(t.kids(t.kids(t.root)[0])[0])[0])
        self.assertEqual((node.value, node.span.length), (None, 65537))

    def test_a_fixed_state_that_is_no_schema(self):
        for bad in (b"\xff", b"", ONNX[: ONNX.rindex(b".onnx.ModelProto") - 6], 5):
            t = Tree(b"\x08\1", bad)
            self.assertEqual([e[1] for e in t.errors()], ["unsupported"], bad if bad == 5 else len(bad))


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_protobuf.so")), "needs the release plugins")
class Onnx(unittest.TestCase):
    def test_the_tensors_of_the_fixture(self):
        t = Tree(fixture("plain.onnx"))
        got = {x["name"]: x for x in t.tensors()}
        brief = {k: (x["dtype"], x["shape"], x["nbytes"], x["stored"], x["span"].length if x["span"] else None) for k, x in got.items()}
        self.assertEqual(brief, {
            "w/0": ("F32", [3, 3], 36, "raw_data", 36), "shape": ("I64", [2], 16, "int64_data", None), "typed": ("F32", [2, 2], 16, "float_data", 16),
            "doubles": ("F64", [1], 8, "double_data", 8), "words": ("STRING", [2], None, "string_data", None), "four": ("I4", [3], 2, "int32_data", None),
            "scalar": ("BOOL", [], 1, "int32_data", None), "none": ("F16", [0, 4], 0, "raw_data", 0), "graph": ("U16", [2048], 4096, "raw_data", 4096),
            "sparse": ("F32", [2], 8, "raw_data", 8), "sparse.indices": ("I64", [2], 16, "raw_data", 16),
        })
        self.assertEqual(t.bytes(got["typed"]["span"]), struct.pack("<4f", 1, 2, 3, 4))
        self.assertEqual((got["sparse"]["dense_shape"], got["sparse.indices"]["dense_shape"]), ([3, 4], [3, 4]))
        self.assertFalse([x for x in got.values() if "error" in x or ("dense_shape" in x and "sparse" not in x["name"])])

    def tensors(self, *tensors):
        return Tree(f(7, b"".join(f(5, t) for t in tensors))).tensors()

    def test_entries_that_are_wrong(self):
        ok = f(1, 2) + f(2, 1) + f(8, "ok") + f(9, bytes(8))
        cases = [
            (f(1, 2) + f(2, 99) + f(9, b"x"), "the size of this type is not known"),
            (f(1, 3) + f(2, 1) + f(9, bytes(8)), "the elements do not have the size of the tensor"),
            (f(1, -1) + f(2, 1) + f(9, b""), "a dimension is negative"),
            (f(1, 1 << 40) * 2 + f(2, 1) + f(9, b""), "the tensor is too large"),
            (f(1, 2) + f(2, 1), "the tensor has no elements"),
            (f(1, 2) + f(2, 1) + b"\x4a\x7f", "the tensor is damaged"),
            (f(1, 2) + f(2, 1) + f(14, 1), "the reference to external data is not complete"),
            (f(1, 2) + f(2, 1) + f(14, 1) + f(13, f(1, "location") + f(2, "a")) + f(13, f(1, "offset") + f(2, "x")), "the reference to external data is not complete"),
            (f(1, 2) + f(2, 1) + f(14, 1) + f(13, f(1, "location") + f(2, "a")) + f(13, f(1, "length") + f(2, "7")), "the external data does not have the size of the tensor"),
        ]
        got = self.tensors(*(c for c, _ in cases), ok)
        self.assertEqual([t.get("error") for t in got], [m for _, m in cases] + [None])
        self.assertEqual(got[-1]["span"].length, 8)
        packed = self.tensors(f(1, b"\2\3") + f(2, 1) + f(9, bytes(24)))[0]
        self.assertEqual((packed["shape"], packed.get("error")), ([2, 3], None))

    def resolver(self, name="external.onnx", folder=FIXTURES):
        plugins, failed = registry().plugin_set()
        store, sources = Store(), SourceSet()
        driver = Driver(store, plugins, sources, ScanPolicy(), Config())
        self.opened = []

        def open_file(path):
            self.opened.append(os.path.basename(path))
            sid = sources.add_file(store, path)
            return sid, sources.length(sid)

        r = Resolver(driver, open_file)
        return lambda part: b"".join(r.pieces(r.data(r.resolve(os.path.join(folder, name), part))))

    def test_bytes_in_another_file(self):
        get = self.resolver()
        self.assertEqual(get("ns+onnx:/inline"), b"\1\2")
        self.assertEqual(self.opened, ["external.onnx"])
        self.assertEqual(get("ns+onnx:/a"), struct.pack("<6f", *range(6)))
        self.assertEqual(get("ns+onnx:/b"), struct.pack("<4q", *range(4)))
        self.assertEqual(self.opened, ["external.onnx", "external.onnx.data"])
        for name, message in (("far", "its bytes reach past the end"), ("up", "which is not a file beside this one"), ("gone", "No such file"), ("nope", "nothing is named")):
            with self.subTest(name), self.assertRaisesRegex(UnipathError, message):
                get("ns+onnx:/" + name)

    def test_paths(self):
        get = self.resolver("plain.onnx")
        self.assertEqual(get("ns+onnx:/w%2F0"), struct.pack("<9f", *range(9)))
        self.assertEqual(get("ns+onnx:/w/0"), struct.pack("<9f", *range(9)))
        # A tensor's name comes before a field's.
        self.assertEqual(get("ns+onnx:/graph"), struct.pack("<2048H", *range(2048)))
        self.assertEqual(get("ns+onnx:/graph/node/0/doc_string"), "über".encode())
        self.assertEqual(get("ns+onnx:/metadata_props/1/value"), b"x" * 5000)

    def test_both_hosts(self):
        rust = os.path.join(TARGET, "release", "pparse")
        if not os.path.exists(rust):
            self.skipTest("needs the release host")
        registry()
        from tests.test_truncation import _REG

        plugins = _REG["d"]
        for part in ("a", "b", "far", "up", "gone", "inline", "graph/initializer/5/raw_data", "b?is.size=32"):
            for more in ([], ["--bytes"]):
                runs = [subprocess.run([*cmd, "get", os.path.join(FIXTURES, "external.onnx"), "ns+onnx:/" + part, "--plugins", plugins, *more], capture_output=True, env=dict(os.environ, PYTHONPATH=PYPATH))
                        for cmd in ([rust], [sys.executable, "-m", "thirdparty.pparse"])]
                self.assertEqual(*[(r.returncode, r.stdout, r.stderr) for r in runs], (part, more))

    @unittest.skipUnless(onnx, "needs the onnx package")
    def test_the_models_of_the_onnx_package(self):
        sys.path.insert(0, os.path.join(FIXTURES, "generators"))
        import onnx_models
        from onnx import numpy_helper

        models = {}
        folder = os.path.join(os.path.dirname(onnx.__file__), "backend", "test", "data")
        for where, _, names in os.walk(folder):
            for name in names:
                if name.endswith(".onnx"):
                    with open(os.path.join(where, name), "rb") as fh:
                        models[os.path.join(where, name)] = fh.read()
        try:
            from onnx.backend.test.case.node import collect_testcases
            for case in collect_testcases(None):
                models[case.name] = case.model.SerializeToString()
        except ImportError:
            pass
        self.assertGreater(len(models), 20)
        tensors = 0
        for name, data in models.items():
            m = onnx.load_from_string(data)
            t = Tree(data)
            same(self, t.message(), onnx_models.plain(m), name)
            self.assertEqual(t.errors(), [], name)
            got = t.tensors()
            self.assertEqual([x["name"] for x in got], [i.name for i in m.graph.initializer], name)
            for x, i in zip(got, m.graph.initializer):
                self.assertEqual((x["shape"], x["onnx_type"], x.get("error")), (list(i.dims), i.data_type, None), name)
                if x["span"] is not None:
                    self.assertEqual(t.bytes(x["span"]), numpy_helper.to_array(i).tobytes(), name)
                    tensors += 1
        print("\n%d models, %d tensors with bytes" % (len(models), tensors), file=sys.stderr)
        self.assertGreater(tensors, 20)


if __name__ == "__main__":
    unittest.main()
