"""7z and RAR: archives of the 7z tool and of the small writers of the old pparse, on both hosts."""

import gzip
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
import unittest

from tests import FIXTURES, PYPATH
from tests.test_truncation import registry
from tests.test_two_host import rust_binary

TOOL = shutil.which("7z") or shutil.which("7za")
rng = random.Random(11)
WORDS = [bytes(rng.randrange(97, 123) for _ in range(rng.randrange(2, 9))) for _ in range(300)]


def text(n):
    return b" ".join(rng.choice(WORDS) for _ in range(n))


with open(sys.executable, "rb") as _f:
    _f.seek(1 << 20)
    CODE = _f.read(400000)
FILES = {"a.txt": text(4000), "dir/b.txt": text(20000), "dir/code.bin": CODE, "noise.bin": rng.randbytes(50000), "empty": b"", "zeros": bytes(300000), "naïve ☃.txt": text(50)}
with open(os.path.join(FIXTURES, "model.safetensors"), "rb") as _f:
    FILES["model.safetensors"] = _f.read()


class Archives(unittest.TestCase):
    def setUp(self):
        registry()
        from tests.test_truncation import _REG

        if rust_binary() is None:
            self.skipTest("the Rust host cannot be built here")
        self.plugins = _REG["d"]
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.dir = d.name

    def run_host(self, host, *args):
        cmd = [rust_binary()] if host == "rust" else [sys.executable, "-m", "thirdparty.pparse"]
        return subprocess.run(cmd + list(args) + ["--plugins", self.plugins], capture_output=True, env=dict(os.environ, PYTHONPATH=PYPATH))

    def same(self, *args):
        """What both hosts say, which has to be the same."""
        a, b = (self.run_host(h, *args) for h in ("rust", "python"))
        self.assertEqual((a.returncode, a.stdout, a.stderr), (b.returncode, b.stdout, b.stderr), args)
        return a

    def tree(self, path, *more):
        self.same("parse", path, "--dump", "bin")
        return self.same("parse", path, *more)

    def members(self, path, driver, files):
        for name, data in files.items():
            with self.subTest(member=name):
                r = self.run_host("rust", "get", "%s#ns+%s:/%s" % (path, driver, name), "--bytes")
                self.assertEqual((r.returncode, r.stderr, r.stdout == data), (0, b"", True))


class Nested(Archives):
    def test_the_limit_of_a_parse(self):
        """Rule 53: 16 derived sources from one another. Only a hunt allows one more, in both hosts."""
        data = b"hello"
        for _ in range(20):
            data = gzip.compress(data, mtime=0)
        path = os.path.join(self.dir, "deep.gz")
        with open(path, "wb") as f:
            f.write(data)
        out = self.tree(path).stdout
        self.assertEqual(len([line for line in out.splitlines() if line.lstrip().startswith(b"data @")]), 16)
        self.assertIn(b"archives nest too deep", out)


@unittest.skipUnless(TOOL, "needs the 7z tool")
class SevenZip(Archives):
    def pack(self, *options, files=FILES):
        d = tempfile.mkdtemp(dir=self.dir)
        for name, data in files.items():
            os.makedirs(os.path.dirname(os.path.join(d, name)), exist_ok=True)
            with open(os.path.join(d, name), "wb") as f:
                f.write(data)
        path = d + ".7z"
        r = subprocess.run([TOOL, "a", "-bd", *options, path, "."], cwd=d, capture_output=True)
        return path if r.returncode == 0 else None

    def test_every_method(self):
        for options in ([], ["-m0=lzma"], ["-m0=lzma2", "-mx=1", "-ms=off"], ["-m0=ppmd"], ["-m0=ppmd:mem=64k:o=6"], ["-m0=ppmd:mem=2k:o=32"], ["-m0=bzip2"], ["-m0=deflate"], ["-m0=copy"],
                        ["-m0=bcj", "-m1=lzma"], ["-m0=delta:4", "-m1=lzma2"], ["-m0=arm64", "-m1=lzma2"], ["-m0=ppc", "-m1=bzip2"], ["-mhc=off"], ["-m0=lzma2", "-ms=2f"]):
            path = self.pack(*options)
            if path is None:
                continue  # not a method of this 7z
            with self.subTest(options=options):
                r = self.tree(path)
                self.assertEqual((r.returncode, r.stderr), (0, b""), r.stdout[-2000:])
                self.assertNotIn(b"! ", r.stdout)
                self.assertIn(b"safetensors", r.stdout)
                self.members(path, "7z", FILES)

    def test_small_steps(self):
        """The state is saved after each step, so the archives are small."""
        few = {"a.txt": text(60), "b/c.bin": CODE[:300], "model.safetensors": FILES["model.safetensors"]}
        for options in (["-m0=lzma:d=4k"], ["-m0=ppmd:mem=64k:o=4"], ["-m0=copy", "-ms=off", "-mhc=off"], ["-m0=bcj", "-m1=lzma2:d=4k"]):
            path = self.pack(*options, files=few)
            with self.subTest(options=options):
                want = self.same("parse", path, "--dump", "bin").stdout
                self.assertEqual(self.same("parse", path, "--dump", "bin", "--budget", "1", "--fresh-contexts").stdout, want)

    def test_what_is_not_supported(self):
        for options, why in ((["-m0=bcj2", "-m1=lzma", "-m2=lzma", "-m3=lzma", "-mb0:1", "-mb0s1:2", "-mb0s2:3"], b"BCJ2"), (["-m0=deflate64"], b"Deflate64"), (["-psecret"], b"encrypted"), (["-psecret", "-mhe=on"], b"the header is encrypted")):
            path = self.pack(*options)
            with self.subTest(options=options):
                self.assertIsNotNone(path)
                self.assertIn(why, self.tree(path).stdout)

    def test_no_files(self):
        path = os.path.join(self.dir, "none.7z")
        with open(path, "wb") as f:
            f.write(bytes.fromhex("377abcaf271c00048d9bd50f0000000000000000000000000000000000000000"))
        self.assertEqual(self.tree(path).returncode, 0)

    def test_damage(self):
        """A byte that is wrong gives an error or nothing, and the same on both hosts."""
        few = {k: v[:3000] for k, v in FILES.items() if k != "zeros"}
        for options in ([], ["-m0=ppmd", "-mhc=off"], ["-m0=copy", "-mhc=off"]):
            with open(self.pack(*options, files=few), "rb") as f:
                good = f.read()
            for k in range(25):
                bad = bytearray(good)
                at = rng.randrange(len(bad)) if k % 2 else len(bad) - 1 - rng.randrange(min(400, len(bad)))
                bad[at] ^= 1 << rng.randrange(8)
                if k % 5 == 0:
                    del bad[at:]
                path = os.path.join(self.dir, "bad.7z")
                with open(path, "wb") as f:
                    f.write(bad)
                with self.subTest(options=options, at=at):
                    r = self.same("parse", path)
                    self.assertNotIn(b"internal", r.stdout + r.stderr)


class Rar(Archives):
    """The fixtures have the crc32 of what was packed, so without an error the data is right."""

    PACKED = {"rar5.rar": 12, "rar4.rar": 12}

    def test_one_file(self):
        """Without a solid run, nothing is joined."""
        r = self.tree(os.path.join(FIXTURES, "rar5_one.rar"))
        self.assertEqual((r.returncode, r.stdout.count(b"! ")), (0, 0))
        self.assertIn(b"data @2:0+6300", r.stdout)

    def test_every_member(self):
        for name, count in self.PACKED.items():
            path = os.path.join(FIXTURES, name)
            with self.subTest(file=name):
                r = self.tree(path)
                self.assertEqual((r.returncode, r.stderr, r.stdout.count(b"\n  entry ")), (0, b"", count))
                self.assertNotIn(b"! ", r.stdout)
                self.members(path, "rar", {"dir/plain.txt": b"stored"})
                text = self.run_host("rust", "get", path + "#ns+rar:/t.txt", "--bytes").stdout
                self.assertTrue(text.startswith(b"The quick brown fox jumps over the lazy dog. " * 40))
                self.members(path, "rar", {"solid/0.bin": text[:900], "solid/1.bin": text[300:1500]})

    def test_what_is_not_supported(self):
        why = {
            "rar5_odd.rar": [b"encrypted", b"RAR 7", b"does not say how long", b'["target", "t.txt"]', b"blake2sp", b'service @1:243+9 = 40003([["name", "CMT"]', b'["name", "after"]'],
            "rar4_odd.rar": [b"RAR before 2.9", b"encrypted", "a/ünï ☃.txt".encode(), b"with files before it", b"more than one volume"],
        }
        for name, texts in why.items():
            out = self.tree(os.path.join(FIXTURES, name)).stdout
            for t in texts:
                with self.subTest(file=name, text=t):
                    self.assertIn(t, out)

    def test_behind_a_program(self):
        with open(os.path.join(FIXTURES, "rar5.rar"), "rb") as f:
            data = f.read()
        path = os.path.join(self.dir, "setup.rar")
        with open(path, "wb") as f:
            f.write(b"MZ" + bytes(3000) + b"Rar!\x1a\x07\x01\x00 is no archive" + data)
        r = self.tree(path)
        self.assertIn(b'["offset", 3024]', r.stdout)
        self.assertEqual(r.stdout.count(b"\n  entry "), 12)

    def test_damage(self):
        for name in self.PACKED:
            with open(os.path.join(FIXTURES, name), "rb") as f:
                good = f.read()
            for k in range(40):
                bad = bytearray(good)
                at = rng.randrange(len(bad))
                bad[at] ^= 1 << rng.randrange(8)
                path = os.path.join(self.dir, "bad.rar")
                with open(path, "wb") as f:
                    f.write(bad)
                with self.subTest(file=name, at=at):
                    r = self.same("parse", path)
                    self.assertNotIn(b"internal", r.stdout + r.stderr)
                    self.assertIn(b"! ", r.stdout)


if __name__ == "__main__":
    unittest.main()
