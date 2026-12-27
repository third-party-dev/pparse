"""Which files belong together (spec/hunting.md, "Relating findings"): the shared lists on both hosts, natively and in WASM, and the groups of the same
files in a folder, a ZIP and a TAR."""

import importlib.util
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile

from tests import PYPATH, TARGET
from tests.test_hunt_buried import BURY, MISSING
from tests.test_hunt_inside import tarred, zipped
from tests import test_hunt_report
from tests.test_two_host import rust_binary
from thirdparty.pparse import cbor

V2 = {"zarr_format": 2, "shape": [2], "chunks": [2], "dtype": "|u1", "compressor": None, "fill_value": 0, "filters": None, "order": "C"}


class Lists(unittest.TestCase):
    def setUp(self):
        with open(os.path.join(test_hunt_report.SPEC, "vectors", "relate.json")) as f:
            self.vectors = json.load(f)
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.path = os.path.join(d.name, "list")
        for kind, file in ("native", ("release", "libpparse_plugin_hunt.so")), ("wasm", ("wasm32v1-none", "release", "pparse_plugin_hunt.wasm")):
            if os.path.exists(os.path.join(TARGET, *file)):
                os.mkdir(os.path.join(d.name, kind))
                shutil.copy(os.path.join(TARGET, *file), os.path.join(d.name, kind))

    def commands(self):
        # Only this one: a host compiles every WASM plugin in a folder.
        native, wasm = (os.path.join(os.path.dirname(self.path), kind) for kind in ("native", "wasm"))
        python, rust = [sys.executable, "-m", "thirdparty.pparse"], rust_binary()
        pairs = [(python, native)]
        if importlib.util.find_spec("wasmtime") and os.path.exists(wasm):
            pairs.append((python, wasm))
        if rust:
            pairs += [([rust], p) for _, p in pairs]
        return [[*h, "parse", self.path, "--parser", "relate", "--dump", "json", "--plugins", p] for h, p in pairs]

    def run_on(self, rows):
        def made(v):
            return bytes.fromhex(v["hex"]) if isinstance(v, dict) else [made(i) for i in v] if isinstance(v, list) else v

        with open(self.path, "wb") as f:
            f.write(b"".join(cbor.encode(made(r)) for r in rows))
        return [subprocess.run(c, capture_output=True, env={**os.environ, "PYTHONPATH": PYPATH}) for c in self.commands()]

    @unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_hunt.so")), "build the release plugins")
    def test_the_shared_lists(self):
        for case in self.vectors["cases"]:
            for r in self.run_on(case["rows"]):
                with self.subTest(case["name"], args=r.args[:3]):
                    self.assertEqual((r.returncode, r.stderr), (0, b""))
                    self.assertEqual([row[8] for kind, *rows in json.loads(r.stdout) if kind == "node" for row in rows if row[4] == "group"], case["groups"])

    @unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_hunt.so")), "build the release plugins")
    def test_what_is_not_a_list(self):
        for rows in self.vectors["invalid"]:
            for r in self.run_on(rows):
                self.assertIn(b"not a list of findings", r.stdout + r.stderr)


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Folders(test_hunt_report.Base):
    def groups(self, *args):
        """[(format, anchor's name, by, names of the members, missing, outside)]"""
        out = self.records(*args)
        names = {r["id"]: r["name"] for r in out if "name" in r}
        folders = {r["id"]: (r["name"], r.get("parent")) for r in out if r["record"] == "folder"}
        parents = {r["id"]: r.get("parent") for r in out if "id" in r}

        def path(i):
            name, up = names[i], parents[i]
            while up in folders and folders[up][1] is not None:
                name, up = folders[up][0] + "/" + name, folders[up][1]
            return name.removeprefix("./")

        return [(r["format"], path(r["anchor"]), r["by"], sorted(map(path, r.get("members", []))), r.get("missing"), r.get("outside")) for r in out if r["record"] == "group"]

    def test_a_folder_and_the_same_in_archives(self):
        group = {"zarr_format": 3, "node_type": "group", "attributes": {}}
        array = {"zarr_format": 3, "node_type": "array", "shape": [2, 2], "data_type": "uint8", "chunk_grid": {"name": "regular", "configuration": {"chunk_shape": [1, 2]}},
                 "chunk_key_encoding": {"name": "default", "configuration": {"separator": "/"}}, "codecs": [{"name": "bytes"}], "fill_value": 0, "attributes": {}}
        files = [("t/c/0/0", b"ab"), ("t/c/1/0", b"cd"), ("t/zarr.json", json.dumps(array).encode()), ("u/.zarray", json.dumps(V2).encode()), ("u/0", b"xy"), ("u/notes.txt", b"n"), ("zarr.json", json.dumps(group).encode())]
        want = [("zarr", "t/zarr.json", ["pattern"], ["t/c/0/0", "t/c/1/0"], None, None), ("zarr", "u/.zarray", ["pattern"], ["u/0"], None, None)]
        for name, data in files:
            self.file(name, data)
        self.assertEqual(self.groups(self.top), want)
        self.assertEqual(self.groups(self.file("../a.zip", zipped(files))), want)
        self.assertEqual(self.groups(self.file("../b.zip", zipped(files[::-1], zipfile.ZIP_STORED))), want)
        self.assertEqual(self.groups(self.file("../a.tar", tarred([("./" + n, d) for n, d in files]))), want)
        self.assertIn("  group: t/zarr.json: zarr, with 2 files\n", self.hunt(self.top))
        self.assertIn("# group: u/.zarray: zarr, with 1 file\n", self.hunt(self.top, "--as", "list"))

    def test_two_folders(self):
        """Each folder that is named is one, and files that are named are none."""
        for d in "ab":
            self.file(d + "/.zarray", json.dumps(V2).encode())
            self.file(d + "/0", b"xy")
        a, b = (os.path.join(self.top, d) for d in "ab")
        self.assertEqual([g[1] for g in self.groups(a, b)], [".zarray", ".zarray"])
        self.assertEqual([r["parent"] for r in self.records(a, b) if r["record"] == "group"], ["1", "4"])
        self.assertEqual(self.groups(os.path.join(a, ".zarray"), os.path.join(a, "0")), [])

    def test_a_copy_is_what_the_first_is(self):
        one = json.dumps(V2).encode()
        z = zipped([("a/.zarray", one), ("a/0", b"1"), ("b/.zarray", one), ("b/0", b"2")])
        self.assertEqual([g[1] for g in self.groups(self.file("x.zip", z))], ["a/.zarray", "b/.zarray"])


if __name__ == "__main__":
    unittest.main()
