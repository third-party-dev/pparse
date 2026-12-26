"""The deflate codec plugin under the Python host: the same checks as plugins/deflate/tests/codec.rs
(corpus under several budgets, every prefix, checkpoints and resume). Native build, and the WASM build
where wasmtime-py is installed."""

import os
import random
import unittest
import zlib
from dataclasses import replace

from tests import TARGET
from tests.test_loaders import HAVE_WASMTIME
from thirdparty.pparse import msg
from thirdparty.pparse.cbor import PairMap, Span
from thirdparty.pparse.driver import DONE, Config, Driver, Plugins, Sources, Unlimited
from thirdparty.pparse.loaders import PluginSet
from thirdparty.pparse.store import Store, final

SO = os.path.join(TARGET, "release", "libpparse_plugin_deflate.so")
WASM = os.path.join(TARGET, "wasm32v1-none", "release", "pparse_plugin_deflate.wasm")


class Doc(Sources):
    def __init__(self, data):
        self.data = data

    def read_up_to(self, r):
        return bytes(self.data[min(r.offset, len(self.data)):min(r.offset + r.length, len(self.data))])


class Combined(Plugins):
    """The deflate plugin plus a probe parser that asks for one derive."""

    def __init__(self, deflate: PluginSet, derive):
        self.deflate, self.derive = deflate, derive

    def version(self, parser):
        return "1" if parser == "probe" else self.deflate.version(parser)

    def context(self, parser):
        if parser != "probe":
            return self.deflate.context(parser)
        derive = self.derive

        class Probe:
            def step(self, data):
                i = msg.decode_input(data)
                if not i.replies:
                    return msg.encode_output(msg.Output(None, [], [derive], msg.Wait()))
                return msg.encode_output(msg.Output(None, [], [], msg.Done(0)))

        return Probe()


def make(z, fmt, kind="native", checkpoint=None, config=Config()):
    deflate = PluginSet()
    (deflate.add_native if kind == "native" else deflate.add_wasm)(SO if kind == "native" else WASM)
    params = [("format", fmt)] + ([("checkpoint", checkpoint)] if checkpoint is not None else [])
    store = Store()
    store.source_add("file:///in.z", "file", final(len(z)))
    derive = msg.DeriveReq(1, "deflate", PairMap(params), [Span(1, 0, len(z))])
    d = Driver(store, Combined(deflate, derive), Doc(z), Unlimited(), config)
    root = d.add_root("probe", None, None, Span(1, 0, 1))
    assert d.load(root) == DONE
    derived = next(s.id for s in store.sources.values() if s.kind == "derived")
    return d, derived


def corpus():
    rnd = random.Random(5)
    words = [b"tensor", b"layer", b"weights", b"\n", b"0123456789", b"zzzzzzzzzz", b"model"]
    text = b" ".join(rnd.choice(words) for _ in range(40000))
    inputs = {
        "empty": b"", "tiny": b"abc", "text": text, "random": rnd.randbytes(70000),
        "mixed": text[:30000] + rnd.randbytes(30000) + bytes(40000) + text[:30000], "zeros": bytes(300000),
    }
    for name, data in inputs.items():
        for level in (1, 6):
            for wbits, fmt in ((-15, "raw"), (15, "zlib")):
                c = zlib.compressobj(level, zlib.DEFLATED, wbits)
                yield f"{name}-{level}-{fmt}", fmt, data, c.compress(data) + c.flush()


KINDS = ["native"] + (["wasm"] if HAVE_WASMTIME and os.path.exists(WASM) else [])


@unittest.skipUnless(os.path.exists(SO), "needs the release build of the deflate plugin")
class DeflatePlugin(unittest.TestCase):
    def test_corpus_whatever_the_budget_and_the_context_reuse(self):
        for kind in KINDS:
            for name, fmt, orig, z in corpus():
                if kind == "wasm" and len(z) > 50000:
                    continue
                for bytes_budget, reuse in ((1 << 24, True), (4096, True), (7, False)):
                    if bytes_budget == 7 and len(z) > 3000:
                        continue
                    cfg = replace(Config(), budget=msg.Budget((1 << 64) - 1, 1 << 20, bytes_budget), reuse_contexts=reuse)
                    d, s = make(z, fmt, kind, config=cfg)
                    got = d.read_range(Span(s, 0, len(orig) + 10))
                    self.assertEqual(got, orig, f"{kind} {name} budget {bytes_budget}")
                    e = d.derived_finish(s)
                    self.assertEqual((e.length, e.consumed, e.error), (len(orig), len(z), None), name)

    def test_every_prefix_gives_a_prefix_and_truncated(self):
        for name, fmt, orig, z in corpus():
            if len(z) >= 40000 or "-6-" not in name:
                continue
            step = max(len(z) // 60, 1)
            last = 0
            for cut in list(range(0, len(z), step)) + [max(len(z) - 1, 0)]:
                d, s = make(z[:cut], fmt)
                got = d.read_range(Span(s, 0, 1 << 40))
                self.assertTrue(orig.startswith(got), f"{name} cut {cut}")
                self.assertGreaterEqual(len(got), last)
                last = len(got)
                e = d.derived_finish(s)
                self.assertEqual(e.length, len(got))
                self.assertEqual(e.error[0], "truncated", f"{name} cut {cut}: {e}")
                self.assertIsNone(e.consumed)

    def test_invalid_block_is_malformed_and_keeps_the_output_before_it(self):
        z = bytes([0x00, 0x05, 0x00, 0xFA, 0xFF]) + b"hello" + bytes([0x07])
        d, s = make(z, "raw")
        self.assertEqual(d.read_range(Span(s, 0, 100)), b"hello")
        e = d.derived_finish(s)
        self.assertEqual((e.length, e.consumed, e.error[0]), (5, None, "malformed"))

    def test_checkpoints_and_resume(self):
        rnd = random.Random(9)
        words = [bytes(rnd.choice(b"abcdefghij ") for _ in range(rnd.randint(2, 8))) for _ in range(2000)]
        block = b" ".join(rnd.choice(words) for _ in range(120000))[: 1 << 20]
        c = zlib.compressobj(1, zlib.DEFLATED, -15)
        raw, z = bytearray(), bytearray()
        for i in range(20):
            chunk = block.translate(bytes((b + i) % 256 if 97 <= b <= 122 else b for b in range(256)))
            raw += chunk
            z += c.compress(chunk)
        z += c.flush()
        cfg = replace(Config(), derived_keep=1 << 20, budget=msg.Budget((1 << 64) - 1, 1 << 20, 1 << 22))
        d, s = make(bytes(z), "raw", checkpoint=1 << 20, config=cfg)
        end = len(raw)
        self.assertEqual(d.read_range(Span(s, end - 100, 100)), bytes(raw[-100:]))
        first = d.derived_stats(s).decoded
        self.assertEqual(first, end)
        cps = len(d.store.source(s).checkpoints)
        self.assertGreaterEqual(cps, 4)
        at = end * 9 // 10
        self.assertEqual(d.read_range(Span(s, at, 4096)), bytes(raw[at:at + 4096]))
        st = d.derived_stats(s)
        self.assertEqual(st.resumes, 1)
        self.assertLess(st.decoded - first, 4 << 20)
        self.assertEqual(d.read_range(Span(s, 5, 100)), bytes(raw[5:105]))
        # A read far ahead of where decoding now is starts from the checkpoint nearest to it, not from here (yannt-85k7).
        before = replace(d.derived_stats(s))  # a copy: the host keeps changing its own
        at = end * 8 // 10
        self.assertEqual(d.read_range(Span(s, at, 100)), bytes(raw[at:at + 100]))
        st = d.derived_stats(s)
        self.assertEqual(st.resumes - before.resumes, 1)
        self.assertLess(st.decoded - before.decoded, 3 << 20)


if __name__ == "__main__":
    unittest.main()
