"""Mapped sources (spec/step-contract.md, "Maps"): the shared vectors, whose Rust twin is pparse-core/tests/map.rs, and what a large disk costs."""

import json
import os
import struct
import unittest

from tests import ROOT
from thirdparty.pparse import msg
from thirdparty.pparse.cbor import PairMap, Span
from thirdparty.pparse.driver import Config, Driver, Plugins, Sources, Trap, Unlimited
from thirdparty.pparse.mapped import _clamped
from thirdparty.pparse.matcher import Matcher, OwnTag
from thirdparty.pparse.store import Store


def file(offset, length):
    return bytes((i * i * 31 >> 5) & 255 for i in range(offset, min(offset + length, 4096)))


class Xor:
    def step(self, data):
        i = msg.decode_input(data)
        if not i.windows:
            return msg.encode_output(msg.Output(None, [], [msg.BytesReq(1, [msg.Range(i.span.source, i.span.offset, i.span.length)])], msg.Wait()))
        return msg.encode_output(msg.Output(None, [msg.EmitOp(bytes(b ^ 0x55 for b in i.windows[0].data), None)], [], msg.Done(i.span.length)))


class Scripted(Plugins, Sources):
    def __init__(self, outputs):
        self.outputs, self.asked = outputs, []

    def version(self, parser):
        return "1" if parser in ("m", "xor") else None

    def inputs(self, codec):
        return 2

    def context(self, parser):
        return self if parser == "m" else Xor()

    def read_up_to(self, r):
        return file(r.offset, r.length)

    def step(self, data):
        i = msg.decode_input(data)
        assert i.span == Span(1, 100, 1000) and list(i.inputs) == [Span(1, 2000, 500)] and not i.live and not i.save
        if not i.windows:
            self.asked.append("%d,%d" % tuple(i.state[1:]))
        out = self.outputs.pop(0) if len(self.outputs) > 1 else self.outputs[0]
        if out == "trap":
            raise Trap()
        return bytes.fromhex(out)


def one(pattern):
    return Matcher([("e", OwnTag("t", pattern, b"", None, 1, (), None, False))])


class Vectors(unittest.TestCase):
    def test_vectors(self):
        with open(os.path.join(ROOT, "spec", "vectors", "map.json")) as f:
            cases = json.load(f)
        self.assertEqual(len(cases), 52)
        for name, length, *rest in cases:
            with self.subTest(name):
                length = int(length.split()[1])
                p = Scripted([t[4:] for t in rest if t.startswith("out ")])
                store = Store()
                store.source_add("x", "file", ("final", 4096))
                d = Driver(store, p, p, Unlimited(), Config())
                sid, why = d._derive_create("m", PairMap([("name", "disk"), ("map", length)]), [Span(1, 100, 1000), Span(1, 2000, 500)])
                self.assertIsNone(why)
                self.assertEqual((store.source(sid).end, store.source(sid).unipath), (("final", length), "x#dat+slice:/?offset=100&length=1000#dat+disk:/"))
                dump = store.dump()
                rest = [t for t in rest if not t.startswith("out ")]
                for do, says in zip(rest[::2], rest[1::2]):
                    self.assertEqual("= " + self.said(d, p, sid, length, *do.split()), says, do)
                self.assertEqual(store.dump(), dump)
                again = Driver(Store.from_dump(dump), p, p, Unlimited(), Config())
                again._adopt_sources()
                self.assertEqual(again.derived_end(sid).length, length)

    def said(self, d, p, sid, length, do, *args):
        if do == "asked":
            asked, p.asked = p.asked, []
            return " ".join(asked)
        if do == "sweep":
            pattern, (low, high, most) = bytes.fromhex(args[0]), map(int, args[1:])
            hits, following = d.sweep_with(one(pattern), Span(sid, 0, length), Span(sid, low, high - low), 1, most)
            return "%s %s" % (",".join(str(h.offset) for h in hits), "null" if following is None else following)
        if do == "scan":
            at = d._scan(bytes.fromhex(args[0]), Span(sid, int(args[1]), int(args[2])))
            return "null" if at is None else str(at)
        r = Span(sid, *map(int, args))
        if do == "skip":
            return str(d._reach(r))
        data = d.read_range(r)
        why = d.why_short(Span(sid, r.offset + len(data), r.length - len(data))) if len(data) < r.length else None
        return data.hex() + (" %s: %s" % why if why else "")


class Disk(Plugins, Sources):
    """A disk of blocks of 64 KiB. The image has a table with the place of each, as u32 (0 is nothing), and then the blocks."""

    def __init__(self, blocks, there):
        self.blocks, self.there, self.questions, self.read = blocks, sorted(there), 0, 0

    def version(self, parser):
        return "1"

    def context(self, parser):
        return self

    def read_up_to(self, r):
        self.read += r.length
        table = bytearray(max(min(r.offset + r.length, self.blocks * 4) - r.offset, 0))
        for n, b in enumerate(self.there):
            if r.offset <= 4 * b < r.offset + len(table):
                struct.pack_into("<I", table, 4 * b - r.offset, n + 1)
        return bytes(table) + bytes((r.offset + i) >> 8 & 255 for i in range(len(table), r.length))

    def step(self, data):
        i = msg.decode_input(data)
        _, offset, _ = i.state
        first, base = offset >> 16, i.span.offset
        if not i.windows:
            self.questions += 1
            return msg.encode_output(msg.Output(i.state, [], [msg.BytesReq(1, [msg.Range(1, base + 4 * first, min(4 * (self.blocks - first), 1 << 18))])], msg.Wait()))
        pieces, n = [], 0
        for (v,) in struct.iter_unpack("<I", i.windows[0].data):
            size = 65536 - (offset & 65535 if n == 0 else 0)
            what = ["span", Span(1, base + 4 * self.blocks + (v - 1) * 65536 + 65536 - size, size)] if v else ["fill", 0]
            n += 1
            if v == 0 and pieces and pieces[-1][1][0] == "fill":
                pieces[-1][0] += size
            elif len(pieces) == 4096:
                break
            else:
                pieces.append([size, what])
        return msg.encode_output(msg.Output(pieces, [], [], msg.Done(0)))


class Small(Plugins, Sources):
    """One piece of 1 MiB that a codec makes, 4 KiB in each step."""

    def __init__(self):
        self.made = 0

    def version(self, parser):
        return "1"

    def context(self, parser):
        return self

    def read_up_to(self, r):
        return bytes(r.length)

    def step(self, data):
        i = msg.decode_input(data)
        if type(i.state) is list:
            return msg.encode_output(msg.Output([[1 << 20, ["codec", "c", None, i.span, 0]]], [], [], msg.Done(0)))
        n = i.state or 0
        self.made += 4096
        return msg.encode_output(msg.Output(n + 1, [msg.EmitOp(bytes([n & 255]) * 4096, None)], [], msg.Again() if n < 255 else msg.Done(0)))


class Costs(unittest.TestCase):
    def test_a_packed_piece_that_is_read_in_small_steps(self):
        p, store = Small(), Store()
        store.source_add("x", "file", ("final", 100))
        d = Driver(store, p, p, Unlimited(), Config())
        sid, _ = d._derive_create("m", PairMap([("map", 1 << 20)]), [Span(1, 0, 100)])
        got = b"".join(d.read_range(Span(sid, at, 4096)) for at in range(0, 1 << 20, 4096))
        self.assertEqual(got, b"".join(bytes([n]) * 4096 for n in range(256)))
        self.assertLess(p.made, 3 << 20)  # and not 128 MiB

    def test_many_sources_of_the_same_bytes(self):
        """Each is found by what it is made of, however many there are: comparing with all would take 50 million comparisons here."""
        p, store = Small(), Store()
        store.source_add("x", "file", ("final", 100))
        d = Driver(store, p, p, Unlimited(), Config())
        make = lambda n: d._derive_create("m", PairMap([("map", 1 << 20), ("note", n)]), [Span(1, 0, 100)])[0]
        ids = [make(n) for n in range(10_000)]
        self.assertEqual((len(set(ids)), [make(n) for n in range(10_000)] == ids), (10_000, True))

    def test_a_read_goes_to_the_input_that_has_the_bytes(self):
        inputs = [Span(1, 0, 100), Span(2, 0, 900), Span(1, 100, 50), Span(1, 90, 20)]
        for start, length, room, want in ((100, 80, 999, 50), (100, 80, 9, 9), (95, 80, 999, 15), (90, 5, 999, 5), (150, 9, 999, 0), (300, 9, 999, 0)):
            self.assertEqual(_clamped(inputs, Span(1, start, length), room), Span(1, start, want))


class Large(unittest.TestCase):
    def test_a_read_near_the_end_of_a_terabyte(self):
        blocks = 1 << 24
        p, store = Disk(blocks, [blocks - 3]), Store()
        store.source_add("x", "file", ("final", 4 * blocks + 65536))
        d = Driver(store, p, p, Unlimited(), Config())
        sid, _ = d._derive_create("m", PairMap([("map", blocks << 16)]), [Span(1, 0, 4 * blocks + 65536)])
        at = (blocks - 3) << 16
        self.assertEqual(d.read_range(Span(sid, at - 2, 4)), b"\0\0" + p.read_up_to(Span(1, 4 * blocks, 2)))
        self.assertEqual(p.questions, 1)
        self.assertLess(p.read, 1 << 19)
        # All of it is looked through, and nothing is read but the tables.
        self.assertEqual(d._scan(b"\0\1\1", Span(sid, 0, blocks << 16)), at + 255)
        self.assertLess(p.questions, 300)
        self.assertLess(p.read, 80 << 20)

    def test_a_block_a_million_times(self):
        """An image of 5 MB with a disk of 64 GiB in it, in which each block is the same: a hunt gives up after a while, and says so."""
        blocks = 1 << 20
        p, store = Disk(blocks, []), Store()
        p.read_up_to = lambda r, of=p.read_up_to: struct.pack("<I", 1) * (r.length // 4) if r.offset < 4 * blocks else of(r)
        store.source_add("x", "file", ("final", 4 * blocks + 65536))
        d = Driver(store, p, p, Unlimited(), Config(hunt=True, hunt_decoded=1 << 24))
        sid, _ = d._derive_create("m", PairMap([("map", blocks << 16)]), [Span(1, 0, 4 * blocks + 65536)])
        whole, pos, rounds = Span(sid, 0, blocks << 16), 0, 0
        while pos is not None:
            _, pos = d.sweep_with(one(b"none"), whole, Span(sid, pos, whole.length - pos), 1, 9)
            rounds += 1
        self.assertEqual(rounds, 1)
        self.assertTrue(d._maps.cut)


if __name__ == "__main__":
    unittest.main()
