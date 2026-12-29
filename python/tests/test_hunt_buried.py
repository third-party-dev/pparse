"""What `pparse hunt` finds in files with buried fixtures (tools/bury.py), and that its results depend on the bytes alone.

It needs the command with hunting, which tools/test.sh builds; without it the tests are skipped.
"""

import importlib.util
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
from concurrent.futures import ThreadPoolExecutor

from tests import cases, fixture_path, xor_fixtures

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))


def load():
    spec = importlib.util.spec_from_file_location("bury", os.path.join(ROOT, "tools", "bury.py"))
    bury = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(bury)
    return bury


BURY = load()
MISSING = "no command with hunting: (cd rust && CARGO_TARGET_DIR=target/hunt cargo build --offline --release -p pparse-host --features catalog)"


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Buried(unittest.TestCase):
    """pparse-models runs this again with its formats: it gives `bury`."""

    bury = BURY
    fixtures = BURY.FIXTURES
    rounds = 40

    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.dir = d.name

    def hunt(self, data, *options, name="a.bin", wasm=False):
        path = xor_fixtures.link(data, os.path.join(self.dir, name))  # there are programs in some
        self.addCleanup(xor_fixtures.forget, path)
        return self.bury.hunt(path, *options, plugins=self.bury.PLUGINS[wasm])

    def each(self, work, items):
        """Most of the time is the command's, so several run at once."""
        with ThreadPoolExecutor(8) as pool:
            return list(pool.map(work, items))

    def test_found(self):
        def one(seed):
            data, plants = self.bury.bury(seed)
            self.assertEqual((data, plants), self.bury.bury(seed))
            bad = self.bury.compare(plants, self.hunt(data, name="%d.bin" % seed))
            # The map says something about each byte, once.
            where = [a for p in self.bury.PLUGINS[False] for a in ("--plugins", p)]
            out = subprocess.run([self.bury.PPARSE, "hunt", os.path.join(self.dir, "%d.bin" % seed), "--as", "json", *where], capture_output=True, check=True).stdout
            ranges = [(r["offset"], r["length"]) for r in map(json.loads, out.splitlines()) if r["record"] == "range"]
            ends = [0] + [offset + length for offset, length in ranges]
            if [offset for offset, _ in ranges] + [len(data)] != ends:
                bad.append("the map of %d has a gap: %s" % (seed, ranges))
            return bad

        self.assertEqual([line for bad in self.each(one, range(self.rounds)) for line in bad], [])

    def test_each_fixture(self):
        """Between foreign bytes it is found where it is, up to its end if it has one, or cases.py says why it is not."""
        why = {name: reason for reason, names in cases.NOT_FOUND.items() for name in names}

        def one(case):
            format, name = case[:2]
            data = cases.fixture(name)
            found = self.hunt(b"\x55" * 1004 + data + b"\x55" * 500, name="%s.bin" % name.replace("/", "_"))

            def right(f):
                end = len(data) + 500 * (f.end == "open")
                sure = f.value["confidence"] != "weak" or name in cases.WEAK
                return (f.format, f.start) == (format, 1004) and (f.length == end or f.length < end and format in cases.EARLY) and sure

            good = list(filter(right, found))
            if name in why:
                return "%s is found now" % name if good else None
            return None if good else "%s: %s" % (name, [f[:4] + (f.value["confidence"],) for f in found][:4])

        self.assertEqual([line for line in self.each(one, cases.CASES) if line], [])

    def test_every_path_of_the_fixtures(self):
        """`get` opens each path that a hunt prints, and gets a content's bytes, or no more than the finding has."""
        where = [a for p in self.bury.PLUGINS[False] for a in ("--plugins", p)]

        def one(r):
            how = ["--bytes"] if r["record"] == "content" else ["--depth", "0"]
            got = subprocess.run([self.bury.PPARSE, "get", r["path"], *how, *where], capture_output=True)
            if r["record"] == "content":
                # Of one with an error, some bytes aren't there.
                good = got.returncode == 0 and len(got.stdout) == r["length"] or "error" in r and got.returncode == 2 and len(got.stdout) < r["length"]
            else:
                # What follows a format in its file belongs to the finding, and not to the node.
                root = re.match(rb"\S+ @\d+:\d+\+(\d+)", got.stdout)
                good = root and int(root[1]) <= r["length"] and (got.returncode == 0 or b"! " in got.stdout)
            return [] if good else ["%s: %d %r" % (r["path"], got.returncode, got.stderr)]

        # The programs are encoded in the folder, so each is hunted by itself.
        paths = [self.fixtures, *(fixture_path(p) for p in xor_fixtures.encoded(self.fixtures))]
        out = b"".join(subprocess.run([self.bury.PPARSE, "hunt", path, "--as", "json", *where], capture_output=True).stdout for path in paths)
        records = [r for r in map(json.loads, out.splitlines()) if r["record"] in ("finding", "content") and "path" in r and r.get("length") is not None and "not_examined" not in r]
        self.assertGreater(len(records), 100)
        self.assertEqual([line for bad in self.each(one, records) for line in bad], [])

    def test_a_wrong_claim_hides_no_pickle(self):
        """Something that begins like a pickle, and a text in it that is longer than all that follows."""
        real = cases.fixture("sample-p2.pkl")
        false = b"\x80\x02](X" + struct.pack("<I", 1 << 30)
        found = self.hunt(b"\x55" * 100 + false + b"\x55" * 6000 + real + b"\x55" * 100 + real)
        at = 100 + len(false) + 6000
        self.assertEqual([(f.start, f.length) for f in found if f.value["confidence"] == "sure"], [(at, len(real)), (at + len(real) + 100, len(real))])

    def test_a_cut_archive_hides_nothing(self):
        """The first one says that its data goes on, and what is there is the second one."""
        rar = cases.fixture("rar4.rar")
        self.assertIn((400, len(rar), "exact"), [(f.start, f.length, f.end) for f in self.hunt(rar[:400] + rar + b"\x55" * 100)])

    def test_an_archive_that_is_not_in_itself(self):
        """Nothing of this one can be read, so all of it is a gap: it was found in that again, sixteen times."""
        data = cases.fixture("rar4.rar")[:200] + b"\x55" * 3000 + cases.fixture("stored.zip") * 3
        path = os.path.join(self.dir, "cut.bin")
        with open(path, "wb") as f:
            f.write(data)
        where = [a for p in self.bury.PLUGINS[False] for a in ("--plugins", p)]
        out = subprocess.run([self.bury.PPARSE, "hunt", path, "--as", "json", "--least", "weak", *where], capture_output=True, check=True).stdout
        found = [r["format"] for r in map(json.loads, out.splitlines()) if r["record"] == "finding"]
        self.assertEqual((found.count("rar"), "zip" in found), (1, True))

    def test_a_planted_fault_is_seen(self):
        """What the comparison is for."""
        data, plants = self.bury.bury(1)
        found = self.hunt(data)
        whole = next(p for p in plants if p.how == "whole")
        (good,) = [f for f in found if (f.format, f.start) == (whole.format, whole.start)]
        others = [f for f in found if f is not good]
        for wrong, word in ((others, "missing"), ([*others, good._replace(length=good.length - 1)], "wrong end"), ([*found, good], "found twice"), ([*found, good._replace(start=0)], "false")):
            (line,) = self.bury.compare(plants, wrong)
            self.assertTrue(line.startswith(word), line)

    def test_batch_size(self):
        for seed in (3, 4):
            data, _ = self.bury.bury(seed)
            want = self.hunt(data)
            for n, got in zip((1, 2, 3, 7, 1000), self.each(lambda n: self.hunt(data, "--batch", str(n), name="%d-%d.bin" % (seed, n)), (1, 2, 3, 7, 1000))):
                self.assertEqual(got, want, "batches of %d" % n)

    def test_wasm(self):
        for seed in (5, 6):
            data, _ = self.bury.bury(seed)
            self.assertEqual(self.hunt(data, wasm=True), self.hunt(data))

    def test_saved_state(self):
        """A hunt whose state goes through the host after each step, as when it is saved."""
        for seed in (9, 10):
            data, _ = self.bury.bury(seed)
            self.assertEqual(self.hunt(data, "--fresh-contexts", "--batch", "3"), self.hunt(data))

    def test_damage_does_not_end_a_hunt(self):
        """And it hides nothing: what is not damaged is there each time, however wrong the claims before it are."""
        made = {}
        for seed in range(11, 21):
            data, plants = self.bury.bury(seed)
            # One that is in an archive comes after it.
            last = plants[-2] if plants[-1].how == "inside" else plants[-1]
            made[seed] = data, last, [p for p in plants if p.start + p.length <= last.start]

        def one(n):
            rng = random.Random(n)
            data, last, others = made[11 + n % 10]
            bad = bytearray(data)
            for _ in range(20):
                p = rng.choice(others)
                bad[rng.randrange(p.start, p.start + p.length)] = rng.randrange(256)
            return last, self.hunt(bytes(bad), name="%d.bin" % n)

        for last, found in self.each(one, range(100)):
            self.assertIn((last.format, last.start), [f[:2] for f in found])
            self.assertLessEqual({f.value["confidence"] for f in found}, {"sure", "likely", "weak"})

    def test_everything(self):
        """What is skipped by default is found with --everything, and nothing is lost."""
        data, _ = self.bury.bury(7)
        less, more = self.hunt(data), self.hunt(data, "--everything")
        self.assertLessEqual({f[:4] for f in less}, {f[:4] for f in more})
        self.assertFalse(any("skipped" in f.value for f in more))

    def test_growing_input(self):
        """A finding stays when more bytes come: with the same start and format, and an exact end where it was."""
        data, plants = self.bury.bury(8)
        begin = plants[0].start
        # Every cut in the first plants, and then some.
        cuts = sorted({*range(begin, min(begin + 400, len(data))), *range(begin, len(data), 211), len(data)})
        found = self.each(lambda n: self.hunt(data[:n], name="%d.bin" % n), cuts)
        for before, after, n in zip(found, found[1:], cuts[1:]):
            self.assertEqual(withdrawn(before, after), [], "with %d bytes" % n)
        self.assertGreater(len(found[-1]), 3)
        self.assertNotEqual(withdrawn(found[-1], found[-1][1:]), [])

    # ----- the rules -----

    def zip(self, *members):
        out = io.BytesIO()
        with zipfile.ZipFile(out, "w") as z:
            for name, data in members:
                z.writestr(zipfile.ZipInfo(name), data)
        return out.getvalue()

    def spans(self, found):
        return [(f.format, f.start, f.length, f.end) for f in found]

    def test_confidence(self):
        """Sure is an end that is known, and a parser that reads it; likely is what can be read."""
        a = self.zip(("a", b"1" * 50), ("b", b"2" * 60))
        end = a.index(b"PK\x05\x06")
        for data, want in ((a, "sure"), (a[:end], "likely"), (a[:60], "likely")):
            (f,) = self.hunt(b"\x01" * 9 + data + b"\x01" * 200)
            self.assertEqual(f.value["confidence"], want, len(data))

    def test_a_format_that_ends_where_nothing_says_so(self):
        """Its parser fails at the first byte that is not of the format any more. It read the rest, so that is a finding."""
        xml = b'<?xml version="1.0"?>\n<a><b/></a>\n<!-- c -->\n'
        java = b"\xac\xed\x00\x05t\x00\x03abc"
        for format, data in (("xml", xml), ("java", java)):
            for behind in (b"\x55" * 9, bytes(9), data):
                found = self.hunt(b"\x01" * 9 + data + behind)
                self.assertEqual((found[0][:4], found[0].value["confidence"], "error" in found[0].value), ((format, 9, len(data), "claimed"), "likely", True))
                # The hunt goes on right behind it.
                self.assertEqual([f[:3] for f in found[1:]], [(format, 9 + len(data), len(data))] if behind == data else [])
        # Broken before anything of it was whole; or pieces of XML in a program, with zeros between them.
        for data in (xml[:30], java[:4], b'<?xml version="1.0"?><a>\0\0<b/></a>'):
            (f,) = self.hunt(b"\x01" * 9 + data + b"\x01" * 9)
            self.assertEqual((f.end, f.value["confidence"]), ("open", "weak"))

    def run_text(self, data, *options):
        """(lines, MiB) of the command without --dump. `self.read` is how many bytes it read."""
        path = os.path.join(self.dir, "text.bin")
        with open(path, "wb") as f:
            f.write(data)
        where = [a for d in self.bury.PLUGINS[0] for a in ("--plugins", d)]
        r = subprocess.run([self.bury.PPARSE, "hunt", path, "--as", "list", "--stats", *options, *where], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.read = int(r.stderr.split("bytes_read=")[1].split()[0])
        return r.stdout.splitlines(), int(r.stderr.split("peak_rss_kib=")[1].split()[0]) / 1024

    def test_memory(self):
        """Trees go first, and then findings are only counted. No finding that is there is less sure for it."""
        a = self.zip(("a", b"1" * 50)) + b"\x01" * 7
        n = 6000
        few, _ = self.run_text(a * 2)
        all, more = self.run_text(a * n)
        read = self.read
        self.assertEqual(all[-1], "# %d sure, 0 likely, 0 weak; %d places looked at, %d bytes skipped" % (n, 2 * n, 22 * n))
        cut, less = self.run_text(a * n, "--memory", "4")
        self.assertEqual((few[1:3], cut[1:3]), (all[1:3], all[1:3]))
        kept = sum(line[0] != "#" for line in cut)
        self.assertEqual(cut[-1], "# %d more were found and not kept: the memory for findings is used up (--memory)" % (n - kept))
        self.assertTrue(any(line.startswith("# %d sure, 0 likely, 0 weak; %d places" % (kept, 2 * n)) for line in cut[-3:]), cut[-3:])
        self.assertTrue(0 < kept < n)
        self.assertLess(less, more)
        # Trees alone fit after they are dropped. What a node takes is a matter of the host.
        self.assertEqual(self.run_text(a * n, "--memory", "48" if self.bury.IN_PYTHON else "24")[0], all)
        # And none of them is parsed again at the end.
        self.assertEqual(self.read, read)

    def test_a_finding_that_is_too_large(self):
        """Its parse stops at the limit. That says nothing against it, and what follows is found."""
        big = json.dumps(["%06d" % n for n in range(60_000)]).encode()
        archive = self.zip(("big.json", big), ("b.json", b"[1]"))
        after = self.zip(("a.json", b"[2]"))
        path = os.path.join(self.dir, "large.bin")
        with open(path, "wb") as f:
            f.write(archive + b"\x01" * 500 + after)
        where = [a for d in self.bury.PLUGINS[False] for a in ("--plugins", d)]

        def found(*options):
            out = subprocess.run([self.bury.PPARSE, "hunt", path, "--as", "json", *options, *where], capture_output=True, check=True).stdout
            records = [json.loads(line) for line in out.splitlines()]
            names = {r["id"]: r["name"] for r in records if r["record"] == "content"}
            return {names[r["parent"]]: (r["format"], r["confidence"], "error" in r) for r in records if r["record"] == "finding" and r["parent"] in names}

        small = {"b.json": ("json", "sure", False), "a.json": ("json", "sure", False)}
        self.assertEqual(found("--memory", "8"), {"big.json": ("json", "likely", True), **small})
        self.assertEqual(found(), {"big.json": ("json", "sure", False), **small})

    def test_least(self):
        a = self.zip(("a", b"1" * 50), ("b", b"2" * 60))
        data = a + b"\x01" * 7 + a[:60] + b"\x01" * 200
        for least, shown, hidden in (("sure", 1, 1), ("likely", 2, 0), ("weak", 2, 0)):
            lines, _ = self.run_text(data, "--least", least)
            self.assertEqual(sum(not l.startswith("#") for l in lines), shown)
            self.assertEqual("# %d are not shown: --least weak shows all" % hidden in lines, hidden > 0)
        path = os.path.join(self.dir, "text.bin")
        for options, message in ((["--least", "maybe"], "--least takes sure, likely or weak, not maybe"), (["--memory", "0"], "--memory takes a number of MiB, not 0"),
                                 (["--parser", "zip"], "zip does not hunt; --parser takes hunt, hunt-disk or hunt-memory")):
            r = subprocess.run([self.bury.PPARSE, "hunt", path, "--as", "list", *options, "--plugins", *self.bury.PLUGINS[0][:1]], capture_output=True, text=True)
            self.assertEqual((r.returncode != 0, message in r.stderr), (True, True), r.stderr)

    def test_two_that_touch(self):
        a, b = self.zip(("a", b"1")), self.zip(("b", b"22"), ("c", b"3"))
        self.assertEqual(self.spans(self.hunt(b"\x01" * 9 + a + b + b"\x01")), [("zip", 9, len(a), "exact"), ("zip", 9 + len(a), len(b), "exact")])

    def test_parts_are_joined(self):
        """Without an end record: up to the last member that is whole, or to the directory."""
        a = self.zip(("a", b"1" * 50), ("b", b"2" * 60))
        directory, end = a.index(b"PK\x01\x02"), a.index(b"PK\x05\x06")
        (f,) = self.hunt(b"\x01" * 9 + a[:end] + b"\x01" * 200)
        self.assertEqual((f[:4], f.value["parts"], f.value["checked"]), (("zip", 9, directory, "claimed"), 2, directory))
        # The first bytes are missing: the members that are left, and the directory with the end record.
        second = a.index(b"PK\x03\x04", 4)
        (f,) = self.hunt(a[9:])
        self.assertEqual((f[:3], f.value["parts"]), (("zip", second - 9, len(a) - second), 2))
        self.assertIn("start-missing", f.value["evidence"])

    def test_one_inside_a_member_and_one_between_members(self):
        inner, hidden = self.zip(("i", b"inner")), self.zip(("h", b"hidden"))
        a = self.zip(("in.zip", inner), ("b", b"2"))
        found = self.hunt(b"\x01" * 9 + a)
        self.assertEqual(self.spans(found), [("zip", 9 + a.index(inner), len(inner), "exact"), ("zip", 9, len(a), "exact")])
        # Between two members, where no member has it. The places in the directory and the end record are moved.
        second, directory, end = a.index(b"PK\x03\x04", a.index(inner) + len(inner)), a.index(b"PK\x01\x02", a.index(inner) + len(inner)), a.rindex(b"PK\x05\x06")
        b = bytearray(a[:second] + hidden + a[second:])
        n = len(hidden)
        entry = b.index(b"PK\x01\x02", directory + n + 4)
        b[entry + 42 : entry + 46] = (second + n).to_bytes(4, "little")
        b[end + n + 16 : end + n + 20] = (directory + n).to_bytes(4, "little")
        self.assertEqual(zipfile.ZipFile(io.BytesIO(bytes(b))).read("b"), b"2")
        found = self.hunt(bytes(b))
        self.assertEqual(self.spans(found), [("zip", a.index(inner), len(inner), "exact"), ("zip", second, n, "exact"), ("zip", 0, len(b), "exact")])

    def test_a_comment_that_is_not_there(self):
        """The length of a comment is claimed: what is in it is searched all the same."""
        a = bytearray(self.zip(("a", b"1")))
        a[-2:] = (500).to_bytes(2, "little")
        b = self.zip(("b", b"2"))
        found = self.hunt(bytes(a) + b"\x01" * 20 + b + b"\x01" * 900)
        self.assertEqual(self.spans(found), [("zip", 0, len(a) + 500, "claimed"), ("zip", len(a) + 20, len(b), "exact")])
        self.assertFalse(any("confirmed" in f.value for f in found))

    def test_nothing(self):
        self.assertEqual(self.hunt(b""), [])
        self.assertEqual(self.hunt(bytes(5000)), [])


def withdrawn(before, after):
    """The findings of a cut file that are not in the longer one. A part may be joined, and a weak one without an end be a member of one that begins before it."""
    out = []
    for f in before:
        same = [g for g in after if g.format == f.format and g.start == f.start and (f.end != "exact" or (g.end, g.length) == (f.end, f.length))]
        part = "parts" in f.value or (f.value["confidence"], f.end) == ("weak", "open")
        inside = [g for g in after if part and g.format == f.format and g.start <= f.start < g.start + g.length]
        if not same and not inside:
            out.append(f)
    return out


if __name__ == "__main__":
    unittest.main()
