"""JFFS2 beside the folder that mkfs.jffs2 got, and as a chip looks after a while: files that were changed, every compression, both byte orders, and damage. Both hosts have to say the same."""

import base64
import os
import random
import shutil
import struct
import subprocess
import unittest

from tests import FIXTURES
from tests.test_disks import Files, generator
from tests.test_truncation import registry
from thirdparty.pparse import cbor
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store

MADE = generator("jffs2")
MKFS = shutil.which("mkfs.jffs2", path=os.environ.get("PATH", "") + ":/usr/sbin:/sbin")
SUM = shutil.which("sumtool", path=os.environ.get("PATH", "") + ":/usr/sbin:/sbin")
PATH = os.path.join(FIXTURES, "flash", "used.jffs2")
DAMAGED = "some nodes are damaged, and what was in them is missing, or older"
OTHERS = {"docs", "packed", "docs/second", "docs/null", "docs/disk", "link"}


class Jffs2(Files):
    PARSER = "jffs2"

    def data(self, path):
        """{path: bytes} of the ordinary files."""
        reg = registry()
        plugins, _ = reg.plugin_set()
        store, sources = Store(), SourceSet()
        driver = Driver(store, plugins, sources, ScanPolicy(), Config())
        span = cbor.Span(sources.add_file(store, path), 0, os.path.getsize(path))
        root, _ = reg.scanner().open(driver, reg.scanner().match_for("jffs2"), span, None)
        out = {}
        for c in store.children(root):
            n = store.node(c)
            v = dict(n.value.pairs) if n.kind == "entry" else {}
            if v.get("typeflag") == "regular":
                s = n.span or next((store.node(d).span for d in store.children(c)), None)
                out[v["name"]] = s and driver.read_range(s)
        return out

    def clean(self, path):
        root, files, _, _, wrong = self.read(path)
        self.assertEqual((wrong, {n: e for n, (_, e) in files.items() if e}), ([], {}))
        return root, files

    def test_the_fixture(self):
        with open(PATH, "rb") as f:
            self.assertEqual(f.read(), MADE.image())
        self.steps_that_save("jffs2", PATH)
        for path, order in ((PATH, "big"), (self.file(MADE.image(big=False)), "little")):
            with self.subTest(order=order):
                root, files = self.clean(path)
                self.assertEqual((root["byte_order"], root["erase_size"], root["damaged"]), (order, 8192, 0))
                self.assertEqual(set(files), {*MADE.FILES, *OTHERS})
                v = files["hello.txt"][0]
                self.assertEqual((v["mode"], v["uid"], v["gid"], v["mtime"], {k: base64.b64decode(x) for k, x in v["xattrs"].items()}), (0o640, 1000, 100, MADE.NOW, {"user.note": b"a note"}))
                self.assertEqual([files["docs/" + n][0]["rdev"] for n in ("null", "disk")], [[1, 3], [259, 300]])
                self.assertEqual(files["link"][0]["linkname"], "docs/model.json")
                # The folder's names are in the order of their bytes.
                self.assertEqual([files["docs/second"][0][k] for k in ("typeflag", "linkname", "link", "target")], ["hardlink", "hello.txt", "hard", "hello.txt"])
                self.assertEqual(self.data(path), MADE.FILES)
        for n in ("docs/changed.txt", "docs/holes", "packed/3", "packed/8", "hello.txt"):
            self.assertEqual(self.same("get", "%s#ns+jffs2:/%s" % (PATH, n), "--bytes").stdout, MADE.FILES[n])
        self.assertEqual(self.same("get", PATH + "#ns+jffs2:/docs/model.json#ns+json:/one/2", "--bytes").stdout, b"3")

    def test_the_program(self):
        out = subprocess.run(["python3", os.path.join(FIXTURES, "generators", "jffs2.py"), self.dir], capture_output=True, check=True).stdout
        self.assertIn(b"used.jffs2", out)

    def tree(self):
        """A folder, and {path: bytes}."""
        rng = random.Random(5)
        top = os.path.join(self.dir, "in")
        data = {"d/%d.bin" % i: rng.randbytes(n) if i % 3 else b"%d " % i * (n // 3) for i, n in ((i, rng.choice((0, 30, 100, 900, 9000))) for i in range(400))}
        data.update({"d/a b/ü": b"x", "d/a b/large": rng.randbytes(100000) + b"text " * 60000, "d/a b/" + 250 * "n": b"long", "holes": bytes(70000) + b"middle" + bytes(40000)})
        for n, b in data.items():
            p = os.path.join(top, n)
            os.makedirs(os.path.dirname(p), exist_ok=True)
            with open(p, "wb") as f:
                f.write(b)
            os.utime(p, (10**9, 1234567890))
        os.symlink("../holes", os.path.join(top, "d", "link"))
        os.mkfifo(os.path.join(top, "d", "queue"))
        os.chmod(os.path.join(top, "d", "a b"), 0o1751)
        return top, data

    def compare(self, path, top, data):
        root, files = self.clean(path)
        self.assertEqual(set(files), {os.path.relpath(os.path.join(at, n), top) for at, folders, names in os.walk(top) for n in folders + names})
        for n, (v, _) in files.items():
            s = os.lstat(os.path.join(top, n))
            self.assertEqual((v["mode"], v["uid"], v["gid"], v["mtime"]), (s.st_mode & 0o7777, s.st_uid & 0xFFFF, s.st_gid & 0xFFFF, int(s.st_mtime)), n)
        self.assertEqual((files["d/link"][0]["linkname"], files["d/queue"][0]["typeflag"]), ("../holes", "fifo"))
        there = self.data(path)
        self.assertEqual([n for n in data if there.get(n) != data[n]], [])
        return root

    def by_mkfs(self, *layouts):
        top, data = self.tree()
        for title, order, erase, *options in layouts:
            with self.subTest(layout=title):
                path = os.path.join(self.dir, "x.jffs2")
                subprocess.run([MKFS, "-r", top, "-o", path, *options], check=True, capture_output=True)
                root = self.compare(path, top, data)
                self.assertEqual((root["byte_order"], root.get("erase_size")), (order, erase))
        return path, top, data

    @unittest.skipUnless(MKFS, "needs mkfs.jffs2")
    def test_little(self):
        self.by_mkfs(("zlib and rtime", "little", 65536, "-l", "-p"), ("no marks", "little", None, "-l", "-n", "-x", "zlib"))

    @unittest.skipUnless(MKFS, "needs mkfs.jffs2")
    def test_big(self):
        self.by_mkfs(("LZO", "big", 131072, "-b", "-e", "128KiB", "-X", "lzo", "-x", "zlib", "-x", "rtime"), ("rtime", "big", 65536, "-b", "-x", "zlib"))

    @unittest.skipUnless(MKFS, "needs mkfs.jffs2")
    def test_not_packed(self):
        self.by_mkfs(("nothing is packed", "little", 65536, "-l", "-m", "none", "-s", "16384"))

    @unittest.skipUnless(MKFS and SUM, "needs mkfs.jffs2 and sumtool")
    def test_summaries(self):
        path, top, data = self.by_mkfs(("before", "little", 131072, "-l", "-e", "128KiB", "-p"))
        again = os.path.join(self.dir, "sum.jffs2")
        subprocess.run([SUM, "-l", "-e", "128KiB", "-p", "-i", path, "-o", again], check=True, capture_output=True)
        self.assertEqual(self.compare(again, top, data)["erase_size"], 131072)

    def test_damaged(self):
        whole = MADE.image()

        def at(text, skip=0):
            i = whole.index(text) + skip
            return self.file(whole[:i] + bytes([whole[i] ^ 1]) + whole[i + 1 :])

        # The newest bytes of a file are damaged, so the older ones are there.
        path = at(b"new end")
        root, files, _, _, wrong = self.read(path)
        self.assertEqual((root["damaged"], wrong, self.data(path)["docs/changed.txt"][4000:]), (1, [DAMAGED], MADE.LINES[4000:8192] + bytes(808)))
        # A name, and the only node of an inode.
        _, files, _, _, wrong = self.read(at(b"empty"))
        self.assertEqual((wrong, "docs/empty" in files), ([DAMAGED], False))
        _, files, _, _, wrong = self.read(at(b"hello\n"))
        self.assertEqual((wrong, files["hello.txt"][1], files["docs/second"][1]), ([DAMAGED], ["its inode is missing or damaged"], ["its inode is missing or damaged"]))
        # A checksum in a head: the next node is found.
        self.assertEqual(self.read(at(b"deleted.txt", -30))[4], [DAMAGED])

    def test_a_compression_that_nobody_knows(self):
        c = MADE.Chip()
        c.inode(1, 1, MADE.D)
        MADE.PACK[77] = bytes
        c.name(1, 1, 2, "a")
        c.inode(2, 1, MADE.F, 5, 0, b"other", 77)
        _, files, _, _, wrong = self.read(self.file(c.image()))
        self.assertEqual((wrong, files["a"][1]), ([], ["the compression of some of its bytes is not known"]))

    def test_a_folder_in_itself(self):
        c = MADE.Chip()
        c.name(1, 1, 2, "a")
        c.name(2, 1, 2, "b")
        c.name(2, 2, 1, "c")
        c.name(2, 3, 3, "../d")
        for n in (1, 2, 3):
            c.inode(n, 1, MADE.D if n < 3 else MADE.F)
        _, files, _, _, wrong = self.read(self.file(c.image()))
        self.assertEqual((wrong, sorted((n, len(e)) for n, (_, e) in files.items())), ([], [("a", 0), ("a/../d", 1), ("a/b", 1), ("a/c", 1)]))

    def test_cut_or_longer(self):
        whole = MADE.image()
        for n in (30, 4000, 9000, 20000, 25001):
            with self.subTest(n=n):
                _, files, _, _, wrong = self.read(self.file(whole[:n]))
                self.assertLessEqual(set(files), {*MADE.FILES, *OTHERS, "old name.txt", "docs/deleted.txt"})
        rest = random.Random(2).randbytes(3000)
        root, _ = self.clean(self.file(whole + rest))
        self.assertEqual(self.data(self.file(whole + rest)), MADE.FILES)

    def test_random_damage(self):
        whole = MADE.image()
        r = random.Random(8)
        for i in range(10):
            b = bytearray(whole)
            for _ in range(3):
                at = r.randrange(len(b))
                b[at] = r.randrange(256)
                node = b.rfind(b"\x19\x85", 0, at)
                kind, n = struct.unpack_from(">HI", b, node + 2)
                if i % 2 and kind == 0xE002 and at > node + 12 and at < node + 60:
                    # With a right checksum, so that a reader believes it.
                    b[node + 64 : node + 68] = struct.pack(">I", MADE.crc(bytes(b[node : node + 60])))
            self.same("parse", self.file(bytes(b)), "--dump", "json")

    def test_a_hunt(self):
        noise = random.Random(6).randbytes(3001)
        whole = MADE.image()
        said = self.reports(self.file(noise + whole + noise * 15))
        self.assertRegex(said, r"@3001 +jffs2, sure, %d bytes" % len(whole))
        self.assertRegex(said, r"model.json +json, sure")
        self.assertEqual(said.count(" jffs2"), 1)
        self.assertRegex(self.reports(self.file(noise + whole[:20000])), r"@3001 +jffs2")
        # Of a large one, only the parser knows the end.
        c = MADE.Chip()
        c.inode(1, 1, MADE.D)
        c.name(1, 1, 2, "large.json")
        for i in range(60):
            c.inode(2, i + 1, MADE.F, 4000 * i + 4000, 4000 * i, random.Random(i).randbytes(4000))
        whole = c.image()
        said = self.reports(self.file(noise + whole + noise))
        self.assertRegex(said, r"@3001 +jffs2, likely, %d bytes" % len(whole))
        self.assertEqual(said.count(" jffs2"), 1)


if __name__ == "__main__":
    unittest.main()
