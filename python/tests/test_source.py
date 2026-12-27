"""Sources of bytes that are not files (spec/source.md): messages, the shared sessions, and a source that is hostile on purpose. The same as
pparse-msg/tests/source.rs and pparse-platform/tests/source.rs."""

import hashlib
import json
import os
import sys
import tempfile
import threading
import time
import unittest
from unittest import mock

from thirdparty.pparse import cbor, source
from thirdparty.pparse.source import ASKS, SAYS, Session, Trouble
from thirdparty.pparse.source_process import Process, Times

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "source_script.py")
VECTORS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "spec", "vectors", "source.json")

#: Which damaged messages are still good. pparse-msg/tests/source.rs has the same number.
DAMAGED = "8a5f3de9d9ea006b6ce628e8af24194b4b3779bcba0009ca1b54b57b1f31a8ce"


def vectors():
    with open(VECTORS) as f:
        return json.load(f)


def reads(kinds, data):
    """If ``data`` is good, and then it is written the same again."""
    try:
        v = source.decode(kinds, data)
    except cbor.CborError:
        return False
    assert source.encode(v) == data, data.hex()
    return True


class Messages(unittest.TestCase):
    def cases(self):
        for m in vectors()["messages"]:
            yield m, ASKS if m["rule"] == "source-request" else SAYS, bytes.fromhex(m["hex"])

    def test_good_ones_are_read_and_written_and_others_refused(self):
        for m, kinds, data in self.cases():
            self.assertEqual(reads(kinds, data), m["valid"], m["name"])

    def test_damaged_ones(self):
        good = hashlib.sha256()
        for m, kinds, data in self.cases():
            for n in range(len(data) if m["valid"] else 0):
                self.assertFalse(reads(kinds, data[:n]), (m["name"], n))
                for change in (1, 0x20, 0xFF):
                    good.update(b"\1" if reads(kinds, data[:n] + bytes([data[n] ^ change]) + data[n + 1 :]) else b"\0")
        self.assertEqual(good.hexdigest(), DAMAGED)


class Sessions(unittest.TestCase):
    def test_the_shared_sessions(self):
        for v in vectors()["sessions"]:
            steps = [s for s in v["steps"] if not s["ask"].startswith('["write"')]  # no host can ask for that
            with self.subTest(v["name"]):
                self.play(steps, renumbered=len(steps) != len(v["steps"]))

    def play(self, steps, renumbered):
        left, closes = iter(steps), []

        def exchange(data):
            ask = source.decode(ASKS, data)
            if ask[0] == "close" and ask[2] is None:
                closes.append(ask)
            step = next(left, None)
            if step is None:
                return b""
            want, say = bytes.fromhex(step["ask_hex"]), bytes.fromhex(step["say_hex"])
            if renumbered:
                want, say = (source.encode(m[:1] + ask[1:2] + m[2:]) for m in (cbor.decode(want), cbor.decode(say)))
            self.assertEqual(data, want)
            return say

        session = None
        for step in steps:
            ask = cbor.decode(bytes.fromhex(step["ask_hex"]))
            try:
                if session is None:
                    session = Session(exchange)
                else:
                    session.ask(ask[0], *ask[2:])
                got = "ok"
            except Trouble as t:
                got = {"refused": t.detail} if t.kind == "refused" else t.kind
            self.assertEqual(got, step["outcome"], step["ask"])
            if isinstance(got, dict):
                self.assertEqual(len(closes), 1, "a source that was refused is closed at once")
                if session:
                    with self.assertRaisesRegex(Trouble, "closed"):
                        session.about(1)
        if session:
            session.end()
            self.assertEqual(len(closes), 1, "it is closed once, however it ends")


def memory(regions, align=1, block=4096, speed="fast", bad="", reads=None):
    """A memory of a few (start, bytes); what is wrong with it is chosen by ``bad``."""

    def exchange(data):
        name, number, *args = source.decode(ASKS, data)
        return source.encode([name, number, *answer(name, args)])

    def answer(name, args):
        if name == "hello":
            return [1, "memory", "1", ["read", "map", "list"], ["test"], "untouched"]
        if name == "open":
            return [7, "both"]
        if name == "about":
            return [None, "still", b"\1", block, align, speed]
        if name == "map":
            start, most = args[2:]
            if bad == "endless":
                return [[], start + 1]
            if bad == "many":
                return [[[start + 2 * n, 1, "readable", bytes(100)] for n in range(most)], start + 2 * most]
            return [[[at, len(d), "readable", None] for at, d in regions if at >= start], None]
        if name == "list":
            n = args[1][0] if args[1] else 0
            return [[], bytes([1 if n == 3 else n + 1])]
        if name == "read":
            _, _, offset, length, _ = args
            assert offset % align == length % align == 0
            if reads is not None:
                reads.append(length)
            if bad == "too much":
                return [bytes(length + 1), "complete", None]
            for at, d in regions:
                if at <= offset < at + len(d):
                    d = d[offset - at : offset - at + length]
                    return [d, "complete" if len(d) == length else "unreadable", None]
            return [b"", "unreadable", None]
        return []

    s = Session(exchange)
    s.open(["locator", "test:"])
    s.about(7)
    return s


def pattern(n):
    return bytes((i * 31 + 7) & 255 for i in range(n))


class Reading(unittest.TestCase):
    def test_reads_with_blocks_and_alignment(self):
        d, base = pattern(300_000), 1 << 63
        for align, block, speed in ((1, 4096, "fast"), (4, 4096, "slow"), (4096, 4096, "slow"), (8, 100_000, "network")):
            with self.subTest(align=align, block=block):
                lengths = []
                s = memory([(base, d)], align, block, speed, reads=lengths)
                for at, n in ((4005, 200), (0, 300_000), (289_905, 100), (5, 9000)):
                    self.assertEqual(s.read(7, base + at, n), (d[at : at + n], "complete"))
                self.assertEqual(s.read(7, base + 299_000, 5000), (d[299_000:], "unreadable"))
                if speed == "slow":
                    self.assertLessEqual(max(lengths), block)

    def test_a_hole_is_no_end(self):
        s = memory([(100, pattern(50)), (200, pattern(50))])
        self.assertEqual(s.read(7, 100, 150), (pattern(50), "unreadable"))
        self.assertEqual(s.read(7, 150, 10), (b"", "unreadable"))
        self.assertEqual(s.read(7, 200, 50), (pattern(50), "complete"))

    def test_the_last_bytes_of_an_address_space(self):
        base = source.TOP - 8191
        for align, want in ((1, 8191), (4096, 4096)):
            s = memory([(base, pattern(8191))], align)
            self.assertEqual(s.read(7, base, 8192), (pattern(8191)[:want], "end"))

    def test_a_hostile_source_has_an_end(self):
        with mock.patch.object(source, "MOST_PAGES", 1000):
            self.assertEqual(memory([], bad="endless").map(7), ([], False))
        with mock.patch.object(source, "MOST_NAMES", 1 << 20):
            found = memory([], bad="many").map(7)
        self.assertEqual((len(found.items), found.whole), ((1 << 20) // 100, False))
        with self.assertRaises(Trouble) as t:
            memory([]).list(7)
        self.assertEqual((t.exception.kind, t.exception.detail), ("refused", 7))
        s = memory([], bad="too much")
        with self.assertRaisesRegex(Trouble, "more or fewer bytes"):
            s.read(7, 0, 10)
        with self.assertRaisesRegex(Trouble, "closed"):
            s.about(7)

    def test_what_a_host_does_not_ask(self):
        for locator, good in (("test://me:secret@there/x", False), ("test://me@there/a:b", True), ("test://there/a:b@c", True)):
            self.assertEqual(source._has_password(locator), not good, locator)
        s = memory([])
        with self.assertRaisesRegex(Trouble, "a password") as t:
            s.open(["locator", "test://me:secret@there/x"])
        self.assertNotIn("secret", str(t.exception))
        for ask in (("write", 7, b"\1", 0, b"\0"), ("read", 7, b"\1", source.TOP, 1, False), ("about", 8), ("cancel",)):
            with self.assertRaises(Trouble) as t:
                s.ask(*ask)
            self.assertEqual(t.exception.kind, "host", ask)

    def test_words_of_a_source_are_not_for_the_terminal(self):
        self.assertEqual(str(Trouble("error", "internal", "a\x1b[2Jb\n")), r"the source says: internal (a\x1b[2Jb\n)")


class Processes(unittest.TestCase):
    """The same sessions with a process, and processes that hang, die or flood."""

    def test_the_shared_sessions(self):
        for v in vectors()["sessions"]:
            steps = [s for s in v["steps"] if not s["ask"].startswith('["write"')]
            process = Process([sys.executable, SCRIPT, "play", v["name"]], Times(cancel=20))
            session, got = None, []
            for step in steps:
                name, _, *args = cbor.decode(bytes.fromhex(step["ask_hex"]))
                process.stop.set() if "cancel" in step else process.stop.clear()
                try:
                    if session is None:
                        session = Session(process)
                    else:
                        session.ask(name, *args)
                    got.append("ok")
                except Trouble as t:
                    got.append({"refused": t.detail} if t.kind == "refused" else t.kind)
            if session:
                session.end()
            with self.subTest(v["name"]):
                self.assertEqual(got, [s["outcome"] for s in steps])
                self.assertEqual(process._p.returncode, 0)

    TIMES = Times(fast=0.3, cancel=0.3, close=1)

    def start(self, mode, times=TIMES):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.left = os.path.join(d.name, "left")
        self.process = Process([sys.executable, SCRIPT, mode, self.left], times)
        s = Session(self.process)
        handle, _ = s.open(["locator", "test:"])
        s.about(handle)
        self.assertEqual(s.read(handle, 0, 10), (pattern(10), "complete"))
        return s, handle

    def test_one_that_goes_wrong_has_an_end(self):
        for mode, want, status in (("die", "ended", 1), ("hang", "time", -9), ("stuck", "time", -9), ("huge", "ended", -9), ("flood", "refused", -9)):
            with self.subTest(mode):
                s, handle = self.start(mode)
                began = time.monotonic()
                with self.assertRaises(Trouble) as t:
                    s.read(handle, 50, 10)
                self.assertIn(want, (t.exception.kind, t.exception.detail))
                self.assertLess(time.monotonic() - began, 5)
                self.assertEqual(self.process._p.returncode, status)
                with self.assertRaisesRegex(Trouble, "closed"):
                    s.read(handle, 0, 10)

    def test_one_that_is_slow_is_cancelled_and_goes_on(self):
        s, handle = self.start("slow", Times(fast=0.3))
        self.assertEqual(s.read(handle, 50, 10), (b"", "cancelled"))
        self.assertEqual(s.read(handle, 0, 10), (pattern(10), "complete"))
        s.end()
        self.assertEqual(self.process._p.returncode, 0)

    def test_the_user_stops_it(self):
        s, handle = self.start("slow", Times())
        threading.Timer(0.2, self.process.stop.set).start()
        self.assertEqual(s.read(handle, 50, 10), (b"", "cancelled"))
        s.end()

    def test_the_target_is_left_as_promised(self):
        """Once: when the host closes, also if the source was refused, and when the host is gone."""
        s, handle = self.start("noise")
        self.assertEqual(s.read(handle, 50, 5000), (pattern(5050)[50:], "complete"))
        s.end()
        s.end()
        with open(self.left) as f:
            self.assertEqual(f.read(), "left\n")
        self.start("good")
        self.process._p.stdin.close()
        self.assertEqual(self.process._p.wait(10), 0)
        self.process._p.stdout.close()
        with open(self.left) as f:
            self.assertEqual(f.read(), "left\n")

    def test_what_a_source_does_not_know(self):
        """Another version, a request that is none, and one that is not in the schema: each has an answer, and the session goes on."""
        p = Process([sys.executable, SCRIPT, "good"])
        for ask, code in ((["hello", 1, 2], "unsupported"), (["write", 2, 1, b"\1", 0, b"x"], "unsupported"), (["read", 3, 1], "invalid"), (["map", 4, 1, None, 0, 1], "unsupported")):
            self.assertEqual(source.decode(SAYS, p(source.encode(ask)))[:3], ["error", ask[1], code])
        self.assertEqual(source.decode(SAYS, p(source.encode(["hello", 5, 1])))[0], "hello")
        p(source.encode(["close", 6, None]))
        self.assertEqual(p._p.returncode, 0)

    def test_there_is_no_such_program(self):
        with self.assertRaises(OSError):
            Process(["/there/is/no/such/program"])


if __name__ == "__main__":
    unittest.main()
