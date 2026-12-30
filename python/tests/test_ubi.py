"""UBI: volumes whose blocks lie anywhere on a flash chip, beside ubinize, and what is damaged. Both hosts have to say the same."""

import json
import os
import random
import shutil
import struct
import subprocess
import unittest

from tests import FIXTURES
from tests.test_disks import Disks, generator

MADE = generator("ubi")
UBINIZE = shutil.which("ubinize", path=os.environ.get("PATH", "") + ":/usr/sbin:/sbin")
PATH = os.path.join(FIXTURES, "flash", "chip.ubi")
DAMAGED = "some erase blocks have a damaged header, and what is in them is missing"
NO_TABLE = "the table of the volumes is missing, so they have no names, and their sizes are those of what is there"


class Ubi(Disks):
    def volume(self, path, key, value):
        return self.same("get", "%s#dev+ubi:/?id.%s=%s" % (path, key, value), "--bytes")

    def bytes_of(self, path, key, value):
        got = self.volume(path, key, value)
        self.assertEqual(got.returncode, 0, got.stderr)
        return got.stdout

    def said(self, path):
        """Errors of the root and of the volumes."""
        rows = json.loads(self.same("parse", path, "--dump", "json", "--parser", "ubi").stdout)
        return sorted(r[1][2][1] for r in rows if r[0] == "error")

    def test_the_fixture(self):
        with open(PATH, "rb") as f:
            self.assertEqual(f.read(), MADE.chip())
        self.steps_that_save("ubi", PATH)
        root, got = self.nodes(PATH)
        self.assertEqual({k: root[k] for k in ("image", "block_size", "data_size", "free", "old", "damaged")}, {"image": 0x1234, "block_size": 8192, "data_size": 7168, "free": 1, "old": 2, "damaged": 0})
        self.assertEqual([(k, v["index"], v.get("name"), v.get("type"), v.get("size"), e) for k, _, v, e in got], [("entry", 0, "rootfs", "dynamic", 5 * 7168, []), ("area", 1, None, None, None, []), ("entry", 2, "model.json", "static", len(MADE.JSON), [])])
        want = MADE.TEXT[: 2 * 7168].ljust(2 * 7168, b"\xff") + b"the end\n".ljust(7168, b"\xff") + b"\xff" * 2 * 7168
        self.assertEqual(self.bytes_of(PATH, "name", "rootfs"), want)
        self.assertEqual(self.bytes_of(PATH, "index", 0), want)
        self.assertEqual(self.bytes_of(PATH, "name", "model.json"), MADE.JSON)
        self.assertEqual(self.same("get", PATH + "#dev+ubi:/?id.name=model.json#ns+json:/weights/7", "--bytes").stdout, b"7")

    def test_the_program(self):
        out = subprocess.run(["python3", os.path.join(FIXTURES, "generators", "ubi.py"), self.dir], capture_output=True, check=True).stdout
        self.assertIn(b"chip.ubi", out)

    @unittest.skipUnless(UBINIZE, "needs ubinize")
    def test_beside_ubinize(self):
        rng = random.Random(3)
        for title, options, size, each in (("NAND", ("-p", "128KiB", "-m", "2048"), 131072, 131072 - 4096), ("NAND with parts of pages", ("-p", "128KiB", "-m", "2048", "-s", "512"), 131072, 131072 - 2048),
                                           ("NOR", ("-p", "64KiB", "-m", "1"), 65536, 65536 - 128), ("small", ("-p", "16KiB", "-m", "512"), 16384, 16384 - 1024)):
            with self.subTest(title=title):
                data = {"kernel": rng.randbytes(3 * each + 77), "root fs": rng.randbytes(5 * each), "short": b"abc", "wide": rng.randbytes(2 * (each // 4096 * 4096))}
                text = ""
                for i, (name, b) in enumerate(data.items()):
                    self.file(b, "v%d" % i)
                    text += "[v%d]\nmode=ubi\nimage=%s\nvol_id=%d\nvol_size=%d\nvol_type=%s\nvol_name=%s\nvol_alignment=%d\n" % (i, os.path.join(self.dir, "v%d" % i), i * 3, 8 * each, "static" if i % 2 == 0 else "dynamic", name, 4096 if name == "wide" else 1)
                text += "vol_flags=autoresize\n"
                ini, path = self.file(text.encode(), "a.ini"), os.path.join(self.dir, "x.ubi")
                subprocess.run([UBINIZE, "-o", path, "-Q", "77", *options, ini], check=True, capture_output=True)
                root, got = self.nodes(path, "entry")
                self.assertEqual((root["image"], root["block_size"], root["data_size"], root["old"], root["damaged"]), (77, size, each, 0, 0))
                self.assertEqual([(v["index"], v["name"], v.get("grows"), e) for _, _, v, e in got], [(0, "kernel", None, []), (3, "root fs", None, []), (6, "short", None, []), (9, "wide", True, [])])
                for i, (name, b) in enumerate(data.items()):
                    there = self.bytes_of(path, "index", 3 * i)
                    if i % 2 == 0:
                        self.assertEqual(there, b)
                    else:
                        self.assertEqual((there[: len(b)] == b, set(there[len(b) :]), len(there)), (True, {255}, 8 * (each // 4096 * 4096 if name == "wide" else each)))

    def test_blocks_in_any_order(self):
        """A chip on which every block was moved many times."""
        rng = random.Random(4)
        c = MADE.Chip(size=4096, vid=64, data=128)
        data = rng.randbytes(700 * c.each)
        blocks = [(MADE.vid(5, i, 1000 + i), b) for i, b in enumerate(MADE.pieces(data, c.each))]
        blocks += [(MADE.vid(5, i, i), b"old") for i in range(0, 700, 3)] + [(MADE.vid(MADE.LAYOUT, i, i), c.table([MADE.record()] * 5 + [MADE.record(b"all", 700)])) for i in (0, 1)] + [(b"", b"")] * 50
        rng.shuffle(blocks)
        for header, b in blocks:
            c.add(header, b)
        path = self.file(c.image_bytes())
        root, got = self.nodes(path)
        self.assertEqual((root["old"], root["free"], len(got)), (234, 50, 6))
        self.assertEqual(self.bytes_of(path, "name", "all"), data)

    def test_what_is_missing(self):
        whole = MADE.chip()
        blocks = MADE.pieces(whole, 8192)

        def without(*gone):
            return self.file(b"".join(b"\xff" * 8192 if i in gone else b for i, b in enumerate(blocks)))

        static = [i for i, b in enumerate(blocks) if b[512:516] == b"UBI!" and struct.unpack_from(">I", b, 520)[0] == 2]
        self.assertEqual(len(static), 2)
        path = without(static[1])
        self.assertEqual(self.said(path), ["blocks of the volume are missing"])
        got = self.volume(path, "index", 2)
        self.assertEqual((got.returncode, b"blocks of the volume are missing" in got.stderr), (2, True), got.stderr)
        # Of a dynamic one, nobody can tell a block that is gone from one that was never written.
        path = without(len(blocks) - 1)
        self.assertEqual((self.said(path), self.bytes_of(path, "index", 0)[2 * 7168 :]), ([], b"\xff" * 3 * 7168))
        # One of the two tables is enough.
        self.assertEqual(self.said(without(1)), [])
        path = without(1, len(blocks) - 2)
        self.assertEqual(self.said(path), [NO_TABLE])
        self.assertEqual([(v["index"], v.get("name"), v["size"]) for _, _, v, _ in self.nodes(path, "entry")[1]], [(0, None, 3 * 7168), (2, None, len(MADE.JSON))])

    def test_damage(self):
        whole = MADE.chip()

        def one(at, value):
            b = bytearray(whole)
            b[at] = value
            return self.file(bytes(b))

        # A header, the other header, and a table.
        self.assertEqual(self.said(one(2 * 8192 + 9, 1)), [DAMAGED])
        self.assertEqual(self.said(one(2 * 8192 + 512 + 9, 1)), [DAMAGED])
        self.assertEqual(self.said(one(8192 + 1024 + 20, 1)), [])
        # The second block has no header: the size is known from those behind it.
        self.assertEqual(self.nodes(one(8192 + 3, 1))[0]["block_size"], 8192)
        self.assertEqual(self.said(self.file(whole[:8192])), ["there is only one erase block, so nobody knows how large it is"])
        self.assertNotIn(b'"block_size"', self.same("parse", one(20, 9)).stdout)
        r = random.Random(8)
        for _ in range(8):
            b = bytearray(whole)
            for _ in range(4):
                b[r.randrange(len(b))] = r.randrange(256)
            self.same("parse", self.file(bytes(b)), "--dump", "json")

    def test_cut(self):
        """A chip has no end that it knows of. The blocks that are there are read, and each byte of them is where it is in the whole image."""
        whole = MADE.chip()
        for n in (8191, 8364, 20000, 30001, 60000, len(whole) - 7000):
            with self.subTest(n=n):
                path = self.file(whole[:n])
                root, got = self.nodes(path, "entry")
                self.assertLessEqual(root.get("blocks", 1), -(-n // 8192))
                for _, _, v, _ in got:
                    if v["index"] == 0 and v["size"]:
                        there = self.volume(path, "index", 0).stdout
                        for at in range(0, len(there), 7168):
                            self.assertIn(there[at : at + 100], (MADE.TEXT[at : at + 100], b"\xff" * 100, b"old".ljust(100, b"-"), b"the end\n".ljust(100, b"\xff"), b""))

    def test_being_replaced(self):
        c = MADE.Chip()
        c.add(MADE.vid(MADE.LAYOUT, 0, 0), c.table([MADE.record(b"half", 3, updating=True)]))
        c.add(MADE.vid(0, 0, 1), b"x")
        self.assertEqual(self.said(self.file(c.image_bytes())), ["the volume was being replaced, and is not complete"])

    def test_a_hunt(self):
        noise = random.Random(6).randbytes(3001)
        whole = MADE.chip()
        said = self.reports(self.file(noise + whole + noise))
        self.assertRegex(said, r"@3001 +ubi, sure, %d bytes\n +model.json +json, sure" % len(whole))
        self.assertEqual(said.count(" ubi"), 1)
        # Two images, one after the other, and one that is cut.
        said = self.reports(self.file(whole + MADE.chip(image=9)))
        self.assertRegex(said, r"@%d +ubi, sure" % len(whole))
        self.assertRegex(self.reports(self.file(noise + whole[:20000])), r"@3001 +ubi")
        self.assertIn("#dev+ubi:/?id.index=2", self.reports(self.file(noise + whole), "--as", "json"))


if __name__ == "__main__":
    unittest.main()
