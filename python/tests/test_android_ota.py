"""payload.bin, the update of an Android device: partitions made of each kind of operation, alone and in the ZIP, updates that need the version before, and what is damaged. Both hosts have to say the same."""

import base64
import hashlib
import json
import os
import random
import re
import struct
import unittest
import zipfile

from tests import FIXTURES
from tests.test_disks import Disks, generator
from tests.test_hunt_buried import BURY, MISSING

MADE = generator("android_ota")
BLOCK = MADE.BLOCK
ALONE = {MADE.REPLACE: "replace", MADE.BZ: "replace_bz", MADE.XZ: "replace_xz", MADE.ZSTD: "replace_zstd", MADE.ZERO: "zero", MADE.DISCARD: "discard"}


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Ota(Disks):
    def entries(self, path):
        root, rows = self.nodes(path)
        return root, {v["name"]: (s, v, e) for k, s, v, e in rows if k == "entry"}, [(v["area"], s[1], s[2]) for k, s, v, _ in rows if k == "area"]

    def bytes_of(self, path, name):
        return self.same("get", "%s#dev+android-ota:/?id.name=%s" % (path, name), "--bytes").stdout

    def test_the_fixture(self):
        path = os.path.join(FIXTURES, "boot", "payload.bin")
        with open(path, "rb") as f:
            whole = f.read()
        self.assertEqual(whole, MADE.fixture())
        self.steps_that_save("android_ota", path)
        root, entries, areas = self.entries(path)
        self.assertEqual(root, {"variant": "full", "version": 2, "minor_version": 0, "block_size": 4096, "max_timestamp": 1714566608, "groups": [{"name": "group_a", "maximum_size": 1 << 30, "partitions": ["system"]}]})
        self.assertEqual(areas, [("table", 0, 714), ("signature", 714, 16), ("signature", len(whole) - 16, 16)])
        want = {"boot": MADE.read("boot/boot.img"), "system": MADE.read("disks/erofs.img"), "misc": b"text".ljust(7 * BLOCK, b"\0"), "vbmeta": MADE.read("boot/vbmeta.img").ljust(BLOCK, b"\0")}
        self.assertEqual({n: self.bytes_of(path, n) for n in entries}, want)
        for n, (_, v, e) in entries.items():
            self.assertEqual((v["size"], v["sha256"], e), (len(want[n]), base64.urlsafe_b64encode(hashlib.sha256(want[n]).digest()).rstrip(b"=").decode(), []))
        self.assertEqual(entries["misc"][1]["operations"], [{"type": "replace", "count": 1, "packed_size": 4096, "size": 4096}, {"type": "zero", "count": 1, "packed_size": 0, "size": 16384}, {"type": "discard", "count": 1, "packed_size": 0, "size": 8192}])
        self.assertEqual(entries["system"][1]["version"], "1714566608")
        # What is in a partition has a path, too, also from the ZIP that such an update comes in.
        inner = "dev+android-ota:/?id.name=system#ns+erofs:/pieces.json"
        plain = self.same("get", path + "#" + inner, "--bytes").stdout
        self.assertTrue(plain.startswith(b'{"pieces"'))
        ota = os.path.join(self.dir, "ota.zip")
        with zipfile.ZipFile(ota, "w") as z:
            z.writestr("META-INF/com/android/metadata", "ota-type=AB\n")
            z.write(path, "payload.bin")
        self.assertEqual(self.same("get", ota + "#ns+zip:/payload.bin#" + inner, "--bytes").stdout, plain)
        self.assertRegex(self.reports(ota), r"(?s)payload.bin +android_ota, sure.*pieces.json +json, sure")

    def test_every_operation(self):
        """Blocks in any order, several places for one operation, and a last block that isn't full."""
        r = random.Random(4)
        for block in (4096, 512):
            p, want = MADE.Payload(block=block), {}
            for kind in ALONE:
                data = bytearray(b"".join(r.choice((r.randbytes(block), bytes(block), b"x" * block)) for _ in range(40))[: 40 * block - 100])
                runs, at = [], 0
                while at < 40:
                    n = min(r.randrange(1, 6), 40 - at)
                    runs.append((at, n))
                    at += n
                r.shuffle(runs)
                plan = []
                while runs:
                    n = r.randrange(1, 4)
                    plan.append((kind if r.random() < 0.7 else r.choice(list(MADE.PACK)), runs[:n]))
                    runs = runs[n:]
                for k, extents in plan:
                    for a, n in extents if k not in MADE.PACK else ():
                        data[a * block : (a + n) * block] = bytes(len(data[a * block : (a + n) * block]))
                name = ALONE[kind]
                want[name] = bytes(data)
                p.full(name.encode(), want[name], plan)
            path = self.file(p.bytes())
            root, entries, _ = self.entries(path)
            self.assertEqual((root["variant"], root["block_size"], [e for *_, e in entries.values()]), ("full", block, [[]] * 6))
            for name, data in want.items():
                self.assertEqual(self.bytes_of(path, name) == data, True, name)

    def test_an_incremental_update(self):
        p = MADE.Payload(minor=8, more=[(16, 1)])
        old = b"o" * (4 * BLOCK)
        new = b"n" * BLOCK + old[BLOCK:]
        p.partition(b"system", new, [p.operation(MADE.REPLACE, [(0, 1)], new[:BLOCK]), p.operation(MADE.SOURCE_COPY, [(1, 1), (3, 1)], source=[(1, 1), (3, 1)]), p.operation(MADE.BROTLI_BSDIFF, [(2, 1)], b"patch", source=[(2, 1)]), p.operation(77, [], b"later")], old=old)
        p.full(b"boot", new, [(MADE.XZ, [(0, 4)])])
        path = self.file(p.bytes())
        root, entries, _ = self.entries(path)
        self.assertEqual((root["variant"], root["minor_version"], root["partial"]), ("incremental", 8, True))
        _, v, e = entries["system"]
        self.assertEqual((v["size"], v["old_size"], e), (len(new), len(old), ["the update changes the partition system of the version before, which is not here"]))
        self.assertEqual([(o["type"], o["count"], o["packed_size"], o["size"]) for o in v["operations"]], [("replace", 1, 4096, 4096), ("source_copy", 1, 0, 8192), ("brotli_bsdiff", 1, 5, 4096), (77, 1, 5, 0)])
        self.assertEqual(self.bytes_of(path, "boot"), new)

    def test_what_goes_wrong(self):
        def said(p):
            path = self.file(p.bytes() if isinstance(p, MADE.Payload) else p)
            _, rows = self.nodes(path)
            return [e for k, _, _, e in rows if k == "entry"], path

        data = b"d" * (3 * BLOCK)
        op = lambda extents, b=data: [lambda p: p.operation(MADE.REPLACE, extents, b)]
        for make, want in (
            (op([(0, 3)]) + op([(2, 1)]), ["two operations write to the same place"]),
            (op([((1 << 64) - 1, 1)]), ["an operation has places that cannot be"]),
            (op([(1, 1 << 62)]), ["an operation has places that cannot be"]),
        ):
            p = MADE.Payload()
            p.partition(b"a", data, [m(p) for m in make])
            self.assertEqual(said(p)[0], [want])
        # Blocks that nobody writes, and data that isn't packed as it is said to be.
        p = MADE.Payload()
        p.partition(b"hole", data, [p.operation(MADE.REPLACE, [(0, 1)], data[:BLOCK]), p.operation(MADE.REPLACE, [(2, 1)], data[:10])])
        p.partition(b"bad", data, [p.operation(MADE.XZ, [(0, 3)], b"no xz at all")])
        errors, path = said(p)
        self.assertEqual(errors, [[], []])
        for name, start in (("hole", data[:BLOCK]), ("bad", b"")):
            r = self.same("get", "%s#dev+android-ota:/?id.name=%s" % (path, name), "--bytes")
            self.assertEqual((r.stdout[: len(start)] == start, r.returncode != 0), (True, True), name)
        # The manifest ends in the middle of a field.
        whole = p.bytes()
        n = struct.unpack_from(">Q", whole, 12)[0]
        self.assertIn(b"the manifest is damaged", self.same("parse", self.file(whole[:12] + struct.pack(">Q", n - 3) + whole[20:]), "--dump", "json").stdout)
        for b, want in ((MADE.Payload(version=1).bytes(), b"a payload of this version is not read"), (MADE.Payload(block=1000).bytes(), b"the size of a block is damaged"), (whole[:100], b"the disk ends inside its table"), (whole[:-1], b"the file ends before the payload does")):
            self.assertIn(want, self.same("parse", self.file(b), "--dump", "json").stdout)

    def test_damaged_files(self):
        """Any bytes changed: an answer, the same from both hosts."""
        r, whole = random.Random(3), MADE.fixture()
        for i in range(30):
            b = bytearray(whole)
            for _ in range(1 + i % 4):
                b[r.choice((r.randrange(len(b)), r.randrange(20, 740), r.randrange(20, 740)))] = r.choice((0, 255, 127, r.randrange(256)))
            self.same("parse", self.file(bytes(b)), "--dump", "json")

    def test_a_hunt(self):
        noise, whole = random.Random(6).randbytes(3001), MADE.fixture()
        said = self.reports(self.file(noise + whole + noise))
        self.assertRegex(said, r"@3001 +android_ota, sure, %d bytes" % len(whole))
        self.assertRegex(said, r"pieces.json +json, sure")
        self.assertRegex(self.reports(self.file(noise + whole[:20000])), r"@3001 +android_ota, \w+, 20000 bytes, end claimed, cut")
        self.assertNotIn("android_ota", self.reports(self.file(noise + whole[:24] + noise + noise)))

    def test_the_paths_of_a_hunt(self):
        """Each one opens the partition that it is said of, with the driver, and not with a parser of one version."""
        files = {"boot/payload.bin": "android-ota", "disks/super.img": "android-super", "disks/tiny.simg": "android-sparse"}
        for file, driver in files.items():
            path = os.path.join(FIXTURES, *file.split("/"))
            records = [json.loads(line) for line in self.reports(path, "--as", "json").splitlines()]
            top = next(r["id"] for r in records if r["record"] == "finding")
            parts = [r for r in records if r["record"] == "content" and r["parent"] == top and r["kind"] == "entry"]
            self.assertTrue(parts, file)
            for r in parts:
                with self.subTest(r["path"]):
                    self.assertEqual(r["path"], "file://%s#dev+%s:/?id.index=%d" % (path, driver, r["at"][0]))
                    got = self.same("get", r["path"], "--bytes").stdout
                    self.assertEqual(len(got), r["length"])
                    if "name" in r:
                        self.assertEqual(got, self.same("get", "%s#dev+%s:/?id.name=%s" % (path, driver, r["name"]), "--bytes").stdout)
            self.assertNotIn("ns+pparse", self.reports(path, "--as", "list", "--paths"))

    def test_a_limit_ends_the_search_in_a_part(self):
        """The first partition takes all that the hunt may unpack. The second one has a finding, which is not reached: the report says so."""
        big = random.Random(8).randbytes(BLOCK) * 768  # 3 MiB
        p = MADE.Payload()
        p.full(b"system", big, [(MADE.XZ, [(0, 512)]), (MADE.XZ, [(512, 256)])])
        p.full(b"vbmeta", MADE.read("boot/vbmeta.img").ljust(BLOCK, b"\0"), [(MADE.XZ, [(0, 1)])])
        path = self.file(p.bytes())
        why = "a limit is reached (--decoded)"
        self.assertIn("avb", self.reports(path))
        self.assertNotIn(why, self.reports(path))
        tree, rows, records = (self.reports(path, "--decoded", "1", *more) for more in ((), ("--as", "list"), ("--as", "json")))
        self.assertNotIn("avb", tree)
        self.assertRegex(tree, r"vbmeta +searched only in part: " + re.escape(why))
        self.assertIn("# searched only in part: 0/vbmeta: %s\n" % why, rows)
        records = [json.loads(line) for line in records.splitlines()]
        stopped = [r["name"] for r in records if r.get("stopped") == "limit"]
        self.assertIn("vbmeta", stopped)
        self.assertEqual(records[-1]["not_examined"], len(stopped))


if __name__ == "__main__":
    unittest.main()
