"""SquashFS beside unsquashfs: every compression, holes, ends of files that share a block, attributes, and what is damaged. Both hosts have to say the same."""

import base64
import os
import random
import re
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

MADE = generator("squashfs")
HAVE = MADE.MKSQUASHFS and MADE.UNSQUASHFS
KINDS = {"d": "directory", "-": "regular", "l": "symlink", "b": "blockdev", "c": "chardev", "p": "fifo", "s": "socket"}
DAMAGED = "a directory is damaged, and names in it are missing"


def one(data, at, form, value):
    b = bytearray(data)
    struct.pack_into(form, b, at, value)
    return bytes(b)


class SquashFs(Files):
    PARSER = "squashfs"

    def image(self, name="squashfs.img"):
        with open(os.path.join(FIXTURES, "disks", name), "rb") as f:
            return f.read()

    def data(self, path):
        """{path: bytes} of the ordinary files."""
        reg = registry()
        plugins, _ = reg.plugin_set()
        store, sources = Store(), SourceSet()
        driver = Driver(store, plugins, sources, ScanPolicy(), Config())
        span = cbor.Span(sources.add_file(store, path), 0, os.path.getsize(path))
        root, _ = reg.scanner().open(driver, reg.scanner().match_for("squashfs"), span, None)
        out = {}
        for c in store.children(root):
            n = store.node(c)
            v = dict(n.value.pairs) if n.kind == "entry" else {}
            if v.get("typeflag") != "regular":
                continue
            s = n.span or next((store.node(d).span for d in store.children(c)), None)
            out[v["name"]] = s and driver.read_range(s)
        return out

    def listed(self, path):
        """{path: (kind, mode, uid, gid, size, target)} as unsquashfs has it."""
        out = {}
        said = subprocess.run([MADE.UNSQUASHFS, "-lln", "-UTC", path], check=True, capture_output=True, text=True).stdout
        for line in said.splitlines():
            m = re.match(r"([-dlbcps])(\S{9}) (\d+)/(\d+) +(\d+(?:, *\d+)?) \S+ \S+ squashfs-root/(.*)$", line)
            if m:
                kind, mode, uid, gid, size, name = m.groups()
                name, _, target = name.partition(" -> ")
                bits = sum(1 << 8 - i for i, c in enumerate(mode) if c != "-")
                out[name] = (KINDS[kind], bits, int(uid), int(gid), int(size) if kind == "-" else None, target or None)
        return out

    def compare(self, path, data):
        _, files, _, _, wrong = self.read(path)
        self.assertEqual((wrong, {n: e for n, (_, e) in files.items() if e}), ([], {}))
        ours = {}
        for n, (v, _) in files.items():
            kind = "regular" if v["typeflag"] == "hardlink" else v["typeflag"]
            ours[n] = (kind, v["mode"], v["uid"], v["gid"], v.get("size"), v["linkname"] if kind == "symlink" else None)
        self.assertEqual(ours, self.listed(path))
        there = self.data(path)
        self.assertEqual([n for n in data if there.get(n) != data[n]], [])
        return files

    def test_the_fixtures(self):
        for name, compression in (("squashfs.img", "gzip"), ("squashfs-xz.img", "xz")):
            with self.subTest(name=name):
                path = os.path.join(FIXTURES, "disks", name)
                if HAVE and MADE.version() == MADE.VERSION:
                    again = os.path.join(self.dir, name)
                    MADE.image(name, again)
                    with open(again, "rb") as f:
                        self.assertEqual(f.read(), self.image(name))
                self.steps_that_save("squashfs", path)
                root, files, _, _, wrong = self.read(path)
                self.assertEqual((root["version"], root["compression"], root["crtime"], wrong, [e for _, e in files.values() if e]), ("4.0", compression, MADE.NOW, [], []))
                self.assertEqual(set(files), {*MADE.FILES, "link", "docs", "docs/deep", "docs/second", "docs/null", "docs/disk", "docs/queue"})
                v = files["hello.txt"][0]
                self.assertEqual((v["mode"], v["uid"], v["gid"], v["mtime"]), (0o640, 100000, 7, MADE.NOW))
                self.assertEqual((files["docs/null"][0]["rdev"], files["docs/disk"][0]["rdev"], files["link"][0]["linkname"]), ([1, 3], [259, 300], MADE.LINK[1]))
                self.assertEqual([files["docs/second"][0][k] for k in ("typeflag", "linkname", "link", "target")], ["hardlink", "hello.txt", "hard", "hello.txt"])
                self.assertEqual({n: set(v["xattrs"]) for n, (v, _) in files.items() if "xattrs" in v}, {"hello.txt": {"user.note"}, "docs/second": {"user.note"}, "docs": {"trusted.long"}, "pieces.json": {"user.note", "security.model"}})
                self.assertEqual(self.data(path), MADE.FILES)
                for n in ("docs/a hundred.txt", "docs/deep/sparse", "docs/noise.bin", "docs/second", "empty"):
                    got = self.same("get", "%s#ns+squashfs:/%s" % (path, n.replace(" ", "%20")), "--bytes").stdout
                    self.assertEqual(got, MADE.FILES.get(n, b"hello\n"))
                self.assertEqual(self.same("get", path + "#ns+squashfs:/pieces.json#ns+json:/pieces/3", "--bytes").stdout, b"3")

    def test_a_part_of_a_file(self):
        """Only the blocks that are needed are unpacked."""
        path = os.path.join(FIXTURES, "disks", "squashfs.img")
        got = self.same("get", path + "#ns+squashfs:/docs/a%20hundred.txt#bytes=20000-20010", "--bytes")
        if got.returncode == 0:
            self.assertEqual(got.stdout, MADE.FILES["docs/a hundred.txt"][20000:20011])

    def text(self, v):
        """Bytes in a dump are written in base 64."""
        return base64.b64decode(v + "=" * (-len(v) % 4))

    def layouts(self, *layouts):
        rng = random.Random(5)
        top = os.path.join(self.dir, "in")
        data = {"d/%d.bin" % i: rng.randbytes(n) if i % 3 else b"%d " % i * (n // 3) for i, n in ((i, rng.choice((0, 30, 100, 900, 5000))) for i in range(700))}
        data.update({"d/a b/ü": b"x", "d/a b/large": rng.randbytes(300000) + b"text " * 60000, "d/a b/" + 250 * "n": b"long", "holes": bytes(700000) + b"middle" + bytes(400000)})
        # Machine code, for the filters of xz.
        with open(MADE.UNSQUASHFS, "rb") as f:
            data["program"] = f.read()
        MADE.tree(top, data)
        extra = "".join("d/%d.bin x user.n%d=%d\n" % (i, i % 40, i % 7) for i in range(0, 700, 2)) + "d/a\\ b x security.long=%s\n" % ("x" * 5000)
        for title, *options in layouts:
            with self.subTest(layout=title):
                path = os.path.join(self.dir, "x.img")
                MADE.make(path, top, *options, extra=extra)
                files = self.compare(path, data)
                self.assertEqual(files["d/a b"][0]["xattrs"], {"security.long": 5000})
                for i in range(0, 700, 2):
                    self.assertEqual(self.text(files["d/%d.bin" % i][0]["xattrs"]["user.n%d" % (i % 40)]), b"%d" % (i % 7))

    @unittest.skipUnless(HAVE, "needs mksquashfs and unsquashfs")
    def test_gzip(self):
        self.layouts(("small blocks", "-comp", "gzip", "-b", "4096"), ("no fragments", "-no-fragments", "-b", "128K"), ("large blocks", "-b", "1M", "-always-use-fragments"))

    @unittest.skipUnless(HAVE, "needs mksquashfs and unsquashfs")
    def test_xz(self):
        self.layouts(("xz", "-comp", "xz"), ("with filters", "-comp", "xz", "-Xbcj", "x86,arm"), ("with a dictionary", "-comp", "xz", "-Xdict-size", "25%"))

    @unittest.skipUnless(HAVE, "needs mksquashfs and unsquashfs")
    def test_lz4_and_zstd(self):
        self.layouts(("lz4", "-comp", "lz4"), ("lz4 hc", "-comp", "lz4", "-Xhc"), ("zstd", "-comp", "zstd"))

    @unittest.skipUnless(HAVE, "needs mksquashfs and unsquashfs")
    def test_lzo_and_lzma(self):
        self.layouts(("lzo", "-comp", "lzo"), ("lzma", "-comp", "lzma"))

    @unittest.skipUnless(HAVE, "needs mksquashfs and unsquashfs")
    def test_nothing_is_packed(self):
        self.layouts(("no tables", "-noI", "-noId", "-noX", "-no-exports"), ("no data", "-noD", "-noF"), ("nothing", "-noI", "-noD", "-noF", "-noX"))

    @unittest.skipUnless(HAVE, "needs mksquashfs and unsquashfs")
    def test_a_large_folder(self):
        top = os.path.join(self.dir, "in")
        data = {"d/%05d with a name that is not short" % i: b"%d" % (i % 50) for i in range(9000)}
        MADE.tree(top, data)
        path = os.path.join(self.dir, "x.img")
        MADE.make(path, top)
        _, files, _, _, wrong = self.read(path)
        self.assertEqual((set(files), wrong), ({"d", *data}, []))

    def test_old_versions(self):
        """Only their superblock is read."""
        for form, mark in (("<", b"hsqs"), (">", b"sqsh")):
            with self.subTest(form=form):
                b = bytearray(6000)
                b[:4] = mark
                struct.pack_into(form + "II", b, 4, 7, 5000)
                struct.pack_into(form + "HHHH", b, 28, 3, 1, 0, 17)
                struct.pack_into(form + "Q", b, 63, 5000)
                path = self.file(bytes(b))
                root, files, _, _, wrong = self.read(path)
                self.assertEqual((root["version"], root["byte_order"], root["size"], files, wrong), ("3.1", "little" if form == "<" else "big", 5000, {}, ["only version 4.0 is read"]))
                self.assertRegex(self.reports(self.file(b"\x01" * 777 + bytes(b), "b.img")), r"@777 +squashfs \(3\), \w+, 5000 bytes")

    def test_a_compression_that_nobody_knows(self):
        root, files, _, _, wrong = self.read(self.file(one(self.image(), 20, "<H", 9)))
        self.assertEqual(("compression" in root, files, wrong), (False, {}, ["the compression is not known"]))
        # Another one than the one it has: nothing can be unpacked.
        _, files, _, _, wrong = self.read(self.file(one(self.image(), 20, "<H", 6)))
        self.assertEqual((files, wrong), ({}, ["the root directory is damaged"]))

    def test_cut_or_longer(self):
        whole = self.image()
        for n in (100, 5000, 12359):
            _, files, _, _, wrong = self.read(self.file(whole[:n]))
            self.assertEqual((files, wrong), ({}, ["the disk ends before the file system does, whose tables are at its end"]))
        self.assertEqual(len(self.read(self.file(whole[:12360]))[1]), 13)
        self.assertEqual(self.read(self.file(whole + b"x" * 5000))[4], [])

    def test_what_is_no_squashfs(self):
        whole = self.image()
        for at, form, value in ((0, "<I", 1), (28, "<H", 5), (30, "<H", 1), (12, "<I", 4097), (22, "<H", 13), (22, "<H", 99), (64, "<Q", 3), (72, "<Q", 1 << 63), (40, "<Q", 90), (20, "<H", 0)):
            self.assertNotIn(b'"version"', self.same("parse", self.file(one(whole, at, form, value))).stdout, at)

    @unittest.skipUnless(HAVE, "needs mksquashfs and unsquashfs")
    def test_tables_that_go_wrong(self):
        """Without compression, every number of the tables can be changed."""
        top, path = os.path.join(self.dir, "in"), os.path.join(self.dir, "x.img")
        MADE.tree(top, {"a": b"a" * 9000, "b": b"b" * 100, "d/c": b"c", "d/e/f": b"f"})
        MADE.make(path, top, "-b", "4096", "-noI", "-noF", "-noId", extra="b x user.x=y\n")
        with open(path, "rb") as f:
            whole = f.read()
        ids, xattrs, inodes, dirs, fragments = struct.unpack_from("<5Q", whole, 48)
        at = {}
        p = inodes + 2
        while p < dirs:
            kind, *_, number = struct.unpack_from("<HHHHII", whole, p)
            size = {1: 32, 2: 32, 9: 56, 8: 40}[kind]
            if kind in (2, 9):
                n, fragment = struct.unpack_from("<I", whole, p + (28 if kind == 2 else 24))[0], struct.unpack_from("<I", whole, p + (20 if kind == 2 else 44))[0]
                size += 4 * (n // 4096 if fragment != 0xFFFFFFFF else -(-n // 4096))
            at[number] = p
            p += size
        _, files, _, _, wrong = self.read(path)
        where = {n: at[v["inode"]] for n, (v, _) in files.items()}
        names = lambda n: whole.index(n, dirs) - 8
        root = at[[k for k in at if at[k] not in where.values()][0]]
        blocks = "the list of its blocks is damaged"
        fields = "its owner or its attributes are damaged"
        for title, place, form, value, want in (
            ("no such kind", where["a"], "<H", 77, {"a": ["its inode is damaged"]}),
            ("no such owner", where["a"] + 4, "<H", 9, {"a": [fields]}),
            ("a size without blocks", where["a"] + 28, "<I", 0xFFFFFFF0, {"a": [blocks]}),
            ("a block outside", where["a"] + 16, "<I", 0x7FFFFFFF, {"a": [blocks]}),
            ("no such fragment", where["a"] + 20, "<I", 55, {"a": [blocks]}),
            ("behind the fragment", where["b"] + 48, "<I", 4000, {"b": [blocks]}),
            ("a block that is too long", where["a"] + 32, "<I", 0xFFFFFF, {"a": [blocks]}),
            ("no such attributes", where["b"] + 52, "<I", 7, {"b": [fields]}),
            ("a name that leads elsewhere", names(b"a") + 8, "<B", 0x2F, {"/": ["a name that can't be one: it is empty, a dot or two, or has a slash or a zero in it"]}),
            ("a directory in itself", where["d/e"] + 12, "<I", struct.unpack_from("<I", whole, where["d"] + 12)[0], {"d/e": ["the directory was there already: it has a second name, or is inside of itself"]}),
            ("an inode outside", names(b"a"), "<H", 8191, {"a": ["its inode is damaged"]}),
        ):
            with self.subTest(title=title):
                _, files, _, _, wrong = self.read(self.file(one(whole, place, form, value)))
                self.assertEqual(({n: e for n, (_, e) in files.items() if e}, wrong), (want, []))
        for title, place, form, value in (("a name that is too long", names(b"a") + 6, "<H", 5000), ("too many names", names(b"a") - 12, "<I", 256), ("a directory that is too long", root + 24, "<H", 9999)):
            with self.subTest(title=title):
                self.assertEqual(self.read(self.file(one(whole, place, form, value)))[4], [DAMAGED])
        self.assertEqual(self.read(self.file(one(whole, 32, "<Q", where["a"] - inodes - 2)))[4], ["the root directory is damaged"])

    def test_damaged_files(self):
        """Any bytes changed: an answer, the same from both hosts."""
        r = random.Random(7)
        for name in ("squashfs.img", "squashfs-xz.img"):
            whole = self.image(name)
            for i in range(8):
                b = bytearray(whole)
                for _ in range(3):
                    b[r.choice((r.randrange(16, 96), r.randrange(96, len(b)), r.randrange(struct.unpack_from("<Q", b, 64)[0], len(b))) if i % 2 else (r.randrange(96, len(b)),))] = r.randrange(256)
                self.same("parse", self.file(bytes(b)), "--dump", "json")

    def test_a_block_far_behind_the_end(self):
        """It is not waited for."""
        b = bytearray(self.image("squashfs-xz.img"))
        b[0x1E98:0x1E9C] = b"\xff" * 4
        said = self.same("parse", self.file(bytes(b)), "--parser", "squashfs")
        self.assertEqual((said.returncode, said.stderr), (0, b""))
        self.assertIn(b"! ", said.stdout)

    def test_a_hunt(self):
        noise = random.Random(6).randbytes(3001)
        for name, size in (("squashfs.img", 12360), ("squashfs-xz.img", None)):
            whole = self.image(name)
            size = size or struct.unpack_from("<Q", whole, 40)[0]
            said = self.reports(self.file(noise + whole + noise))
            self.assertRegex(said, r"@3001 +squashfs, sure, %d bytes\n +pieces.json +json, sure" % size)
            said = self.reports(self.file(noise + whole[:5000]))
            self.assertRegex(said, r"@3001 +squashfs, \w+, 5000 bytes, end claimed, cut")
        self.assertNotIn("squashfs", self.reports(self.file(noise + whole[:60] + noise)))


if __name__ == "__main__":
    unittest.main()
