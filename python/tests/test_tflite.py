"""The tensors of a TFLite model by name, with data inside the flatbuffer, after it and in another file, against the
current pparse's view (read only, in its own process): on models made here, and on real ones in the directory
``$PPARSE_TFLITE_MODELS`` names."""

import glob
import hashlib
import json
import os
import struct
import subprocess
import sys
import tempfile
import unittest

from tests import ALONE, FIXTURES, LEGACY, PYPATH, TARGET
from tests.test_truncation import registry
from thirdparty.pparse import msg
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store
from thirdparty.pparse.unipath import Resolver, UnipathError

sys.path.insert(0, os.path.join(FIXTURES, "generators"))
from fixtures_tflite import FB, buffer_table, string, subgraph_table, table, tables, tensor_table, tiny_tflite, u32, u64  # noqa: E402

OLD = os.path.join(LEGACY, "src")
OLD_SCRIPT = """
import hashlib, json, sys
from thirdparty.pparse.view.tflite import TFLite
v = TFLite().open_fpath(sys.argv[1])
out = []
for i, sg in enumerate(v.subgraphs()):
    for t in sg.tensors:
        ref = t.data_ref()
        data = hashlib.sha256(bytes(t.get_data_bytes())).hexdigest() if ref["kind"] in ("inline", "external-offset") and ref["length"] else None
        out.append([t.name, i, t.index, t.type_id, [int(d) for d in t.get_shape()], t.buffer_index, t.nbytes, bool(t.sparsity), data])
print(json.dumps(out))
"""


class Model:
    def __init__(self, path, config=Config()):
        reg = registry()
        plugins, failed = reg.plugin_set()
        assert not failed, failed
        self.store, self.sources = Store(), SourceSet()
        self.path, self.config = path, config
        self.driver = Driver(self.store, plugins, self.sources, ScanPolicy(), config)

        def open_file(p):
            sid = self.sources.add_file(self.store, p)
            return sid, self.sources.length(sid)

        self.resolver = Resolver(self.driver, open_file)
        self.root = self.resolver.node(path, "ns+tflite:/")
        self.driver.load_all(self.root)

    def tensors(self):
        """The nodes' values, with the tensor's bytes, if they are in this file."""
        out = []
        for n in self.store.children(self.store.children(self.root)[1]):
            v = self.store.node(n)
            data = b"".join(self.resolver.pieces(v.span)) if v.span else None
            out.append(dict(v.value.pairs, data=data))
        return out

    def bytes(self, part):
        return b"".join(self.resolver.pieces(self.resolver.data(self.resolver.resolve(self.path, part))))


def old(path):
    if not os.path.isdir(OLD):
        return None
    r = subprocess.run([sys.executable, *ALONE, "-c", OLD_SCRIPT, path], capture_output=True, env=dict(os.environ, PYTHONPATH=OLD), timeout=300, cwd=os.path.dirname(path))
    return json.loads(r.stdout) if r.returncode == 0 else None


def model(subgraphs, buffers, **more):
    return FB().build({0: u32(3), 2: tables(subgraphs), 4: tables(buffers), **{int(k[1:]): v for k, v in more.items()}})


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_flatbuffers.so")), "needs the release plugins")
class Tensors(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="pparse-tflite-")
        self.addCleanup(tmp.cleanup)
        self.tmp = tmp.name

    def file(self, data, name="m.tflite"):
        path = os.path.join(self.tmp, name)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def compare(self, path, wrong=()):
        want = old(path)
        if want is None:
            self.skipTest("the old pparse is not importable")
        m = Model(path)
        have = m.tensors()
        got = [[t["name"], t["subgraph"], t["index"], t["tflite_type"], t["shape"], t["buffer"], t["nbytes"], t.get("sparse", False), hashlib.sha256(t["data"]).hexdigest() if t["data"] else None]
               for t in have]
        self.assertEqual(got, want)
        self.assertEqual([t["error"] for t in have if "error" in t], list(wrong))
        return have

    def test_against_the_old_view(self):
        have = self.compare(self.file(tiny_tflite()), ["the data does not have the size of the tensor"])  # 3 of 4 bits, in 16 bytes
        by = {(t["subgraph"], t["name"]): t for t in have}
        self.assertEqual((by[0, "w"]["dtype"], by[0, "w"]["data"]), ("F32", struct.pack("<4f", 1, 2, 3, 4)))
        self.assertEqual((by[0, "x"]["data"], len(have)), (None, 11))
        self.compare(self.file(tiny_tflite(external=False, appended_zip=False)))

    @unittest.skipUnless(os.environ.get("PPARSE_TFLITE_MODELS"), "needs real models")
    def test_real_models(self):
        paths = sorted(glob.glob(os.path.join(os.environ["PPARSE_TFLITE_MODELS"], "*.tflite")))
        self.assertTrue(paths)
        for path in paths:
            with self.subTest(os.path.basename(path)):
                have = self.compare(path)
                print("\n%s: %d tensors, %d with data" % (os.path.basename(path), len(have), sum(t["data"] is not None for t in have)), file=sys.stderr)

    def test_data_after_the_flatbuffer(self):
        def build(offset, size=8):
            return model([subgraph_table("g", [tensor_table("a", [2], buffer=1), tensor_table("b", [], buffer=2)], [], [], [
                table({}), table({9: u64(offset + 8), 10: u64(4)})])],
                [buffer_table(), buffer_table(offset=offset, size=size), buffer_table(offset=1, size=0)])

        n = len(build(1 << 20))
        path = self.file(build(n) + b"weights!opts")
        m = Model(path)
        self.assertEqual([t["data"] for t in m.tensors()], [b"weights!", None])
        self.assertEqual(m.bytes("ns+tflite:/a"), b"weights!")
        self.assertEqual(m.bytes("ns+tflite:/buffers/1"), b"weights!")
        self.assertEqual(m.bytes("ns+tflite:/subgraphs/0/operators/1"), b"opts")
        # The offsets count from the start of the model, wherever that is.
        whole = self.file(b"x" * 100 + build(n) + b"weights!opts", "inside")
        r = m.resolver
        part = "dat+slice:/?offset=100&length=%d" % (n + 12)
        self.assertEqual(b"".join(r.pieces(r.data(r.resolve(whole, part, "ns+tflite:/a")))), b"weights!")
        # Not all there.
        m = Model(self.file(build(n) + b"weig", "cut.tflite"))
        a, b = m.store.children(m.store.children(m.root)[1])
        self.assertEqual([e.message for _, e in m.store.errors(a)], ["the data is not all inside the file"])
        self.assertEqual((m.store.node(a).span.length, m.store.errors(b)), (8, []))

    def test_data_in_another_file(self):
        def tensor(name, ext):
            return table({0: tensor_table(name, [2]).value[0], 3: string(name), 10: u32(ext)})

        self.file(b"--external", "w.bin")
        external = lambda i, group, offset, length: table({0: u32(i), 1: u32(group), 2: u64(offset), 3: u64(length)})
        path = self.file(model([subgraph_table("g", [tensor("a", 7), tensor("b", 9), tensor("c", 8)], [], [], [])], [buffer_table()],
                               _8=tables([table({0: string("no")}), table({0: string("w.bin")})]), _9=tables([external(7, 1, 2, 8), external(8, 0, 0, 8)])))
        m = Model(path)
        a, b, c = m.tensors()
        self.assertEqual((a["location"], a["offset"], a["length"], a.get("error")), ("w.bin", 2, 8, None))
        self.assertEqual(b["error"], "its external buffer is not there")
        self.assertEqual(m.bytes("ns+tflite:/a"), b"external")
        with self.assertRaisesRegex(UnipathError, "No such file"):
            m.bytes("ns+tflite:/c")

    def test_names(self):
        path = self.file(tiny_tflite())
        m = Model(path)
        find = lambda part: dict(m.store.node(m.resolver.resolve(path, "ns+tflite:/" + part).node).value.pairs)
        self.assertEqual((find("a")["subgraph"], find("a?id.subgraph=1")["subgraph"], find("a?id.occurrence=1")["subgraph"]), (2, 1, 1))
        self.assertEqual(m.bytes("ns+tflite:/w?is.size=16"), struct.pack("<4f", 1, 2, 3, 4))
        self.assertEqual(m.bytes("ns+tflite:/description"), b"pparse tiny")

    def test_entries_that_are_wrong(self):
        path = self.file(model([subgraph_table("g", [tensor_table("big", [1 << 30] * 3, buffer=0), tensor_table("size", [3], buffer=1), tensor_table("type", [3], 99),
                                                     tensor_table("none", [3], buffer=5), tensor_table("open", [-1, 3])], [], [], [])], [buffer_table(), buffer_table(b"12")]))
        self.assertEqual([t.get("error") for t in Model(path).tensors()], ["the tensor is too large", "the data does not have the size of the tensor", "the size of this type is not known",
                                                                          "its buffer is not there", None])

    def test_many_tensors_in_every_mode(self):
        long = "n" * 300
        path = self.file(model([subgraph_table("e", [], [], [], []), subgraph_table("g", [tensor_table("%s%d" % (long * (i % 7 == 0), i), [1] * (i % 20)) for i in range(200)], [], [], []), subgraph_table("h", [tensor_table("z", [1])], [], [], [])], [buffer_table()]))
        slow = Config(reuse_contexts=False, budget=msg.Budget(1, 1 << 20, 1 << 24))
        a, b = Model(path), Model(path, slow)
        self.assertEqual(a.store.dump(), b.store.dump())
        names = [t["name"] for t in a.tensors()]
        self.assertEqual((len(names), names[0], names[150], names[-1]), (201, long + "0", "150", "z"))

    def test_both_hosts(self):
        rust = os.path.join(TARGET, "release", "pparse")
        if not os.path.exists(rust):
            self.skipTest("needs the release host")
        registry()
        from tests.test_truncation import _REG

        path = self.file(tiny_tflite())
        for part in ("w", "a?id.subgraph=1", "buffers/3", "nothing"):
            for more in ([], ["--bytes"]):
                runs = [subprocess.run([*cmd, "get", path, "ns+tflite:/" + part, "--plugins", _REG["d"], *more], capture_output=True, env=dict(os.environ, PYTHONPATH=PYPATH))
                        for cmd in ([rust], [sys.executable, "-m", "thirdparty.pparse"])]
                self.assertEqual(*[(r.returncode, r.stdout, r.stderr) for r in runs], (part, more))


if __name__ == "__main__":
    unittest.main()
