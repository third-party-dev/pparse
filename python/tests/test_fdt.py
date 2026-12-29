"""Device trees beside dtc, and FIT images beside mkimage and dumpimage: names, values, data in the tree and behind it, hashes, and trees that are damaged, cut or hostile. Both hosts have to say the same."""

import base64
import glob
import gzip
import os
import random
import re
import shutil
import struct
import subprocess
import unittest

from tests import FIXTURES
from tests.test_disks import Disks, generator
from tests.test_hunt_buried import BURY, MISSING

MADE = generator("fdt")
BOARD, IMAGE = (os.path.join(FIXTURES, "fdt", n) for n in ("board.dtb", "image.itb"))
DTC, MKIMAGE, DUMPIMAGE = map(shutil.which, ("dtc", "mkimage", "dumpimage"))


def source(b):
    """A tree as `dtc` would print it, by the bytes: {path: value}."""
    out, at, path = {}, 0, []
    for line in b.decode("latin1").split("\n"):
        line = line.strip()
        if m := re.fullmatch(r"(\S+) \{", line):
            path.append(m[1])
            if len(path) > 1:
                out["/".join(path[1:])] = None
        elif line == "};":
            path.pop()
        elif m := re.fullmatch(r"([^ ;]+)(?: = (.*))?;", line):
            if path:
                out["/".join([*path[1:], m[1]])] = m[2] or ""
    return out


def said(value):
    """The value of a property, as `dtc` writes it."""
    if "text" in value:
        t = value["text"] if isinstance(value["text"], list) else [value["text"]]
        escape = lambda s: "".join({"\n": "\\n", "\t": "\\t", "\r": "\\r", '"': '\\"', "\\": "\\\\"}.get(c, c) for c in s)
        return ", ".join('"%s"' % escape(s) for s in t)
    if "cells" in value:
        return "<%s>" % " ".join("0x%02x" % n for n in value["cells"])
    if "bytes" in value:
        b = value["bytes"]
        return "[%s]" % " ".join("%02x" % x for x in base64.urlsafe_b64decode(b + "=" * (-len(b) % 4)))
    return ""


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Fdt(Disks):
    def all(self, path):
        """(root, {name: (value, offset, length)} of nodes and properties, [(value, offset, length, errors)] of the images)."""
        root, rows = self.nodes(path)
        return root, {v["name"]: (k, v, at) for k, at, v, _ in rows if k != "entry"}, [(v, at, e) for k, at, v, e in rows if k == "entry"]

    def test_the_fixtures(self):
        for path, want in ((BOARD, MADE.board()), (IMAGE, MADE.fit(MADE.images(), "behind"))):
            with open(path, "rb") as f:
                self.assertEqual(f.read(), want)
            self.steps_that_save("fdt", path)
        root, have, images = self.all(BOARD)
        self.assertEqual((root, images), ({"version": 17, "size": os.path.getsize(BOARD), "boot_cpu": 0, "reserved": [[0x80000000, 0x1000]], "variant": "dtb"}, []))
        self.assertEqual(have["soc/serial@9000000/compatible"][1], {"name": "soc/serial@9000000/compatible", "text": ["ns16550a", "ns16550"]})
        self.assertEqual(have["soc/serial@9000000"][0], "node")
        self.assertEqual(self.same("get", BOARD + "#ns+fdt:/memory@80000000/reg", "--bytes").stdout, MADE.cells(0x80000000, 0x10000000))

    def test_images(self):
        made = MADE.images()
        for where in ("here", "behind", "place"):
            path = self.file(MADE.fit(made, where, ("crc32", "sha256", "sha1")), "a.itb")
            root, _, images = self.all(path)
            self.assertEqual(root["variant"], "fit")
            self.assertEqual([(v["name"], v["type"], v["compression"], v["size"], v["unchecked"], v["signatures"], e) for v, _, e in images],
                             [("images/" + n, m["type"], m["compression"], len(d), ["sha1"], ["sha256,rsa2048"], []) for n, d, m in made])  # fmt: skip
            self.assertEqual([images[0][0][k] for k in ("description", "arch", "os", "load", "entry")], ["A text", "arm64", "linux", 0x80080000, 0x80080000])
            for name, data, _ in made:
                self.assertEqual(self.same("get", "%s#ns+fit:/images/%s" % (path, name), "--bytes").stdout, data)
            self.assertEqual(self.same("get", path + "#ns+fit:/images/fdt-1#ns+fdt:/model", "--bytes").stdout, b"A board that nobody built\0")
            self.assertRegex(self.reports(path), r"images/kernel-1 +gzip, sure\n(.*\n)*? +images/settings +json, sure\n +images/fdt-1 +fdt, sure")

    def test_a_wrong_hash(self):
        for where in ("here", "behind"):
            for algorithm in ("crc32", "sha256"):
                b = bytearray(MADE.fit(MADE.images(), where, (algorithm,)))
                b[b.index(b'"model"') + 2] ^= 1
                images = self.all(self.file(b))[2]
                self.assertEqual([e for *_, e in images], [[], ["its checksum is wrong"], []])

    @unittest.skipUnless(DTC, "no dtc")
    def test_as_dtc_reads_it(self):
        paths = [BOARD, IMAGE, *glob.glob("/usr/share/qemu/*.dtb")]
        # Every kind of value, and old order of the parts.
        r = random.Random(1)
        values = {"a%d" % i: v for i, v in enumerate([b"", b"\0", b"\0\0\0\0", b"a\0\0\0", b"ab\0\0", b"abc\0\0d\0", b"tab\there\n\0", b'say "x\\"\0', b"no end", b"\xff\0", r.randbytes(7), r.randbytes(64), b"\0abc"])}
        root = ("", values, [("n%d" % i, dict(list(values.items())[i:]), [("deep", {"a1": b"x\0"}, [])]) for i in range(5)])
        paths += [self.file(MADE.tree(root, order=o, version=v), "%d%s.dtb" % (v, o[0])) for v, o in ((17, ("tree", "words")), (17, ("words", "tree")), (16, ("tree", "words")))]
        for path in paths:
            with self.subTest(path=path):
                got = subprocess.run([DTC, "-q", "-I", "dtb", "-O", "dts", path], capture_output=True)
                self.assertEqual(got.returncode, 0, got.stderr)
                want = source(got.stdout)
                self.assertGreater(len(want), 15)
                root, have, _ = self.all(path)
                # The values of images go through several lines of dtc in the same way, but long ones aren't shown.
                mine = {n: None if k == "node" else said(v) for n, (k, v, at) in have.items()}
                # An image of a FIT is an entry and not a node.
                want = {n: v for n, v in want.items() if not (v is None and re.fullmatch("images/[^/]+", n))}
                self.assertEqual({n: v for n, v in mine.items() if v != ""}, {n: v for n, v in want.items() if v != ""})
                self.assertEqual(set(mine), set(want))

    @unittest.skipUnless(MKIMAGE and DUMPIMAGE and DTC, "no mkimage, dumpimage or dtc")
    def test_as_mkimage_writes_it(self):
        data = {"kernel-1": gzip.compress(random.Random(2).randbytes(70000)), "cfg": b'{"a": [1, 2]}', "ramdisk-1": bytes(5000)}
        for n, b in data.items():
            self.file(b, n)
        node = lambda n: '%s { description="%s"; data=/incbin/("%s"); type="firmware"; arch="arm64"; os="linux"; compression="none"; load=<1>; entry=<2>; hash-1 { algo="crc32"; }; hash-2 { algo="sha256"; }; hash-3 { algo="sha512"; }; };' % (n, n, n)
        self.file(('/dts-v1/; / { description="x"; images { %s }; configurations { default="c"; c { firmware="cfg"; }; }; };' % " ".join(map(node, data))).encode(), "a.its")
        for more in ([], ["-E"], ["-E", "-p", "0x3000"], ["-E", "-B", "200"]):
            with self.subTest(more=more):
                r = subprocess.run([MKIMAGE, *more, "-f", "a.its", "a.itb"], capture_output=True, cwd=self.dir)
                self.assertEqual(r.returncode, 0, r.stderr)
                path = os.path.join(self.dir, "a.itb")
                images = self.all(path)[2]
                self.assertEqual([(v["name"], v["size"], v["unchecked"], e) for v, _, e in images], [("images/" + n, len(b), ["sha512"], []) for n, b in data.items()])
                for i, (n, b) in enumerate(data.items()):
                    subprocess.run([DUMPIMAGE, "-T", "flat_dt", "-p", str(i), "-o", "out", "a.itb"], capture_output=True, cwd=self.dir, check=True)
                    with open(os.path.join(self.dir, "out"), "rb") as f:
                        self.assertEqual(f.read(), b)
                    self.assertEqual(self.same("get", "%s#ns+fit:/images/%s" % (path, n), "--bytes").stdout, b)
                with open(path, "rb") as f:
                    whole = f.read()
                report = self.reports(self.file(b"\x55" * 1000 + whole + b"\x55" * 1000, "a.bin"), "--as", "list")
                # With -B, zeros that nothing speaks of fill up the end.
                n = int(re.search(r"^1000\t(\d+)\tfdt\tsure\t", report, re.M)[1])
                self.assertTrue(n == len(whole) or "-B" in more and not any(whole[n:]), (n, len(whole)))

    def test_damaged(self):
        whole = MADE.board()
        n = lambda i: struct.unpack_from(">I", whole, i * 4)[0]
        tree = n(2)
        for at, value, message in (
            (4, 30, "the header is damaged"),
            (8, 0xFFFFFFF0, "the header is damaged"),
            (12, 0x7FFFFFFF, "the header is damaged"),
            (32, 0xFFFFFFFF, "the header is damaged"),
            (36, 0xFFFFFFFF, "the header is damaged"),
            (20, 3, "a device tree of a version before 16"),
            (24, 18, "the header is damaged"),
            (tree, 7, "there is something in the tree that is no part of it"),
            (tree, 2, "the tree ends in the middle, or has two roots"),
            (tree, 9, "the tree ends in the middle, or has two roots"),
            (tree + 8, 9, "the tree ends in the middle, or has two roots"),
            (tree + 12, 0x7FFFFFF0, "a value goes past the end of the tree"),
            (tree + 16, 0x7FFFFFF0, "a name that can't be read"),
        ):
            b = bytearray(whole)
            struct.pack_into(">I", b, at, value)
            self.assertIn(message, self.same("parse", self.file(b), "--parser", "fdt").stdout.decode(), (at, value))
        for root in (("", {}, [("a/b", {}, [])]), ("", {}, [("", {}, [])])):
            self.assertIn(b"a name that can't be read", self.same("parse", self.file(MADE.tree(root))).stdout)
        deep = ("x", {}, [])
        for _ in range(80):
            deep = ("x", {}, [deep])
        self.assertIn(b"deeper than what is read", self.same("parse", self.file(MADE.tree(("", {}, [deep])))).stdout)
        r = random.Random(3)
        for whole in (whole, MADE.fit(MADE.images(), "behind")):
            for _ in range(6):
                b = bytearray(whole)
                for _ in range(3):
                    b[r.randrange(28, len(b))] = r.randrange(256)
                self.same("parse", self.file(b), "--parser", "fdt")

    def test_damaged_images(self):
        image = lambda p: self.all(self.file(MADE.tree(("", {}, [("images", {}, [("a", p, [])])]))))[2]
        self.assertEqual(image({"type": b"kernel\0"}), [({"name": "images/a", "type": "kernel"}, None, ["nothing says where its bytes are"])])
        for key in ("data-offset", "data-position"):
            ((value, _, errors),) = image({key: MADE.cells(0xFFFFFFF0), "data-size": MADE.cells(0xFFFFFFF0)})
            self.assertEqual((value["size"], errors), (0xFFFFFFF0, ["the disk ends before the file does"]))
        # The same bytes in a thousand images, each with its checksum: only so many are compared.
        data = bytes(20000)
        nodes = [("i%d" % i, {"data-position": MADE.cells(0), "data-size": MADE.cells(100000)}, [("hash", MADE.hashed("crc32", data), [])]) for i in range(1000)]
        b = MADE.tree(("", {"x": bytes(20000)}, [("images", {}, nodes)]))
        said = [e[0] for *_, e in self.all(self.file(b))[2]]
        self.assertEqual((said[0], said[-1]), ("its checksum is wrong", "its checksum isn't compared: the files here are the same bytes many times over"))

    def test_hunted(self):
        noise = random.Random(4).randbytes(3000)
        for data in (MADE.board(), MADE.fit(MADE.images(), "here"), MADE.fit(MADE.images(), "behind"), MADE.fit(MADE.images(), "place")):
            said = self.reports(self.file(noise + data + noise, "a.bin"), "--as", "list")
            self.assertIn("3000\t%d\tfdt\tsure\texact\theader,tree" % len(data), said)
        said = self.reports(self.file(noise + MADE.board()[:300], "a.bin"))
        self.assertRegex(said, r"@3000 +fdt, likely, 300 bytes, end claimed, cut")


if __name__ == "__main__":
    unittest.main()
