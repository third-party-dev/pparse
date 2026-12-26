"""The scanner skeleton: identification from manifests with competing ranks, supersedes, probes, profiles,
and opening a match through the driver under its load policy (port of pparse-core/tests/scanner.rs: the
same cases must give the same results)."""

import unittest

from thirdparty.pparse import cbor, msg
from thirdparty.pparse.cbor import Span
from thirdparty.pparse.driver import DONE, IDLE, Config, Driver, DriverError, NoSources, Plugins
from thirdparty.pparse.scanner import EXTENSION, MAGIC, STRUCTURE, FixedChoice, Match, NoProbe, Sample, Scanner, ScanPolicy
from thirdparty.pparse.store import Store, final


def ident(extensions, magic, rank, supersedes, load):
    return msg.Identification(list(extensions), list(magic), rank, list(supersedes), load, [], None)


def manifest(id, identification, profiles=()):
    return msg.Manifest(id, "1", "native", 1, None, ["parser"], identification, list(profiles), [], None, [])


def scanner():
    """Two fake manifests with competing ranks, plus a third that supersedes the first."""
    s = Scanner()
    s.add_manifest(manifest("alpha", ident([".dat"], [(0, b"ALPH")], "magic", [], msg.Identify())))
    s.add_manifest(manifest("beta", ident([".dat", ".BETA"], [], "extension", [], msg.Lazy())))
    s.add_manifest(manifest("gamma", ident([], [(0, b"ALPH")], "structure", ["alpha"], msg.Depth(2))))
    return s


def names(ms):
    return [m.name for m in ms]


def sample(name, head):
    return Sample(name, head)


class Verdicts:
    def __init__(self, verdicts):
        self.verdicts = dict(verdicts)

    def probe(self, e, _):
        return self.verdicts.get(e.name)


class Identify(unittest.TestCase):
    def test_equal_ranks_all_win(self):
        s = scanner()
        m = s.identify(sample("a.dat", b"zzzz"))
        self.assertEqual(names(m), ["alpha", "beta"])
        self.assertTrue(all(x.confidence == EXTENSION for x in m))
        self.assertEqual(names(s.identify(sample("MODEL.Beta", b""))), ["beta"])
        self.assertEqual(s.identify(sample("a.txt", b"ALP")), [])

    def test_a_higher_rank_beats_a_name_and_supersedes_removes_the_replaced(self):
        s = scanner()
        m = s.identify(sample("a.dat", b"ALPHxxxx"))
        self.assertEqual(names(m), ["gamma"])
        self.assertEqual(m[0].confidence, MAGIC)
        self.assertEqual(names(s.candidates(sample("a.dat", b"ALPHxxxx"))), ["alpha", "gamma", "beta"])
        self.assertEqual(names(s.identify(sample("noname", b"ALPH"))), ["gamma"])

    def test_a_probe_raises_or_removes_a_structure_entry(self):
        s = scanner()
        yes = s.identify(sample("a.dat", b"ALPH"), Verdicts({"gamma": True}))
        self.assertEqual(names(yes), ["gamma"])
        self.assertEqual(yes[0].confidence, STRUCTURE)
        no = s.identify(sample("a.dat", b"ALPH"), Verdicts({"gamma": False}))
        self.assertEqual(names(no), ["alpha"])  # alpha is no longer superseded by a winner

        probed = []

        class Records:
            def probe(self, e, _):
                probed.append(e.name)

        s.identify(sample("a.dat", b"ALPH"), Records())
        self.assertEqual(probed, ["gamma"], "entries that are not rank structure are never probed")

    def test_a_rank_caps_what_a_hit_counts_for(self):
        s = Scanner()
        s.add_manifest(manifest("modest", ident([], [(0, b"MODE")], "extension", [], msg.Identify())))
        s.add_manifest(manifest("other", ident([".x"], [], "extension", [], msg.Identify())))
        m = s.identify(sample("f.x", b"MODE"))
        self.assertEqual(names(m), ["modest", "other"])
        self.assertTrue(all(x.confidence == EXTENSION for x in m))

    def test_magic_at_an_offset_needs_the_sample_to_reach_it(self):
        s = Scanner()
        s.add_manifest(manifest("tfl", ident([], [(4, b"TFL3"), (0, b"OLD!")], "magic", [], msg.Identify())))
        self.assertEqual(s.sample_len(), 8)
        self.assertEqual(names(s.identify(sample("m", b"\0\0\0\0TFL3"))), ["tfl"])
        self.assertEqual(names(s.identify(sample("m", b"OLD!"))), ["tfl"])
        self.assertEqual(s.identify(sample("m", b"\0\0\0\0TF")), [])
        self.assertEqual(Scanner().sample_len(), 0)

    def test_profiles_are_entries_with_their_own_identification_and_fixed_state(self):
        s = Scanner()
        generic = ident([], [], "extension", [], msg.Identify())
        profiles = [
            msg.Profile("tflite", "schema-1", None, ident([".tflite"], [(4, b"TFL3")], "magic", [], msg.Depth(1))),
            msg.Profile("onnx", None, "onnx.pb", ident([".onnx"], [], "extension", [], msg.Full())),
        ]
        s.add_manifest(manifest("flatbuffers", generic, profiles))
        s.add_bundle_profile("flatbuffers", "mnn", "mnn.bfbs", ident([".mnn"], [], "extension", [], msg.Lazy()))

        m = s.identify(sample("m.tflite", b"\0\0\0\0TFL3"))
        self.assertEqual(names(m), ["tflite"])
        self.assertEqual(m[0].plugin, "flatbuffers")
        self.assertEqual(m[0].load_policy, msg.Depth(1))
        self.assertEqual(m[0].fixed, FixedChoice.value(cbor.encode("schema-1")))
        o = s.identify(sample("m.onnx", b""))
        self.assertEqual((names(o), o[0].fixed), (["onnx"], FixedChoice.bundle_file("onnx.pb")))
        n = s.identify(sample("m.mnn", b""))
        self.assertEqual((names(n), n[0].fixed), (["mnn"], FixedChoice.bundle_file("mnn.bfbs")))
        self.assertEqual(s.identify(sample("m.bin", b"TFL3")), [], "the generic plugin has nothing to match on")
        self.assertEqual(s.match_for("onnx").plugin, "flatbuffers")
        self.assertIsNone(s.match_for("nope"))


# ---------- opening a match through the driver ----------


class Echo:
    """Adds a ``fixed`` node holding its fixed state and finishes."""

    def step(self, data):
        i = msg.decode_input(data)
        fixed = i.fixed.value if isinstance(i.fixed, msg.FixedFull) else None
        out = msg.Output(None, [msg.AddOp(0, msg.SelfNode(), "fixed", None, fixed)], [], msg.Done(i.span.length))
        return msg.encode_output(out)


class Plugs(Plugins):
    def version(self, parser):
        return "1" if parser == "p" else None

    def context(self, parser):
        return Echo() if parser == "p" else None


def driver():
    store = Store()
    store.source_add("file:///t", "file", final(10))
    return Driver(store, Plugs(), NoSources(), ScanPolicy(), Config(budget=msg.Budget(100, 100, 1 << 16)))


def open_(load, fixed):
    m = Match("p", "p", MAGIC, fixed, load)
    d = driver()
    root, state = Scanner().open(d, m, Span(1, 0, 10), lambda name: b"BYTES" if name == "schema.bin" else None)
    return d, root, state


def fixed_values(d, root):
    out = []

    def visit(n, _):
        v = d.store.node(n)
        if v.kind == "fixed":
            out.append(cbor.encode(v.value))
        return True

    d.store.walk(root, visit)
    return out


class Open(unittest.TestCase):
    def test_the_load_policy_decides_how_far_a_match_is_opened(self):
        for policy in (msg.Identify(), msg.Lazy()):
            d, root, state = open_(policy, FixedChoice.none())
            self.assertEqual(state, IDLE)
            self.assertEqual(fixed_values(d, root), [])
        for policy in (msg.Depth(1), msg.Full()):
            d, root, state = open_(policy, FixedChoice.none())
            self.assertEqual(state, DONE)
            self.assertEqual(fixed_values(d, root), [b"\xf6"])

    def test_the_fixed_state_comes_from_the_match(self):
        inline = cbor.encode("inline")
        d, root, _ = open_(msg.Full(), FixedChoice.value(inline))
        self.assertEqual(fixed_values(d, root), [inline])
        d, root, _ = open_(msg.Full(), FixedChoice.bundle_file("schema.bin"))
        self.assertEqual(fixed_values(d, root), [cbor.encode(b"BYTES")])
        # A file the host cannot supply stops the open instead of opening without its schema.
        m = Match("p", "p", MAGIC, FixedChoice.bundle_file("missing"), msg.Full())
        with self.assertRaises(DriverError):
            Scanner().open(driver(), m, Span(1, 0, 10), lambda _: None)

    def test_an_unknown_plugin_is_an_error(self):
        m = Match("q", "q", MAGIC, FixedChoice.none(), msg.Full())
        with self.assertRaises(DriverError) as cm:
            Scanner().open(driver(), m, Span(1, 0, 10), lambda _: None)
        self.assertEqual(cm.exception.code, DriverError.UNKNOWN_PARSER)


if __name__ == "__main__":
    unittest.main()
