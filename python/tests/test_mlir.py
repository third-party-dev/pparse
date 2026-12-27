"""MLIR bytecode against the parser and the samples of the current pparse (read only, in its own process), what MLIR itself says of them, and
modules written here for what the samples do not have."""

import json
import os
import struct
import subprocess
import sys
import tempfile
import unittest
from collections import Counter

from tests import ALONE, FIXTURES, LEGACY
from tests.mlir_writer import Module, block, svarint, varint
from tests.test_formats import both, errors, opened
from tests.test_tflite import OLD

OLD_TESTS = os.path.join(LEGACY, "tests")
LAB = os.path.join(OLD_TESTS, "labs", "mlir", "samples")
SAMPLES = sorted(f for f in os.listdir(FIXTURES) if f.startswith("mlir-"))

OLD_SCRIPT = """
import json, sys
from thirdparty.pparse.view.mlir import Mlir
out = []
for path in sys.argv[1:]:
    v = Mlir().open_fpath(path)
    t, g = v.tables(), v.graph()
    out.append({
        "sections": [[s["name"], s["offset"], s["length"]] for s in v.sections()],
        "strings": v.strings(), "names": v.op_names(), "attrs": [[a["offset"], a["size"]] for a in t.attrs], "types": [[a["offset"], a["size"], t.type_text(i)] for i, a in enumerate(t.types)],
        "tensors": [[x["name"], x["attr"], x["type"], x["shape"], x["offset"], x.get("stored_bytes"), x.get("splat", False)] for x in v.value["tensors"] if x["source"] != "dense_string"],
        "ops": [[n["op_type"], n["parent"], n["block"], len(n["outputs"]), sorted(n["attributes"]), [g["values"][o]["type"] for o in n["outputs"]]] for n in g["nodes"]],
        "edges": g["edges"], "errors": g["errors"]})
print(json.dumps(out))
"""


def value(r, n):
    v = r.store.node(n).value
    return plain(v)


def plain(v):
    if hasattr(v, "pairs"):
        return {plain(k): plain(x) for k, x in v.pairs}
    return [plain(x) for x in v] if isinstance(v, (list, tuple)) else v


def told(path):
    """What the parser of pparse says, in the form of ``OLD_SCRIPT``."""
    r, root = opened(path, "ns+mlir:")
    place = lambda n: [r.store.node(n).span.offset, r.store.node(n).span.length]  # noqa: E731
    kids = lambda n, kind: [c for c in r.store.children(n) if r.store.node(c).kind == kind]  # noqa: E731
    sections = {value(r, s)["name"]: s for s in kids(root, "section")}
    ops, values, uses = [], {}, []

    def walk(blocks, parent, scope):
        for b, block in enumerate(blocks):
            for a in value(r, block)["arguments"] if parent is not None else ():
                values[scope, a["value"]] = None
            for op in kids(block, "operation"):
                v, i = value(r, op), len(ops)
                ops.append([v["name"], parent, b, len(v["results"]), sorted(v["attributes"]), [x["type"] for x in v["results"]]])
                values.update({(scope, x["value"]): i for x in v["results"]})
                uses.extend((scope, x, i, slot) for slot, x in enumerate(v["operands"]))
                for region in kids(op, "region"):
                    walk(kids(region, "block"), i, (i, region) if value(r, region)["isolated"] else scope)

    walk([sections["ir"]], None, 0)
    tensors = [(value(r, n), r.store.node(n)) for n in kids(root, "tensor")]
    # The order of the old parser: an operation, then those of its first region.
    return {
        "sections": [[value(r, s)["name"], *place(s)] for s in kids(root, "section")],
        "strings": [value(r, n) for n in kids(sections["string"], "string")], "names": [value(r, n)["name"] for n in kids(sections["dialect"], "operation_name")],
        "attrs": [place(n) for n in kids(sections["attr_type"], "attribute")],
        "types": [place(n) + [value(r, n).get("type", "<type %d>" % value(r, n)["number"])] for n in kids(sections["attr_type"], "type")],
        "tensors": [[v["name"], v["attribute"], v.get("dtype"), v["shape"], n.span.offset if n.span else None, v.get("nbytes"), v.get("splat", False)] for v, n in tensors if v["source"] not in ("strings", "external")],
        "ops": ops, "edges": [[values[s, x], i, slot] for s, x, i, slot in uses], "errors": errors(r, root)}


class Mlir(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.dir = d.name

    def compare(self, paths):
        r = subprocess.run([sys.executable, *ALONE, "-c", OLD_SCRIPT, *paths], capture_output=True, text=True, env=dict(os.environ, PYTHONPATH=OLD))
        if r.returncode:
            self.skipTest("the current pparse cannot run here: " + r.stderr.strip().split("\n")[-1])
        olds = json.loads(r.stdout)
        self.assertEqual(len(olds), len(paths))
        for path, old in zip(paths, olds):
            with self.subTest(os.path.basename(path)):
                new = told(path)
                self.assertEqual(new["errors"], [])
                # Tensors that are in another file are only in its graph there.
                for key in ("sections", "strings", "names", "attrs", "tensors"):
                    self.assertEqual(new[key], old[key], key)
                # The current one has no text for some types of VHLO.
                self.assertEqual([t[:2] for t in new["types"]], [t[:2] for t in old["types"]])
                self.assertEqual([t for t, o in zip(new["types"], old["types"]) if not o[2].startswith("<type")], [t for t in old["types"] if not t[2].startswith("<type")])
                # It goes through the operations of a block before it goes into them: compare them without an order.
                known = lambda ops: sorted(json.dumps([o[0], o[2], o[3], o[5]]) for o in ops)  # noqa: E731
                self.assertEqual(known(new["ops"]), known(old["ops"]))
                if not old["errors"]:
                    link = lambda t: Counter((None if a is None else t["ops"][a][0], t["ops"][b][0], slot) for a, b, slot in t["edges"])  # noqa: E731
                    mine, its = link(new), link(dict(old, edges=[[a, b, slot] for a, _, b, slot in old["edges"]]))
                    self.assertEqual(mine.total(), its.total())
                    # In a region it does not always know what made a value: it says None then, and nothing else may differ.
                    self.assertEqual({k for k in its - mine if k[0] is not None}, set())

    def test_samples_against_the_current_parser(self):
        self.assertEqual(len(SAMPLES), 11)
        self.compare([os.path.join(FIXTURES, f) for f in SAMPLES])

    def test_larger_samples_against_the_current_parser(self):
        if not os.path.isdir(LAB):
            self.skipTest("the current pparse is not here")
        self.compare([os.path.join(LAB, f) for f in ("squeezenet.mlirbc", "resnet50.mlirbc", "jax_export.vhlo.mlirbc", "unregistered.v0.mlirbc", "locs.v2.mlirbc")])

    @unittest.skipUnless(os.path.isdir(OLD_TESTS), "needs the fixtures of the first pparse")
    def test_what_mlir_says_of_the_samples(self):
        with open(os.path.join(OLD_TESTS, "data", "mlir", "oracle.json")) as f:
            oracle = json.load(f)
        for name, want in oracle.items():
            if "ops" in want:
                with self.subTest(name):
                    ops = told(os.path.join(FIXTURES, "mlir-" + name[: -len(".mlirbc")].replace(".", "-") + ".mlirbc"))["ops"]
                    self.assertEqual([[o[0], o[3], o[5], set(o[4])] for o in ops], [[o["name"], o["num_results"], o["result_types"], set(o["attributes"])] for o in want["ops"]])

    def test_versions_4_and_6_say_the_same(self):
        old, new = (told(os.path.join(FIXTURES, "mlir-dense-v%d.mlirbc" % v))["ops"] for v in (4, 6))
        self.assertEqual(old, new)

    # ----- modules written here -----

    def tree(self, data):
        path = os.path.join(self.dir, "a.mlirbc")
        with open(path, "wb") as f:
            f.write(data)
        both(self, ["ns+mlir:"], [path], whole=True)
        return opened(path, "ns+mlir:")

    def of(self, r, root, kind):
        """The values of the nodes with that kind, in the order of the file."""
        here = [value(r, root)] if r.store.node(root).kind == kind else []
        return here + [v for c in r.store.children(root) for v in self.of(r, c, kind)]

    def test_regions_beside_each_other(self):
        """Their values have the same numbers in the file, but are not the same."""
        m = Module()
        f32, region = m.type(b"\x0b"), m.op
        body = lambda *more: block([f32], [region("t.use", [0, 1], [f32]), region("t.yield", [2], []), *more])  # noqa: E731
        loop = region("t.while", [0], [f32], [body(), body()])
        last = region("t.end", [1], [])
        r, root = self.tree(m.done(region("t.func", [], [], [block([f32], [loop, last])], isolated=True)))
        self.assertEqual(errors(r, root), [])
        got = [(v["name"], v["operands"], [x["value"] for x in v["results"]]) for v in self.of(r, root, "operation")]
        # 0 is the argument of the function, 1 the result of the loop; the bodies have 2 and 3, and 4 and 5.
        self.assertEqual(got, [("t.func", [], []), ("t.while", [0], [1]), ("t.use", [0, 1], [3]), ("t.yield", [2], []), ("t.use", [0, 1], [5]), ("t.yield", [4], []), ("t.end", [1], [])])
        self.assertEqual([[a["value"] for a in b["arguments"]] for b in self.of(r, root, "block")], [[0], [2], [4]])

    def test_blocks_that_follow_each_other(self):
        """Successors, a value of a block further on, and the orders of uses."""
        m = Module()
        i1 = m.type(b"\x01" + varint(1 << 2))
        first = block([i1, i1], [m.op("t.go", [2], [], successors=[1, 0])], uses=[(1, [1, 0])])
        second = block([i1], [m.op("t.two", [0], [i1, i1], uses=[(0, [2, 1, 0]), (1, [])]), m.op("t.one", [3], [i1], uses=[(0, [1])])])
        r, root = self.tree(m.done(m.op("t.f", [], [], [first + second], blocks=[2], isolated=True)))
        self.assertEqual(errors(r, root), [])
        ops = self.of(r, root, "operation")
        self.assertEqual([(v["operands"], v.get("successors")) for v in ops], [([], None), ([2], [1, 0]), ([0], None), ([3], None)])
        self.assertEqual(self.of(r, root, "block")[0]["arguments"][0]["type"], "i1")

    def test_values_of_attributes(self):
        m = Module()
        t = {k: m.type(v) for k, v in {"i1": b"\x01" + varint(1 << 2), "i8": b"\x01" + varint(8 << 2), "ui8": b"\x01" + varint(8 << 2 | 2), "i64": b"\x01" + varint(64 << 2), "i128": b"\x01" + varint(128 << 2), "i4": b"\x01" + varint(4 << 2),
                                       "f16": b"\x09", "f32": b"\x0b", "f64": b"\x0d", "bf16": b"\x07"}.items()}
        t = {k: varint(v) for k, v in t.items()}
        a = lambda code, *rest: m.attr(varint(code) + b"".join(rest))  # noqa: E731
        wants = [
            (a(8, t["i1"], b"\1"), True), (a(8, t["i8"], b"\xff"), -1), (a(8, t["ui8"], b"\xff"), 255), (a(8, t["i64"], svarint(-(1 << 62))), -(1 << 62)), (a(8, t["i64"], svarint(-(1 << 63))), -(1 << 63)),
            (a(8, t["i128"], varint(2), svarint(5), svarint(-1)), 5 - (1 << 64)), (a(9, t["f16"], svarint(0x3C00)), 1.0), (a(9, t["f16"], svarint(1)), 2.0**-24), (a(9, t["bf16"], svarint(0x4000)), 2.0),
            (a(9, t["f32"], svarint(struct.unpack("<i", struct.pack("<f", -1.5))[0])), -1.5), (a(9, t["f64"], svarint(struct.unpack("<q", struct.pack("<d", 0.1))[0])), 0.1),
            (a(5, varint(a(2, varint(m.string("a")))), varint(1), varint(a(4, varint(a(2, varint(m.string("b"))))))), "@a::@b"), (a(7), True), (a(6, t["i4"]), "i4"),
            (a(17, t["i64"], varint(2), varint(16), struct.pack("<2q", -3, 9)), [-3, 9]),
        ]
        text = m.attr(b"#x.y<1>\0", custom=False)
        name = m.attr(varint(2) + varint(m.string("n")))
        wants += [(a(0, varint(2), varint(text), varint(name)), ["#x.y<1>", "n"]), (a(1, varint(2), varint(name), varint(text), varint(name), varint(name)), {"n": "#x.y<1>"})]
        file = a(11, varint(name), varint(7), varint(8))
        wants += [(a(14, varint(name), varint(a(12, varint(1), varint(file)))), {"name": "n", "file": "n", "line": 7, "column": 8}), (a(15), None)]
        r, root = self.tree(m.done(m.op("t.f", [], [])))
        self.assertEqual(errors(r, root), [])
        got = {v["number"]: v["value"] for v in self.of(r, root, "attribute")}
        for n, want in wants:
            have = got[n]
            if isinstance(want, float):
                have = struct.unpack(*(("<d", struct.pack("<Q", have.bits)) if have.width == 64 else ("<f", struct.pack("<I", have.bits))))[0]
            self.assertEqual(have, want)

    def test_storage_of_tensors(self):
        m = Module()
        scalar = {k: m.type(v) for k, v in {"i1": b"\x01" + varint(1 << 2), "i4": b"\x01" + varint(4 << 2), "f32": b"\x0b", "f80": b"\x0f", "index": b"\x03"}.items()}
        scalar["complex"] = m.type(varint(9) + varint(scalar["f32"]))
        cases = [  # element, shape, bytes, what is said of it
            ("f32", [2, 3], 24, {"dtype": "F32"}), ("f32", [2, 3], 4, {"dtype": "F32", "splat": True}), ("i1", [10], b"\x0d\x03", {"dtype": "BOOL", "bits": True}), ("i1", [10], b"\xff", {"dtype": "BOOL", "splat": True}),
            ("i1", [], b"\xff", {"dtype": "BOOL"}), ("i4", [3], b"\1\2\x0f", {}), ("index", [2], 16, {"dtype": "I64"}), ("complex", [2], 16, {"dtype": "C64"}), ("f32", [0], 0, {"dtype": "F32"}),
            ("f32", [2], 5, {"dtype": "F32", "error": True}), ("f80", [2], 20, {}), ("f32", [2, -1], 8, {"dtype": "F32", "error": True}), ("f32", [1 << 40, 1 << 40], 8, {"dtype": "F32", "error": True}),
        ]
        for element, shape, data, _ in cases:
            data = bytes(data) if isinstance(data, int) else data
            ty = m.type(varint(13) + varint(len(shape)) + b"".join(map(svarint, shape)) + varint(scalar[element]))
            m.attr(varint(18) + varint(ty) + varint(len(data)) + data)
        m.attr(b'#stream.parameter.named<"mod\\"el"::"a.b"> : tensor<4x?xi8>\0', custom=False)
        r, root = self.tree(m.done(m.op("t.f", [], [])))
        found = [n for n in r.store.children(root) if r.store.node(n).kind == "tensor"]
        self.assertEqual(len(found), len(cases) + 1)
        for n, (element, shape, data, want) in zip(found, cases):
            v = value(r, n)
            self.assertEqual(v["shape"], [d if d >= 0 else None for d in shape])
            have = {k: v[k] for k in ("dtype", "splat", "bits") if k in v}
            self.assertEqual(dict(have, **({"error": True} if errors(r, n) else {})), want, (element, shape))
            if not isinstance(data, int):
                self.assertEqual(b"".join(r.pieces(r.store.node(n).span)), data)
        self.assertEqual({k: v for k, v in value(r, found[-1]).items() if k != "attribute"}, {"name": "a.b", "scope": 'mod"el', "source": "external", "type": "tensor<4x?xi8>", "element": "i8", "dtype": "I8", "shape": [4, None]})
        shown = {v["number"]: v["value"].get("values") for v in self.of(r, root, "attribute") if isinstance(v.get("value"), dict)}
        self.assertEqual(shown[2], [bool(0x30D >> i & 1) for i in range(10)])
        self.assertEqual((shown[3], shown[5], shown[8]), ([True] * 10, [1, 2, -1], []))

    def test_entries_that_lead_to_each_other(self):
        """An attribute in itself, and lists of lists that would be shown a billion times."""
        m = Module()
        m.attr(varint(0) + varint(1) + varint(0))
        for i in range(12):
            m.attr(varint(0) + varint(40) + varint(i) * 40)
        ty = m.type(varint(15) + varint(2) + varint(0) + varint(0))
        r, root = self.tree(m.done(m.op("t.f", [], [], attributes=12)))
        self.assertEqual(errors(r, root), [])
        self.assertLess(max(len(json.dumps(v)) for v in self.of(r, root, "attribute")), 50_000)
        self.assertLess(len(self.of(r, root, "type")[ty]["type"]), 50_000)

    def test_damage(self):
        good = Module()
        f32 = good.type(b"\x0b")
        cases = {
            "an operand is not a value of the regions around it": lambda m: m.op("t.f", [], [], [block([f32], [m.op("t.a", [7], [])])], isolated=True),
            "a region has more values than it says": lambda m: m.op("t.f", [], [], [block([f32], [m.op("t.a", [], [f32])])], isolated=True, values=[1]),
            "a region has fewer values than it says": lambda m: m.op("t.f", [], [], [block([f32], [m.op("t.a", [], [])])], isolated=True, values=[3]),
            "the IR is damaged": lambda m: b"\x81\x81" + m.op("t.f", [], []),
            "operations are nested too deeply": lambda m: nest(m, 60),
        }

        def nest(m, n):
            out = m.op("t.f", [], [])
            for _ in range(n):
                out = m.op("t.f", [], [], [block([], [out])])
            return out

        for message, make in cases.items():
            with self.subTest(message):
                m = Module()
                m.type(b"\x0b")
                r, root = self.tree(m.done(make(m)))
                self.assertIn(message, str(errors(r, root)))
        head = b"ML\xefR\x0dtest\0"
        for data, code in ((head + b"\x7f\x05ab", "malformed"), (head + b"\x81\x03\x07\1", "malformed"), (head + b"\x81\x03\x11\0\0\0\0\0\0\0", "malformed"), (head + b"\x01" + varint(1 << 60) + b"x", "malformed"), (head + b"\x01\x03\1\x01\x03\1", "malformed"),
                           (b"ML\xefR\x13test\0", "unsupported"), (b"module @m {}", "unsupported"), (b"ML\xefR\x0d" + b"x" * 2000, "malformed"), (head, "truncated"), (head + b"\x01\x05\1", "truncated"), (head + b"\x01\x03\1", "truncated")):
            with self.subTest(data[:20]):
                r, root = self.tree(data)
                self.assertIn(code, str(errors(r, root)).lower())


if __name__ == "__main__":
    unittest.main()
