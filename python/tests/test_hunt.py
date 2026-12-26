"""What hunting adds to messages and manifests, and the names of formats (spec/hunting.md). This host reads all of it, and does not hunt."""

import contextlib
import hashlib
import io
import json
import os
import tempfile
import unittest

from tests import ROOT
from thirdparty.pparse import cbor, cli, msg
from thirdparty.pparse.discovery import Registry, _add_bundle, _add_plugin, _Found, _Unusable
from thirdparty.pparse.scanner import Sample, Scanner

#: which damaged messages and identifications are still good. pparse-msg/tests/hunt.rs has the same number.
DAMAGED = "c0beb2c7c9a42751679a49680ceab26eabdc14e1b229ff5e3d90d6bcad2d67da"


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


class Command(unittest.TestCase):
    def test_this_host_says_that_it_cannot_hunt(self):
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            self.assertEqual(cli.main(["hunt", "file"], io.StringIO()), 2)
        self.assertEqual(err.getvalue(), "pparse: hunt: this host cannot hunt; pparse in Rust can, if it was built with it (the feature hunt)\n")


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
