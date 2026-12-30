"""What divides a disk: partition tables beside sfdisk, chains that go wrong, disks that are cut, and what a hunt says. Both hosts have to say the same."""

import json
import os
import shutil
import subprocess
import struct
import sys
import unittest
import zlib

from tests import FIXTURES, PYPATH
from tests.files import generator
from tests.test_archives import Archives
from tests.test_hunt_buried import BURY, MISSING
from tests.test_truncation import registry
from thirdparty.pparse import cbor, msg
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store

ROOT = os.path.abspath(os.path.join(FIXTURES, ".."))
SFDISK = shutil.which("sfdisk", path=os.environ.get("PATH", "") + ":/usr/sbin:/sbin")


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

    def steps_that_save(self, parser, path):
        """The same tree if the state is saved after each step and read again, and if a step gets only a few bytes."""
        reg = registry()
        plugins, _ = reg.plugin_set()
        dumps = []
        for config in (Config(), Config(reuse_contexts=False), Config(budget=msg.Budget(5, 1 << 20, 700), reuse_contexts=False)):
            store, sources = Store(), SourceSet()
            driver = Driver(store, plugins, sources, ScanPolicy(), config)
            span = cbor.Span(sources.add_file(store, path), 0, os.path.getsize(path))
            root, _ = reg.scanner().open(driver, reg.scanner().match_for(parser), span, None)
            dumps.append(repr([(n.kind, n.span, n.value) for n in self.flat(store, root)]))
        self.assertEqual(dumps[0], dumps[1])
        self.assertEqual(dumps[0], dumps[2])

    def flat(self, store, root):
        yield store.node(root)
        for c in store.children(root):
            yield from self.flat(store, c)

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


class Files(Disks):
    """File systems."""

    PARSER = ""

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
        mine = [n for n in nodes if n[7] is None and n[6][0] == self.PARSER]
        files = {n[8]["name"]: (n[8], errors.get(n[0], [])) for n in mine if n[4] == "entry" and n[2] == [root, 0]}
        deleted = [n[8] for n in mine if n[4] == "entry" and n[2][0] in lists]
        areas = [(n[8]["area"], n[5][1], n[5][2]) for n in mine if n[4] == "area"]
        return nodes[0][8], files, deleted, areas, errors.get(root, [])

    def contents(self, path):
        """{path: bytes} of all files, put together from what the tree says of their places."""
        rows = [r for r in json.loads(self.run_host("rust", "parse", path, "--dump", "json", "--depth", "2").stdout)]
        with open(path, "rb") as f:
            disk = f.read()
        made = {r[1][0]: r[1][6] for r in rows if r[0] == "source"}

        def read(source, at, n):
            if made[source] is None:
                return disk[at : at + n]
            codec, params, inputs = made[source]
            if codec == "join":
                return b"".join(read(*i) for i in inputs)[at : at + n]
            pieces = params["pieces"]
            return b"".join(bytes(m) if o < 0 else disk[inputs[0][1] + o :][:m] for o, m in zip(pieces[::2], pieces[1::2]))[at : at + n]

        nodes = [r[1] for r in rows if r[0] == "node"]
        root = [nodes[0][0], 0]
        places = {n[2][0]: n[5] for n in nodes if n[4] == "data"}
        files = [(n[8]["name"], n[5] or places.get(n[0])) for n in nodes if n[4] == "entry" and n[2] == root and n[8]["typeflag"] == "regular"]
        return {name: place and read(*place) for name, place in files}

    def data(self, path, ranges=()):
        """{path: bytes} of the ordinary files, or of some ranges {path: [(from, length)]}, which nothing was read before."""
        reg = registry()
        plugins, _ = reg.plugin_set()
        store, sources = Store(), SourceSet()
        driver = Driver(store, plugins, sources, ScanPolicy(), Config())
        span = cbor.Span(sources.add_file(store, path), 0, os.path.getsize(path))
        root, _ = reg.scanner().open(driver, reg.scanner().match_for(self.PARSER), span, None)
        out = {}
        for c in store.children(root):
            n = store.node(c)
            v = dict(n.value.pairs) if n.kind == "entry" else {}
            if v.get("typeflag") != "regular" or ranges and v["name"] not in ranges:
                continue
            s = n.span or next((store.node(d).span for d in store.children(c)), None)
            if ranges:
                out[v["name"]] = [driver.read_range(cbor.Span(s.source, s.offset + at, n)) for at, n in ranges[v["name"]]]
                continue
            out[v["name"]] = s and b"".join(driver.read_range(cbor.Span(s.source, s.offset + at, min(1 << 20, s.length - at))) for at in range(0, s.length, 1 << 20))
        return out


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
        self.steps_that_save("mbr", self.path)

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
        self.assertTrue(found[0]["path"].endswith("#dat+slice:/?offset=700&length=32768#dev+mbr:/"), found[0]["path"])
        # A path of the report opens the part.
        self.assertEqual(self.same("get", "%s#%s#ns+zip:/etc/hostname" % (path, parts[-1]), "--bytes").stdout, b"laptop\n")

    def test_a_hunt_and_a_disk_that_is_cut(self):
        """One without any partition, or with types that nobody knows, is more likely chance."""
        rest = b"\x11" * 9000
        for name, rows, found in (("two", [(0, 0x83, 4, 12), (0, 0x82, 400, 1000)], True), ("none is there", [(0, 0x83, 0x55555500, 0x55555555)], False), ("no such type", [(0, 0x83, 4, 12), (0, 0x7F, 400, 1000)], False)):
            with self.subTest(name=name):
                said = self.reports(self.file(b"\x11" * 700 + MBR.sector(rows) + rest))
                self.assertEqual("mbr, " in said, found, said)


GPT = generator("gpt")


class Gpt(Disks):
    path = os.path.join(FIXTURES, "disks", "gpt.img")

    def entries(self, path, *more):
        """The value of the root, {index: (offset, length, value)} and the errors of the root and of the entries."""
        rows = json.loads(self.same("parse", path, "--dump", "json", *more).stdout)
        wrong = [r[1][2][1] for r in rows if r[0] == "error" and r[1][0][0] == 1]
        root, got = self.nodes(path, "entry", *more)
        return root, {v["index"]: (s and tuple(s[1:]), v) for _, s, v, _ in got}, wrong, {v["index"]: e for _, _, v, e in got if e}

    def test_the_fixture_is_what_the_script_makes(self):
        with open(self.path, "rb") as f:
            self.assertEqual(f.read(), GPT.disk())
        self.steps_that_save("gpt", self.path)

    def beside(self, path, size=512):
        root, got, wrong, errors = self.entries(path)
        self.assertEqual((wrong, errors, root["first"], root["second"], root["sector_size"]), ([], {}, "right", "right", size))
        return root, got

    @unittest.skipUnless(SFDISK, "needs sfdisk")
    def test_beside_sfdisk(self):
        made = self.file(bytes(24 << 20))
        script = "label: gpt\nsize=2048,type=uefi,name=one\nsize=4096,name=\"two, with spaces\"\nstart=20480,size=1000,type=swap,attrs=\"LegacyBIOSBootable\"\n9: start=30000,size=8\n"
        subprocess.run([SFDISK, "-q", "--no-reread", "--no-tell-kernel", made], input=script.encode(), check=True, capture_output=True)
        for path in (self.path, made):
            with self.subTest(path=path):
                root, got = self.beside(path)
                out = subprocess.run([SFDISK, "--json", path], capture_output=True, check=True, env={"LC_ALL": "C.UTF-8"}).stdout
                table = json.loads(out)["partitiontable"]
                self.assertEqual(root["guid"], table["id"].lower())
                want = {int(p["node"][len(path) :]): ((p["start"] * 512, p["size"] * 512), p["type"].lower(), p["uuid"].lower(), p.get("name")) for p in table["partitions"]}
                self.assertEqual({n: (at, v["type"], v["guid"], v.get("label")) for n, (at, v) in got.items()}, want)

    def test_sectors_of_4096_bytes(self):
        """sfdisk reads files with 512 only, so the script says what is right."""
        path = self.file(GPT.disk([(GPT.LINUX, GPT.PARTS[1][1], 8, 2, 0, "x")], {8: MBR.zipped({"a.json": b"[1]"})}, 40, 4096))
        _, got = self.beside(path, 4096)
        self.assertEqual({n: at for n, (at, _) in got.items()}, {1: (8 * 4096, 8192)})
        self.assertEqual(self.same("get", path + "#dev+gpt:/?id.index=1#ns+zip:/a.json", "--bytes").stdout, b"[1]")

    def test_paths(self):
        for keys in ("id.index=2", "id.guid=a3c1f0de-93b7-4c55-b0a1-7e4f2d9c6812", "id.guid=a3c1f0de-93b7-4c55-b0a1-7e4f2d9c6812&id.index=2"):
            self.assertEqual(self.same("get", "%s#dev+gpt:/?%s#ns+zip:/etc/hostname" % (self.path, keys), "--bytes").stdout, b"laptop\n")
        self.assertEqual(self.same("get", self.path + "#dev+gpt:/?id.index=3", "--bytes").returncode, 2)

    def test_tables_that_are_damaged(self):
        good = GPT.disk()

        def change(*places):
            d = bytearray(good)
            for at in places:
                d[at] ^= 1
            return bytes(d)

        end = len(good)
        other = bytearray(good)
        MBR.put(other, end - 33 * 512, GPT.disk(GPT.PARTS[:2])[end - 33 * 512 :])
        gone = good[:512] + bytes(512) + good[1024:]
        for name, data, words, used, says in (
            ("the first header", change(512 + 60), ("damaged", "right"), "one at the end", 3),
            ("the first rows", change(1024 + 33), ("damaged", "right"), "one at the end", 3),
            ("the first is gone", gone, ("missing", "right"), "one at the end", 3),
            ("the second header", change(end - 512 + 60), ("right", "damaged"), "second table is damaged", 3),
            ("the second is gone", good[:-512] + bytes(512), ("right", "missing"), "second table is missing", 3),
            ("both", change(1024 + 33, end - 512 + 60), ("damaged", "damaged"), "both tables", 3),
            ("they differ", bytes(other), ("right", "differs"), "two tables of the disk differ", 3),
            ("more behind it", good + bytes(5120), ("right", "right"), None, 3),
            ("cut", good[:-40 * 512], ("right", "cut"), "ends before the second", 3),
        ):
            with self.subTest(name=name):
                root, got, wrong, _ = self.entries(self.file(data))
                self.assertEqual(((root["first"], root["second"]), len(got), len(wrong)), (words, says, 1 if used else 0))
                self.assertIn(used or "", "".join(wrong))

    def test_rows_that_can_not_be(self):
        """Each row is there, with an error. The numbers of a header can't make the parser read or list without end."""
        a, b, c = (GPT.PARTS[1][1][:-1] + x for x in "abc")
        parts = [(GPT.LINUX, a, 40, 8, 0, ""), (GPT.LINUX, b, 44, 8, 0, ""), (GPT.LINUX, c, 60, 0, 0, ""), (GPT.LINUX, a, 1 << 62, 1 << 40, 0, ""), (GPT.LINUX, b, 5, 1, 0, "")]
        _, got, _, errors = self.entries(self.file(GPT.disk(parts, {})))
        self.assertEqual((sorted(got), sorted(errors)), ([1, 2, 3, 4, 5], [2, 3, 4, 5]))
        table = GPT.rows(GPT.PARTS)
        for count, size in ((1 << 31, 128), (128, 1 << 31), (0, 128), (128, 0), (128, 130)):
            d = bytearray(GPT.disk())
            h = bytearray(d[512 : 512 + 92])
            struct.pack_into("<II", h, 80, count, size)
            h[16:20] = bytes(4)
            struct.pack_into("<I", h, 16, zlib.crc32(h))
            d[512 : 512 + 92] = h
            r = self.same("parse", self.file(bytes(d)), "--parser", "gpt")
            self.assertIn(b"longer than what is read" if count * size > 1 << 20 else b"one at the end", r.stdout + r.stderr)
        self.assertEqual(len(table), 16384)

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_a_hunt_finds_the_disk(self):
        good = GPT.disk()
        large = GPT.disk([(GPT.LINUX, GPT.PARTS[1][1], 8, 2, 0, "x")], {}, 40, 4096)
        # Without the first table, what is on the disk is found before the disk is.
        for name, data, others in (("whole", good, []), ("4096", large, []), ("the first is gone", good[:512] + bytes(512) + good[1024:], ["zip"])):
            with self.subTest(name=name):
                path = self.file(b"\x11" * 700 + data + b"\x11" * 900)
                rows = [json.loads(line) for line in self.reports(path, "--as", "json").splitlines()]
                found = [r for r in rows if r["record"] == "finding" and r["parent"] == "1"]
                self.assertEqual([r["format"] for r in found[:-1]], others)
                disk = found[-1]
                self.assertEqual((disk["offset"], disk["length"], disk["format"], disk["end"]), (700, len(data), "gpt", "exact"))
                self.assertIn("#dev+gpt:/", disk["path"])


if __name__ == "__main__":
    unittest.main()
