"""Names for what no plugin reads (spec/hunting.md, "The catalog"): the files, what fits in which order, and that both hosts say the same.

What hunts needs the command in Rust with hunting, which tools/test.sh builds; without it those tests are skipped.
"""

import hashlib
import json
import os
import random
import subprocess
import sys
import unittest
import zlib

from tests.test_hunt_buried import BURY, MISSING
from tests.test_hunt_inside import zipped
from tests.test_hunt_report import Base
from thirdparty.pparse import msg
from thirdparty.pparse.catalog import FORMATS, MANY

HERE = os.path.dirname(os.path.abspath(__file__))
SPEC = os.path.join(HERE, "..", "..", "spec")
#: Which damaged files are still good. rust/pparse-msg/tests/catalog.rs has the same number.
DAMAGED = "dd28cb671991e43e93bb3db64134185cde3c8f80d7f3b42ddbd2426fdffcf231"
PNG = b"\x89PNG\r\n\x1a\n" + b"".join(
    len(d).to_bytes(4, "big") + k + d + zlib.crc32(k + d).to_bytes(4, "big") for k, d in ((b"IHDR", b"\0\0\0\1\0\0\0\1\x08\0\0\0\0"), (b"IDAT", zlib.compress(b"\0\0")), (b"IEND", b""))
)
#: Bytes that nothing knows.
NOTHING = bytes(random.Random(5).choices(range(0xA0, 0xC0), k=5000))


def tag(data, at=0, name="magic", **more):
    return msg.Tag(name=name, bytes=data, at=at, **more)


def row(name, *tags, extensions=None, sweep=False, title="a title", mime=None):
    return msg.CatalogRow(name, title, 0, sweep, list(tags), mime, extensions)


def reads(data):
    try:
        msg.decode_catalog(data)
        return True
    except ValueError:
        return False


class Files(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(os.path.join(SPEC, "vectors", "catalog.json")) as f:
            cls.all = [(v["name"], bytes.fromhex(v["hex"]), v["valid"]) for v in json.load(f)["files"]]

    def test_they_are_as_generated(self):
        r = subprocess.run([sys.executable, os.path.join(SPEC, "vectors", "generate_catalog.py"), "--check"], capture_output=True, text=True)
        self.assertEqual((r.returncode, r.stderr), (0, ""))

    def test_good_ones_are_read_and_written_and_others_refused(self):
        for name, data, valid in self.all:
            with self.subTest(name):
                self.assertEqual(reads(data), valid)
                if valid:
                    self.assertEqual(msg.encode_catalog(msg.decode_catalog(data)), data)

    def test_damaged_ones(self):
        good = bytearray()
        for name, data, valid in self.all:
            for n in range(len(data) if valid else 0):
                self.assertFalse(reads(data[:n]), (name, n))
                for change in (1, 0x20, 0xFF):
                    good.append(reads(data[:n] + bytes([data[n] ^ change]) + data[n + 1 :]))
        self.assertEqual(hashlib.sha256(good).hexdigest(), DAMAGED)

    def test_the_one_that_comes_with_pparse(self):
        data = FORMATS.read_bytes()
        c = msg.decode_catalog(data)
        self.assertEqual((c.id, msg.encode_catalog(c)), ("formats", data))
        self.assertTrue(all("BSD-2-Clause" in s or "pparse" in s for s in c.sources), c.sources)
        png = [r for r in c.rows if r.name == "png"]
        self.assertEqual((png[0].title, png[0].mime, png[0].extensions, png[0].sweep), ("PNG image data", "image/png", ["png"], True))


class Both(Base):
    """Each hunt is made by both hosts, which have to print the same."""

    def run_it(self, *args):
        where = [a for p in BURY.PLUGINS[False] for a in ("--plugins", p)]
        rust = subprocess.run([BURY.PPARSE, *args, *where], capture_output=True)
        python = subprocess.run([sys.executable, "-m", "thirdparty.pparse", *args, *where], capture_output=True, cwd=os.path.dirname(HERE))
        self.assertEqual((python.returncode, python.stdout), (rust.returncode, rust.stdout), python.stderr)
        # The hosts have different words around an error.
        self.assertEqual(bool(python.stderr), bool(rust.stderr), (python.stderr, rust.stderr))
        return rust

    def catalog(self, *rows):
        path = os.path.join(os.path.dirname(self.top), "own.pparse-catalog")
        with open(path, "wb") as f:
            f.write(msg.encode_catalog(msg.Catalog("own", "1", ["tests"], list(rows))))
        return "--no-catalog", "--catalog", path

    def named(self, path, *options):
        """[(offset, length, format, evidence, also, by_name)], and the sums."""
        out = self.records(path, *options)
        return [(r["offset"], r["length"], r["format"], r["evidence"], r.get("also"), r.get("by_name")) for r in out if r["record"] == "named"], out[-1]


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Hunts(Both):
    def test_a_file_an_entry_and_a_place(self):
        z = zipped([("in.png", PNG), ("x.txt", b"hello")])
        self.file("a.png", PNG)
        self.file("blob", NOTHING[:1001] + PNG + NOTHING[:500] + z)
        out = self.hunt(self.top)
        self.assertRegex(out, r"(?m)^  a\.png +png, framed, sure \(PNG image data\)$")
        self.assertRegex(out, r"(?m)^    @1001 +png, framed, sure, %d bytes \(PNG image data\)$" % len(PNG))
        self.assertRegex(out, r"(?m)^      in\.png +png, framed, sure \(PNG image data\)$")
        self.assertIn("# 3 named by a catalog and not opened\n", out)
        listed = self.hunt(self.top, "--as", "list")
        self.assertIn("1001\t%d\tpng\tframed sure\texact\tbytes,chunks,sum\n" % len(PNG), listed)
        self.assertIn("0\t%d\tpng\tframed sure\texact\tbytes,extension,chunks,sum\t%d/in.png\n" % (len(PNG), 1001 + len(PNG) + 500), listed)

    def test_nothing_else_changes(self):
        self.file("blob", NOTHING[:1001] + PNG + NOTHING[:500] + zipped([("in.png", PNG)]))
        with_, without = self.records(self.top), self.records(self.top, "--no-catalog")
        self.assertEqual(with_[0].pop("catalogs")[0]["id"], "formats")
        self.assertEqual((with_[-1].pop("named"), with_[-1].pop("named_more")), (2, 0))
        self.assertEqual([r for r in with_ if r["record"] != "named"], without)
        self.assertNotIn("named", self.hunt(self.top, "--no-catalog"))

    def test_what_comes_first(self):
        own = self.catalog(row("short", tag(b"AB")), row("long", tag(b"ABCD")), row("same", tag(b"ABCD")), row("named", tag(b"AB"), extensions=["nam"]), row("other", extensions=["oth", "tar.oth"]), row("marked", tag(b"MARK"), extensions=["oth", "mrk"]))
        for name, data, want in (
            ("x", b"ABCDEF", ("long", ["bytes"], ["same", "named", "short"], None)),
            ("x.NAM", b"ABCDEF", ("named", ["bytes", "extension"], ["long", "same", "short"], None)),
            ("x.oth", b"ABCDEF", ("long", ["bytes", "name-disagrees"], ["same", "named", "short"], "marked")),
            ("x.oth", b"zzzzzz", ("other", ["extension"], None, None)),
            (".oth", b"ABxxxx", ("named", ["bytes"], ["short"], None)),
        ):
            with self.subTest(name=name, data=data):
                self.assertEqual(self.named(self.file(name, data), *own)[0], [(0, 6, *want)])
        self.assertEqual(self.named(self.file(".oth", b"zzzz"), *own)[0], [])
        # The mark of this one is known, and is not there.
        self.assertEqual(self.named(self.file("x.mrk", b"zzzz"), *own)[0], [])
        self.assertEqual(self.named(self.file("empty.oth", b""), *own)[0], [])

    def test_checks_and_the_end(self):
        few = msg.Check("required", 4, "u32le", msg.RangeTest(1, 100))
        own = self.catalog(row("sized", tag(b"SIZE", checks=[few]), sweep=True), row("late", tag(b"LATE", at=100), sweep=True))
        good, bad = b"SIZE" + (20).to_bytes(4, "little"), b"SIZE" + (9000).to_bytes(4, "little")
        data = bad + NOTHING[:300] + b"LATE" + good + NOTHING[:300]
        self.assertEqual(self.named(self.file("f", data), *own)[0], [(208, len(data) - 208, "late", ["bytes"], None, None), (312, len(data) - 312, "sized", ["bytes"], None, None)])
        # What would begin before the file is nothing.
        self.assertEqual(self.named(self.file("g", NOTHING[:99] + b"LATE" + NOTHING[:50]), *own)[0], [])

    def test_a_parser_makes_a_row_quiet(self):
        own = self.catalog(row("zip", tag(b"ABCD")), row("like-zip", tag(b"PK\x03\x04\x14")), row("jar", tag(b"PK\x03\x04"), tag(b"JARS", name="own")))
        self.assertEqual(self.named(self.file("a", b"ABCDEFGH"), *own)[0], [])
        self.assertEqual(self.named(self.file("b", b"PK\x03\x04\x14" + NOTHING[:90]), *own)[0], [])
        self.assertEqual([n[2] for n in self.named(self.file("c", b"JARS" + NOTHING[:90]), *own)[0]], ["jar"])

    def test_many_are_counted(self):
        own = self.catalog(row("many", tag(b"MANY", name="a"), tag(b"MANYMORE", name="b"), sweep=True), row("few", tag(b"FEW!"), sweep=True))
        data = b"MANYMORE" * (MANY + 7) + b"FEW!"
        got, end = self.named(self.file("f", data), *own)
        # The first is that of the file, and the two tags of a row are one thing.
        self.assertEqual([n[2] for n in got], ["many"] * (MANY + 1) + ["few"])
        self.assertEqual((end["named"], end["named_more"]), (MANY + 2, 6))

    def test_what_is_hidden_in_the_name_of_a_file(self):
        own = self.catalog(row("other", extensions=["oth"]))
        for name in (b"caf\xe9.oth", b"a\x1b[2J.oth", b"\xff\xfe.OTH"):
            self.file(name, NOTHING[:80])
        # The folder: the host in Rust takes no such name in the command.
        self.assertEqual([n[2] for n in self.named(self.top, *own)[0]], ["other"] * 3)

    def test_one_beside_the_plugins(self):
        folder = os.path.join(os.path.dirname(self.top), "plugins")
        os.mkdir(folder)
        os.rename(self.catalog(row("beside", tag(b"ABCD")))[2], os.path.join(folder, "own.pparse-catalog"))
        f = self.file("f", b"ABCDEFGH")
        self.assertEqual([c["id"] for c in self.records(f, "--plugins", folder)[0]["catalogs"]], ["formats", "own"])
        self.assertEqual([n[2] for n in self.named(f, "--plugins", folder)[0]], ["beside"])
        self.assertNotIn("catalogs", self.records(f, "--plugins", folder, "--no-catalog")[0])

    def test_a_bad_catalog_is_an_error(self):
        f = self.file("f", b"abc")
        for bad in (b"", b"\xa0", FORMATS.read_bytes()[:-1]):
            path = self.file("bad.pparse-catalog", bad)
            r = self.run_it("hunt", f, "--catalog", path)
            self.assertEqual((r.returncode, r.stdout), (2, b""))
            self.assertIn(b"this is not a catalog", r.stderr)
        self.assertEqual(self.run_it("hunt", f, "--catalog", path + ".none").returncode, 2)


if __name__ == "__main__":
    unittest.main()
