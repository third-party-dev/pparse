"""FAT12, FAT16 and FAT32 beside mtools and fsck.fat: names, files in pieces, deleted files, chains that go wrong, and what a hunt finds. Both hosts have to say the same."""

import json
import os
import random
import re
import shutil
import subprocess
import unittest

from tests import FIXTURES
from tests.test_disks import Disks, generator
from tests.test_hunt_buried import BURY, MISSING

MADE = generator("vfat")
FAT = MADE.Volume
SBIN = os.environ.get("PATH", "") + ":/usr/sbin:/sbin"
MKFS, FSCK, MCOPY, MDEL = shutil.which("mkfs.fat", path=SBIN), shutil.which("fsck.fat", path=SBIN), shutil.which("mcopy"), shutil.which("mdel")
UTF8 = dict(os.environ, LC_ALL="C.UTF-8", MTOOLS_SKIP_CHECK="1")


class Vfat(Disks):
    def read(self, path, *more):
        """The root's value, {path: (value, errors)} of the files, the deleted ones, and the areas."""
        rows = json.loads(self.same("parse", path, "--dump", "json", *more).stdout)
        errors = {}
        for r in rows:
            if r[0] == "error":
                errors.setdefault(r[1][0][0], []).append(r[1][2][1])
        nodes = [r[1] for r in rows if r[0] == "node"]
        root = nodes[0][0]
        lists = {n[0]: n[8] for n in nodes if n[4] == "array" and n[2] == [root, 0]}
        mine = [n for n in nodes if n[7] is None and n[6][0] == "vfat"]
        files = {n[8]["name"]: (n[8], errors.get(n[0], [])) for n in mine if n[4] == "entry" and n[2] == [root, 0]}
        deleted = [n[8] for n in mine if n[4] == "entry" and n[2][0] in lists]
        areas = [(n[8]["area"], n[5][1], n[5][2]) for n in mine if n[4] == "area"]
        return nodes[0][8], files, deleted, areas, errors.get(root, [])

    def test_the_fixtures(self):
        for bits in (12, 32):
            path = os.path.join(FIXTURES, "disks", "fat%d.img" % bits)
            with open(path, "rb") as f:
                self.assertEqual(f.read(), MADE.disk(bits, MADE.KINDS[bits]).image())
            self.steps_that_save("vfat", path)

    def test_every_kind(self):
        for bits, clusters in MADE.KINDS.items():
            with self.subTest(bits=bits):
                path = self.file(MADE.disk(bits, clusters).image())
                if FSCK:
                    subprocess.run([FSCK, "-n", path], check=True, capture_output=True)
                root, files, deleted, areas, wrong = self.read(path)
                self.assertEqual((root["variant"], root["label"], root["uuid"], root["blocks"], wrong), ("fat%d" % bits, "PPARSE", "1A2B-3C4D", clusters, []))
                self.assertEqual({n: v[1] for n, v in files.items()}, {n: [] for n in [*MADE.FILES, "docs", "docs/deep"]})
                self.assertEqual([v["typeflag"] for v, _ in files.values()].count("directory"), 2)
                v = files["docs/A name that is longer than thirteen letters.txt"][0]
                self.assertEqual((v["size"], v["mtime"], v["atime"], v["crtime"], v["short_name"]), (2304, "2024-05-01 12:30:08", "2024-05-01", "2024-05-01 12:30:09.50", "ANAMET~1.TXT"))
                self.assertEqual([(d["name"], d["size"]) for d in deleted], [("gone for good.txt", 8), ("_LD.TXT", 4)])
                for name, data in MADE.FILES.items():
                    self.assertEqual(self.same("get", "%s#ns+vfat:/%s" % (path, name.replace(" ", "%20")), "--bytes").stdout, data, name)
                self.assertIn(b"1", self.same("get", path + "#ns+vfat:/docs/deep/pieces.json#ns+json:/pieces/0").stdout)
                self.assertEqual(sum(n for word, _, n in areas if word == "free"), root["free"])

    @unittest.skipUnless(MKFS and MCOPY and MDEL, "needs mkfs.fat and mtools")
    def test_beside_mtools(self):
        rng = random.Random(7)
        top = os.path.join(self.dir, "in")
        os.makedirs(os.path.join(top, "a", "b c", "déjà vu"))
        data = {"a/b c/%s" % n: rng.randbytes(s) for n, s in (("one.bin", 1), ("two.bin", 70000), ("déjà vu/x" + 200 * "y", 5000), ("UPPER.TXT", 512), ("lower.txt", 0), ("Mixed.Txt", 513))}
        data.update({"a/%d.dat" % i: rng.randbytes(rng.randrange(4000)) for i in range(300)})
        for name, b in data.items():
            with open(os.path.join(top, name), "wb") as f:
                f.write(b)
        for bits, kib in ((12, 1900), (16, 20000), (32, 40000)):
            with self.subTest(bits=bits):
                path = os.path.join(self.dir, "%d.img" % bits)
                with open(path, "wb") as f:
                    f.truncate(kib << 10)
                run = lambda *a: subprocess.run(a, check=True, capture_output=True, env=UTF8)
                run(MKFS, "-F", str(bits), "-s", "1", path)
                run(MCOPY, "-s", "-i", path, os.path.join(top, "a"), "::/")
                # Holes, which the next file is put in.
                left = dict(data)
                for i in range(0, 300, 3):
                    del left["a/%d.dat" % i]
                run(MDEL, "-i", path, *("::/a/%d.dat" % i for i in range(0, 300, 3)))
                left["pieces"] = rng.randbytes(300000)
                with open(os.path.join(self.dir, "pieces"), "wb") as f:
                    f.write(left["pieces"])
                run(MCOPY, "-i", path, os.path.join(self.dir, "pieces"), "::/")
                root, files, deleted, _, wrong = self.read(path)
                self.assertEqual((wrong, [e for _, e in files.values() if e]), ([], []))
                self.assertEqual({n: v["size"] for n, (v, _) in files.items() if v["typeflag"] == "regular"}, {n: len(b) for n, b in left.items()})
                # Some of the places in the directory were used again.
                self.assertGreater(len(deleted), 90)
                for name in ("pieces", "a/b c/two.bin", "a/b c/déjà vu/x" + 200 * "y", "a/b c/lower.txt", "a/1.dat"):
                    self.assertEqual(self.run_host("rust", "get", "%s#ns+vfat:/%s" % (path, name.replace(" ", "%20")), "--bytes").stdout, left[name], name)
                free = run(shutil.which("mdir"), "-i", path, "::/").stdout.decode()
                self.assertEqual(root["free"], int(re.sub(r"\D", "", free.strip().splitlines()[-1])))

    def test_chains_that_go_wrong(self):
        def volume(**k):
            v = FAT(12, 60)
            v.file("", b"FIRST", b"1" * 1500)
            v.file("", b"X", b"2" * 1500, at=[10, 11, 12], **k)
            v.file("", b"LAST", b"3" * 600)
            return v

        def table(**k):
            v = volume()
            v.table.update({int(n[1:]): to for n, to in k.items()})
            return v

        for name, v, says, whole in (
            ("right", volume(), None, 1500),
            ("ends early", table(c11=0xFFF), "ends before", 1024),
            ("goes on", table(c12=20, c20=0xFFF), "goes on behind", 1500),
            ("a free one", table(c11=0), "ends before", 1024),
            ("a bad one", table(c11=0xFF7), "ends before", 1024),
            ("leads out", table(c11=0x800), "ends before", 1024),
            ("a loop", table(c11=10), "belongs to something else", 1024),
            ("shared", table(c11=3), "belongs to something else", 1024),
            ("longer than its chain", volume(size=1 << 31), "ends before", 1536),
        ):
            with self.subTest(name=name):
                path = self.file(v.image())
                _, files, _, _, wrong = self.read(path)
                self.assertEqual((list(files), wrong, files["FIRST"][1], files["LAST"][1]), (["FIRST", "X", "LAST"], [], [], []))
                self.assertEqual(len(files["X"][1]), 1 if says else 0)
                self.assertIn(says or "", "".join(files["X"][1]))
                self.assertEqual(len(self.same("get", path + "#ns+vfat:/X", "--bytes").stdout), whole)

    def test_directories_that_go_wrong(self):
        v = FAT(12, 60)
        v.folder("a", b"A", name=False)
        v.folder("a/b", b"B", name=False)
        v.entry("a/b", "", b"UP", 0x10, v.places["a"], 0)
        v.entry("a", "", b"NOWHERE", 0x10, [], 0)
        v.entry("a", "", b"A/B", 0x20, [], 0)
        v.file("a/b/", b"X.TXT", b"x")
        _, files, _, _, _ = self.read(self.file(v.image()))
        self.assertEqual({n: bool(e) for n, (_, e) in files.items()}, {"a": False, "a/b": False, "a/NOWHERE": True, "a/A/B": True, "a/b/UP": True, "a/b/X.TXT": False})
        self.assertIn("belongs to something else", files["a/b/UP"][1][0])

    def test_names_that_do_not_fit(self):
        """A long name whose checksum is that of another entry isn't its name."""
        v = FAT(12, 60)
        v.dirs[""] += MADE.long_entries("not mine.txt", b"OTHER   TXT")
        v.file("", b"MINE.TXT", b"1")
        v.dirs[""] += MADE.long_entries("half of a name that has two parts.txt", b"TWO     TXT")[:32]
        v.file("", b"TWO.TXT", b"2")
        v.file("", b"\x05A\x8e.TXT", b"3")
        _, files, _, _, _ = self.read(self.file(v.image()))
        self.assertEqual([n for n in files if isinstance(n, str)][:2], ["MINE.TXT", "TWO.TXT"])

    def test_a_disk_that_is_cut_or_longer(self):
        whole = MADE.disk(12, 90).image()
        _, files, _, areas, wrong = self.read(self.file(whole[:11 * 1024]))
        self.assertEqual((len(files), areas, wrong), (8, [], ["the disk ends before the file system does"]))
        self.assertIn("ends before", files["docs/deep/pieces.json"][1][0])
        self.assertEqual(files["HELLO.TXT"][1], [])
        _, _, _, areas, wrong = self.read(self.file(whole + bytes(5000)))
        self.assertEqual((areas[-1], wrong), (("slack", len(whole), 5000), []))

    def test_what_is_no_fat(self):
        boot = MADE.disk(12, 90).image()[:2048]
        for at, b in ((11, b"\x01\x02"), (13, b"\x03"), (14, b"\0\0"), (16, b"\0"), (21, b"\x12"), (22, b"\0\0"), (19, b"\x03\0"), (510, b"\0\0")):
            r = self.same("parse", self.file(boot[:at] + b + boot[at + len(b) :]))
            self.assertNotIn(b'"variant"', r.stdout, at)

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_a_hunt_finds_it(self):
        for bits, clusters in MADE.KINDS.items():
            data = MADE.disk(bits, clusters).image()
            path = self.file(b"\x11" * 700 + data + b"\x11" * 900)
            rows = [json.loads(line) for line in self.reports(path, "--as", "json").splitlines()]
            found = [r for r in rows if r["record"] == "finding" and r["parent"] == "1"]
            self.assertEqual([(r["offset"], r["length"], r["format"], r["confidence"], r["end"]) for r in found], [(700, len(data), "vfat", "sure", "exact")])
            paths = [r["path"] for r in rows if r["record"] == "finding" and r["format"] == "json"]
            self.assertEqual(len(paths), 2)
            self.assertIn("#ns+vfat:/docs/deep/pieces.json", paths[-1])


if __name__ == "__main__":
    unittest.main()
