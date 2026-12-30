"""Sparse images of Android beside img2simg and simg2img: every kind of chunk, images in parts, and those that are damaged, cut or hostile. Both hosts have to say the same."""

import os
import random
import shutil
import struct
import subprocess
import unittest

from tests import FIXTURES
from tests.test_disks import Disks, generator
from tests.test_formats import errors, opened, read

MADE = generator("android_sparse")
PLACE = os.path.join(FIXTURES, "disks")
TINY = os.path.join(PLACE, "tiny.simg")
PARTS = [os.path.join(PLACE, "split.%d.simg" % n) for n in (0, 1)]
DRIVER = "dev+android-sparse:/"
CHUNK = "a chunk that can't be one: what comes behind it is missing"
BLOCKS = "the chunks have another number of blocks than the header says"
CUT = "the image ends before its last chunk does"


class Sparse(Disks):
    def got(self, path, *volumes):
        more = [a for v in volumes for a in ("--volumes", v)]
        out = self.same("get", path + "#" + DRIVER, "--bytes", *more)
        r, _ = opened(path, DRIVER, load=False, volumes=volumes)
        self.assertTrue(read(r, path, DRIVER) == out.stdout)
        return out.stdout

    def root(self, path, *volumes):
        r, _ = opened(path, DRIVER, load=False, volumes=volumes)
        self.same("parse", path, *(a for v in volumes for a in ("--volumes", v)))
        node = r.node(path, DRIVER)
        return dict(r.store.node(node).value.pairs), [e[-1] if isinstance(e, (tuple, list)) else e for e in errors(r, node)]

    def simg2img(self, *paths):
        out = os.path.join(self.dir, "raw.img")
        subprocess.run([shutil.which("simg2img"), *paths, out], check=True, capture_output=True)
        with open(out, "rb") as f:
            return f.read()

    def test_the_fixtures(self):
        for name, data in MADE.files().items():
            with open(os.path.join(PLACE, name), "rb") as f:
                self.assertEqual(f.read(), data)
        whole = MADE.volume()
        for path in (TINY, PARTS[0]):
            self.steps_that_save("android_sparse", path)
        value, wrong = self.root(TINY)
        self.assertEqual((value.pop("checksum") > 0, value, wrong), (True, {"version": "1.0", "size": 36864, "block_size": 4096, "chunks": 7, "unset": 12288}, []))
        self.assertEqual(self.got(TINY), whole)
        # Either part can be the first one.
        for a, b in (PARTS, PARTS[::-1]):
            self.assertEqual(self.root(a, b), ({"version": "1.0", "size": 36864, "block_size": 4096, "chunks": 9, "unset": 12288}, []))
            self.assertEqual(self.got(a, b), whole)
        self.assertEqual(self.got(PARTS[0]), whole[:20480] + bytes(16384))
        self.assertEqual(self.same("get", TINY + "#" + DRIVER + "#ns+tar:/model.json#ns+json:/one/2", "--bytes").stdout, b"3")

    @unittest.skipUnless(shutil.which("simg2img"), "needs simg2img")
    def test_the_same_as_simg2img(self):
        self.assertEqual(self.simg2img(TINY), self.got(TINY))
        self.assertEqual(self.simg2img(*PARTS), self.got(*PARTS))
        rng = random.Random(4)
        blocks = [bytes(4096), b"\xff" * 4096, b"abcd" * 1024, b"\0\0\0\1" * 1024]
        data = b"".join(rng.choice([*blocks, rng.randbytes(4096)]) * rng.randrange(1, 4) for _ in range(120))
        raw, path = self.file(data), os.path.join(self.dir, "x.simg")
        subprocess.run([shutil.which("img2simg"), raw, path], check=True, capture_output=True)
        self.assertEqual(self.root(path)[1], [])
        self.assertTrue(self.got(path) == data)
        # Other sizes, longer heads, and zeros that are said.
        for block, head, own in ((512, 28, 12), (65536, 40, 16)):
            path = self.file(MADE.image(MADE.pack(data, block, MADE.FILL), block, head, own))
            self.assertTrue(self.got(path)[: len(data)] == data)
            self.assertEqual(self.root(path)[0]["unset"], 0)

    def test_four_parts(self):
        """A pattern that a part begins in the middle of, and one part over another."""
        whole = b"".join(random.Random(i).randbytes(4096) if i % 3 else b"wxyz" * 1024 for i in range(40))
        parts = []
        for a, b in ((0, 7), (7, 20), (20, 21), (21, 40)):
            name = os.path.join(self.dir, "p%d" % a)
            with open(name, "wb") as f:
                f.write(MADE.image([a, *MADE.pack(whole[a * 4096 : b * 4096]), 40 - b]))
            parts.append(name)
        self.assertTrue(self.got(*parts) == whole)
        with open(os.path.join(self.dir, "over"), "wb") as f:
            f.write(MADE.image([2, (b"1234", 2), 36]))
        got = self.got(*parts, f.name)
        self.assertTrue(got == whole[:8192] + b"1234" * 2048 + whole[16384:])

    def test_damaged(self):
        whole, data = MADE.image(MADE.pack(MADE.volume())), MADE.volume()
        root, wrong = self.root(self.file(whole[:6000]))
        self.assertEqual((root["size"], wrong), (len(data), [CUT]))
        b = bytearray(whole)
        b[28 + 12 + 4096] ^= 1
        path = self.file(bytes(b))
        self.assertEqual(self.root(path), ({**self.root(TINY)[0], "unset": 0}, [CHUNK]))
        self.assertEqual(self.same("get", path + "#" + DRIVER, "--bytes").stdout[:4096], data[:4096])
        for n in (3, 1 << 31):
            b = bytearray(whole)
            b[16:20] = struct.pack("<I", n)
            root, wrong = self.root(self.file(bytes(b)))
            self.assertEqual((root["size"], wrong), (n * 4096, [BLOCKS]))

    def test_cut_and_random_damage(self):
        whole = MADE.image(MADE.pack(MADE.volume()))
        r = random.Random(3)
        for n in (0, 5, 27, 28, 39, 41, 5000, len(whole) - 1):
            self.same("parse", self.file(whole[:n]), "--parser", "android_sparse")
        places = [28, 28 + 12 + 4096, 28 + 24 + 4096, 28 + 40 + 4096]
        for _ in range(12):
            b = bytearray(whole)
            b[r.choice(places) + r.randrange(12) if r.randrange(3) else r.randrange(28)] = r.randrange(256)
            self.same("parse", self.file(bytes(b)), "--parser", "android_sparse")

    def test_a_hunt(self):
        noise = random.Random(6).randbytes(3001)
        whole = MADE.image(MADE.pack(MADE.volume()))
        said = self.reports(self.file(noise + whole + noise))
        self.assertRegex(said, r"@3001 +android_sparse, sure, %d bytes" % len(whole))
        self.assertRegex(said, r"model.json +json, sure")


if __name__ == "__main__":
    unittest.main()
