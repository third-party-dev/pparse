"""cpio: the five variants beside GNU cpio, hard links, archives behind one another, damage, and what a hunt finds. Both hosts have to say the same."""

import importlib.util
import json
import os
import re
import shutil
import subprocess
import unittest

from tests import FIXTURES
from tests.test_archives import Archives
from tests.test_hunt_buried import BURY, MISSING

ROOT = os.path.abspath(os.path.join(FIXTURES, ".."))
KINDS = ("newc", "crc", "odc", "old-little", "old-big")
TOOL = shutil.which("cpio")


def generator():
    spec = importlib.util.spec_from_file_location("cpio_fixtures", os.path.join(ROOT, "fixtures", "generators", "cpio.py"))
    made = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(made)
    return made


MADE = generator()


class Cpio(Archives):
    def entries(self, path):
        """The values of the entries, which both hosts give."""
        rows = json.loads(self.same("parse", path, "--dump", "json").stdout)
        return [r[1][8] for r in rows if r[0] == "node" and r[1][4] == "entry"]

    def file(self, data, name="a.cpio"):
        path = os.path.join(self.dir, name)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def test_the_fixtures_are_what_the_script_makes(self):
        for kind in KINDS:
            with open(os.path.join(FIXTURES, "cpio", kind + ".cpio"), "rb") as f:
                self.assertEqual(f.read(), MADE.fill(MADE.archive(kind, MADE.FILES), 512), kind)

    def test_every_variant(self):
        for kind in KINDS:
            with self.subTest(kind=kind):
                path = os.path.join(FIXTURES, "cpio", kind + ".cpio")
                got = self.entries(path)
                self.assertEqual(len(got), len(MADE.FILES))
                for g, (name, mode, inode, links, data, dev) in zip(got, MADE.FILES):
                    self.assertEqual((g["size"], g["mode"], g["uid"], g["inode"], g["mtime"], g["format"]), (len(data), mode & 0o7777, 1000, inode, MADE.MTIME, kind), name)
                    self.assertEqual((g.get("rdev", [0, 0]), g.get("nlink", 1)), (list(dev), links), name)
                same = ["hardlink", "hardlink", "regular"] if kind in ("newc", "crc") else ["regular"] * 3
                self.assertEqual([g["typeflag"] for g in got], ["directory", "regular", *same, "symlink", "regular", "chardev", "blockdev", "fifo", "regular"])
                self.assertEqual(got[5]["linkname"], "../etc/hostname")
                # A hard link leads to the bytes, whether they are there once or three times.
                self.members(path, "cpio", {"etc/hostname": b"laptop\n", "caf%E9": b"not UTF-8", **{"etc/%s.json" % n: b'{"one": 1}' for n in "abc"}})
                self.assertIn(b'= "one"', self.same("get", path + "#ns+cpio:/etc/a.json#ns+json:/").stdout)

    @unittest.skipUnless(TOOL, "needs the program cpio")
    def test_beside_gnu_cpio(self):
        """What the program writes, and what it lists and extracts."""
        top = os.path.join(self.dir, "in")
        os.makedirs(os.path.join(top, "d", "deep"))
        files = {"a": b"first", "d/odd": bytes(range(255)), "d/deep/even": b"12345678", "none": b"", "d/large": os.urandom(70000)}
        for name, data in files.items():
            with open(os.path.join(top, name), "wb") as f:
                f.write(data)
        os.link(os.path.join(top, "d/odd"), os.path.join(top, "z-odd"))
        os.symlink("d/odd", os.path.join(top, "link"))
        files["z-odd"] = files["d/odd"]
        names = sorted(os.path.relpath(os.path.join(d, n), top) for d, ds, fs in os.walk(top) for n in ds + fs)
        for form in ("newc", "crc", "odc", "bin"):
            with self.subTest(form=form):
                path = self.file(subprocess.run([TOOL, "-o", "-H", form], input="\n".join(names).encode(), cwd=top, capture_output=True, check=True).stdout, form + ".cpio")
                got = self.entries(path)
                with open(path, "rb") as f:
                    listed = subprocess.run([TOOL, "-t", "--quiet"], stdin=f, capture_output=True, check=True).stdout.decode().split("\n")[:-1]
                self.assertEqual([g["name"] for g in got], listed)
                for g in got:
                    s = os.lstat(os.path.join(top, g["name"]))
                    self.assertEqual((g["mode"], g["mtime"], g.get("linkname") if g["typeflag"] == "symlink" else None), (s.st_mode & 0o7777, int(s.st_mtime), "d/odd" if g["name"] == "link" else None), g)
                self.members(path, "cpio", files)

    def test_an_initramfs(self):
        path = os.path.join(FIXTURES, "cpio", "initramfs.img")
        got = self.entries(path)
        self.assertEqual([(g["name"], g.get("archive", 1)) for g in got], [("kernel", 1), ("kernel/x86.bin", 1), ("init", 1), ("init", 2), ("init", 1), ("etc/fstab", 1)])
        # The last one counts, as in the kernel. What is compressed is a file behind the archives.
        self.members(path, "cpio", {"init": b"new\n", "init?id.archive=2": b"new\n"})
        self.assertEqual(self.same("get", path + "#ns+cpio:/init?id.occurrence=1", "--bytes").stdout, b"old\n")
        with open(path, "rb") as f:
            at = f.read().index(b"\x1f\x8b")
        packed = "%s#dat+slice:/?offset=%d&length=%d#dat+gzip:/#ns+cpio:/init" % (path, at, os.path.getsize(path) - at)
        self.assertEqual(self.same("get", packed, "--bytes").stdout, b"#!/bin/sh\n")

    def test_damage(self):
        good = {k: MADE.archive(k, MADE.FILES) for k in KINDS}
        at = good["crc"].index(b"laptop")
        wrong = self.same("parse", self.file(good["crc"][:at] + b"L" + good["crc"][at + 1 :])).stdout
        self.assertEqual(wrong.count(b"the checksum of the data does not match"), 1)
        self.assertEqual(len(re.findall(rb"^  entry", wrong, re.M)), 11)
        newc = good["newc"]
        for data, says in (
            (newc[:230], b"the archive ends inside a name"),
            (newc[:50], b"the archive ends inside a header"),
            (newc[:243], b"the archive ends inside a member's data"),
            (newc[: newc.index(b"070701", 1)], b"the archive ends before its last entry"),
            (newc[:94] + b"0000zz00" + newc[102:], b"something else where a number"),
            (newc[:94] + b"00000000" + newc[102:], b"something else where a number"),
            (newc[:116] + b"x" * 50, b"there is no header where"),
        ):
            with self.subTest(says=says):
                self.assertIn(says, self.same("parse", self.file(data), "--parser", "cpio").stdout)

    def test_many_names_of_one_file(self):
        files = [("n%d" % i, 0o100644, 1, 2, b"the bytes", (0, 0)) for i in range(700)]
        path = self.file(MADE.archive("newc", files))
        got = self.entries(path)
        self.assertEqual([g.get("target") for g in got], ["n699"] * 699 + [None])
        self.members(path, "cpio", {"n0": b"the bytes", "n698": b"the bytes"})
        self.assertEqual(self.same("parse", path, "--dump", "bin", "--budget", "1", "--fresh-contexts").stdout, self.same("parse", path, "--dump", "bin").stdout)

    def test_fields(self):
        for kind in KINDS:
            path = os.path.join(FIXTURES, "cpio", kind + ".cpio")
            with open(path, "rb") as f:
                data = f.read()
            for name, size in (("etc/hostname", 7), ("etc/link", 15)):
                out = self.same("get", "%s#ns+cpio:/%s" % (path, name), "--fields").stdout.decode()
                found = {key: data[int(at) : int(at) + int(n)] for at, n, key in re.findall(r'^(\d+) (\d+) "([^"]+)"', out, re.M)}
                self.assertEqual(found["name"], name.encode(), out)
                self.assertEqual(found.get("linkname"), b"../etc/hostname" if name == "etc/link" else None)
                read = {"newc": lambda b: int(b, 16), "crc": lambda b: int(b, 16), "odc": lambda b: int(b, 8), "old-little": lambda b: b[2] | b[3] << 8, "old-big": lambda b: b[2] << 8 | b[3]}
                self.assertEqual(read[kind](found["size"]), size)

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_hunt(self):
        for kind in KINDS:
            whole = MADE.fill(MADE.archive(kind, MADE.FILES), 512)
            for behind in (b"\x55" * 700, b""):
                with self.subTest(kind=kind, behind=len(behind)):
                    found = BURY.hunt(self.file(b"\x55" * 301 + whole + behind, "b.bin"))
                    self.assertEqual([(f.format, f.start, f.length) for f in found], [("cpio", 301, len(whole))])


del Archives

if __name__ == "__main__":
    unittest.main()
