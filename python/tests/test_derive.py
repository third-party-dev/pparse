"""Derived sources with a mock codec (``xor``: every byte xor 0x55); port of pparse-core/tests/derive.rs.
params: ``{"chunk": n, "cp": 0/1, "hole_at": n}``."""

import unittest
import zlib
from dataclasses import replace

from thirdparty.pparse import msg
from thirdparty.pparse.cbor import PairMap, Span
from thirdparty.pparse.driver import DONE, Config, Driver, Plugins, Sources, Unlimited
from thirdparty.pparse.store import Store, final, UNKNOWN

KEY = 0x55


class XorCtx:
    def __init__(self):
        self.params = None

    def step(self, data):
        i = msg.decode_input(data)
        if isinstance(i.fixed, msg.FixedFull):
            self.params = dict(i.fixed.value.pairs) if i.fixed.value is not None else {}
        p = self.params
        chunk, cp, hole_at = p.get("chunk", 4), p.get("cp", 0) == 1, p.get("hole_at")
        pos = i.state if isinstance(i.state, int) else i.span.offset
        ops, requests, state = [], [], i.state
        if not i.windows:
            requests.append(msg.BytesReq(1, [msg.Range(i.span.source, pos, chunk)]))
            status = msg.Wait()
        elif len(i.windows[0].data) == 0:
            status = msg.Done(pos - i.span.offset)
        else:
            w = i.windows[0]
            if hole_at is not None and w.range.offset // chunk == hole_at:
                ops.append(msg.HoleOp(len(w.data), msg.StepError("malformed", "bad chunk")))
                out = b""
            else:
                out = bytes(b ^ KEY for b in w.data)
            n = pos + len(w.data)
            if cp and len(out) == chunk:
                ops.append(msg.EmitOp(out, msg.Checkpoint(n, n)))
            elif out:
                ops.append(msg.EmitOp(out, None))
            state = n
            status = msg.Again()
        return msg.encode_output(msg.Output(state, ops, requests, status))


class MixCtx:
    """Two inputs: each byte of the first xor the byte at the same place in the second. It also asks for what it was not given."""

    def step(self, data):
        i = msg.decode_input(data)
        (other,) = i.inputs
        at = i.state if isinstance(i.state, int) else i.span.offset
        if not i.windows:
            ranges = [msg.Range(i.span.source, at, 7), msg.Range(other.source, other.offset + at - i.span.offset, 7)]
            stray = msg.Range(other.source, other.offset + other.length + 1, 5)
            return msg.encode_output(msg.Output(at, [], [msg.BytesReq(1, ranges), msg.BytesReq(2, [stray])], msg.Wait()))
        a, b, stray = (w.data for w in i.windows)
        assert not stray
        if not a:
            return msg.encode_output(msg.Output(None, [], [], msg.Done(0)))
        out = bytes(x ^ y for x, y in zip(a, b))
        return msg.encode_output(msg.Output(at + len(a), [msg.EmitOp(out, None)], [], msg.Again() if len(b) == len(a) else msg.Failed(msg.StepError("truncated", "short"))))


class Plug(Plugins):
    def __init__(self, derive):
        self.derive = derive
        self.answer = None

    def version(self, _):
        return "1"

    def inputs(self, codec):
        return 2 if codec == "mix" else 1

    def context(self, parser):
        plug = self
        if parser == "xor":
            return XorCtx()
        if parser == "mix":
            return MixCtx()

        class Reader:
            """Asks for ranges that end before a hole, begin in it, and are behind it; it ends after as many bytes as it got."""

            def step(self, data):
                i = msg.decode_input(data)
                if not i.windows:
                    return msg.encode_output(msg.Output(None, [], [msg.BytesReq(1, [Span(i.span.source, at, n) for at, n in ((8, 16), (16, 4), (24, 4))])], msg.Wait()))
                return msg.encode_output(msg.Output(None, [], [], msg.Done(sum(len(w.data) for w in i.windows))))

        if parser == "reader":
            return Reader()

        class Probe:
            def step(self, data):
                i = msg.decode_input(data)
                if not i.replies:
                    return msg.encode_output(msg.Output(None, [], [plug.derive], msg.Wait()))
                plug.answer = i.replies[0].result.source
                return msg.encode_output(msg.Output(None, [], [], msg.Done(0)))

        return Probe()


class Doc(Sources):
    def __init__(self, data):
        self.data = data

    def read_up_to(self, r):
        return bytes(self.data[min(r.offset, len(self.data)):min(r.offset + r.length, len(self.data))])


def inp(n):
    return bytes(i * 7 % 251 for i in range(n))


def decoded(n):
    return bytes(b ^ KEY for b in inp(n))


class Rig:
    def __init__(self, n, params, config=Config()):
        store = Store()
        store.source_add("file:///in.bin", "file", final(n))
        plug = Plug(msg.DeriveReq(1, "xor", params, [Span(1, 0, n)]))
        self.d = Driver(store, plug, Doc(inp(n)), Unlimited(), config)
        root = self.d.add_root("probe", None, None, Span(1, 0, 4))
        assert self.d.load(root) == DONE
        self.derived = plug.answer


def params(chunk, cp=False, hole_at=None):
    p = {"chunk": chunk, "cp": int(cp)}
    if hole_at is not None:
        p["hole_at"] = hole_at
    return PairMap(p.items())


class Join(unittest.TestCase):
    """The codec of the host itself (step-contract, "Codecs")."""

    SPANS = [(10, 20), (0, 5), (50, 0), (90, 10)]

    def join(self, d, spans, params=None):
        return d._derive_create("join", params, [Span(*s) for s in spans])

    def test_any_range_of_the_spans_one_after_the_other(self):
        d = Rig(100, params(8)).d
        sid, error = self.join(d, [(1, *s) for s in self.SPANS])
        self.assertIsNone(error)
        want = b"".join(inp(100)[at : at + n] for at, n in self.SPANS)
        s = d.store.source(sid)
        self.assertEqual((s.end, len(s.derivation.inputs)), (final(35), 4))
        for at in range(37):
            for n in range(1, 38):
                self.assertEqual(d.read_range(Span(sid, at, n)), want[at : at + n])
                self.assertEqual(d._available(Span(sid, at, n)), len(want[at : at + n]))
        e = d.derived_finish(sid)
        self.assertEqual((e.length, e.consumed, e.error), (35, 35, None))
        self.assertEqual(self.join(d, [(1, *s) for s in self.SPANS]), (sid, None))
        self.assertNotEqual(self.join(d, [(1, *s) for s in self.SPANS[:2]])[0], sid)

    def test_a_hole_ends_a_read_and_only_what_is_read_is_decoded(self):
        r = Rig(100, params(8, hole_at=2))
        sid, _ = self.join(r.d, [(r.derived, 32, 8), (r.derived, 0, 40)])
        self.assertEqual(r.d._derived_depth(sid), 2)
        self.assertEqual(r.d.read_range(Span(sid, 0, 48)), decoded(100)[32:40] + decoded(100)[:16])
        self.assertEqual(r.d.read_range(Span(sid, 32, 16)), decoded(100)[24:40])
        self.assertEqual(r.d._available(Span(sid, 0, 48)), 24)
        self.assertLessEqual(r.d.derived_stats(r.derived).decoded, 56)

    def test_what_it_does_not_take(self):
        d = Rig(100, params(8)).d
        self.assertEqual(self.join(d, []), (None, "join takes at least one input span"))
        self.assertEqual(self.join(d, [(1, 0, 4)], PairMap([("a", 1)])), (None, "join takes no parameters"))
        self.assertEqual(self.join(d, [(1, 0, 4), (1, 0, (1 << 64) - 2)]), (None, "the inputs are too long"))


class Derive(unittest.TestCase):
    def test_derived_data_is_the_codec_output_and_the_end_becomes_final(self):
        r = Rig(100, params(8))
        self.assertEqual(r.d.store.source(r.derived).end, UNKNOWN)
        self.assertEqual(r.d.read_range(Span(r.derived, 0, 100)), decoded(100))
        self.assertEqual(r.d.read_range(Span(r.derived, 90, 50)), decoded(100)[90:])
        e = r.d.derived_finish(r.derived)
        self.assertEqual((e.length, e.consumed, e.error), (100, 100, None))
        self.assertEqual(r.d.store.source(r.derived).end, final(100))

    def test_the_derived_source_is_named_after_its_input_and_codec(self):
        r = Rig(100, params(8))
        s = r.d.store.source(r.derived)
        self.assertEqual((s.unipath, s.kind, s.derivation.codec), ("file:///in.bin#dat+xor:/", "derived", "xor"))

    def test_decoding_is_lazy(self):
        r = Rig(10_000, params(16))
        self.assertEqual(r.d.read_range(Span(r.derived, 0, 20)), decoded(10_000)[:20])
        self.assertLessEqual(r.d.derived_stats(r.derived).decoded, 48)
        self.assertEqual(r.d.store.source(r.derived).end, UNKNOWN)

    def test_a_read_behind_the_window_resumes_from_the_nearest_checkpoint(self):
        n = 4000
        r = Rig(n, params(16, True), replace(Config(), derived_keep=64))
        self.assertEqual(r.d.read_range(Span(r.derived, n - 32, 32)), decoded(n)[n - 32:])
        first = r.d.derived_stats(r.derived).decoded
        self.assertEqual(first, n)
        self.assertGreaterEqual(len(r.d.store.source(r.derived).checkpoints), 200)
        self.assertEqual(r.d.read_range(Span(r.derived, 2000, 10)), decoded(n)[2000:2010])
        st = r.d.derived_stats(r.derived)
        self.assertEqual(st.resumes, 1)
        self.assertLessEqual(st.decoded - first, 32)
        self.assertEqual(r.d.read_range(Span(r.derived, 0, 10)), decoded(n)[:10])
        self.assertEqual(r.d.derived_stats(r.derived).resumes, 2)

    def test_the_crc_is_made_in_the_first_pass(self):
        """Its length and its CRC-32 take one pass, however much is kept."""
        def crc(a, b):
            return zlib.crc32(decoded(4000)[a:b]).to_bytes(4, "big")

        config = replace(Config(), derived_keep=100)
        for finish_first in (False, True):
            r = Rig(4000, params(16), config)
            if finish_first:
                r.d.derived_finish(r.derived)
            self.assertEqual(r.d._digest("crc32", Span(r.derived, 0, 4000)), crc(0, 4000))
            self.assertEqual(r.d.derived_stats(r.derived).decoded, 4000)
        r = Rig(4000, params(16), config)
        for at in (1000, 8, 2500, 300):
            r.d.read_range(Span(r.derived, at, 50))
        for a, b in ((0, 4000), (0, 3999), (5, 100)):
            self.assertEqual(r.d._digest("crc32", Span(r.derived, a, b - a)), crc(a, b))
        self.assertIsNone(r.d._digest("crc32", Span(r.derived, 0, 4001)))

    def test_a_finished_source_keeps_only_its_last_part_and_all_together_not_much_more(self):
        r = Rig(4000, params(16), replace(Config(), derived_keep=100))
        self.assertEqual(r.d.derived_finish(r.derived).length, 4000)
        for at, resumes in ((3900, 0), (0, 1)):
            self.assertEqual(r.d.read_range(Span(r.derived, at, 100)), decoded(4000)[at : at + 100])
            self.assertEqual(r.d.derived_stats(r.derived).resumes, resumes)
        every = [r.d._derive_create("xor", params(10), [Span(1, k * 100, 100)])[0] for k in range(10)]

        def read(k):
            self.assertEqual(r.d.read_range(Span(every[k], 0, 100)), decoded(4000)[k * 100 : k * 100 + 100])
            return r.d.derived_stats(every[k]).resumes

        self.assertEqual(sum(map(read, range(10))), 0)
        # Four times 100 bytes are there; the first one takes the place of the seventh.
        self.assertEqual([read(k) for k in (6, 7, 8, 9, 0, 7, 8, 9, 0, 6)], [0, 0, 0, 0, 1, 0, 0, 0, 1, 1])

    def test_without_checkpoints_a_read_behind_the_window_decodes_from_the_start(self):
        n = 1000
        r = Rig(n, params(16), replace(Config(), derived_keep=32))
        r.d.read_range(Span(r.derived, 900, 100))
        first = r.d.derived_stats(r.derived).decoded
        self.assertEqual(r.d.read_range(Span(r.derived, 100, 10)), decoded(n)[100:110])
        st = r.d.derived_stats(r.derived)
        self.assertEqual(st.resumes, 1)
        self.assertGreaterEqual(st.decoded - first, 100)

    def test_a_hole_is_recorded_and_is_not_zero_bytes(self):
        r = Rig(64, params(8, hole_at=2))
        self.assertEqual(r.d.read_range(Span(r.derived, 0, 16)), decoded(64)[:16])
        self.assertEqual(r.d.read_range(Span(r.derived, 8, 16)), decoded(64)[8:16])
        self.assertEqual(r.d.read_range(Span(r.derived, 16, 8)), b"")
        self.assertEqual(r.d.read_range(Span(r.derived, 24, 8)), decoded(64)[24:32])
        holes = r.d.store.source(r.derived).holes
        self.assertEqual([(h.offset, h.length, h.error.code) for h in holes], [(16, 8, "malformed")])

    def test_nobody_waits_for_a_hole(self):
        """The end of the source is not known yet, and these bytes don't come."""
        r = Rig(64, params(8, hole_at=2))
        node = r.d.add_root("reader", None, None, Span(r.derived, 0, 64))
        self.assertEqual(r.d.load(node), DONE)
        self.assertEqual((r.d.store.node(node).span.length, r.d.store.source(r.derived).end[0]), (8 + 0 + 4, "unknown"))

    def test_a_value_over_and_over(self):
        r = Rig(100, params(8))
        make = lambda p, i=[]: r.d._derive_create("fill", p, i)  # noqa: E731, B006
        s, why = make([b"abc", 3 << 60])
        self.assertIsNone(why)
        self.assertEqual(make([b"abc", 3 << 60]), (s, None))
        self.assertNotEqual(make([b"abd", 3 << 60])[0], s)
        self.assertEqual(r.d.read_range(Span(s, 4, 7)), b"bcabcab")
        self.assertEqual(r.d.read_range(Span(s, (3 << 60) - 2, 7)), b"bc")
        self.assertEqual(r.d.read_range(Span(s, 5 << 60, 7)), b"")
        self.assertEqual((r.d.store.source(s).end, r.d.derived_finish(s).length), (final(3 << 60), 3 << 60))
        for bad in ([b"", 0], [b"ab", 3], [b"ab"], None, [b"ab", -2], ["ab", 2], [bytes(65537), 65537]):
            self.assertIsNone(make(bad)[0])
        self.assertIsNone(make([b"a", 1], [Span(1, 0, 1)])[0])
        dump = r.d.store.dump()
        self.assertEqual(Store.import_dump(dump).dump(), dump)

    def test_a_codec_with_two_inputs(self):
        for second, fails in ((60, False), (33, True)):
            r = Rig(100, params(8))
            inputs = [Span(1, 10, 60), Span(r.derived, 20, second)]
            s, why = r.d._derive_create("mix", None, inputs)
            self.assertIsNone(why)
            want = bytes(inp(100)[10 + i] ^ decoded(100)[20 + i] for i in range(second))
            self.assertEqual(r.d.read_range(Span(s, 0, 100)), want)
            self.assertEqual(r.d.derived_finish(s).error is not None, fails)
            self.assertEqual(list(r.d.store.source(s).derivation.inputs), inputs)
            self.assertEqual(r.d.store.source(s).unipath, "file:///in.bin#dat+slice:/?offset=10&length=60#dat+mix:/")
            for codec, n in (("mix", 3), ("xor", 2), ("mix", 0)):
                self.assertIsNotNone(r.d._derive_create(codec, None, [Span(1, 0, 1)] * n)[1])


if __name__ == "__main__":
    unittest.main()
