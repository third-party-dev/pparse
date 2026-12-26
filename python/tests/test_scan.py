"""`pparse scan DIR` on the Rust host (yannt-z1iz): every file under a directory, a store per file, a memory cap per store that holds
(a level that would go over it is not kept), the same lines with any number of jobs, and multi-GB models scanned in little memory."""

import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest

from tests import FIXTURES, PYPATH, has_plugins
from tests.cases import SCAN, SCAN_DEEP
from tests.test_http import RUST, registry_dir

FILES = list(SCAN)
#: Models of some GiB, where there is a parser for them.
BIG = ["big/three.safetensors", "big/five.safetensors"] if has_plugins("safetensors") else []


def sparse_safetensors(path, gib, tensors=400):
    """A safetensors file of `gib` GiB whose data is a hole: the header is real, the weights read as zeros and take no disk."""
    table, at = {}, 0
    size = (gib << 30) // tensors // 4 * 4
    for i in range(tensors):
        table["layer%03d.weight" % i] = {"dtype": "F32", "shape": [size // 4], "data_offsets": [at, at + size]}
        at += size
    head = json.dumps(table, separators=(",", ":")).encode()
    head += b" " * (-len(head) % 8)
    with open(path, "wb") as f:
        f.write(struct.pack("<Q", len(head)) + head)
        f.truncate(8 + len(head) + at)


@unittest.skipUnless(os.path.exists(RUST), "needs the release host")
class Scan(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.dir = tempfile.mkdtemp()
        for name in FILES:
            os.makedirs(os.path.join(cls.dir, os.path.dirname(name)), exist_ok=True)
            shutil.copyfile(os.path.join(FIXTURES, name), os.path.join(cls.dir, name))
        os.makedirs(os.path.join(cls.dir, "big"))
        for name, gib in zip(BIG, (3, 5)):
            sparse_safetensors(os.path.join(cls.dir, name), gib)
        with open(os.path.join(cls.dir, "notes.unknown"), "wb") as f:
            f.write(b"nothing a plugin knows")

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.dir)

    def scan(self, *args):
        r = subprocess.run([RUST, "scan", self.dir, "--plugins", registry_dir(), *args], capture_output=True, timeout=600)
        self.assertEqual((r.returncode, r.stderr), (0, b""))
        *lines, summary = r.stdout.decode().splitlines()
        rows = {l.split("\t")[0]: l.split("\t")[1:] for l in lines}
        return rows, dict(kv.split("=") for kv in summary.split())

    def test_every_file_whole(self):
        rows, summary = self.scan()
        self.assertEqual(summary["files"], str(len(FILES + BIG) + 1))
        self.assertEqual(rows["notes.unknown"][:2], ["-", "unidentified"])
        for name in FILES + BIG:
            self.assertEqual(rows[name][1:2] + rows[name][4:], ["done", "all"], name)
        # 400 tensors of a 5 GiB model: the header is read, not the weights.
        self.assertEqual(len({rows[name][2] for name in BIG}), min(len(BIG), 1))
        self.assertLess(int(summary["peak_rss_kib"]), 256 << 10)

    def test_jobs_change_nothing(self):
        one, _ = self.scan()
        four, summary = self.scan("--jobs", "4")
        self.assertEqual((one, summary["jobs"]), (four, "4"))

    def test_a_cap_that_holds(self):
        whole, _ = self.scan()
        cap = 40000
        rows, summary = self.scan("--memory-cap", str(cap))
        capped = 0
        for name, (parser, state, nodes, held, depth) in rows.items():
            with self.subTest(name=name):
                if state == "over the cap at its root":
                    self.assertGreater(int(held), cap)
                    continue
                self.assertLessEqual(int(held), cap)
                if state == "capped":
                    capped += 1
                    self.assertLess(int(nodes), int(whole[name][2]))
                    self.assertNotEqual(depth, "all")
                else:
                    self.assertEqual(rows[name], whole[name])
        self.assertGreaterEqual(capped, 1)
        self.assertLessEqual(int(summary["peak_footprint"]), cap)
        self.assertEqual(int(summary["over_cap"]), sum(r[1] == "over the cap at its root" for r in rows.values()))

    def test_a_depth_with_a_cap(self):
        rows, _ = self.scan("--memory-cap", "100000000", "--depth", "1")
        self.assertEqual(rows[SCAN_DEEP][1:2] + rows[SCAN_DEEP][4:], ["done", "1"])

    def test_the_python_host_prints_the_same(self):
        """But for the bytes that a store holds (yannt-x97u)."""
        env = dict(os.environ, PYTHONPATH=PYPATH)
        want = [l.split("\t") for l in subprocess.run([RUST, "scan", self.dir, "--plugins", registry_dir()], capture_output=True).stdout.decode().splitlines()[:-1]]
        for more in ((), ("--jobs", "3")):
            r = subprocess.run([sys.executable, "-m", "thirdparty.pparse", "scan", self.dir, "--plugins", registry_dir(), *more], capture_output=True, env=env, timeout=600)
            self.assertEqual((r.returncode, r.stderr), (0, b""))
            *lines, summary = r.stdout.decode().splitlines()
            self.assertEqual([l.split("\t") for l in lines], [[c if i != 4 else "-" for i, c in enumerate(l)] for l in want])
            self.assertIn("files=%d jobs=%s " % (len(FILES + BIG) + 1, more[1] if more else "1"), summary)
        r = subprocess.run([sys.executable, "-m", "thirdparty.pparse", "scan", self.dir, "--memory-cap", "1000"], capture_output=True, env=env)
        self.assertEqual((r.returncode, b"needs the Rust host" in r.stderr), (2, True))


if __name__ == "__main__":
    unittest.main()
