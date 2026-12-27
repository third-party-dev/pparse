"""What `pparse hunt` finds in containers, in what they hold and in what that unpacks to, and what bounds it (spec/hunting.md, "Inside of findings").

It needs the command with hunting, which tools/test.sh builds; without it the tests are skipped.
"""

import gzip
import io
import os
import random
import struct
import subprocess
import tarfile
import time
import unittest
import zipfile
import zlib

from tests import xor_fixtures
from tests.test_hunt_buried import BURY, MISSING


def zipped(files, method=zipfile.ZIP_DEFLATED):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", method) as z:
        for name, data in files:
            z.writestr(zipfile.ZipInfo(name), data, method)
    return out.getvalue()


def tarred(files):
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w", format=tarfile.USTAR_FORMAT) as t:
        for name, data in files:
            info = tarfile.TarInfo(name)
            info.size = len(data)
            t.addfile(info, io.BytesIO(data))
    return out.getvalue()


def foreign(n, seed=1):
    rng = random.Random(seed)
    return bytes(rng.choice(b"\x55\x33\x71") for _ in range(n))


SMALL = zipped([("weights", b"1234567890" * 5)], zipfile.ZIP_STORED)


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Inside(unittest.TestCase):
    #: --plugins options are given for these.
    plugins = BURY.PLUGINS

    def hunt(self, data, *options, wasm=False):
        """([fields of a line], [remark]) of what the command prints."""
        # Some are bombs: they are only in memory, where no virus scanner tries to unpack them.
        path = xor_fixtures.in_memory(data)
        self.addCleanup(xor_fixtures.forget, path)
        where = [a for p in self.plugins[wasm] for a in ("--plugins", p)]
        r = subprocess.run([BURY.PPARSE, "hunt", path, "--as", "list", *options, *where], capture_output=True, text=True)
        self.assertEqual((r.returncode, r.stderr), (0, ""))
        lines = r.stdout.splitlines()
        return [line.split("\t") for line in lines if line[0] != "#"], [line[2:] for line in lines[1:] if line[0] == "#"]

    def places(self, data, *options, **more):
        """{where: (offset, length, format)}; "" is the file."""
        out = {}
        for line in self.hunt(data, *options, **more)[0]:
            out.setdefault((line + [""])[6], []).append((int(line[0]), int(line[1]), line[2]))
        return out

    def test_an_archive_in_an_archive_in_a_blob(self):
        inner = zipped([("m/small.zip", SMALL), ("notes.txt", b"hello" * 30)])
        tar = tarred([("x/inner.zip", inner), ("readme", b"nothing")])
        data = foreign(3001) + tar + foreign(999)
        for wasm in (False, True):
            got = self.places(data, wasm=wasm)
            # The archives are in there as they are, but what is in the tar is not found in the file, too.
            self.assertEqual(got[""], [(3001, len(tar), "tar")])
            self.assertEqual(got["3001/x/inner.zip"], [(0, len(inner), "zip")])
            self.assertEqual(got["3001/x/inner.zip > 0/m/small.zip"], [(0, len(SMALL), "zip")])

    def test_a_compressed_archive_in_a_blob(self):
        tar = tarred([("inner.zip", zipped([("m/small.zip", SMALL)]))])
        packed = gzip.compress(tar, mtime=0)
        data = foreign(3001) + packed + foreign(999)
        want = {"": [(3001, len(packed), "gzip")], "3001/(data)": [(0, len(tar), "tar")]}
        want["3001/(data) > 0/inner.zip"] = [(0, len(zipped([("m/small.zip", SMALL)])), "zip")]
        want["3001/(data) > 0/inner.zip > 0/m/small.zip"] = [(0, len(SMALL), "zip")]
        self.assertEqual(self.places(data), want)
        self.assertEqual(self.places(data, wasm=True), want)

    def test_what_nobody_knows_is_searched(self):
        got = self.places(zipped([("firmware.bin", foreign(700) + SMALL + foreign(500))]))
        self.assertEqual(got["0/firmware.bin"], [(700, len(SMALL), "zip")])

    def test_damage(self):
        """What is before the damage is found, in gzip and in a member of a ZIP."""
        rest = random.Random(1).randbytes(60_000)
        tar = tarred([("small.zip", SMALL), ("rest", rest)])
        cut = gzip.compress(tar, mtime=0)[:30_000]
        lines, remarks = self.hunt(cut)
        self.assertIn(["0", str(len(SMALL)), "zip", "sure", "exact", "contents,name", "0/(data) > 0/small.zip"], lines)
        self.assertTrue(any(r.startswith("only the first ") and r.endswith("0/(data): the data is truncated") for r in remarks), remarks)
        archive = bytearray(zipped([("a.tar", tar)]))
        archive[30_000:30_400] = b"\xff" * 400
        lines, remarks = self.hunt(bytes(archive))
        self.assertIn(["0", str(len(SMALL)), "zip", "sure", "exact", "contents,name", "0/a.tar > 0/small.zip"], lines)
        self.assertTrue(any(r.endswith("0/a.tar: the data is malformed") for r in remarks), remarks)

    def test_what_only_begins_like_a_stream(self):
        """A gzip header by chance: with a name that does not end, it is not opened; with data that can't be unpacked, it is weak."""
        header = b"\x1f\x8b\x08%c" + bytes(5) + b"\x03"
        endless = foreign(700) + header % 8 + b"\x55" * 9000
        self.assertEqual(self.places(endless, "--least", "weak"), {})
        codes = foreign(700) + header % 0 + b"\x05\x00" + b"\xff" * 900
        self.assertEqual(self.places(codes), {})
        self.assertEqual([p[2] for p in self.places(codes, "--least", "weak").get("", [])], ["gzip"])

    def test_a_gap(self):
        """An archive between two members, which the directory does not name."""
        a = zipped([("one.txt", b"1" * 50), ("two.txt", b"2" * 50)], zipfile.ZIP_STORED)
        hidden = zipped([("hidden.zip", SMALL)])

        def with_gap(filling):
            p, n = a.index(b"PK\3\4", 4), len(filling)
            b = bytearray(a[:p] + filling + a[p:])
            # The offset of the directory, and that of the second member.
            for at in (b.rindex(b"PK\5\6") + 16, b.rindex(b"PK\1\2") + 42):
                struct.pack_into("<I", b, at, struct.unpack_from("<I", b, at)[0] + n)
            self.assertIsNone(zipfile.ZipFile(io.BytesIO(bytes(b))).testzip())
            return bytes(b), p

        data, p = with_gap(foreign(300) + hidden + foreign(300))
        self.assertEqual(self.places(data)["0/(gap @%d)" % p], [(300, len(hidden), "zip")])
        # Its own marks are no finding.
        self.assertEqual([w for w in self.places(with_gap(foreign(600))[0]) if "gap" in w], [])

    def test_names(self):
        lines, _ = self.hunt(zipped([("a.json", SMALL), ("b.zip", SMALL + b""), ("c", SMALL), ("\x1b[31m\n.zip", zipped([("x", b"y")]))]))
        evidence = {line[6]: line[5] for line in lines if len(line) > 6}
        # `b.zip` and `c` have the same bytes, but the names suggest something else, so each is looked at.
        self.assertEqual(evidence, {"0/a.json": "contents,name-disagrees", "0/b.zip": "contents,name", "0/c": "contents", "0/\\u{1b}[31m\\n.zip": "contents,name"})

    def test_equal_names_and_none(self):
        """Two members of a gzip file, two entries with one name, and a name that isn't text can be told apart."""
        one, two = zipped([("a", foreign(900))]), zipped([("b", foreign(900, 2))])
        members = gzip.compress(one, mtime=0) + gzip.compress(two, mtime=0)
        self.assertEqual(set(self.places(members)), {"", "0/(data)", "0/(data 2)"})
        twice = tarred([("x.zip", one), ("x.zip", two)])
        self.assertEqual(set(self.places(twice)), {"", "0/x.zip (1)", "0/x.zip (2)"})
        odd = tarred([("caf\udce9.zip", one)])
        self.assertEqual(set(self.places(odd)), {"", "0/caf\\xe9.zip"})

    def test_a_row_of_streams(self):
        """Neighbours are one gzip file with several members, found once and not once for each. With something between them they are several."""
        files = [gzip.compress(foreign(400, i), mtime=0) for i in range(300)]
        row = b"".join(files)
        self.assertEqual(self.places(foreign(99) + row + foreign(99)), {"": [(99, len(row), "gzip")]})
        apart = b"".join(f + b"\x55" * 5 for f in files)
        at = [sum(len(f) + 5 for f in files[:i]) for i in range(300)]
        self.assertEqual(self.places(apart), {"": [(a, len(f), "gzip") for a, f in zip(at, files)]})
        # What is behind a row is not lost, and with --everything it is still one.
        self.assertEqual([p[2] for p in self.places(row + SMALL)[""]], ["gzip", "zip"])
        self.assertEqual(len(self.places(row, "--everything")[""]), 1)
        # Damage ends a row. The member with it is one that is open, and the members behind it are the next row.
        bad = bytearray(row)
        bad[at[200] - 200 * 5 + 40] ^= 0xFF
        found = self.places(bytes(bad))[""]
        self.assertEqual(found[0], (0, at[200] - 200 * 5, "gzip"))
        self.assertEqual(found[-1], (at[201] - 201 * 5, len(row) - at[201] + 201 * 5, "gzip"))
        self.assertLess(len(found), 4)
        # Where one ends is known at a limit, too: it does not swallow what comes then.
        for limit in ("--levels", "--contents"):
            self.assertEqual([p[2] for p in self.places(apart[:2000] + SMALL, limit, "0")[""]][-1], "zip")

    def test_encrypted(self):
        b = bytearray(zipped([("secret.bin", foreign(400) + b"PK\3\4" + foreign(400)), ("open.zip", SMALL)], zipfile.ZIP_STORED))
        # The flag of the first member, in its header and in the directory.
        b[6] |= 1
        b[struct.unpack_from("<I", b, len(b) - 6)[0] + 8] |= 1
        lines, remarks = self.hunt(bytes(b), "--least", "weak")
        self.assertIn("not examined: 0/secret.bin: unsupported", remarks)
        self.assertEqual([line[6] for line in lines if len(line) > 6], ["0/open.zip"])

    def test_an_archive_with_parts(self):
        """A TAR archive has no size: it is one finding, whatever is in it, and what is damaged ends it."""
        files = [("m%d" % n, SMALL if n % 5 == 0 else foreign(700, n)) for n in range(12)]
        tar = tarred(files)
        heads = [n for n in range(0, len(tar), 512) if tar[n + 257 : n + 262] == b"ustar"]
        zips = {"0/m%d" % n: [(0, len(SMALL), "zip")] for n in (0, 5, 10)}
        self.assertEqual(self.places(tar), {"": [(0, len(tar), "tar")], **{k: v for k, v in zips.items() if k == "0/m0"}})
        self.assertEqual(self.hunt(tar)[0][0][3:5], ["sure", "claimed, confirmed"])
        self.assertEqual(self.places(foreign(700) + tar + foreign(900, 3))[""], [(700, len(tar), "tar")])
        self.assertEqual(self.places(tar + tar)[""], [(0, len(tar), "tar"), (len(tar), len(tar), "tar")])
        self.assertEqual(self.places(tar[heads[3] :])[""], [(0, len(tar) - heads[3], "tar")])
        # Without the zeros of the last record.
        tight = heads[-1] + 512 + 1024 + 1024
        self.assertEqual(self.places(tar[:tight] + foreign(99))[""], [(0, tight, "tar")])
        bad = bytearray(tar)
        bad[heads[6] + 5] ^= 1
        self.assertEqual(self.places(bytes(bad))[""], [(0, heads[5] + 512 + len(SMALL), "tar"), (heads[7], min(len(tar) - heads[7], 10240), "tar")])
        cut = tar[: heads[7] + 900]
        lines = self.hunt(cut)[0]
        self.assertEqual([line[:5] for line in lines if len(line) == 6], [["0", str(len(cut)), "tar", "likely", "claimed"]])
        self.assertIn("cut", lines[0][5])
        # All of it is searched if that is wanted, and it is still one archive.
        self.assertEqual([p[2] for p in self.places(tar, "--everything")[""]], ["tar", "zip", "zip", "zip"])

    def test_an_end_that_the_file_confirms(self):
        for data in (gzip.compress(b"a" * 50, mtime=0), gzip.compress(b"a" * 50, mtime=0) * 5):
            self.assertEqual([line[3:5] for line in self.hunt(data)[0]], [["sure", "claimed, confirmed"]])
            self.assertEqual([line[3:5] for line in self.hunt(data + b"\0")[0]], [["likely", "claimed"]])
            self.assertEqual(self.hunt(data[:-9])[0][-1][3:5], ["likely", "open"])

    def test_copies(self):
        inner = zipped([("small.zip", SMALL), ("more", random.Random(2).randbytes(50_000))])
        lines, remarks = self.hunt(zipped([("%03d.zip" % n, inner) for n in range(300)]))
        same = [r for r in remarks if r.startswith("the same: ")]
        self.assertEqual(same[0], "the same: 0/001.zip as 0/000.zip")
        self.assertEqual(len([s for s in same if s.endswith(" as 0/000.zip")]), 299)
        self.assertEqual([line[6] for line in lines if len(line) > 6][:2], ["0/000.zip", "0/000.zip > 0/small.zip"])

    def test_limits(self):
        deep = SMALL
        for _ in range(30):
            deep = gzip.compress(deep, mtime=0)
        # Two levels for the 16th: a member and what is in it.
        for options, levels in (([], 16), (["--levels", "3"], 3)):
            lines, remarks = self.hunt(deep, *options)
            self.assertEqual(max(line[6].count("(data)") for line in lines if len(line) > 6), levels)
            self.assertEqual([r for r in remarks if r.startswith("not examined")][0][:22], "not examined: 1 more i")
        wide = zipped([("%d.zip" % n, zipped([("x", b"%d" % n)])) for n in range(50)])
        lines, remarks = self.hunt(wide, "--contents", "20")
        self.assertEqual(len({line[6] for line in lines if len(line) > 6}), 20)
        self.assertIn("not examined: 30 more in 0: a limit is reached (--levels, --contents, --memory)", remarks)
        ratio = zipped([("%d" % n, bytes([n]) * (3 << 20)) for n in range(5)])
        _, remarks = self.hunt(ratio, "--decoded", "4")
        self.assertEqual(sum("a limit is reached (--decoded)" in r for r in remarks), 4)
        self.assertEqual([r for r in self.hunt(ratio)[1] if "limit" in r], [])

    def test_a_limit_within_a_finding(self):
        """The bytes that may be decoded end in the middle of what is found there: that says so, and the hunt goes on to its end."""
        rng = random.Random(1)
        inner = zipped([("%d" % n, rng.randbytes(1000)) for n in range(900)], zipfile.ZIP_STORED)
        packed = gzip.compress(foreign(500_000) + inner + foreign(300_000), mtime=0)
        data = foreign(77) + packed + foreign(50) + SMALL
        places = {"": [(77, len(packed), "gzip"), (len(data) - len(SMALL), len(SMALL), "zip")]}
        self.assertEqual({k: v for k, v in self.places(data).items() if k == ""}, places)
        self.assertEqual(self.places(data)["77/(data)"], [(500_000, len(inner), "zip")])
        lines, remarks = self.hunt(data, "--decoded", "1", "--least", "weak")
        self.assertEqual(sorted({(int(f[0]), f[2]) for f in lines if len(f) == 6}), [(77, "gzip"), (len(data) - len(SMALL), "zip")])
        self.assertTrue(any("a limit is reached (--decoded)" in r for r in remarks), remarks)

    def test_far_ahead_and_back(self):
        """Findings that say where they end, far ahead of where the search is: the content is not decoded from its start for each of them."""
        rng = random.Random(2)
        # A stored member before each archive makes the judge read at the end of the content, and the search goes on at its start.
        some = [zipped([("a", rng.randbytes(40_000)), ("b", b"\x50\x4b\x05\x06" * 9)], zipfile.ZIP_STORED) for _ in range(150)]
        whole = zipped([(str(n), data) for n, data in enumerate(some)], zipfile.ZIP_STORED)
        packed = gzip.compress(foreign(1000) + whole, 1, mtime=0)
        began = time.time()
        got = self.places(foreign(9) + packed)
        self.assertLess(time.time() - began, 30)
        # The stored archives are found by their own marks first, and the one around them at its end.
        self.assertEqual(len(got["9/(data)"]), 151)
        self.assertIn((1000, len(whole), "zip"), got["9/(data)"])
        self.assertEqual({n for _, n, _ in got["9/(data)"]}, {len(whole)} | {len(s) for s in some})

    def test_bombs(self):
        """Each would unpack to many gigabytes."""
        z = zlib.compressobj(9, 8, -15)
        kernel = z.compress(bytes(1 << 24)) + z.flush()

        def archive(entries, body):
            """A directory of (name, offset, packed, unpacked)."""
            d = b"".join(struct.pack("<IHHHHHHIIIHHHHHII", 0x02014B50, 20, 20, 0, 8, 0, 33, 0, p, u, len(n), 0, 0, 0, 0, 0, at) + n for n, at, p, u in entries)
            return body + d + struct.pack("<IHHHHIIH", 0x06054B50, 0, 0, len(entries), len(entries), len(d), len(body), 0)

        def local(name, p, u):
            return struct.pack("<IHHHHHIIIHH", 0x04034B50, 20, 0, 8, 0, 33, 0, p, u, len(name), 0) + name

        one = archive([(b"a", 0, len(kernel), 1 << 24)] * 20_000, local(b"a", len(kernel), 1 << 24) + kernel)
        # Members in one another: each has the headers of those behind it as stored blocks (Fifield, 2019).
        sizes = [(len(kernel) + 40 * n, (1 << 24) + 35 * n) for n in reversed(range(1000))]
        body, entries = b"", []
        for n, (p, u) in enumerate(sizes):
            entries.append((b"f%04d" % n, len(body), p, u))
            body += local(b"f%04d" % n, p, u) + (struct.pack("<BHH", 0, 35, 35 ^ 0xFFFF) if n < 999 else kernel)
        for name, data in (("one member again and again", one), ("members in one another", archive(entries, body))):
            began = time.time()
            _, remarks = self.hunt(data, "--decoded", "64")
            self.assertLess(time.time() - began, 240 if BURY.IN_PYTHON else 60, name)  # both take half a minute in Python
            self.assertRegex(remarks[-1], "^[0-9]+ sure", name)


if __name__ == "__main__":
    unittest.main()
