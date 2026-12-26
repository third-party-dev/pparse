"""A parse that stops because its file is not all there yet, and goes on from its dump in another process (spec/store-dump.md, "A parse
that has stopped"): the result is that of a parse of the whole file, and both hosts write the same bytes on the way."""

import io
import json
import os
import shutil
import subprocess
import tarfile
import tempfile
import unittest
import zipfile
import zlib
from concurrent.futures import ThreadPoolExecutor
from contextlib import redirect_stderr

from tests import TARGET
from tests.test_two_host import rust_binary
from thirdparty.pparse import cbor, stopped
from thirdparty.pparse.cli import main
from thirdparty.pparse.store import Store

LIBRARIES = {p: os.path.join(TARGET, "release", "libpparse_plugin_%s.so" % p) for p in ("json", "zip", "gzip", "deflate", "tar")}


def python(*args):
    """(exit code, stdout, stderr) of the Python host."""
    out, err = io.TextIOWrapper(io.BytesIO(), "utf-8"), io.StringIO()
    with redirect_stderr(err):
        code = main(list(args), out)
    out.flush()
    return code, out.buffer.getvalue(), err.getvalue()


def zipped():
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("a.json", json.dumps({"n": list(range(300)), "s": "x" * 500}))
        z.writestr("b/c.json", json.dumps([{"k": i} for i in range(40)]))
    return out.getvalue()


def gzipped():
    c = zlib.compressobj(9, zlib.DEFLATED, 31)
    return c.compress(json.dumps(list(range(400))).encode()) + c.flush()


def tarred():
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w", format=tarfile.USTAR_FORMAT) as t:
        for name, data in (("a.json", b'{"a": [1, 2]}'), ("raw", bytes(range(256)) * 5)):
            info = tarfile.TarInfo(name)
            info.size = len(data)
            t.addfile(info, io.BytesIO(data))
    # Up to the first block of the end marker: a parse does not need the padding after it.
    return out.getvalue()[: 4 * 512 + 1536]


FILES = {
    "json": json.dumps({"name": "tiny", "layers": [1, 2, [3, {"x": None}]], "done": True}).encode(),
    "zip": zipped(),
    "gzip": gzipped(),
    "tar": tarred(),
}


class Stopped(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.tmp.cleanup)
        cls.plugins = os.path.join(cls.tmp.name, "plugins")
        os.mkdir(cls.plugins)
        for name, lib in LIBRARIES.items():
            if not os.path.exists(lib):
                raise unittest.SkipTest("no release build of the plugin " + name)
            shutil.copy(lib, os.path.join(cls.plugins, name + ".so"))
        exe = rust_binary()
        if exe is None:
            raise unittest.SkipTest("no Rust host")

        def rust(*args):
            r = subprocess.run([exe, *args], capture_output=True)
            return r.returncode, r.stdout, r.stderr.decode()

        cls.hosts = {"python": python, "rust": rust}

    def write(self, name, data):
        path = os.path.join(self.tmp.name, name)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def parse(self, host, path, *more):
        return self.hosts[host]("parse", path, "--plugins", self.plugins, "--dump", "bin", *more)

    def both(self, path, *more):
        """What both hosts say, which must be the same."""
        a, b = self.parse("python", path, *more), self.parse("rust", path, *more)
        self.assertEqual(a, b, more)
        return a

    def stop(self, name, cut, *more):
        """The path of a file of which ``cut`` bytes are there, and of the dump of its parse."""
        data = FILES[name]
        path = self.write("%s-%d.%s" % (name, cut, name), data[:cut])
        code, dump, err = self.both(path, "--parser", name, "--size", str(len(data)), "--parse-id", "none", *more)
        self.assertEqual((code, err), (3, "pparse: the parse is waiting for more of the source\n"))
        return path, self.write("%s-%d.dump" % (name, cut), dump)

    def test_a_parse_that_went_on_is_that_of_the_whole_file(self):
        modes = {"": [], "one substep": ["--budget", "1"], "depth first": ["--order", "depth"], "two levels": ["--depth", "2"]}
        for name, data in FILES.items():
            n = len(data)
            for mode, options in modes.items():
                whole = self.both(self.write("whole." + name, data), "--parser", name, "--parse-id", "none", *options)
                for cut in sorted({0, 1, n // 3, n // 2, n - 1}):
                    with self.subTest(file=name, mode=mode, cut=cut):
                        path, dump = self.stop(name, cut, *options)
                        if name in ("json", "tar"):
                            more = self.write(os.path.basename(path), data[: (cut + n) // 2])
                            code, again, _ = self.both(more, "--resume", dump)
                            if code == 3:
                                dump = self.write("again.dump", again)
                        self.write(os.path.basename(path), data)
                        code, out, err = self.both(path, "--resume", dump)
                        self.assertEqual((code, err), (whole[0], ""))
                        self.assertEqual(rows(out), rows(whole[1]))

    def test_nothing_new_changes_nothing(self):
        path, dump = self.stop("json", 20)
        with open(dump, "rb") as f:
            self.assertEqual(self.both(path, "--resume", dump)[:2], (3, f.read()))

    def test_the_tree_so_far_is_printed_and_xml_is_refused(self):
        path, dump = self.stop("zip", len(FILES["zip"]) - 1)
        for host in self.hosts.values():
            code, out, _ = host("parse", path, "--plugins", self.plugins, "--resume", dump)
            self.assertEqual(code, 3)
            self.assertIn(b"node @1:0+", out)
            code, _, err = host("parse", path, "--plugins", self.plugins, "--resume", dump, "--dump", "xml")
            self.assertEqual((code, "no XML form" in err), (2, True), err)
            code, _, err = host("xml", dump)
            self.assertEqual(code, 2, err)

    def test_a_format_is_not_guessed_from_too_little(self):
        path = self.write("little", FILES["json"][:3])
        code, _, err = self.both(path, "--size", str(len(FILES["json"])))
        self.assertEqual(code, 2)
        self.assertIn("too little of", err)

    def test_what_does_not_fit_is_refused(self):
        data = FILES["json"]
        path, dump = self.stop("json", 20)
        name = os.path.basename(path)

        def refused(why, *more, dump=dump):
            code, out, err = self.both(path, *more, "--resume", dump)
            self.assertEqual((code, out), (2, b""))
            self.assertIn(why, err)

        self.write(name, b"[" + data[1:])
        refused("has changed")
        self.write(name, data[:19])
        refused("fewer than the 20")
        self.write(name, data + b" ")
        refused("the dump says that it will have %d" % len(data))
        self.write(name, data)
        for option in ("--size", "--budget", "--depth"):
            refused("--resume takes what %s says from the dump" % option, option, "3")
        refused("--resume takes what --parser says", "--parser", "json")
        refused("has not stopped", dump=self.done(path))
        self.write(name, data[:20])
        code, _, err = self.both(path, "--parser", "json", "--size", "19")
        self.assertEqual((code, "more than --size 19" in err), (2, True), err)

    def done(self, path):
        code, out, _ = self.parse("python", path, "--parser", "json", "--parse-id", "none")
        self.assertEqual(code, 0)
        return self.write("done.dump", out)

    def test_another_version_of_a_plugin_is_refused(self):
        path, dump = self.stop("json", 20)
        with open(dump, "rb") as f:
            store = Store.import_dump(f.read())
        row = cbor.decode(store.stopped)
        for plugins, why in (([["json", "0.0.1"]], "json 0.0.1, and here it is"), ([["nothere", "1"]], "nothere, which is not here")):
            row[3] = plugins
            store.stopped = cbor.encode(row)
            code, _, err = self.both(path, "--resume", self.write("other.dump", store.dump()))
            self.assertEqual((code, why in err), (2, True), err)

    def test_a_large_file_is_compared_in_stretches(self):
        for n in (0, 1, 1 << 20, (1 << 20) + 1, 10**12):
            parts = stopped.stretches(n)
            self.assertEqual((parts[0][0], sum(parts[-1])), (0, n))
            self.assertEqual(len(parts), 1 if n <= 1 << 20 else 16)

    def test_a_damaged_dump_is_an_error_in_both_hosts(self):
        """No byte of the record may crash a host or make it go on without end. Both refuse the same dumps."""
        path, dump = self.stop("zip", len(FILES["zip"]) // 2)
        self.write(os.path.basename(path), FILES["zip"])
        with open(dump, "rb") as f:
            good = f.read()
        start = good.rindex(b"\x67stopped")
        places = range(start, len(good), max(1, (len(good) - start) // 60))
        damaged = [good[:i] for i in list(places)[::6]]
        for i in places:
            for flip in (0x01, 0x20):
                damaged.append(good[:i] + bytes([good[i] ^ flip]) + good[i + 1 :])
        names = [self.write("damaged-%d.dump" % i, d) for i, d in enumerate(damaged)]
        rust = lambda n: self.hosts["rust"]("parse", path, "--plugins", self.plugins, "--dump", "bin", "--resume", n)
        with ThreadPoolExecutor(8) as pool:
            theirs = list(pool.map(rust, names))
        for i, (name, b) in enumerate(zip(names, theirs)):
            with self.subTest(damaged=i):
                a = self.parse("python", path, "--resume", name)
                self.assertIn(a[0], (0, 1, 2, 3))
                self.assertEqual(a[:2], b[:2], (a[2], b[2]))


def rows(dump):
    """The records of a dump without the name of the file, which is another one."""
    out, at = [], 0
    while at < len(dump):
        reader = cbor.Reader(dump[at:])
        r = reader.value()
        at += reader.pos
        if r[0] == "source":
            r = [r[0], [r[1][0], r[1][1], *r[1][3:]]]
        out.append(cbor.encode(r))
    return out


if __name__ == "__main__":
    unittest.main()
