"""The host primitives: bytes, skip, scan and digest answered from sources, with short windows at the
end of a source (host-semantics rules 21 and 22), and the derive stub (port of pparse-core/tests/requests.rs)."""

import hashlib
import unittest
import zlib
from dataclasses import replace

from thirdparty.pparse import msg
from thirdparty.pparse.cbor import Span
from thirdparty.pparse.driver import DONE, WAITING, Config, Driver, DriverError, Plugins, SkippedAnswer, Sources, Unlimited
from thirdparty.pparse.store import Store, final, pending, UNKNOWN


class Seen:
    def __init__(self):
        self.windows, self.replies, self.ends, self.steps = [], [], [], 0


def _describe(r):
    x = r.result
    if isinstance(x, msg.SkippedReply):
        return (r.id, "skipped", x.available)
    if isinstance(x, msg.ScanReply):
        return (r.id, "scan", x.offset)
    if isinstance(x, msg.DigestReply):
        return (r.id, "digest", bytes(x.digest))
    if isinstance(x, msg.ErrorReply):
        return (r.id, "error", x.error.code)
    return (r.id, type(x).__name__)


class Probe(Plugins):
    """A plugin that asks for ``requests`` in its first step and records every answer it is given."""

    def __init__(self, requests, seen):
        self.requests, self.seen = requests, seen

    def version(self, _):
        return "1"

    def context(self, _):
        probe = self

        class Ctx:
            def step(self, data):
                i = msg.decode_input(data)
                seen = probe.seen
                seen.steps += 1
                if not i.windows and not i.replies:
                    o = msg.Output(i.state, [], list(probe.requests), msg.Wait())
                else:
                    seen.windows.extend((w.request, Span(w.range.source, w.range.offset, w.range.length), bytes(w.data)) for w in i.windows)
                    seen.replies.extend(_describe(r) for r in i.replies)
                    seen.ends = [(e.source, type(e.end).__name__, getattr(e.end, "n", None)) for e in i.ends]
                    o = msg.Output(i.state, [], [], msg.Done(0))
                return msg.encode_output(o)

        return Ctx()


class Doc(Sources):
    """Source 1: ``data``, short reads at its end, as a file would be."""

    def __init__(self, data):
        self.data = data

    def read(self, r):
        e = r.offset + r.length
        return bytes(self.data[r.offset:e]) if e <= len(self.data) else None

    def read_up_to(self, r):
        return bytes(self.data[min(r.offset, len(self.data)):min(r.offset + r.length, len(self.data))])


class Rig:
    def __init__(self, data, end, requests, config=Config()):
        self.seen = Seen()
        self.data = bytearray(data)
        store = Store()
        store.source_add("file:///d", "file", end)
        self.d = Driver(store, Probe(requests, self.seen), Doc(self.data), Unlimited(), config)
        self.root = self.d.add_root("probe", None, None, Span(1, 0, 4))


def ext(offset, length):
    return Span(1, offset, length)


def rng(offset, length):
    return msg.Range(1, offset, length)


def indexed(n):
    return bytes(i & 0xFF for i in range(n))


class Requests(unittest.TestCase):
    def test_bytes_batches_ranges_into_one_window_each_tagged_with_the_request(self):
        r = Rig(indexed(100), final(100), [msg.BytesReq(7, [rng(0, 4), rng(10, 4), rng(90, 10)])])
        self.assertEqual(r.d.load(r.root), DONE)
        self.assertEqual(r.seen.windows, [(7, ext(0, 4), bytes([0, 1, 2, 3])), (7, ext(10, 4), bytes([10, 11, 12, 13])), (7, ext(90, 10), bytes(range(90, 100)))])
        self.assertEqual(r.seen.ends, [(1, "Final", 100)])
        self.assertEqual(r.seen.steps, 2)
        self.assertEqual(r.d.store.requests(r.root), [], "answered")

    def test_a_final_end_gives_a_short_window(self):
        r = Rig(indexed(6), final(6), [msg.BytesReq(1, [rng(4, 8)])])
        self.assertEqual(r.d.load(r.root), DONE)
        self.assertEqual(r.seen.windows, [(1, ext(4, 8), bytes([4, 5]))], "the window is shorter than asked; `ends` says why")
        self.assertEqual(r.seen.ends, [(1, "Final", 6)])
        self.assertFalse(r.d.store.node(r.root).truncated)

    def test_a_pending_end_leaves_the_node_waiting_until_the_source_grows(self):
        r = Rig(indexed(6), pending(6), [msg.BytesReq(1, [rng(4, 6)])])
        self.assertEqual(r.d.load(r.root), WAITING, "bytes 6..10 do not exist yet")
        self.assertFalse(r.d.store.node(r.root).truncated, "it may still arrive")
        self.assertEqual(len(r.d.store.requests(r.root)), 1, "the request stays with the node")
        self.assertEqual(r.seen.steps, 1)
        # The file grows: the request is answered and the node resumes from its last committed state.
        r.data.extend(range(6, 10))
        r.d.store.source_set_end(1, pending(10))
        r.d.source_changed(1)
        r.d.resume()
        self.assertEqual(r.d.run_state(r.root), DONE)
        self.assertEqual(r.seen.windows, [(1, ext(4, 6), bytes([4, 5, 6, 7, 8, 9]))])
        self.assertEqual(r.seen.ends, [(1, "Pending", 10)])

    def test_a_range_beyond_a_final_end_marks_the_node_truncated_and_keeps_its_request(self):
        r = Rig(indexed(6), final(6), [msg.BytesReq(1, [rng(8, 4)])])
        self.assertEqual(r.d.load(r.root), WAITING)
        v = r.d.store.node(r.root)
        self.assertTrue(v.truncated)
        self.assertIsNone(v.state, "last state kept")
        self.assertEqual(len(r.d.store.requests(r.root)), 1)

    def test_growth_to_a_final_end_resumes_a_truncated_node(self):
        r = Rig(indexed(6), final(6), [msg.BytesReq(1, [rng(8, 4)])])
        r.d.load(r.root)
        self.assertTrue(r.d.store.node(r.root).truncated)
        r.data.extend(range(6, 12))
        r.d.store.source_set_end(1, final(12))
        r.d.source_changed(1)
        r.d.resume()
        self.assertEqual(r.d.run_state(r.root), DONE)
        self.assertFalse(r.d.store.node(r.root).truncated)
        self.assertEqual(r.seen.windows, [(1, ext(8, 4), bytes([8, 9, 10, 11]))])

    def test_windows_are_cut_to_the_byte_budget(self):
        cfg = Config(budget=msg.Budget(1, 10, 4))
        r = Rig(indexed(20), final(20), [msg.BytesReq(1, [rng(0, 10), rng(10, 2)])], cfg)
        self.assertEqual(r.d.load(r.root), DONE, "a short window is not an error")
        self.assertEqual([len(w[2]) for w in r.seen.windows], [4, 0], "four bytes in all; the plugin asks again for the rest")

    def test_skip_reports_how_much_of_a_range_exists_now(self):
        for end, want in [(final(6), 6), (pending(4), 4), (UNKNOWN, 6)]:
            r = Rig(indexed(6), end, [msg.SkipReq(3, rng(0, 10))])
            self.assertEqual(r.d.load(r.root), DONE)
            self.assertEqual(r.seen.replies, [(3, "skipped", want)], str(end))

    def test_scan_returns_absolute_offsets_across_chunk_boundaries(self):
        data = bytearray(200_000)
        data[65_533:65_539] = b"NEEDLE"  # straddles the 64 KiB chunk edge
        data[10:14] = b"HEAD"
        cases = [
            (rng(0, 200_000), b"NEEDLE", 65_533),
            (rng(0, 200_000), b"HEAD", 10),
            (rng(5, 100), b"HEAD", 10),
            (rng(11, 200_000), b"HEAD", None),
            (rng(0, 65_536), b"NEEDLE", None),
            (rng(0, 65_539), b"NEEDLE", 65_533),
            (rng(199_990, 100), b"NEEDLE", None),
            (rng(20, 10), b"", 20),
        ]
        for range_, pat, want in cases:
            r = Rig(bytes(data), final(200_000), [msg.ScanReq(2, pat, range_)])
            self.assertEqual(r.d.load(r.root), DONE)
            self.assertEqual(r.seen.replies, [(2, "scan", want)], (range_, pat))

    def test_digest_answers_crc32_crc32c_and_sha256(self):
        data = b"123456789abc"

        def digest(algorithm, range_):
            r = Rig(data, final(12), [msg.DigestReq(4, algorithm, range_)])
            r.d.load(r.root)
            return r.seen.replies

        self.assertEqual(digest("crc32", rng(0, 9)), [(4, "digest", bytes.fromhex("cbf43926"))])
        self.assertEqual(digest("crc32c", rng(0, 9)), [(4, "digest", bytes.fromhex("e3069283"))])
        self.assertEqual(digest("sha256", rng(9, 3)), [(4, "digest", hashlib.sha256(b"abc").digest())])
        self.assertEqual(digest("sha256", rng(9, 4)), [(4, "error", "truncated")], "past the end")

    def test_digest_of_a_large_range_is_computed_in_chunks(self):
        data = bytes((i * 7 + 3) & 0xFF for i in range(300_000))
        r = Rig(data, final(300_000), [msg.DigestReq(1, "crc32", rng(0, 300_000))])
        r.d.load(r.root)
        self.assertEqual(r.seen.replies, [(1, "digest", zlib.crc32(data).to_bytes(4, "big"))])
        r = Rig(data, final(300_000), [msg.DigestReq(1, "crc32c", rng(0, 300_000))])
        r.d.load(r.root)
        import thirdparty.pparse.driver as drv

        self.assertEqual(r.seen.replies, [(1, "digest", drv._crc32c(data).to_bytes(4, "big"))])

    def test_derive_with_two_inputs_is_unsupported_until_resolvers_exist(self):
        r = Rig(indexed(8), final(8), [msg.DeriveReq(5, "gzip", None, [ext(0, 4), ext(4, 4)])])
        self.assertEqual(r.d.load(r.root), DONE)
        self.assertEqual(r.seen.replies, [(5, "error", "unsupported")])

    def test_unsolicited_answers_still_need_an_outstanding_request(self):
        r = Rig(indexed(8), pending(2), [msg.BytesReq(1, [rng(0, 8)])])
        self.assertEqual(r.d.load(r.root), WAITING)
        with self.assertRaises(DriverError) as cm:
            r.d.provide(r.root, SkippedAnswer(99, 1))
        self.assertEqual(cm.exception.code, DriverError.NO_SUCH_REQUEST)


if __name__ == "__main__":
    unittest.main()
