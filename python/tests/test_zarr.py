"""The metadata of Zarr: what is said about an array, and what is refused and why. The chunks are read by yanntnxt's tests."""

import json
import os
import tempfile
import unittest

from tests import FIXTURES
from tests.test_formats import both, errors, nodes, opened

V2 = {"zarr_format": 2, "shape": [5, 7], "chunks": [2, 3], "dtype": "<f4", "order": "C", "filters": None, "fill_value": 0, "compressor": None}
V3 = json.load(open(os.path.join(FIXTURES, "zarr", "zarr.json")))
ZSTD = {"name": "zstd", "configuration": {"level": 1}}
BYTES = {"name": "bytes", "configuration": {"endian": "little"}}


class Zarr(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.dir = d.name

    def parse(self, name, doc):
        path = os.path.join(self.dir, name)
        with open(path, "wb") as f:
            f.write(doc if isinstance(doc, bytes) else json.dumps(doc).encode())
        r, root = opened(path, "ns+zarr:/")
        both(self, ["ns+zarr:/"], [path], whole=True)
        return r, root, [v for v, _ in nodes(r, root, "tensor")]

    def has(self, got, **want):
        self.assertEqual({k: got.get(k) for k in want}, want)

    def test_version_2(self):
        r, root, (t,) = self.parse(".zarray", V2)
        self.assertFalse(errors(r, root))
        self.has(t, name="data", folder="", dtype="F32", shape=[5, 7], chunks=[2, 3], key="{0}.{1}", compression=None, order=None)
        _, _, (t,) = self.parse(".zarray", dict(V2, dtype=">i2", order="F", dimension_separator="/", compressor={"id": "zstd", "level": 1}))
        self.has(t, dtype="I16", byte_order="big", order="F", key="{0}/{1}", compression=["zstd"])

    def test_version_3(self):
        _, _, (t,) = self.parse("zarr.json", dict(V3, codecs=[BYTES, ZSTD]))
        self.has(t, dtype="I16", shape=[3, 4], chunks=[3, 2], key="c/{0}/{1}", fill=-7, compression=["zstd"])

    def test_a_codec_of_bytes_is_only_named(self):
        """Who reads the chunks knows whether it can decode them."""
        r, root, (t,) = self.parse("zarr.json", dict(V3, codecs=[BYTES, {"name": "crossword"}]))
        self.has(t, compression=["crossword"])
        self.assertFalse([e for n in r.store.children(root) for e in errors(r, n)])

    def test_consolidated(self):
        doc = {"zarr_consolidated_format": 1, "metadata": {".zgroup": {"zarr_format": 2}, "a/.zarray": V2, "b/c/.zarray": V2, "a/.zattrs": {"x": 1}}}
        _, _, ts = self.parse(".zmetadata", doc)
        self.assertEqual([t["folder"] for t in ts], ["a", "b/c"])

    def test_what_is_refused(self):
        for name, doc, code in (
            (".zarray", dict(V2, filters=[{"id": "delta"}]), "unsupported"),
            (".zarray", {k: v for k, v in V2.items() if k != "shape"}, "malformed"),
            (".zarray", dict(V2, chunks=[2]), "malformed"),
            (".zarray", dict(V2, chunks=[0, 3]), "malformed"),
            (".zarray", dict(V2, dtype="|O"), "unsupported"),
            ("zarr.json", dict(V3, codecs=[]), "unsupported"),
            ("zarr.json", dict(V3, codecs=[{"name": "crossword"}]), "unsupported"),
            ("zarr.json", dict(V3, storage_transformers=[{"name": "x"}]), "unsupported"),
            ("zarr.json", dict(V3, zarr_format=4), "unsupported"),
            ("zarr.json", b"[1, 2]", "malformed"),
        ):
            with self.subTest(doc=str(doc)[:200]):
                r, root, ts = self.parse(name, doc)
                self.assertIn(code, [c for n in [root, *r.store.children(root)] for c, _ in errors(r, n)])


if __name__ == "__main__":
    unittest.main()
