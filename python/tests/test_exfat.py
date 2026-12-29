"""exFAT beside Sleuthkit and fsck.exfat: files in a row and in pieces, files that were never written to their end, deleted files, and disks on which something is wrong. Both hosts have to say the same."""

import calendar
import json
import os
import re
import shutil
import struct
import subprocess
import unittest

from tests import FIXTURES
from tests.test_disks import Files, generator
from tests.test_hunt_buried import BURY, MISSING

MADE = generator("exfat")
SBIN = os.environ.get("PATH", "") + ":/usr/sbin:/sbin"
FSCK, MKFS = shutil.which("fsck.exfat", path=SBIN), shutil.which("mkfs.exfat", path=SBIN)
FLS, ICAT = shutil.which("fls"), shutil.which("icat")
FIXTURE = os.path.join(FIXTURES, "disks", "exfat.img")
NOON = calendar.timegm((2024, 5, 1, 12, 30, 9))


class Exfat(Files):
    PARSER = "exfat"

    def bytes_of(self, path, name):
        return self.same("get", "%s#ns+exfat:/%s" % (path, name.replace(" ", "%20")), "--bytes").stdout

    def test_the_fixture(self):
        with open(FIXTURE, "rb") as f:
            self.assertEqual(f.read(), MADE.disk().image())
        self.steps_that_save("exfat", FIXTURE)
        root, files, deleted, areas, wrong = self.read(FIXTURE)
        self.assertEqual([root[k] for k in ("variant", "label", "uuid", "block_size", "blocks", "state", "copy", "bitmap")], ["exfat", "Größe", "1A2B-3C4D", 512, 90, "clean", "right", "right"])
        self.assertEqual((wrong, {n: e for n, (_, e) in files.items() if e}, set(files)), ([], {}, {*MADE.FILES, "docs", "docs/deep"}))
        self.assertEqual(files["hello.txt"][0]["mtime"], "2024-05-01 12:30:09.50")
        v = files["docs/started.bin"][0]
        self.assertEqual((v["size"], v["valid_size"], v["mtime"], v["mtime_ns"], v["atime"]), (1800, 800, NOON - 7200, 500000000, NOON - 7201))
        self.assertEqual([(d["name"], d["size"]) for d in deleted], [("gone for good.txt", 8)])
        self.assertEqual(sum(n for word, _, n in areas if word == "free"), root["free"])
        for name, data in MADE.FILES.items():
            self.assertEqual(self.bytes_of(FIXTURE, name), data, name)
        self.assertIn(b"1", self.same("get", FIXTURE + "#ns+exfat:/docs/deep/pieces.json#ns+json:/pieces/0").stdout)

    @unittest.skipUnless(FSCK, "needs fsck.exfat")
    def test_beside_fsck(self):
        subprocess.run([FSCK, "-n", FIXTURE], check=True, capture_output=True)

    @unittest.skipUnless(FLS and ICAT, "needs fls and icat of Sleuthkit")
    def test_beside_sleuthkit(self):
        v = MADE.Volume(3000)
        v.folder("docs", count=12)
        for i in range(60):
            n = v.next
            v.file("docs/%d.bin" % i, bytes([i]) * (i * 97), at=[*range(n + 1, n + 1 + -(-i * 97 // 512))][::-1] if i % 3 else None)
        path = self.file(v.image())
        if FSCK:
            subprocess.run([FSCK, "-n", path], check=True, capture_output=True)
        _, files, _, _, wrong = self.read(path)
        listed = subprocess.run([FLS, "-r", "-p", "-f", "exfat", path], check=True, capture_output=True).stdout.decode()
        theirs = {name: number for number, name in re.findall(r"^[rd]/[rd] (\d+):\t([^$\n(]+)$", listed, re.M)}
        self.assertEqual((wrong, set(files)), ([], set(theirs)))
        for i in (0, 1, 7, 30, 58, 59):
            name = "docs/%d.bin" % i
            self.assertEqual(files[name][1], [])
            self.assertEqual(self.bytes_of(path, name), subprocess.run([ICAT, "-f", "exfat", path, theirs[name]], check=True, capture_output=True).stdout, name)

    @unittest.skipUnless(MKFS, "needs mkfs.exfat")
    def test_an_empty_one(self):
        path = os.path.join(self.dir, "empty.img")
        for size, more in ((5 << 20, []), (300 << 20, ["-c", "128K"]), (8 << 20, ["-s", "4096"])):
            with open(path, "wb") as f:
                f.truncate(size)
            subprocess.run([MKFS, "-L", "stick", *more, path], check=True, capture_output=True)
            root, files, _, _, wrong = self.read(path)
            self.assertEqual((root["label"], root["size"], root["copy"], root["bitmap"], files, wrong), ("stick", size, "right", "right", {}, []))

    def test_files_that_go_wrong(self):
        def volume(**k):
            v = MADE.Volume(60)
            v.file("first", b"1" * 1500)
            v.file("x", b"2" * 1500, **{"at": [20, 21, 22], **k})
            v.file("last", b"3" * 600)
            return v

        def table(to):
            v = volume()
            v.table.update(to)
            return v

        for name, v, says, whole in (
            ("right", volume(), None, 1500),
            ("ends early", table({21: 0xFFFFFFFF}), "ends before", 1024),
            ("goes on", table({22: 30, 30: 0xFFFFFFFF}), "goes on behind the end", 1500),
            ("a free one", table({21: 0}), "ends before", 1024),
            ("a bad one", table({21: 0xFFFFFFF7}), "ends before", 1024),
            ("a loop", table({21: 20}), "belongs to something else", 1024),
            ("shared", table({21: 5}), "belongs to something else", 1024),
            ("in a row", volume(row=True), None, 1500),
            ("in a row, into another one", volume(at=[3, 4, 5], row=True), "belongs to something else", 0),
            ("in a row, out of the disk", volume(at=[60, 61], row=True, size=1 << 40), "behind the last cluster", 1024),
            ("huge", volume(row=True, size=(1 << 64) - 1, valid=0), "belongs to something else|behind the last", 0),
            ("more written than there is", volume(valid=1700), "more bytes are written", 1500),
            ("nothing written", volume(valid=0), None, 1500),
        ):
            with self.subTest(name=name):
                path = self.file(v.image())
                _, files, _, _, _ = self.read(path)
                self.assertEqual((list(files), files["first"][1]), (["first", "x", "last"], []))
                self.assertEqual(len(files["x"][1]), 1 if says else 0)
                self.assertRegex("".join(files["x"][1]), says or "^$")
                if whole:
                    self.assertEqual(self.bytes_of(path, "x"), (b"\0" if name == "nothing written" else b"2") * whole)

    def test_sets_that_go_wrong(self):
        v = MADE.Volume(60)
        v.file("right", b"1")
        v.dirs[""] += MADE.entry_set("half", 0x20, 0, 0, 0, True, 0)[:64]
        v.file("changed", b"2")
        v.dirs[""][-31] ^= 0xFF
        # A deleted one whose last entry was used again.
        b = MADE.entry_set("a name in two entries.txt", 0x20, 9, 1, 1, True, 0)
        v.dirs[""] += b"".join(bytes([b[i] & 0x7F]) + b[i + 1 : i + 32] for i in range(0, 96, 32))
        v.file("last", b"3")
        _, files, deleted, _, _ = self.read(self.file(v.image()))
        self.assertEqual((files["right"][1], files["last"][1], deleted), ([], [], []))
        self.assertEqual(sum("the entries of the file are not all there" in "".join(e) for _, e in files.values()), 2)

    def test_directories_that_go_wrong(self):
        v = MADE.Volume(60)
        v.folder("a")
        v.folder("a/b", at=[20, 25])
        v.dirs["a/b"] += MADE.entry_set("up", 0x10, v.places["a"][0], 512, 512, False, 0)
        v.dirs["a"] += MADE.entry_set("nowhere", 0x10, 0, 512, 512, False, 0) + MADE.entry_set("a/b", 0x20, 0, 0, 0, False, 0)
        v.file("a/b/x", b"x")
        _, files, _, _, _ = self.read(self.file(v.image()))
        self.assertEqual({n: bool(e) for n, (_, e) in files.items()}, {"a": False, "a/b": False, "a/nowhere": True, "a/a/b": True, "a/b/up": True, "a/b/x": False})

    def test_volumes_that_go_wrong(self):
        data = MADE.disk().image()

        def changed(at, b):
            out = bytearray(data)
            out[at : at + len(b)] = b
            return bytes(out)

        for image, key, value, says in (
            (changed(106, b"\x02"), "state", "dirty", None),
            (changed(300, b"\0"), "copy", "differs", "checksum of the boot region"),
            (changed(13 * 512, b"\1"), "copy", "differs", None),
            (changed(MADE.Volume(90).data_at * 512, b"\xff"), "bitmap", "differs", None),
        ):
            root, files, _, _, wrong = self.read(self.file(image))
            self.assertEqual((root[key], len(files)), (value, 8))
            self.assertIn(says or "", "".join(wrong))
        v = MADE.disk()
        v.tables = 2
        v.data_at += v.table_size
        v.total += v.table_size
        root, files, _, _, wrong = self.read(self.file(v.image()))
        self.assertEqual((root["variant"], files, wrong), ("texfat", {}, ["TexFAT, with two tables, is not supported"]))
        _, files, _, areas, wrong = self.read(self.file(data[: 20 * 1024]))
        self.assertEqual((areas, wrong), ([], ["the disk ends before the file system does"]))
        self.assertEqual(files["hello.txt"][1], [])
        _, _, _, areas, wrong = self.read(self.file(data + bytes(5000)))
        self.assertEqual((areas[-1], wrong), (("slack", len(data), 5000), []))

    def test_what_is_no_exfat(self):
        boot = MADE.disk().image()[:2048]
        for at, b in ((3, b"x"), (20, b"\1"), (72, b"\1\0"), (80, struct.pack("<I", 3)), (88, struct.pack("<I", 24)), (92, b"\xff\xff"), (96, b"\1"), (108, b"\x08"), (109, b"\x20"), (110, b"\0"), (510, b"\0\0")):
            r = self.same("parse", self.file(boot[:at] + b + boot[at + len(b) :]))
            self.assertNotIn(b'"variant"', r.stdout, at)

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_a_hunt_finds_it(self):
        data = MADE.disk().image()
        for n, more in ((len(data), ("sure", "exact")), (40000, None)):
            path = self.file(b"\x11" * 700 + data[:n] + b"\x11" * 900 * bool(more))
            rows = [json.loads(line) for line in self.reports(path, "--as", "json").splitlines()]
            found = [r for r in rows if r["record"] == "finding" and r["parent"] == "1"]
            self.assertEqual([(r["offset"], r["length"], r["format"]) for r in found], [(700, n, "exfat")])
            if more:
                self.assertEqual((found[0]["confidence"], found[0]["end"]), more)
            paths = [r["path"] for r in rows if r["record"] == "finding" and r["format"] == "json"]
            self.assertIn("#ns+exfat:/docs/deep/pieces.json", paths[-1])


if __name__ == "__main__":
    unittest.main()
