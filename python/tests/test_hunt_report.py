"""What `pparse hunt` prints about files and folders, in its three forms (spec/hunt-report.md), and that each path in it opens.

It needs the command with hunting, which tools/test.sh builds; without it the tests are skipped.
"""

import base64
import gzip
import io
import json
import os
import random
import re
import struct
import subprocess
import tempfile
import unittest
import zipfile

from tests.test_hunt_buried import BURY, MISSING
from tests.test_hunt_inside import foreign, tarred, zipped
from thirdparty.pparse.discovery import Discovery
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store
from thirdparty.pparse.unipath import Resolver, UnipathError

SPEC = os.path.join(os.path.dirname(__file__), "..", "..", "spec")
JSON = zipped([("x.json", b'{"a": 1}')])


def rules():
    """{record: (keys that it has, keys that it can have)}, from the schema."""
    out = {}
    with open(os.path.join(SPEC, "cddl", "report.cddl")) as f:
        for body in re.findall(r"^report-\w+ = (\{ \"record\".*\})$", f.read(), re.M):
            keys = re.findall(r"(\? )?\"([a-z_]+)\": (\"\w+\")?", body)
            out[keys[0][2].strip('"')] = ({k for q, k, _ in keys if not q}, {k for _, k, _ in keys})
    return out


class Base(unittest.TestCase):
    """Files in a folder of their own, and a hunt of them."""

    maxDiff = None

    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.top = os.path.join(d.name, "top")
        os.mkdir(self.top)

    def file(self, name, data):
        path = os.path.join(os.fsencode(self.top), name if isinstance(name, bytes) else name.encode())
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as f:
            f.write(data)
        return os.fsdecode(path)

    def run_it(self, *args):
        """Without names from the catalog, which test_hunt_catalog.py is about: what they are belongs to its version."""
        where = [a for p in BURY.PLUGINS[False] for a in ("--plugins", p)]
        return subprocess.run([BURY.PPARSE, *args, *where, *(["--no-catalog"] if args[0] == "hunt" else [])], capture_output=True)

    def hunt(self, *args, code=0):
        r = self.run_it("hunt", *args)
        self.assertEqual((r.returncode, r.stderr), (code, b""))
        return r.stdout.decode()

    def records(self, *args, code=0):
        out = [json.loads(line) for line in self.hunt(*args, "--as", "json", code=code).splitlines()]
        known, ids = rules(), set()
        self.assertEqual((out[0]["record"], out[-1]["record"]), ("hunt", "end"))
        for r in out:
            has, can = known[r["record"]]
            self.assertTrue(has <= set(r) <= can, r)
            self.assertTrue(r.get("parent") is None or r["parent"] in ids, r)
            self.assertNotIn(r.get("id"), ids)
            ids.add(r.get("id"))
            ids.discard(None)
        return out


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Report(Base):
    def zoo(self):
        """A folder with files in files."""
        self.file("a/bundle.zip", zipped([("m/x.json", b"[1, 2]"), ("notes.bin", foreign(700) + JSON + foreign(300, 2)), ("readme", b"nothing " * 9)]))
        self.file("a/twice.tar", tarred([("same", JSON), ("same", zipped([("y.json", b"[3]")])), ("copy", JSON)]))
        self.file("disk", foreign(4096) + tarred([("old.tgz", gzip.compress(foreign(99) + JSON, mtime=0))]) + foreign(500) + gzip.compress(b"first", mtime=0) + gzip.compress(JSON, mtime=0) + foreign(77))
        self.file(b"caf\xe9 #1.zip", JSON)
        self.file("empty", b"")
        self.file("plain.txt", b"just words\n" * 30)

    def test_the_tree(self):
        self.zoo()
        self.file("wrong.tar", JSON)
        self.assertEqual(
            self.hunt(self.top).replace(self.top, "top"),
            "top/\n"
            "  a/\n"
            "    bundle.zip                                  zip, sure\n"
            "      m/x.json                                  json, sure\n"
            "      notes.bin\n"
            "        @700                                    zip, sure, 120 bytes\n"
            "          x.json                                json, sure\n"
            "    twice.tar                                   tar, sure\n"
            "      same (1)                                  zip, sure\n"
            "        x.json                                  json, sure\n"
            "      same (2)                                  zip, sure\n"
            "        y.json                                  json, sure\n"
            "      copy                                      the same as 0/same (1)\n"
            "  caf\\xe9 #1.zip                                zip, sure\n"
            "    x.json                                      json, sure\n"
            "  disk\n"
            "    @4096                                       tar, likely, 10240 bytes, end claimed\n"
            "      old.tgz                                   gzip, sure\n"
            "        (data)\n"
            "          @99                                   zip, sure, 120 bytes\n"
            "            x.json                              json, sure\n"
            "    @14836                                      gzip, likely, 111 bytes, end claimed\n"
            "      (data 2)                                  zip, sure\n"
            "        x.json                                  the same as 4096/old.tgz > 0/(data) > 99/x.json\n"
            "  wrong.tar                                     zip, sure; the name says tar\n"
            "    x.json                                      json, sure\n" + self.hunt(self.top)[self.hunt(self.top).index("# "):],
        )

    def test_every_path_opens(self):
        self.zoo()
        n = 0
        for r in self.records(self.top):
            if r["record"] == "finding":
                g = self.run_it("get", r["path"], "--depth", "0")
                self.assertEqual((g.returncode, g.stderr), (0, b""), r["path"])
                self.assertIn(b"+%d" % r["length"], g.stdout.split(b"\n")[0], r["path"])
            elif r["record"] == "content":
                g = self.run_it("get", r["path"], "--bytes")
                self.assertEqual((g.returncode, g.stderr, len(g.stdout)), (0, b"", r["length"]), r["path"])
            else:
                continue
            n += 1
        self.assertGreater(n, 30)

    def test_the_list_says_the_same(self):
        self.zoo()
        lines = [line.split("\t")[:4] for line in self.hunt(self.top, "--as", "list", "--least", "weak").splitlines() if line[0] != "#"]
        found = [[str(r["offset"]), str(r["length"]), r["format"], r["confidence"]] for r in self.records(self.top) if r["record"] == "finding"]
        self.assertEqual(lines, found)

    def test_jobs_change_nothing(self):
        self.zoo()
        for n in range(60):
            self.file("many/%02d.zip" % n, zipped([("n%d.json" % n, b"[%d]" % n)]))
        for form in ("tree", "list", "json"):
            one = self.hunt(self.top, "--as", form, "--jobs", "1")
            self.assertEqual(one, self.hunt(self.top, "--as", form, "--jobs", "8"))
            self.assertIn("59", one)

    def test_what_is_not_a_file(self):
        self.file("d/a.zip", JSON)
        os.symlink("d", os.path.join(self.top, "link"))
        os.symlink("nowhere", os.path.join(self.top, "lost"))
        os.mkfifo(os.path.join(self.top, "pipe"))
        got = {r["name"]: r for r in self.records(self.top) if r["record"] == "other"}
        self.assertEqual({n: (r["kind"], r.get("target")) for n, r in got.items()}, {"link": ("link", "d"), "lost": ("link", "nowhere"), "pipe": ("pipe", None)})
        self.assertIn("a link, not followed", self.hunt(self.top, "--all"))
        self.assertNotIn("lost", self.hunt(self.top))
        # What is named is followed.
        self.assertEqual([r["name"] for r in self.records(os.path.join(self.top, "link")) if r["record"] == "file"], ["a.zip"])
        r = self.run_it("hunt", os.path.join(self.top, "lost"))
        self.assertEqual((r.returncode, r.stdout), (2, b""))
        self.assertIn("read once", self.hunt(os.path.join(self.top, "pipe"), code=1))

    @unittest.skipIf(hasattr(os, "geteuid") and os.geteuid() == 0, "root can read everything")
    def test_what_cannot_be_read(self):
        os.chmod(self.file("b/closed.zip", JSON), 0)
        self.file("c.zip", JSON)
        os.mkdir(os.path.join(self.top, "a"))
        os.chmod(os.path.join(self.top, "a"), 0)
        self.addCleanup(os.chmod, os.path.join(self.top, "a"), 0o700)
        out = self.records(self.top, code=1)
        self.assertEqual([(r["name"], r["error"]) for r in out if r["record"] == "unreadable"], [("a", "Permission denied"), ("closed.zip", "Permission denied")])
        self.assertEqual((out[-1]["unreadable"], out[-1]["files"], out[-1]["sure"]), (2, 1, 2))
        tree = self.hunt(self.top, code=1)
        self.assertIn("a  not read: Permission denied\n", tree)
        self.assertIn("2 not read", tree)

    def test_names_cannot_move_the_cursor(self):
        self.file(b"red\x1b[31m\n@0  pytorch, sure.zip", zipped([("in\x1b]0;t\x07side\u202e.json", b"[1]")]))
        tree = self.hunt(self.top)
        self.assertEqual([c for c in tree if ord(c) < 32 and c != "\n"], [])
        self.assertNotIn("\u202e", tree)
        self.assertIn(r"red\u{1b}[31m\n@0  pytorch, sure.zip", tree)
        self.assertEqual([r["name"] for r in self.records(self.top) if r["record"] == "file"], ["red\x1b[31m\n@0  pytorch, sure.zip"])

    def test_a_name_that_is_not_text(self):
        self.file(b"caf\xe9.zip", JSON)
        name = next(r["name"] for r in self.records(self.top) if r["record"] == "file")
        self.assertEqual(base64.urlsafe_b64decode(name["base64url"] + "=="), b"caf\xe9.zip")

    def test_the_reasons_in_a_path(self):
        path = self.file("a.tar", JSON)
        self.file("b.zip", JSON)
        query = lambda *o: [r["path"].partition("ns+zip:/")[2] for r in self.records(self.top, *o) if r.get("format") == "zip"]  # noqa: E731
        by = "hint.by=end-record,directory,member"
        self.assertEqual(query(), ["?" + by + "&hint.name=tar", ""])
        self.assertEqual(query("--reasons", "always"), ["?" + by + "&hint.name=tar", "?" + by])
        self.assertEqual(query("--reasons", "never"), ["", ""])
        r = next(r for r in self.records(path) if r["record"] == "finding")
        self.assertEqual((r["named"], r["evidence"]), (["tar"], ["end-record", "directory", "member"]))
        self.assertIn("ns+zip:/?" + by, self.hunt(path, "--paths"))

    def test_the_map(self):
        zip_, tgz = zipped([("a.json", b"[1]"), ("b", b"2" * 400)]), gzip.compress(foreign(5000), mtime=0)
        data = foreign(1000) + zip_ + foreign(500) + tgz + foreign(30)
        path = self.file("disk", data)
        out = self.records(path)
        ranges = [(r["kind"], r["offset"], r["length"]) for r in out if r["record"] == "range"]
        self.assertEqual(sum(r[2] for r in ranges), len(data))
        self.assertEqual([r[1] for r in ranges], [sum(r[2] for r in ranges[:n]) for n in range(len(ranges))])
        self.assertEqual(ranges[:3], [("unexplained", 0, 1000), ("explained", 1000, len(zip_)), ("unexplained", 1000 + len(zip_), 500)])
        by = next(r["by"] for r in out if r["record"] == "range" and r["kind"] == "explained")
        self.assertEqual([(r["format"], r["offset"]) for r in out if r.get("id") in by], [("zip", 1000)])
        self.assertIn("explained: zip @1000", self.hunt(path, "--map"))
        self.assertEqual([r for r in self.records(self.file("empty", b"")) if r["record"] == "range"], [])

    def test_what_nothing_explains(self):
        """Weights without a header, between other things, are named in the map, and are no findings."""
        rng = random.Random(5)
        numbers = [rng.gauss(0, 0.05) for _ in range(1 << 16)]
        parts = [(None, zipped([("a.json", b"[1]")])), ("f32", struct.pack("<65536f", *numbers)), (None, zipped([("b.json", b"[2]")])), ("f16", struct.pack("<65536e", *numbers)), (None, JSON), ("random", rng.randbytes(20000)), (None, JSON), (None, rng.randbytes(9000))]
        path = self.file("disk", b"".join(d for _, d in parts))
        out = self.records(path)
        want, at = [], 0
        for name, d in parts:
            if name:
                want.append((name, at, len(d)))
            at += len(d)
        self.assertEqual([(r["resembles"], r["offset"], r["length"]) for r in out if r["record"] == "range" and "resembles" in r], want)
        self.assertEqual({r["format"] for r in out if r["record"] == "finding" and r["confidence"] != "weak"}, {"zip", "json"})
        self.assertIn("unexplained, resembles f32", self.hunt(path, "--map"))

    def test_a_member_is_shown_once(self):
        """That of a stored entry is found by its own mark, too, before the archive around it is."""
        inner = zipped([("x.json", b"[1]")])
        data = foreign(300) + zipped([("in.zip", inner)], zipfile.ZIP_STORED) + foreign(40)
        path = self.file("disk", data)
        tree = self.hunt(path)
        places = [line.split()[0] for line in tree.splitlines() if line.startswith("  @")]
        self.assertEqual(places, sorted(places, key=lambda p: int(p[1:])))
        # Its own contents refer to this one, so it stays.
        self.assertEqual(len(places), 2)
        self.assertEqual(sum(r["record"] == "finding" for r in self.records(path)), 4)

    def test_a_long_list_is_cut_in_the_tree_only(self):
        path = self.file("row", b"".join(foreign(64, n) + zipped([("%d.json" % n, b"[%d]" % n)]) for n in range(70)))
        tree = self.hunt(path)
        self.assertIn("(20 more here: --all shows them)", tree)
        self.assertEqual(self.hunt(path, "--all").count("zip, sure"), 70)
        for text in (tree, self.hunt(path, "--as", "list")):
            self.assertIn("# 140 sure", text)

    def test_wrong_options(self):
        for args, why in ((["x", "--as", "html"], b"--as takes tree, list or json"), (["x", "--reasons", "no"], b"--reasons takes"), ([], b"PATH"), (["/no/such/file"], b"No such file")):
            r = self.run_it("hunt", *args)
            self.assertEqual((r.returncode, r.stdout), (2, b""))
            self.assertIn(why, r.stderr)


class Examples(unittest.TestCase):
    def test_the_examples_fit_the_schema(self):
        with open(os.path.join(SPEC, "vectors", "hunt-report.json")) as f:
            examples = json.load(f)["records"]
        known = rules()
        self.assertEqual({r["record"] for r in examples}, set(known))
        for r in examples:
            has, can = known[r["record"]]
            self.assertTrue(has <= set(r) <= can, r)


if __name__ == "__main__":
    unittest.main()
