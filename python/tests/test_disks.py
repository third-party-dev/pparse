"""What divides a disk: partition tables beside sfdisk, chains that go wrong, disks that are cut, and what a hunt says. Both hosts have to say the same."""

import importlib.util
import json
import os
import shutil
import subprocess
import struct
import sys
import unittest

from tests import FIXTURES, PYPATH
from tests.test_archives import Archives
from tests.test_hunt_buried import BURY, MISSING

ROOT = os.path.abspath(os.path.join(FIXTURES, ".."))
SFDISK = shutil.which("sfdisk", path=os.environ.get("PATH", "") + ":/usr/sbin:/sbin")


def generator(name):
    spec = importlib.util.spec_from_file_location(name + "_fixtures", os.path.join(ROOT, "fixtures", "generators", name + ".py"))
    made = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(made)
    return made


class Disks(Archives):
    def file(self, data, name="a.img"):
        path = os.path.join(self.dir, name)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def nodes(self, path, kind=None, *more):
        """(kind, offset, length, value, errors) of the root's children, and the value of the root, as both hosts say."""
        rows = json.loads(self.same("parse", path, "--dump", "json", *more).stdout)
        errors = {}
        for r in rows:
            if r[0] == "error":
                errors.setdefault(r[1][0][0], []).append(r[1][2][1])
        nodes = [r[1] for r in rows if r[0] == "node"]
        root = nodes[0]
        got = [(n[4], n[5], n[8], errors.get(n[0], [])) for n in nodes if n[2] == root[:2] and (kind is None or n[4] == kind)]
        return root[8], got

    def parts(self, path):
        """{index: (offset, length, type)} of the partitions with bytes."""
        return {v["index"]: (s, v.get("type")) for _, s, v, _ in self.nodes(path, "entry")[1]}

    def sfdisk(self, path):
        out = subprocess.run([SFDISK, "--json", path], capture_output=True, check=True, env={"LC_ALL": "C"}).stdout
        table = json.loads(out)["partitiontable"]
        return table, {int(p["node"][len(path) :]): (p["start"] * 512, p["size"] * 512, p["type"], p.get("bootable", False)) for p in table["partitions"]}

    def reports(self, path, *more):
        """The report of a hunt, which is the same in both hosts."""
        where = [x for d in BURY.PLUGINS[False] for x in ("--plugins", d)]
        a = subprocess.run([BURY.PPARSE, "hunt", path, *more, *where], capture_output=True, check=True).stdout
        b = subprocess.run([sys.executable, "-m", "thirdparty.pparse", "hunt", path, *more, *where], capture_output=True, check=True, env=dict(os.environ, PYTHONPATH=PYPATH)).stdout
        self.assertEqual(a, b)
        return a.decode()


MBR = generator("mbr")


class Mbr(Disks):
    path = os.path.join(FIXTURES, "disks", "mbr.img")

    def values(self, path, *more):
        root, got = self.nodes(path, None, *more)
        return root, {v["index"]: v for k, _, v, _ in got if k == "entry"}, {v["index"]: e for k, _, v, e in got if k == "entry" and e}

    def places(self, path):
        """What sfdisk says, from the values and spans of the entries."""
        out = {}
        for kind, span, v, _ in self.nodes(path, "entry")[1]:
            at = (v["offset"], v["size"]) if "size" in v else tuple(span[1:])
            out[v["index"]] = (*at, "%x" % v["type"], v.get("active", False))
        return out

    def test_the_fixture_is_what_the_script_makes(self):
        with open(self.path, "rb") as f:
            self.assertEqual(f.read(), MBR.disk())

    @unittest.skipUnless(SFDISK, "needs sfdisk")
    def test_beside_sfdisk(self):
        root, values, errors = self.values(self.path)
        table, parts = self.sfdisk(self.path)
        self.assertEqual((root["signature"], root["sector_size"], root["parts"], errors), (table["id"][2:], 512, 6, {}))
        self.assertEqual(self.places(self.path), parts)
        # Tables that it writes: with gaps, a chain, and types.
        for script in ("start=2048,size=4096,type=83,bootable\nstart=8192,size=2048,type=c\n", "size=2048\nsize=1024,type=82\nsize=30000,type=5\nsize=2048,type=83\nsize=1024,type=b\nsize=9000,type=8e\nsize=1\n",
                       "start=2048,size=20000,type=f\nstart=4096,size=2048\nstart=10240,size=4096,type=7\n"):
            with self.subTest(script=script):
                path = self.file(bytes(24 << 20))
                subprocess.run([SFDISK, "-q", "--no-reread", "--no-tell-kernel", path], input=("label: dos\nlabel-id: 0x12345678\n" + script).encode(), check=True, capture_output=True)
                self.assertEqual(self.places(path), self.sfdisk(path)[1])
                self.assertEqual(self.nodes(path)[0]["signature"], "12345678")

    def test_every_byte_is_in_a_part_or_an_area(self):
        got = self.nodes(self.path)[1]
        spans = sorted((s[1], s[2]) for _, s, _, _ in got if s)
        at = 0
        for offset, length in spans:
            self.assertEqual(offset, at)
            at += length
        self.assertEqual(at, 32768)
        # Child number N is part N.
        for i, (kind, _, v, _) in enumerate(got[1:8], 1):
            self.assertEqual((v["index"], kind), (i, "area" if i == 2 else "entry"))

    def test_paths(self):
        for n, data in ((1, 4096), (3, 2048), (5, 4096), (7, 15360)):
            self.assertEqual(len(self.same("get", "%s#dev+mbr:/?id.index=%d" % (self.path, n), "--bytes").stdout), data)
        self.assertEqual(self.same("get", self.path + "#dev+mbr:/?id.index=5#ns+json:/one", "--bytes").stdout, b"1")
        self.assertEqual(self.same("get", self.path + "#dev+mbr:/?id.index=7#ns+zip:/etc/hostname", "--bytes").stdout, b"laptop\n")
        for n, why in ((2, b"nothing in it fits the id. keys"), (8, b"nothing in it fits the id. keys")):
            r = self.same("get", "%s#dev+mbr:/?id.index=%d" % (self.path, n), "--bytes")
            self.assertEqual((r.returncode, why in r.stderr), (2, True), r.stderr)

    def test_chains_that_go_wrong(self):
        def disk(second, mark=True):
            d = bytearray(MBR.disk())
            MBR.put(d, 26 * 512, MBR.sector([(0, 0x0B, 2, 4), second]))
            if not mark:
                d[32 * 512 + 510] = 0
            return bytes(d)

        for data, why, n in (
            (disk((0, 0x05, 0, 10)), "comes back", 6),
            (disk((0, 0x05, 10, 6)), "comes back", 6),
            (disk((0, 0x05, 4000, 6)), "ends before", 6),
            (disk((0, 0x05, 16, 32), False), "no table where", 6),
            (disk((0, 0, 0, 0)), None, 6),
        ):
            with self.subTest(why=why):
                _, values, errors = self.values(self.file(data))
                self.assertEqual((max(values), sorted(errors)), (n, [4] if why else []))
                self.assertIn(why or "", str(errors))

    def test_a_long_chain_ends(self):
        d = bytearray(2 * 600 * 512)
        MBR.put(d, 0, MBR.sector([(0, 0x05, 1, 1199)]))
        for i in range(599):
            MBR.put(d, (1 + 2 * i) * 512, MBR.sector([(0, 0x83, 1, 1), (0, 0x05, 2 * i + 2, 2)]))
        _, values, errors = self.values(self.file(bytes(d)))
        self.assertEqual((len(values), "longer than what is read" in str(errors[1])), (257, True))

    def test_partitions_that_overlap(self):
        d = bytearray(64 * 512)
        MBR.put(d, 0, MBR.sector([(0, 0x83, 4, 8), (0, 0x83, 8, 8), (0, 0xEE, 1, 63)]))
        root, values, errors = self.values(self.file(bytes(d)), "--parser", "mbr")
        self.assertEqual((root["variant"], list(errors)), ("hybrid", [2]))

    def test_a_disk_that_is_cut(self):
        """The first sector is enough to list the primary ones."""
        _, values, errors = self.values(self.file(MBR.disk()[:512]))
        self.assertEqual((sorted(values), sorted(errors)), ([1, 3, 4], [1, 3, 4]))

    def test_sectors_of_4096_bytes(self):
        for chain in (False, True):
            d = bytearray(400 * 4096)
            MBR.put(d, 0, MBR.sector([(0, 0x05 if chain else 0x83, 256, 100)]))
            if chain:
                MBR.put(d, 256 * 4096, MBR.sector([(0, 0x83, 2, 8)]))
            MBR.put(d, 258 * 4096 if chain else 256 * 4096, MBR.zipped({"a.json": b"[1]"}))
            path = self.file(bytes(d))
            root, _ = self.nodes(path)
            self.assertEqual(root["sector_size"], 4096)
            self.assertEqual(self.same("get", "%s#dev+mbr:/?id.index=%d#ns+zip:/a.json" % (path, 5 if chain else 1), "--bytes").stdout, b"[1]")

    def test_what_is_no_table(self):
        """The same mark ends the boot sectors of file systems, and the first one of a Linux kernel."""
        good = MBR.disk()[:1024]
        change = lambda at, data: good[:at] + data + good[at + len(data) :]
        fat = change(0, b"\xeb\x3c\x90mkfs.fat" + struct.pack("<HBHBHHB", 512, 4, 1, 2, 512, 2048, 0xF8))
        for name, data in {
            "no mark": change(510, b"\0"), "a status": change(462, b"\x12"), "nothing in it": change(446, bytes(64)), "overlap": change(446, MBR.row(0, 0x83, 4, 12)), "no type": change(450, b"\0"),
            "ntfs": change(3, b"NTFS    "), "exfat": change(3, b"EXFAT   "), "fat": fat[:54] + b"FAT16   " + fat[62:], "kernel": change(514, b"HdrS"),
        }.items():
            with self.subTest(name=name):
                r = self.same("parse", self.file(data))
                self.assertNotIn(b'"signature"', r.stdout)
        self.assertIn(b'"signature"', self.same("parse", self.file(good)).stdout)

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_a_hunt_finds_the_disk_and_names_its_parts(self):
        path = self.file(b"\x11" * 700 + MBR.disk() + b"\x11" * 900)
        rows = [json.loads(line) for line in self.reports(path, "--as", "json").splitlines()]
        found = [r for r in rows if r["record"] == "finding" and r["parent"] == "1"]
        self.assertEqual([(r["offset"], r["length"], r["format"], r["confidence"], r["end"]) for r in found], [(700, 32768, "mbr", "sure", "exact")])
        parts = [r["path"].partition("#")[2] for r in rows if r["record"] == "content" and r["parent"] == found[0]["id"]]
        self.assertEqual(parts, ["dat+slice:/?offset=700&length=32768#dev+mbr:/?id.index=%d" % n for n in (1, 3, 5, 6, 7)])
        self.assertIn("(part 7)", self.reports(path))
        # A path of the report opens the part.
        self.assertEqual(self.same("get", "%s#%s#ns+zip:/etc/hostname" % (path, parts[-1]), "--bytes").stdout, b"laptop\n")


if __name__ == "__main__":
    unittest.main()
