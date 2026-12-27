"""Hunting in memory, and opening what was found there: built dumps, a dump of a program of our own, and a source that goes wrong in every way that spec/source.md knows.

The hunts need the command with hunting and the source for dumps in it, which tools/test.sh builds; without it they are skipped."""

import hashlib
import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import unittest

from tests.test_hunt_buried import BURY
from tests.test_hunt_inside import zipped
from tests.test_hunt_report import Base
from thirdparty.pparse import memory as memories
from thirdparty.pparse.source_process import Process

HERE = os.path.dirname(os.path.abspath(__file__))
FIXTURES = os.path.join(HERE, "..", "..", "fixtures")
sys.path.insert(0, os.path.join(FIXTURES, "generators"))
import dumps  # noqa: E402

LOW, HIGH = 0x7F12_0000_0000, 0xFFFF_8880_0000_0000
PAGE = 4096
#: Of what dumps.py builds. A core is an ELF file, so none is committed.
DUMPS = {
    "gaps.core": "ba4a3cb5b322a557",
    "many.core": "402aa410c1c0a031",
    "narrow.core": "b0b5b7fc4f4fcfd9",
    "big.core": "6f3550bf27351778",
    "big64.core": "5516fecb51aa541b",
    "top.core": "f79955066b981751",
    "cut.core": "30ecfebc64ce3af6",
    "plain.bin": "3c6ea9309eb2cc31",
}


DUMP = os.path.join(HERE, "..", "..", "rust", "target", "release", "pparse-source-dump" + (".exe" if os.name == "nt" else ""))
PROCESS = os.path.join(os.path.dirname(DUMP), "pparse-source-process")
MISSING = "no command with hunting and the source for dumps: (cd rust && CARGO_TARGET_DIR=target/hunt cargo build --offline --release -p pparse-host --features catalog,source-dump)"


def ready():
    if BURY.IN_PYTHON:  # it runs the program
        return os.path.exists(DUMP)
    return os.path.exists(BURY.PPARSE) and b"source dump" in subprocess.run([BURY.PPARSE, "--version"], capture_output=True).stdout


def noise(size):
    return dumps.filled(b"", size)


def path(locator, address, length):
    return "%s#dat+slice:/?offset=%d&length=%d" % (locator, address, length)


READY = ready()


class Hunts(Base):
    """What both classes below need. Their sources are programs in ``folder``."""

    def setUp(self):
        super().setUp()
        self.folder = os.path.join(self.top, "..", "sources")
        os.mkdir(self.folder)
        if BURY.IN_PYTHON:
            shutil.copy(DUMP, self.folder)
        self.archive = zipped([("x.json", b'{"a": 1}')])

    def write_source(self):
        program = os.path.join(self.folder, "pparse-source-test")
        with open(program, "w") as f:
            f.write("#!/bin/sh\nexec '%s' '%s'\n" % (sys.executable, os.path.join(HERE, "memory_source.py")))
        os.chmod(program, stat.S_IRWXU)

    def run_it(self, *args):
        return super().run_it(*args, "--plugins", self.folder)

    def source(self, regions, **more):
        """The locator of a memory with these regions: (address, bytes, state, label)."""
        out = [[a, self.file("r%d" % n, data), state, label] for n, (a, data, state, label) in enumerate(regions)]
        return "test:" + self.file("memory.json", json.dumps({"regions": out, **more}).encode())

    def found(self, records):
        return [(r["address"], r["length"], r["format"]) for r in records if r["record"] == "finding" and "address" in r]

    def kinds(self, records, kind, *keys):
        return [tuple(r.get(k) for k in keys) for r in records if r["record"] == kind]

    def both(self, *args, code=0):
        """What `get` prints, which is the same from both hosts."""
        rust = self.run_it("get", *args)
        where = [a for p in [*BURY.PLUGINS[False], self.folder] for a in ("--plugins", p)]
        python = subprocess.run([sys.executable, "-m", "thirdparty.pparse", "get", *args, *where], capture_output=True, cwd=os.path.join(HERE, ".."))
        self.assertEqual((python.returncode, python.stdout, python.stderr), (rust.returncode, rust.stdout, rust.stderr))
        self.assertEqual(rust.returncode, code, rust.stderr)
        return rust.stderr if code else rust.stdout


@unittest.skipUnless(READY, MISSING)
@unittest.skipIf(os.name == "nt", "the test source is a script")
class Memory(Hunts):
    """A source that is told what goes wrong."""

    def setUp(self):
        super().setUp()
        self.write_source()

    def test_touching_regions_are_one_and_gaps_are_none(self):
        a = self.archive
        one = dumps.filled(a, 2 * PAGE, PAGE - 60)
        # In the last region the archive begins, and goes on behind a gap, which nobody may close.
        half = noise(PAGE - 50) + a[:50]
        memory = self.source([(LOW, one[:PAGE], "readable", "[heap]"), (LOW + PAGE, one[PAGE:], "readable", None), (LOW + 3 * PAGE, half, "readable", None), (LOW + 5 * PAGE, a[50:] + noise(PAGE), "readable", None), (HIGH, one, "readable", None)])
        r = self.records(memory)
        found = self.found(r)
        self.assertEqual([f for f in found if f[1] == len(a)], [(hex(LOW + PAGE - 60), len(a), "zip"), (hex(HIGH + PAGE - 60), len(a), "zip")])
        self.assertEqual(self.kinds(r, "region", "address", "size", "name")[:2], [(hex(LOW), 2 * PAGE, "[heap]"), (hex(LOW + 3 * PAGE), PAGE, None)])
        self.assertEqual(r[2]["parts"], [{"address": hex(LOW), "size": PAGE, "name": "[heap]"}, {"address": hex(LOW + PAGE), "size": PAGE}])
        for x in r:
            if x["record"] == "finding" and x["length"] == len(a) and "address" in x:
                self.assertEqual(x["path"], path(memory, int(x["address"], 16), len(a)) + "#ns+zip:/")
                self.assertEqual(self.both(x["path"].rpartition("#")[0], "--bytes"), a)
        text = self.hunt(memory)
        self.assertIn("  0x7f1200000000-0x7f1200002000 [heap]\n    @0x7f1200000fc4 ", text)
        self.assertIn("# 4 regions of memory in 1 source, 0 not read\n", text)
        self.assertIn("\n%#x\t%d\tzip\tsure\t" % (LOW + PAGE - 60, len(a)), self.hunt(memory, "--as", "list"))
        self.assertIn("    %#x, %d " % (LOW + PAGE - 60, len(a)), self.hunt(memory, "--map"))

    def test_the_same_with_several_jobs(self):
        regions = [(LOW + 2 * n * PAGE, dumps.filled(self.archive, PAGE, 100 * n), "readable", str(n)) for n in range(20)]
        memory = self.source(regions)
        texts = {self.hunt(memory, "--as", "json", "--jobs", j) for j in "148"}
        self.assertEqual(len(texts), 1)
        self.assertEqual(texts.pop().count('"format":"zip"'), 20)

    def test_a_page_that_the_map_promised(self):
        data = dumps.filled(self.archive, 4 * PAGE, 100)
        data = data[: 3 * PAGE] + dumps.filled(self.archive, PAGE, 7)
        memory = self.source([(LOW, data, "readable", "[heap]")], bad=[[LOW + PAGE, LOW + 2 * PAGE]], align=PAGE)
        r = self.records(memory)
        self.assertEqual(self.found(r), [(hex(LOW + 100), len(self.archive), "zip"), (hex(LOW + 3 * PAGE + 7), len(self.archive), "zip")])
        self.assertEqual(self.kinds(r, "region", "id", "address", "size"), [("2", hex(LOW), PAGE), ("2:2", hex(LOW + 2 * PAGE), 2 * PAGE)])
        self.assertEqual(self.kinds(r, "skipped", "address", "size", "why"), [(hex(LOW + PAGE), PAGE, "unreadable")])
        self.assertEqual((r[-1]["regions"], r[-1]["not_read"]), (2, 1))
        self.assertIn(b"there is no readable memory at %#x" % (LOW + 4 * PAGE), self.both(path(memory, LOW + 100, 4 * PAGE), code=2))
        # The map says that it is there, and only a read finds out.
        self.assertIn(b"of 8292 bytes are there", self.both(path(memory, LOW, 8292), "--bytes", code=2))

    def test_unsafe_memory_is_read_if_it_is_named(self):
        log = os.path.join(self.top, "log")
        one = dumps.filled(self.archive, PAGE, 100)
        memory = self.source([(LOW, one, "readable", None), (LOW + PAGE, one, "unsafe", "a device"), (LOW + 2 * PAGE, one, "unreadable", None)], log=log)

        def reads():
            with open(log) as f:
                out = [(int(a, 16), int(n), yes) for a, n, yes in (line.split() for line in f)]
            os.remove(log)
            return out

        r = self.records(memory)
        self.assertEqual(len(self.found(r)), 1)
        self.assertEqual(self.kinds(r, "skipped", "address", "size", "why", "name"), [(hex(LOW + PAGE), PAGE, "unsafe", "a device"), (hex(LOW + 2 * PAGE), PAGE, "unreadable", None)])
        self.assertTrue(all(a + n <= LOW + PAGE and yes == "False" for a, n, yes in reads()))
        self.assertIn("%#x-%#x a device  not read: unsafe (--unsafe)\n" % (LOW + PAGE, LOW + 2 * PAGE), self.hunt(memory))
        reads()
        r = self.records(memory, "--unsafe", "%#x+0x800" % (LOW + PAGE))
        self.assertEqual(self.found(r)[1:], [(hex(LOW + PAGE + 100), len(self.archive), "zip")])
        self.assertEqual({a + n <= LOW + PAGE + 0x800 for a, n, yes in reads()}, {True})
        self.assertEqual(self.kinds(r, "skipped", "address", "size", "why")[0], (hex(LOW + PAGE + 0x800), 0x800, "unsafe"))

    def test_only_these_addresses(self):
        one = dumps.filled(self.archive, PAGE, 100)
        memory = self.source([(LOW + 2 * n * PAGE, one, "readable", None) for n in range(3)])
        r = self.records(memory, "--range", "%#x-%#x" % (LOW + 2 * PAGE, LOW + 2 * PAGE + 2048), "--range", "%d+%d" % (LOW + 4 * PAGE, PAGE))
        self.assertEqual([f[0] for f in self.found(r)], [hex(LOW + 2 * PAGE + 100), hex(LOW + 4 * PAGE + 100)])
        self.assertEqual(self.kinds(r, "skipped", "address", "size", "why"), [(hex(LOW), PAGE, "range"), (hex(LOW + 2 * PAGE + 2048), 2048, "range")])
        for wrong in ("5", "5-5", "9-3", "0x-5", "a+b", "+1+2"):
            self.assertIn(b"--range takes FROM-TO", self.run_it("hunt", memory, "--range", wrong).stderr)
        self.assertIn(b"are for memory", self.run_it("hunt", self.file("f", b""), "--range", "0-9").stderr)

    def test_time_is_up_in_slow_memory(self):
        one = dumps.filled(self.archive, 64 * PAGE, 100)
        memory = self.source([(LOW, one, "readable", None), (HIGH, one, "readable", "later")], speed="slow", wait=0.25, block=PAGE)
        begun = time.monotonic()
        r = self.records(memory, "--time", "2", "--jobs", "1")
        self.assertLess(time.monotonic() - begun, 20)
        self.assertEqual(self.found(r), [(hex(LOW + 100), len(self.archive), "zip")])
        ((address, size, why, name), later) = self.kinds(r, "skipped", "address", "size", "why", "name")
        ((_, there),) = self.kinds(r, "region", "address", "size")
        self.assertEqual((int(address, 16), there + size, why, name), (LOW + there, 64 * PAGE, "time", None))
        self.assertEqual(later, (hex(HIGH), 64 * PAGE, "time", "later"))
        self.assertTrue(0 < there < 64 * PAGE)
        text = self.hunt(memory, "--time", "1")
        self.assertIn("later  not reached: the time was up\n", text)

    def test_moving_memory_is_read_once(self):
        # Whoever reads a byte again gets another one.
        memory = self.source([(LOW, dumps.filled(self.archive, 4 * PAGE, 100), "readable", None)], stability="moving", once=True)
        before = int(time.time())
        r = self.records(memory)
        self.assertEqual(self.found(r), [(hex(LOW + 100), len(self.archive), "zip")])
        self.assertEqual(r[1]["stability"], "moving")
        self.assertTrue(before <= r[2]["read"] <= time.time())

    def test_memory_that_changes(self):
        one = dumps.filled(self.archive, PAGE, 100)
        regions = [(LOW, one, "readable", None), (HIGH, one, "readable", None)]
        for after, changes, states in ((1, 1, [(None,), (1,)]), (0, 2, [(1,), (1,)])):
            r = self.records(self.source(regions, stability="watched", change_after=after, changes=changes), "--jobs", "1")
            self.assertEqual((len(self.found(r)), self.kinds(r, "region", "state")), (2, states))
        r = self.records(self.source(regions, stability="watched", change_after=0, changes=1000), "--jobs", "1", code=1)
        self.assertEqual((self.found(r), r[-1]["unreadable"], r[-1]["regions"]), ([], 2, 0))
        self.assertIn("it changed 4 times while it was read", r[2]["error"])

    def test_files_that_belong_together_in_memory(self):
        index = json.dumps({"weight_map": {"a": "model-1.bin", "b": "model-2.bin"}}).encode()
        memory = self.source([(LOW, index, "readable", "r-- /m/x.index.json"), (HIGH, noise(PAGE), "readable", "/m/model-1.bin")])
        # No format of pparse alone names files; that nothing goes wrong is all that is said here (pparse-models has the rest).
        self.assertEqual(self.kinds(self.records(memory), "region", "name"), [("r-- /m/x.index.json",), ("/m/model-1.bin",)])

    def test_what_is_not_memory(self):
        self.assertIn(b"not s3:", self.run_it("hunt", "s3:/bucket/key").stderr)
        self.assertIn(b"not s3:", self.both("s3:/bucket/key", code=2))
        self.assertIn(b"not-found", self.run_it("hunt", "test:/no/such/thing").stderr)
        self.assertIn(b"for one file", self.run_it("hunt", "dump:/x", "--raw").stderr)
        # A file with such a name has a path.
        self.file("s3:x", self.archive)
        r = subprocess.run([BURY.PPARSE, "hunt", "./s3:x", *(a for p in BURY.PLUGINS[False] for a in ("--plugins", p))], capture_output=True, cwd=self.top)
        self.assertIn(b"zip, sure", r.stdout)

    def test_a_program_is_only_started_for_its_scheme(self):
        with open(os.path.join(self.folder, "pparse-source-never"), "w") as f:
            f.write("#!/bin/sh\ntouch '%s/started'\n" % self.top)
        os.chmod(f.name, stat.S_IRWXU)
        self.hunt(self.source([(LOW, noise(PAGE), "readable", None)]))
        self.both("plain.zip", code=2)
        self.assertFalse(os.path.exists(os.path.join(self.top, "started")))


@unittest.skipUnless(READY, MISSING)
class Dumps(Hunts):
    """The source for dumps: in Rust the one inside of the binary, and in Python the program."""

    def setUp(self):
        super().setUp()
        self.assertTrue(os.path.exists(DUMP), "not built: tools/build.sh")
        shutil.copy(DUMP, self.folder)

    def run_it(self, *args):
        return Base.run_it(self, *args)

    def dump(self, name):
        if not hasattr(self, "written"):
            self.written = dumps.write(self.top)
        return "dump:" + self.written[name]

    def test_built_dumps_are_always_the_same(self):
        self.assertEqual({n: hashlib.sha256(d).hexdigest()[:16] for n, (d, _) in dumps.built().items()}, DUMPS)

    def test_the_map_and_the_bytes(self):
        stored = dumps.fixture("stored.zip")
        want = [(hex(LOW + PAGE - 60), len(stored), "zip")]
        for name in ("gaps.core", "many.core", "big64.core", "cut.core", "plain.bin"):
            with self.subTest(name):
                memory = self.dump(name)
                self.assertEqual(self.found(self.records(memory)), want)
                self.assertEqual(self.both(path(memory, LOW + PAGE - 60, len(stored)), "--bytes"), stored)
        for name in ("narrow.core", "big.core"):
            self.assertEqual([f[2] for f in self.found(self.records(self.dump(name)))], ["zip"], name)
        r = self.records(self.dump("gaps.core"))
        self.assertEqual([n for (n,) in self.kinds(r, "region", "address")], [hex(a) for a in (0x40_0000, LOW, LOW + 3 * PAGE, HIGH)])
        self.assertEqual(self.kinds(r, "skipped", "address", "why"), [(hex(LOW + 4 * PAGE), "unreadable")])
        self.assertIn(b"there is no readable memory at %#x" % (LOW + 2 * PAGE), self.both(path(self.dump("gaps.core"), LOW + PAGE, 2 * PAGE), code=2))

    def test_what_is_no_dump(self):
        for data in (b"", b"\x7fELF", b"\x7fELF" + bytes(200), dumps.built()["gaps.core"][0][:100]):
            r = self.run_it("hunt", "dump:" + self.file("x", data))
            self.assertEqual((r.returncode, r.stdout), (2, b""), data[:9])
            self.assertIn(b"the source says", r.stderr)

    @unittest.skipUnless(sys.platform == "linux", "only on Linux")
    def test_a_program_of_our_own(self):
        """The bytes of a program that waits, at the addresses that it says."""
        model = self.file("a.zip", self.archive)
        with subprocess.Popen([sys.executable, os.path.join(HERE, "memory_target.py"), "read:" + model, "mapped:" + model], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as p:
            try:
                said = []
                while (line := p.stdout.readline().decode().split()) and line != ["ready"]:
                    said.append((line[0], int(line[1], 16), int(line[2])))
                core = os.path.join(self.top, "own.core")
                try:
                    dumps.of_process(p.pid, core)
                except PermissionError:
                    self.skipTest("this system doesn't let a program read its child")
            finally:
                p.stdin.close()
        found = self.found(self.records("dump:" + core))
        for way, address, length in said:
            self.assertIn((hex(address), length, "zip"), found, way)
            self.assertEqual(self.both(path("dump:" + core, address, length), "--bytes"), self.archive)


#: The target allows a program that isn't its parent to halt it (PR_SET_PTRACER, PR_SET_PTRACER_ANY), and has a second thread that counts.
TARGET = """import ctypes, runpy, sys, threading, time
ctypes.CDLL(None).prctl(0x59616d61, ctypes.c_ulong(-1), 0, 0, 0)
def count():
    while True:
        time.sleep(0.001)
threading.Thread(target=count, daemon=True).start()
sys.argv.pop(0)
runpy.run_path(sys.argv[0], run_name="__main__")"""


@unittest.skipUnless(READY and os.path.exists(PROCESS), "only on Linux, and " + MISSING)
class Halted(Hunts):
    """The source for programs that run. Only this target is ever halted."""

    def setUp(self):
        super().setUp()
        shutil.copy(PROCESS, self.folder)
        shutil.copy(DUMP, self.folder)
        model = self.file("a.zip", self.archive)
        self.target = subprocess.Popen([sys.executable, "-c", TARGET, os.path.join(HERE, "memory_target.py"), "read:" + model, "mapped:" + model], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.addCleanup(self.target.stdout.close)
        self.addCleanup(self.target.wait)
        self.addCleanup(self.target.kill)
        self.said = []
        while (line := self.target.stdout.readline().decode().split()) and line != ["ready"]:
            self.said.append((line[0], int(line[1], 16), int(line[2])))
        self.name = "process:%d" % self.target.pid

    def states(self):
        """The letter of each thread: t is halted by a debugger."""
        out = []
        for tid in os.listdir("/proc/%d/task" % self.target.pid):
            with open("/proc/%d/task/%s/stat" % (self.target.pid, tid)) as f:
                out.append(f.read().rpartition(")")[2].split()[0])
        return out

    def goes_on(self):
        until = time.monotonic() + 5
        while "t" in self.states() and time.monotonic() < until:
            time.sleep(0.01)
        self.assertNotIn("t", self.states())

    def ends_well(self):
        self.goes_on()
        self.target.stdin.close()
        self.assertEqual(self.target.wait(10), 0)

    def test_as_in_its_dump(self):
        core = os.path.join(self.top, "own.core")
        try:
            dumps.of_process(self.target.pid, core)
        except PermissionError:
            self.skipTest("this system doesn't let a program read its child")
        found = self.found(self.records(self.name))
        self.assertEqual(found, self.found(self.records("dump:" + core)))
        for way, address, length in self.said:
            self.assertIn((hex(address), length, "zip"), found, way)
            self.assertEqual(self.both(path(self.name, address, length), "--bytes"), self.archive)
        self.ends_well()

    def test_it_survives_the_end_of_the_source(self):
        for how in ("close", "end", "kill"):
            with self.subTest(how):
                source = Process([os.path.join(self.folder, "pparse-source-process")])
                memory = memories.Memory(source, self.name)
                self.assertEqual(self.states(), ["t", "t"])
                self.assertIn(b"has that program already", self.run_it("hunt", self.name).stderr)
                if how == "close":
                    memory.close()
                elif how == "end":
                    source._p.stdin.close()
                else:
                    source._p.kill()
                source._p.wait(10)
                self.goes_on()
        self.ends_well()

    def test_what_is_no_program(self):
        for name, why in (("process:", "a locator is"), ("process:+1", "a locator is"), ("process:0", "a locator is"), ("process:99999999", "no such process"), ("process:%d" % os.getpid(), "started this one")):
            self.assertIn(why.encode(), self.run_it("hunt", name).stderr, name)


if __name__ == "__main__":
    unittest.main()
