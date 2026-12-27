"""What hunting adds to messages and manifests, the names of formats, and what the host answers a hunt (spec/hunting.md)."""

import hashlib
import io
import json
import os
import random
import struct
import subprocess
import sys
import tempfile
import unittest

from tests import ROOT, cases
from tests.test_hunt_buried import BURY
from thirdparty.pparse import cbor, matcher, msg
from thirdparty.pparse.discovery import Registry, _add_bundle, _add_plugin, _Found, _Unusable
from thirdparty.pparse.discovery import Discovery
from thirdparty.pparse.driver import Driver, Plugins, Sources, Trap, Unlimited
from thirdparty.pparse.matcher import Hit, Matcher, OwnTag, _fits, tags_of
from thirdparty.pparse.scanner import Sample, Scanner
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store

#: which damaged messages and identifications are still good. pparse-msg/tests/hunt.rs has the same number.
DAMAGED = "d94276d02cb7e8d3c7ae134f0183aae9c705d32b8aa057a1c3bbaaff72d2cd8a"


def vectors():
    with open(os.path.join(ROOT, "spec", "vectors", "hunt.json")) as f:
        return json.load(f)


def reads(codec, data):
    """If ``data`` is good, and then it is written the same again."""
    try:
        v = codec.decode(data)
    except cbor.CborError:
        return False
    assert codec.encode(v) == data, data.hex()
    return True


class Vectors(unittest.TestCase):
    def cases(self):
        v = vectors()
        for c in v["messages"]:
            yield c, msg.OUTPUT if c["kind"] == "output" else msg.INPUT
        for c in v["identifications"]:
            yield c, msg.IDENTIFICATION

    def test_good_ones_are_read_and_written_and_others_refused(self):
        for c, codec in self.cases():
            with self.subTest(c["name"], reason=c["reason"]):
                self.assertEqual(reads(codec, bytes.fromhex(c["hex"])), c["valid"])

    def test_damaged_ones(self):
        good = hashlib.sha256()
        for c, codec in self.cases():
            data = bytes.fromhex(c["hex"])
            if not c["valid"] or len(data) > 600:
                continue
            for n in range(len(data)):
                self.assertFalse(reads(codec, data[:n]), (c["name"], n))
                for change in (1, 0x20, 0xFF):
                    good.update(b"\1" if reads(codec, data[:n] + bytes([data[n] ^ change]) + data[n + 1 :]) else b"\0")
        self.assertEqual(good.hexdigest(), DAMAGED)

    def test_a_bad_value_is_not_written_either(self):
        for codec, v in (
            (msg.WORD, "Not a word"),
            (msg.MIME, "application"),
            (msg.TAG, msg.Tag("t", 0, bytes=b"x")),
            (msg.TAG, msg.Tag("t", 0, shape="flatbuffer")),
            (msg.REQUEST, msg.StatsReq(1, msg.Range(1, 0, 1), 255)),
            (msg.REPLY_RESULT, msg.JudgeReply([msg.Candidate(0, 1, "open", 2, False, ["x"], None)])),
        ):
            with self.subTest(v), self.assertRaises(cbor.CborError):
                codec.enc(bytearray(), v)


class Answers:
    """A context that gives outputs in order, the last one again and again; None is a trap."""

    def __init__(self, outputs):
        self.outputs = list(outputs)

    def step(self, data):
        out = self.outputs.pop(0) if len(self.outputs) > 1 else self.outputs[0]
        if out is None:
            raise Trap
        return out


class Judging(Plugins):
    def __init__(self, table, outputs):
        self.table, self.outputs = table, outputs

    def version(self, parser):
        return "1"

    def context(self, parser):
        return Answers(self.outputs)

    def scanner(self):
        return self.table


class Zeros(Sources):
    def read_up_to(self, r):
        return bytes(max(0, min(r.length, 2000 - r.offset)))


class Host(unittest.TestCase):
    """What pparse-hunt and pparse-core answer in the shared cases, this host answers, too."""

    def test_shared_sweeps(self):
        for c in vectors()["sweeps"]:
            tags = [(e, t) for e, i in c["entries"].items() for t in tags_of(msg.IDENTIFICATION.decode(bytes.fromhex(i)))]
            if c["tags"] is not None:
                tags = [(e, t) for e, t in tags if [e, t.name] in c["tags"]]
            m, data = Matcher(tags), bytes.fromhex(c["data"])
            hits, following = m.sweep(lambda at, n: data[at : at + n], c["space"], c["range"], c["align"], c["max"])
            with self.subTest(c["name"]):
                self.assertEqual(([[*m.tag(h.tag), h.offset, h.passed, h.unknown] for h in hits], following), (c["hits"], c["next"]))

    def test_shared_judges(self):
        for c in vectors()["judges"]:
            tags = [msg.Tag("t", 8, bytes=b"abcd"), msg.Tag("u", None, bytes=b"efgh")]
            table = Scanner()
            table.add_manifest(msg.Manifest("f", "1", "native", 1, None, ["parser"], ident(tags=tags, judge=c["judge"]), [], [], None, []))
            store = Store()
            source = store.source_add("file:///t", "file", ("final", 2000))
            driver = Driver(store, Judging(table, [o if o is None else bytes.fromhex(o) for o in c["outputs"]]), Zeros(), Unlimited())
            low, high = c["space"]
            said = bytearray()
            msg.VERDICT.enc(said, driver.judge_hit(cbor.Span(source, low, high - low), c["entry"], c["tag"], c["offset"]))
            with self.subTest(c["name"]):
                self.assertEqual(said.hex(), c["verdict"])

    def test_a_search_of_each_place_finds_the_same(self):
        """Patterns with masks, and ranges, spaces and limits of all kinds."""
        r = random.Random(3)
        for round in range(300):
            data = bytes(r.choice(b"\0\0ab\xff") for _ in range(r.randrange(1, 300)))
            tags = []
            for n in range(r.randrange(1, 6)):
                b = bytes(r.choice(b"\0ab\xff") for _ in range(r.randrange(2, 5)))
                mask = b"" if r.random() < 0.5 else bytes(r.choice((255, 255, 0x0F, 0)) for _ in b)
                at = r.choice((None, 0, 3))
                checks = (msg.Check("required", r.randrange(-4, 5), "u16be", msg.RangeTest(0, 0xFF00)), msg.Check("supporting", 2, "u8", msg.FitsTest(1)))
                tags.append(("e%d" % r.randrange(3), OwnTag("t%d" % n, b, mask, at, 1 if at is None else r.choice((1, 2)), checks[: r.randrange(3)], None, r.random() < 0.3)))
            m = Matcher(tags)
            space = sorted(r.choices(range(len(data) + 1), k=2))
            low, high = sorted(r.choices(range(space[0], space[1] + 1), k=2))
            align, most = r.choice((1, 2, 3)), r.choice((1, 5, 1000))
            want = [Hit(o, n, *bits) for o in range(low, high) for n, (_, t) in enumerate(m.tags) if (bits := _fits(t, data, 0, o, space, align)) is not None]
            got, at = [], low
            while at is not None and at < high:
                hits, at = m.sweep(lambda o, n: data[o : o + n], space, (at, high), align, most)
                got += hits
            self.assertEqual(got, want, round)

    def test_stats(self):
        data = bytes(range(256)) * 5 + b"abc"
        store = Store()
        sources = SourceSet()
        with tempfile.NamedTemporaryFile() as f:
            f.write(data)
            f.flush()
            driver = Driver(store, Judging(None, []), sources, Unlimited())
            source = sources.add_file(store, f.name)
            said = driver._stats(msg.StatsReq(1, cbor.Span(source, 1, len(data) - 1), 512))
            blocks = [data[1:][n : n + 512] for n in range(0, len(data) - 1, 512)]
            self.assertEqual(said, msg.StatsReply(b"".join(struct.pack("<256I", *(b.count(v) for v in range(256))) for b in blocks), None))
            long = driver._stats(msg.StatsReq(1, cbor.Span(source, 0, 257 * 256), 256))
            self.assertEqual((len(long.counts), long.next), (256 * 1024, 256 * 256))

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), "no command with hunting: tools/test.sh")
    def test_places_and_verdicts_as_in_rust(self):
        """All fixtures, one behind the other, with other bytes between them."""
        noise = random.Random(1)
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "all")
            with open(path, "wb") as f:
                for _, name in dict.fromkeys(c[:2] for c in cases.CASES):
                    f.write(noise.randbytes(noise.randrange(1, 40)) + cases.fixture(name)[:20000])
            folders = BURY.PLUGINS[False]
            want = subprocess.run([BURY.PPARSE, "hunt", path, "--judge", *(a for p in folders for a in ("--plugins", p))], capture_output=True, text=True, check=True).stdout
            discovery = Discovery()
            for p in folders:
                discovery.add_directory(p)
            store, sources = Store(), SourceSet()
            driver = Driver(store, discovery.scan().plugin_set()[0], sources, Unlimited())
            space = cbor.Span(sources.add_file(store, path), 0, os.path.getsize(path))
            found = driver.sweep_range(space, space, None, 1, 65536)
            self.assertIsNone(found.next)
            lines = []
            for h in found.hits:
                entry, tag, checks = found.matcher.about(h.tag)
                marks = "".join("+" if h.passed >> n & 1 else "?" if h.unknown >> n & 1 else "-" for n in range(checks))
                lines.append("%d\t%s\t%s\t%s\t%s" % (h.offset, entry, tag, marks, told(driver.judge_hit(space, entry, tag, h.offset))))
            self.assertGreater(len(lines), 90)
            self.assertEqual(lines, want.splitlines()[1:-1])


def told(v):
    if isinstance(v, msg.Candidate):
        return "candidate %d %d %s %d%s %s%s" % (v.start, v.length, v.end, v.checked, " part" if v.part else "", ",".join(v.evidence), " " + v.variant if v.variant else "")
    return "undecided " + v.reason if isinstance(v, msg.Undecided) else "no"


class Command(unittest.TestCase):
    @unittest.skipUnless(os.path.exists(BURY.PPARSE), "no command with hunting: tools/test.sh")
    def test_both_hosts_say_the_same(self):
        """The bytes of the output, the errors and the exit code. The other modules test one host, by default the one in Rust; with PPARSE_HUNT=tools/pparse_python the one here."""
        where = [a for p in BURY.PLUGINS[False] for a in ("--plugins", p)]
        python = os.path.join(BURY.ROOT, "tools", "pparse_python")
        with tempfile.TemporaryDirectory() as folder:
            data, _ = BURY.bury(3)
            hurt = bytearray(data)
            for n in random.Random(1).sample(range(len(hurt)), len(hurt) // 2000):
                hurt[n] ^= 0x55
            for name, b in (("a.bin", data), ("b.bin", bytes(hurt)), ("c.bin", data[: len(data) // 3])):
                with open(os.path.join(folder, name), "wb") as f:
                    f.write(b)
            one = os.path.join(folder, "a.bin")
            for args in ([folder, "--as", "json", "--least", "weak"], [folder, "--map", "--jobs", "3"], [folder, "--as", "list", "--everything"], [one, "--judge"], [one, "--depth", "4"],
                         [one, "--contents", "3", "--levels", "2", "--decoded", "1"], [one, "/nowhere", "--as", "json"], ["/nowhere"], [one, "--least", "x"], [one, "--range", "1-2"], [one, "--parser", "zip"]):  # fmt: skip
                with self.subTest(args[1:]):
                    rust, here = (subprocess.run([*command, "hunt", *args, *where], capture_output=True) for command in ([BURY.PPARSE], [sys.executable, python]))
                    self.assertEqual((here.returncode, here.stderr, here.stdout), (rust.returncode, rust.stderr, rust.stdout))

    def test_zeros_are_no_work(self):
        """A pattern whose only bytes that count in full are zeros is not looked for at each place of a run of them."""
        for data, mask in ((b"\0\0\0\x02", b"\xff\xff\xff\xfe"), (b"\x10" + bytes(7), b"\xf8" + b"\xff" * 7)):
            tag = matcher.OwnTag("t", data, mask, 0, 1, (), None, False)
            k, what = matcher._piece(tag)
            self.assertEqual([m.start() for m in what.finditer(bytes(5000) + data + bytes(5000))], [5000 + k])
            hits, _ = matcher.Matcher([("e", tag)]).sweep(lambda at, n: (bytes(5000) + data + bytes(5000))[at : at + n], (0, 10_000), (0, 10_000), 1, 9)
            self.assertEqual([h.offset for h in hits], [5000])


def ident(aliases=None, extensions=(), **more):
    return msg.Identification(list(extensions), [], "extension", [], msg.Lazy(), [], None, aliases=aliases, **more)


def manifest(id, aliases=None, profiles=(), drivers=()):
    return msg.Manifest(id, "1", "native", 1, None, ["parser"], ident(aliases), [msg.Profile(n, None, None, ident(a)) for n, a in profiles], list(drivers), None, [])


class Names(unittest.TestCase):
    """A name is unique over all that is loaded, and so is an alias. pparse-platform/src/discovery.rs has the same cases."""

    def add(self, *manifests):
        reg = Registry()
        for n, m in enumerate(manifests):
            _add_plugin(reg, "%d.so" % n, _Found(b"", msg.encode_manifest(m), "native", "%d.so" % n, None, None))
        return reg

    def skipped(self, *manifests):
        reg = self.add(*manifests)
        return reg, ["%s: %s" % (s.path, s.reason) for s in reg.skipped]

    def test_an_alias_finds_the_entry(self):
        table = self.add(manifest("one", ["uno"], [("part", ["teil"])], ["ns+one", "dat+one"])).scanner()
        self.assertEqual([table.entry(n).name for n in ("one", "uno", "part", "teil")], ["one", "one", "part", "part"])
        self.assertEqual(table.match_for("teil").name, "part")
        self.assertIsNone(table.match_for("deux"))
        got = [(t, n, getattr(table.driver(t, n), "name", None)) for t in ("ns", "dat") for n in ("one", "uno", "part", "teil", "deux")]
        self.assertEqual(got, [("ns", "one", "one"), ("ns", "uno", "one"), ("ns", "part", "part"), ("ns", "teil", "part"), ("ns", "deux", None),
                               ("dat", "one", "one"), ("dat", "uno", "one"), ("dat", "part", None), ("dat", "teil", None), ("dat", "deux", None)])  # fmt: skip

    def test_a_plugin_with_a_name_that_is_taken(self):
        reg, why = self.skipped(manifest("one", ["uno"], [("part", None)]), manifest("one"), manifest("uno"), manifest("part"), manifest("two", ["one"]), manifest("three", ["drei", "drei"]))
        self.assertEqual(why, ["1.so: duplicate plugin id one (already provided by 0.so)", "2.so: name uno of plugin uno is already taken", "3.so: name part of plugin part is already taken",
                               "4.so: name one of plugin two is already taken", "5.so: name drei of plugin three is already taken"])  # fmt: skip
        self.assertEqual([e.name for e in reg.scanner().entries], ["one", "part"])

    def test_a_profile_with_a_name_that_is_taken(self):
        reg, why = self.skipped(manifest("one", None, [("part", ["teil"])]), manifest("two", None, [("part", None), ("teil", None), ("rest", ["one"]), ("last", None), ("last", None)]))
        self.assertEqual(why, ["1.so: profile part of plugin two is already defined", "1.so: profile teil of plugin two is already defined",
                               "1.so: name one of profile rest of plugin two is already taken", "1.so: profile last of plugin two is already defined"])  # fmt: skip
        self.assertEqual([(e.name, e.plugin) for e in reg.scanner().entries], [("one", "one"), ("part", "one"), ("two", "two"), ("last", "two")])

    def test_a_bundle_with_a_name_that_is_taken(self):
        with tempfile.TemporaryDirectory() as d:
            with open(os.path.join(d, "x.cbor"), "wb") as f:
                f.write(b"\x01")
            files = [msg.BundleFile("x.cbor", "value", hashlib.sha256(b"\x01").digest())]
            for profiles, want in (
                ([("a", None), ("part", None)], "profile part is already defined"),
                ([("a", None), ("b", ["part"])], "name part of profile b is already taken"),
                ([("a", ["b"]), ("b", None)], "profile b is already defined"),
                ([("a", ["c"]), ("b", None)], None),
            ):
                reg = self.add(manifest("one", None, [("part", None)]))
                with open(os.path.join(d, "x.pparse-bundle"), "wb") as f:
                    f.write(msg.encode_bundle(msg.SchemaBundle("x", "1", "one", "1", [msg.BundleProfile(n, "x.cbor", ident(a)) for n, a in profiles], files)))
                got = None
                try:
                    _add_bundle(reg, os.path.join(d, "x.pparse-bundle"))
                except _Unusable as e:
                    got = str(e)
                self.assertEqual(got, want)
                self.assertEqual([e.name for e in reg.scanner().entries], ["one", "part"] + (["a", "b"] if want is None else []))

    def test_identification_does_not_look_at_tags(self):
        def found(i):
            s = Scanner()
            s.add_manifest(msg.Manifest("one", "1", "native", 1, None, ["parser"], i, [], [], None, []))
            return s.sample_len(), s.identify(Sample("a.x", b"\1\2\3\4")), s.identify(Sample("a", b"\1\2\3\4"))

        tags = [msg.Tag("t", 0, bytes=b"\1\2\3\4")]
        self.assertEqual(found(ident(None, [".x"], tags=tags, judge="step", mime="application/x-one")), found(ident(None, [".x"])))


if __name__ == "__main__":
    unittest.main()
