"""Every codec that runs on ``pparse_sdk::codec``: its output against what was compressed, in small steps and with a fresh
context for each step, cut at every byte, damaged, and read out of order with more streams open than the host keeps live.
The files of ``stream`` go through ``pparse get`` on both hosts."""

import bz2
import hashlib
import json
import lzma
import os
import random
import struct
import shutil
import subprocess
import sys
import tempfile
import unittest
import zlib
from concurrent.futures import ThreadPoolExecutor

from tests import FIXTURES, LEGACY, PYPATH, TARGET
from tests import cases
from tests.cases import CODEC_STREAMS
from tests.test_loaders import HAVE_WASMTIME
from tests.test_truncation import registry
from tests.test_two_host import rust_binary
from thirdparty.pparse import msg
from thirdparty.pparse.cbor import PairMap, Span
from thirdparty.pparse.driver import DONE, Config, Driver, Plugins, Sources, Trap, Unlimited
from thirdparty.pparse.loaders import PluginSet
from thirdparty.pparse.store import Store, final

sys.path.insert(0, os.path.join(FIXTURES, "generators"))
import compressed  # noqa: E402
import lz4  # noqa: E402
import lzo  # noqa: E402
import rtime  # noqa: E402
import snappy  # noqa: E402


def corpus():
    """What to compress: (label, bytes)."""
    rng = random.Random(7)
    words = [bytes(rng.randrange(97, 123) for _ in range(rng.randrange(2, 9))) for _ in range(200)]
    return [
        ("empty", b""), ("one", b"x"), ("short", b"abcabcabcabcabcabc"), ("run", b"\0" * 5000),
        ("text", b" ".join(rng.choice(words) for _ in range(3000))),
        ("noise", rng.randbytes(3000)),
        ("floats", b"".join((0x3F800000 + rng.randrange(1 << 16)).to_bytes(4, "little") for _ in range(4000))),
        ("long", (b" ".join(rng.choice(words) for _ in range(20000)) + rng.randbytes(40000)) * 3),
    ]


def big(label):
    return label in ("long", "floats", "text")


#: codec -> [(params, [(label, compressed, plain)])]; filled in below
CODECS = {}


def codec(name, params, compress, keep=lambda label: True):
    CODECS.setdefault(name, []).append((params, [(label, compress(data), data) for label, data in corpus() if keep(label)]))


codec("snappy", {"format": "raw"}, snappy.raw)
codec("snappy", {"format": "framed"}, snappy.framed)
codec("latin1", {}, lambda b: b.decode("latin-1").encode())


def zstd_frames(data):
    """Several frames, some with a checksum or without their size, and skippable ones."""
    a, b = len(data) // 3, len(data) // 2
    skipped = lambda n: (0x184D2A50).to_bytes(4, "little") + n.to_bytes(4, "little") + bytes(n)
    one = zstandard.ZstdCompressor(level=5, write_checksum=True, write_content_size=True).compress(data[:a])
    two = zstandard.ZstdCompressor(level=1, write_content_size=False).compress(data[a:b])
    return skipped(0) + one + skipped(70) + two + zstandard.ZstdCompressor(level=12, write_checksum=True).compress(data[b:]) + skipped(3)


try:
    import zstandard
except ImportError:
    zstandard = None
else:
    for _level in (-7, 1, 3, 7, 13, 19):
        codec("zstd", {}, zstandard.ZstdCompressor(level=_level).compress, keep=lambda label: _level in (3, 19) or label in ("text", "long", "floats"))
    codec("zstd", {}, zstd_frames)
    _text = dict(corpus())["text"]
    _trained = zstandard.train_dictionary(4096, [_text[i : i + 200] for i in range(0, len(_text), 100)]).as_bytes()
    for _dict, _kind in ((_trained, zstandard.DICT_TYPE_FULLDICT), (_text[:3000], zstandard.DICT_TYPE_RAWCONTENT)):
        _data = zstandard.ZstdCompressionDict(_dict, dict_type=_kind)
        codec("zstd", {"dictionary": _dict}, zstandard.ZstdCompressor(level=9, dict_data=_data).compress)


codec("lz4", {"format": "raw"}, lz4.raw)
codec("lz4", {"format": "framed"}, lz4.frame)
codec("lz4", {"format": "framed"}, lz4.frames)

codec("lzo", {}, lzo.raw)
codec("lzo", {"most": 1 << 20}, lambda data: lzo.raw(data, runs=True))

codec("rtime", {"format": "rtime"}, rtime.rtime)

codec("deflate", {"format": "zlib"}, zlib.compress)
codec("deflate", {"format": "raw"}, lambda data: zlib.compress(data, 1)[2:-4])
codec("bzip2", {}, bz2.compress)
codec("bzip2", {}, lambda data: b"".join(bz2.compress(data[i : i + 70001], 1) for i in range(0, len(data) or 1, 70001)), keep=lambda label: label != "empty")

def lzma_sized(data):
    """With the length in the header, and a mark at the end too."""
    whole = lzma.compress(data, lzma.FORMAT_ALONE)
    return whole[:5] + len(data).to_bytes(8, "little") + whole[13:]


_lzma2 = {"id": lzma.FILTER_LZMA2, "preset": 6}
codec("lzma", {"format": "alone"}, lambda data: lzma.compress(data, lzma.FORMAT_ALONE))
codec("lzma", {"format": "alone"}, lzma_sized)
codec("lzma", {"format": "alone"}, lambda data: lzma.compress(data, lzma.FORMAT_ALONE, filters=[{"id": lzma.FILTER_LZMA1, "lc": 1, "lp": 3, "pb": 0, "dict_size": 1 << 16}]))
codec("lzma", {"format": "raw2", "props": b"\x10"}, lambda data: lzma.compress(data, lzma.FORMAT_RAW, filters=[{"id": lzma.FILTER_LZMA2, "dict_size": 1 << 20}]))


def micro(data):
    """MicroLZMA of the text with the zeros behind it that a cluster of EROFS can have: a raw stream whose first byte says what it is."""
    raw = lzma.compress(data, lzma.FORMAT_RAW, filters=[{"id": lzma.FILTER_LZMA1, "lc": 3, "lp": 0, "pb": 2, "dict_size": 1 << 16}])
    # Without the mark at its end, which it doesn't have: as short as liblzma still reads it if it knows the length.
    head = b"\x5d" + (1 << 16).to_bytes(4, "little") + len(data).to_bytes(8, "little")
    ends = lambda n: lzma.LZMADecompressor(lzma.FORMAT_ALONE).decompress(head + raw[:n]) == data
    n = next(n for n in range(max(len(raw) - 16, 5), len(raw) + 1) if ends(n))
    return bytes([~0x5D & 0xFF]) + raw[1:n]


for _label, _data in corpus():
    if _data:
        codec("lzma", {"format": "micro", "size": len(_data), "dictionary": 1 << 16}, micro, keep=lambda label: label == _label)
for _check in (lzma.CHECK_NONE, lzma.CHECK_CRC32, lzma.CHECK_CRC64, lzma.CHECK_SHA256):
    codec("lzma", {"format": "xz"}, lambda data: lzma.compress(data, check=_check), keep=lambda label: _check == 4 or label == "text")
codec("lzma", {"format": "xz"}, lambda data: lzma.compress(data, filters=[{"id": lzma.FILTER_DELTA, "dist": 4}, {"id": lzma.FILTER_X86}, _lzma2]))
codec("lzma", {"format": "xz"}, lambda data: compressed.xz_blocks(data, max(1, len(data) // 3)) + bytes(8) + lzma.compress(b""), keep=lambda label: label != "empty")


def _bytes(v):
    """What JSON cannot say: bytes are ``{"hex": ...}``."""
    if isinstance(v, dict):
        return bytes.fromhex(v["hex"])
    return [_bytes(x) for x in v] if isinstance(v, list) else v


# Streams that have no writer here: the runs of rar4.rar and rar5.rar, and what 7z writes with PPMd; in pparse-models, data units that
# NNCodec wrote. The outputs are of the old pparse (which equals NNCodec, and the checksums in the archives).
with open(os.path.join(FIXTURES, CODEC_STREAMS), "rb") as _f:
    for _i, _case in enumerate(json.loads(zlib.decompress(_f.read()))):
        _params = {k: _bytes(v) for k, v in _case["params"].items()}
        CODECS.setdefault(_case["codec"], []).append((_params, [("case %d" % _i, bytes.fromhex(_case["data"]), bytes.fromhex(_case["output"]))]))


CODECS = {name: streams for name, streams in CODECS.items() if name in cases.CODECS}


class Doc(Sources):
    def __init__(self, files):
        self.files = files

    def read_up_to(self, r):
        d = self.files[r.source - 1]
        return bytes(d[min(r.offset, len(d)) : min(r.offset + r.length, len(d))])


class Asks(Plugins):
    """A codec, and a parser that asks for one derived source of each file."""

    build = "release"

    def __init__(self, codec, params, files, kind, more=()):
        """``more``: the files after ``files`` that are further inputs of each source."""
        self.set = PluginSet()
        if kind == "native":
            self.set.add_native(os.path.join(TARGET, self.build, "libpparse_plugin_%s.so" % codec))
        else:
            self.set.add_wasm(os.path.join(TARGET, "wasm32v1-none", "release", "pparse_plugin_%s.wasm" % codec))
        self.asks = [
            msg.DeriveReq(i + 1, codec, PairMap(list(params.items())), [Span(i + 1, 0, len(d)), *(Span(len(files) + k + 1, 0, len(m)) for k, m in enumerate(more))])
            for i, d in enumerate(files)
        ]

    def version(self, parser):
        return "1" if parser == "probe" else self.set.version(parser)

    def inputs(self, codec):
        return self.set.inputs(codec)

    def context(self, parser):
        if parser != "probe":
            return self.set.context(parser)
        asks = self.asks

        class Probe:
            def step(self, data):
                if not msg.decode_input(data).replies:
                    return msg.encode_output(msg.Output(None, [], asks, msg.Wait()))
                return msg.encode_output(msg.Output(None, [], [], msg.Done(0)))

        return Probe()


def inputs(params):
    """The cases of deepcabac have the levels of earlier updates (a byte for each is whether it changed) in their params: these are
    further inputs, and the params say which."""
    more = []

    def number(b, changed):
        more.append(b"".join(bytes([x, 0, 0, 0]) for x in b) if changed else b)
        return len(more)

    params = dict(params)
    if params.get("below"):
        params["below"] = [b if b is None else number(b, False) for b in params["below"]]
    if params.get("history"):
        params["history"] = [[] if b is None else [number(b, True)] for b in params["history"]]
    return {k: v for k, v in params.items() if v is not None or k not in ("below", "history")}, more


def opened(codec, params, files, config=Config(), kind="native"):
    """The driver, and the derived source of each file."""
    store = Store()
    params, more = inputs(params)
    for i, d in enumerate([*files, *more]):
        store.source_add("file:///%d" % i, "file", final(len(d)))
    driver = Driver(store, Asks(codec, params, files, kind, more), Doc([*files, *more]), Unlimited(), config)
    root = driver.add_root("probe", None, None, Span(1, 0, len(files[0])))
    assert driver.load(root) == DONE
    return driver, [s.id for s in store.sources.values() if s.kind == "derived"]


def decoded(codec, params, data, config=Config(), kind="native"):
    """(output, input used, error, output lost to holes) of a stream."""
    driver, (sid,) = opened(codec, params, [data], config, kind)
    out, at = bytearray(), 0
    while True:
        b = driver.read_range(Span(sid, at, 1 << 20))
        out += b
        at += len(b)
        if not b:
            hole = next((h for h in driver.store.source(sid).holes if h.offset <= at < h.offset + h.length), None)
            if hole is None:
                break
            at = hole.offset + hole.length
            out += bytes(hole.length)
    end = driver.derived_finish(sid)
    return bytes(out), end.consumed, end.error, sum(h.length for h in driver.store.source(sid).holes)


class Codecs(unittest.TestCase):
    def each(self, check, keep=lambda label: True):
        only = os.environ.get("PPARSE_TEST_CODECS", "").split(",")  # tools/quick.py
        for name, variants in CODECS.items():
            if only != [""] and name not in only:
                continue
            for params, streams in variants:
                for label, data, plain in streams:
                    if keep(label):
                        with self.subTest(codec=name, params=params, data=label):
                            check(name, params, label, data, plain)

    def test_whole(self):
        def check(name, params, _, data, plain):
            self.assertEqual(decoded(name, params, data), (plain, len(data), None, 0))

        self.each(check)

    @unittest.skipUnless(HAVE_WASMTIME, "needs wasmtime")
    def test_wasm(self):
        def check(name, params, _, data, plain):
            self.assertEqual(decoded(name, params, data, kind="wasm"), (plain, len(data), None, 0))

        self.each(check)

    def test_small_steps_and_fresh_contexts(self):
        def check(name, params, label, data, plain):
            small = Config(budget=msg.Budget(1, 1 << 20, 97 if not big(label) else 5000))
            for config in (small, Config(reuse_contexts=False), Config(budget=small.budget, reuse_contexts=False)):
                self.assertEqual(decoded(name, params, data, config), (plain, len(data), None, 0))

        self.each(check)

    def test_every_cut(self):
        def check(name, params, label, data, plain):
            cuts = range(len(data)) if len(data) < 600 else sorted({*range(40), *range(40, len(data), max(1, len(data) // 60)), *range(len(data) - 20, len(data))})
            longest = 0
            for cut in cuts:
                out, used, error, lost = decoded(name, params, data[:cut])
                self.assertTrue(plain.startswith(out), cut)
                self.assertGreaterEqual(len(out), longest)
                longest = len(out)
                if error is None:  # between two frames
                    self.assertEqual(used, cut)
                else:
                    self.assertEqual(error[0], "truncated", (cut, error))
                self.assertEqual(lost, 0)

        self.each(check)

    def test_damage(self):
        rng = random.Random(3)
        def check(name, params, _, data, plain):
            for _ in range(60):
                bad = bytearray(data)
                for _ in range(rng.choice((1, 1, 3))):
                    bad[rng.randrange(len(bad))] = rng.randrange(256)
                out, _, error, _ = decoded(name, params, bytes(bad))
                self.assertLess(len(out), 1 << 27)
                if error is not None:
                    self.assertNotEqual(error[0], "internal", error)

        self.each(check, lambda label: label not in ("empty", "long"))

    def test_reading_out_of_order_with_many_streams(self):
        rng = random.Random(5)
        def check(name, params, _, data, plain):
            driver, sids = opened(name, params, [data] * 7, Config(derived_keep=1 << 14))
            for _ in range(40):
                at, n = rng.randrange(len(plain)), rng.randrange(1, 9000)
                self.assertEqual(driver.read_range(Span(rng.choice(sids), at, n)), plain[at : at + n])
            self.assertLessEqual(len(driver._codec_sessions), 4)

        self.each(check, lambda label: label == "long")

    def test_a_lost_context(self):
        """A codec whose plugin crashes once goes on from its last checkpoint or the start; at the second time it ends."""

        def check(name, params, label, data, plain):
            if name == "deflate":
                return  # its state is always with the host, so nothing is lost: a step that crashes would crash again
            for traps in ({2}, {3}, {2, 5}):
                driver, (sid, *_) = opened(name, params, [data] * 6, Config(budget=msg.Budget(1, 1 << 20, 5000)))
                contexts, count = driver.plugins.context, [0]

                class Crashes:
                    def __init__(self, inner):
                        self.inner = inner

                    def step(self, data):
                        count[0] += 1
                        if count[0] in traps:
                            raise Trap()
                        return self.inner.step(data)

                driver.plugins.context = lambda parser: Crashes(contexts(parser))
                got = driver.read_range(Span(sid, 0, len(plain)))
                if len(traps) == 1:
                    self.assertEqual(got, plain)
                else:
                    self.assertEqual(driver.derived_finish(sid).error, ("internal", "codec trapped"))

        self.each(check, lambda label: label == "long")


def unfiltered(data, number, props):
    """What liblzma makes of data behind a filter; the newest filters are only in the tool."""
    stored = lzma.compress(data, lzma.FORMAT_RAW, filters=[_lzma2])
    if number < 10:
        return lzma.decompress(stored, lzma.FORMAT_RAW, filters=[dict(props, id=number), _lzma2])
    option = "--%s%s" % ({10: "arm64", 11: "riscv"}[number], "=start=%d" % props["start_offset"] if props else "")
    try:
        r = subprocess.run(["xz", "-dc", "--format=raw", option, "--lzma2=preset=6"], input=stored, capture_output=True)
    except FileNotFoundError:
        return None
    return r.stdout if r.returncode == 0 else None


class Cases(unittest.TestCase):
    """Streams that say something about one codec."""

    def test_rar_symbols_that_write_nothing_behind_the_end(self):
        """Found by tools/fuzz_codecs.py: zeros behind the end meant "the last match again" for ever, with no last match."""
        params, ((_, data, _),) = CODECS["unrar"][8]
        self.assertEqual((params["version"], len(data)), (3, 460))
        bad = data[:113] + b"\xff" * 38 + data[151:]
        self.assertEqual(decoded("unrar", dict(params, files=[316, 260]), bad)[2], ("malformed", "the file ends before it is as long as it says"))

    @unittest.skipUnless(zstandard, "needs zstandard")
    def test_zstd_goes_on_after_a_damaged_frame(self):
        c = zstandard.ZstdCompressor(level=3)
        plain = dict(corpus())["long"]
        a, b = plain[:300000], plain[300000:]
        first = bytearray(c.compress(a))
        for at in (200, len(first) // 2, len(first) - 30):
            bad = bytearray(first)
            bad[at] ^= 0xFF
            out, used, error, lost = decoded("zstd", {}, bytes(bad) + c.compress(b))
            self.assertIsNone(error)
            self.assertGreater(lost, 0)
            self.assertEqual((len(out), out[len(a) :]), (len(plain), b))
            self.assertEqual(out[: len(a) - lost], a[: len(a) - lost])
        # Foreign bytes behind a frame are not the codec's: it says how far it came.
        self.assertEqual(decoded("zstd", {}, c.compress(a) + b"junk")[:3], (a, len(c.compress(a)), None))
        with_dict = zstandard.ZstdCompressor(dict_data=zstandard.ZstdCompressionDict(_trained)).compress(a)
        self.assertEqual(decoded("zstd", {}, with_dict)[2], ("unsupported", "the zstd frame needs a dictionary"))

    def test_going_on_after_damage(self):
        plain = dict(corpus())["long"]
        xz = compressed.xz_blocks(plain, 100000)
        for at in (3000, len(xz) // 2):
            with self.subTest(at=at):
                bad = bytearray(xz)
                bad[at] ^= 0x10
                out, used, error, lost = decoded("lzma", {"format": "xz"}, bytes(bad))
                self.assertEqual((error, used, len(out)), (None, len(xz), len(plain)))
                self.assertGreater(lost, 0)
                self.assertGreaterEqual(sum(a == b for a, b in zip(out, plain)), len(plain) - lost)
        # Nothing says how long the text of a damaged block of bzip2 is: it ends there.
        bad = bytearray(bz2.compress(plain[:100000], 1) + bz2.compress(plain[100000:]))
        bad[5000] ^= 0x10
        out, _, error, lost = decoded("bzip2", {}, bytes(bad))
        self.assertEqual((error[0], lost), ("malformed", 0))

    def lzop(self, data, level):
        """[(compressed, plain)] of the blocks of 256 KiB that the program lzop packs."""
        b = subprocess.run(["lzop", "-c", "-%d" % level], input=data, capture_output=True, check=True).stdout
        number = lambda at, n=4: int.from_bytes(b[at : at + n], "big")
        self.assertEqual((b[:9], number(9, 2) >= 0x0940), (b"\x89LZO\0\r\n\x1a\n", True))
        flags, at = number(17), 34 + b[33] + 4
        # Checksums of the plain and of the packed bytes, Adler-32 or CRC-32.
        plain_sums, packed_sums = (4 * sum(flags >> k & 1 for k in pair) for pair in ((0, 8), (1, 9)))
        blocks, done = [], 0
        while number(at):
            size, packed = number(at), number(at + 4)
            at += 8 + plain_sums + (packed_sums if packed < size else 0)
            if packed < size:  # what doesn't get smaller is stored
                blocks.append((b[at : at + packed], data[done : done + size]))
            at, done = at + packed, done + size
        self.assertEqual((done, at + 4), (len(data), len(b)))
        return blocks

    @unittest.skipUnless(shutil.which("lzop"), "needs the program lzop")
    def test_blocks_of_lzop(self):
        seen = 0
        for level in (1, 3, 7, 9):
            for label, data in corpus():
                for k, (packed, plain) in enumerate(self.lzop(data, level) if data else []):
                    with self.subTest(level=level, data=label, block=k):
                        seen += 1
                        self.assertEqual(decoded("lzo", {"most": len(plain)}, packed), (plain, len(packed), None, 0))
                        self.assertEqual(decoded("lzo", {"most": len(plain) - 1}, packed)[2], ("malformed", "an LZO stream makes more than it should"))
        self.assertGreater(seen, 15)

    def test_lzo_by_hand(self):
        """The instructions as the document of Linux has them."""
        for packed, plain in (
            ("110000", b""),
            ("12 61 110000", b"a"),
            ("15 61626364 110000", b"abcd"),  # 21 is four literals
            ("01 61626364 110000", b"abcd"),  # no first byte of its own: 3 + 1
            ("15 61626364 6c00 110000", b"abcd" + b"abcd"),  # 01LDDDSS: 4 bytes from 4 back
            ("12 61 20 00000000 01 0000 110000", b"a" + b"a" * (2 + 31 + 255 * 4 + 1)),
            ("12 61 0100 7a 110000", b"aaa" + b"z"),  # after one literal: two bytes from 1 back, and a literal
            ("1101 12 61 19 fdff 01 7a 110000", b"a" + b"\0" * (8 + 1 + 4) + b"z"),  # a run of zeros
        ):
            data = bytes.fromhex(packed)
            self.assertEqual(decoded("lzo", {}, data), (plain, len(data), None, 0), packed)
        for packed, says in (
            ("16", "truncated"), ("12 61 6400 110000", "malformed"), ("120000", "truncated"), ("10 01 0000", "malformed"), ("120061", "truncated"),
            ("1102 12 61 110000", "unsupported"), ("12 61 120000", "malformed"),
        ):
            self.assertEqual(decoded("lzo", {}, bytes.fromhex(packed))[2][0], says, packed)

    def test_rubin(self):
        """Its streams have no end: at most a few bytes follow that belong to nothing."""
        seen = 0
        for label, data in corpus():
            for form, pack in (("dynrubin", rtime.dynrubin), ("rubinmips", rtime.rubinmips)):
                for plain in (data[:4096], data[5000:5100]):
                    with self.subTest(data=label, format=form):
                        got, _, error, _ = decoded("rtime", {"format": form}, pack(plain))
                        self.assertEqual((got[: len(plain)] == plain, error), (True, None))
                        seen += 1
        self.assertGreater(seen, 15)
        for form in ("rtime", "dynrubin", "rubinmips"):
            for bad in (b"", b"\0" * 8, b"a", b"\xff" * 77, b"\0" * 5000, bytes(range(256))):
                decoded("rtime", {"format": form}, bad)

    def test_an_lzo_length_without_end(self):
        """255 bytes for each of a million zeros: nothing of it is made if nobody can need it, and it's no reason to hang."""
        bomb = b"\x12a\x20" + bytes(1 << 20) + b"\1\0\0" + b"\x11\0\0"
        self.assertEqual(decoded("lzo", {"most": 1 << 17}, bomb)[0::2], (b"a", ("malformed", "an LZO stream makes more than it should")))

    def test_files_of_the_lz4_tool(self):
        folder = os.path.join(LEGACY, "tests", "data", "lz4")
        if not os.path.isdir(folder):
            self.skipTest("needs the files of the old pparse")
        with open(os.path.join(folder, "manifest.json")) as f:
            for name, want in json.load(f).items():
                with self.subTest(file=name), open(os.path.join(folder, name), "rb") as f:
                    out, _, error, lost = decoded("lz4", {"format": "framed"}, f.read())
                    self.assertEqual((len(out), hashlib.sha256(out).hexdigest(), error, lost), (want["size"], want["sha256"], None, 0))

    def test_branch_filters(self):
        """Every filter of xz, on bytes with many branches in them, in pieces and from another address."""
        rng = random.Random(9)
        some = (b"\xe8", b"\xe9", b"\xff\xff", b"\0", b"\xeb", b"\x48\0\0\x01", b"\xf0\x12\xf8", b"\x40\0", b"\x7f\xff", b"\x94", b"\x97", b"\x90", b"\xb0",
                b"\xef\0", b"\x97\0\0\0\xe7\x80", b"\x17\x01", b"\x17\x03\0\x10", b"\x10", b"\x1d")
        data = b"".join(rng.choice(some) if rng.random() < 0.6 else rng.randbytes(rng.randrange(1, 5)) for _ in range(60000))
        for number in (3, 4, 5, 6, 7, 8, 9, 10, 11):
            for props in ({"dist": 1}, {"dist": 256}) if number == 3 else ({}, {"start_offset": 4096}):
                with self.subTest(filter=number, props=props):
                    # Undoing the filter of data that never went through it is a test of all its cases.
                    want = unfiltered(data, number, props)
                    if want is None:
                        continue
                    told = bytes([props["dist"] - 1]) if number == 3 else props["start_offset"].to_bytes(4, "little") if props else b""
                    params = {"format": "filter", "filter": number, "props": told}
                    if not told:
                        del params["props"]
                    for config in (Config(), Config(budget=msg.Budget(1, 1 << 20, 997), reuse_contexts=False)):
                        self.assertEqual(decoded("lzma", params, data, config), (want, len(data), None, 0))
                    if number < 10:
                        xz = lzma.compress(data, filters=[dict(props, id=number), _lzma2])
                        self.assertEqual(decoded("lzma", {"format": "xz"}, xz), (data, len(xz), None, 0))

    def test_a_block_of_xz_alone(self):
        plain = dict(corpus())["text"]
        xz = lzma.compress(plain, check=lzma.CHECK_CRC32)
        index = (int.from_bytes(xz[-8:-4], "little") + 1) * 4
        self.assertEqual(decoded("lzma", {"check": 1, "format": "xz-block"}, xz[12 : -12 - index]), (plain, len(xz) - 24 - index, None, 0))


class Files(unittest.TestCase):
    """``stream`` files with something in them that a parser knows."""

    CASES = {".sz": snappy.framed, ".bz2": bz2.compress, ".lz4": lz4.frame, ".zz": zlib.compress, ".lzma": lambda b: lzma.compress(b, lzma.FORMAT_ALONE),
             ".xz": lambda b: compressed.xz_blocks(b, 3000), ".z.xz": lambda b: lzma.compress(b[:5000]) + lzma.compress(b[5000:])}
    if zstandard:
        CASES[".zst"] = zstd_frames

    def test_both_hosts_open_them(self):
        registry()
        from tests.test_truncation import _REG

        rust = rust_binary()
        if rust is None:
            self.skipTest("the Rust host cannot be built here")
        env = dict(os.environ, PYTHONPATH=PYPATH)
        with open(os.path.join(FIXTURES, "weights.tar"), "rb") as f:
            tar = f.read()
        with tempfile.TemporaryDirectory() as d:
            jobs = []
            for ext, compress in self.CASES.items():
                whole = compress(tar)
                bad = bytearray(whole)
                bad[len(bad) // 2] ^= 0x55
                for name, data in (("whole", whole), ("cut", whole[: len(whole) * 2 // 3]), ("bad", bytes(bad)), ("head", whole[:5]), ("none", b"")):
                    path = os.path.join(d, name + ext)
                    with open(path, "wb") as f:
                        f.write(data)
                    jobs += [(ext, name, ["parse", path] + mode) for mode in ([], ["--dump", "bin"], ["--dump", "bin", "--budget", "1", "--fresh-contexts"])]
                driver = self.driver(ext)
                jobs += [(ext, "get", ["get", os.path.join(d, "whole" + ext) + "#dat+%s:/" % driver, "--bytes"])]
                jobs += [(ext, "inner", ["get", os.path.join(d, "whole" + ext) + "#dat+%s:/#ns+tar:/" % driver])]

            def run(job):
                return [subprocess.run(host + job[2] + ["--plugins", _REG["d"]], capture_output=True, env=env) for host in ([rust], [sys.executable, "-m", "thirdparty.pparse"])]

            with ThreadPoolExecutor(4) as pool:
                for (ext, name, args), (a, b) in zip(jobs, pool.map(run, jobs)):
                    with self.subTest(ext=ext, file=name, args=args[2:]):
                        self.assertEqual((a.returncode, a.stdout, a.stderr), (b.returncode, b.stdout, b.stderr))
                        if name == "get":
                            self.assertEqual(a.stdout, tar)
                        if name in ("whole", "inner"):
                            self.assertEqual(a.returncode, 0, a.stderr)
                        if name == "whole" and len(args) == 2:
                            self.assertIn(b"tar", a.stdout)

    def test_only_the_block_that_is_needed(self):
        """Bytes of an xz file need only their own block: the others may be damaged."""
        registry()
        from tests.test_truncation import _REG

        rng = random.Random(4)
        plain = rng.randbytes(100000)
        xz = bytearray(compressed.xz_blocks(plain, 10000))
        xz[2000] ^= 0xFF
        env = dict(os.environ, PYTHONPATH=PYPATH)
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "x.xz")
            with open(path, "wb") as f:
                f.write(xz)
            for host in ([rust_binary()], [sys.executable, "-m", "thirdparty.pparse"]):
                run = lambda *args: subprocess.run(host + list(args) + ["--plugins", _REG["d"]], capture_output=True, env=env)
                r = run("parse", path)
                self.assertEqual((r.returncode, r.stdout.count(b" block ")), (0, 10), r.stdout[:3000] + r.stderr)
                for at in (10000, 55555, 99000):
                    r = run("get", path + "#dat+xz:/#dat+slice:/?offset=%d&length=1000" % at, "--bytes")
                    self.assertEqual((r.returncode, r.stdout), (0, plain[at : at + 1000]), r.stderr)
                self.assertNotEqual(run("get", path + "#dat+xz:/#dat+slice:/?offset=0&length=5000", "--bytes").stdout, plain[:5000])

    @staticmethod
    def driver(ext):
        return {".sz": "snappy", ".zst": "zstd", ".bz2": "bzip2", ".zz": "zlib", ".z.xz": "xz"}.get(ext, ext[1:])


if __name__ == "__main__":
    unittest.main()
