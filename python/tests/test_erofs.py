"""EROFS beside fsck.erofs: every layout and compression, parts of files that are shared, packed inodes, attributes, and what is damaged. Both hosts have to say the same."""

import base64
import os
import random
import stat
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

MADE = generator("erofs")
HAVE = MADE.MKFS and MADE.FSCK
CUT = "the disk ends before the file system does"
KINDS = {stat.S_IFDIR: "directory", stat.S_IFREG: "regular", stat.S_IFLNK: "symlink"}


def one(data, at, form, value):
    b = bytearray(data)
    struct.pack_into(form, b, at, value)
    return bytes(b)


def unsummed(data):
    """The same without a checksum, so that the superblock can be changed."""
    return one(data, 1032, "<I", struct.unpack_from("<I", data, 1032)[0] & ~1)


class Erofs(Files):
    PARSER = "erofs"

    def image(self, name="erofs.img"):
        with open(os.path.join(FIXTURES, "disks", name), "rb") as f:
            return f.read()

    def data(self, path, ranges=()):
        """{path: bytes} of the ordinary files, or of some ranges {path: [(from, length)]}, which nothing was read before."""
        reg = registry()
        plugins, _ = reg.plugin_set()
        store, sources = Store(), SourceSet()
        driver = Driver(store, plugins, sources, ScanPolicy(), Config())
        span = cbor.Span(sources.add_file(store, path), 0, os.path.getsize(path))
        root, _ = reg.scanner().open(driver, reg.scanner().match_for("erofs"), span, None)
        out = {}
        for c in store.children(root):
            n = store.node(c)
            v = dict(n.value.pairs) if n.kind == "entry" else {}
            if v.get("typeflag") != "regular" or ranges and v["name"] not in ranges:
                continue
            s = n.span or next((store.node(d).span for d in store.children(c)), None)
            if ranges:
                out[v["name"]] = [driver.read_range(cbor.Span(s.source, s.offset + at, n)) for at, n in ranges[v["name"]]]
                continue
            out[v["name"]] = s and b"".join(driver.read_range(cbor.Span(s.source, s.offset + at, min(1 << 20, s.length - at))) for at in range(0, s.length, 1 << 20))
        return out

    def compare(self, path, there=None):
        """The tree and all bytes are those that fsck.erofs writes into a folder, or those of the folder `there`."""
        now = there and MADE.NOW
        if there is None:
            there = os.path.join(self.dir, "out%d" % len(os.listdir(self.dir)))
            subprocess.run([MADE.FSCK, "-d0", "--preserve-perms", "--path=/", "--extract=" + there, path], check=True, capture_output=True)
        root, files, _, _, wrong = self.read(path)
        self.assertEqual((wrong, {n: e for n, (_, e) in files.items() if e}), ([], {}))
        want, same = {}, {}
        for top, folders, names in os.walk(there):
            for n in folders + names:
                p = os.path.join(top, n)
                s, name = os.lstat(p), os.path.relpath(p, there)
                kind = KINDS[stat.S_IFMT(s.st_mode)]
                want[name] = (kind, stat.S_IMODE(s.st_mode) if kind != "symlink" else None, now or int(s.st_mtime), s.st_size if kind == "regular" else None, os.readlink(p) if kind == "symlink" else None)
                if kind == "regular":
                    with open(p, "rb") as f:
                        same[name] = f.read()
        ours = {}
        for n, (v, _) in files.items():
            kind = "regular" if v["typeflag"] == "hardlink" else v["typeflag"]
            ours[n] = (kind, v["mode"] if kind != "symlink" else None, v["mtime"], v.get("size"), v["linkname"] if kind == "symlink" else None)
        self.assertEqual(ours, want)
        got = self.data(path)
        self.assertEqual([n for n in got if got[n] != same[n]], [])
        self.assertEqual({n for n, (v, _) in files.items() if v["typeflag"] == "regular"}, set(got))
        return root, files, got

    def test_the_fixtures(self):
        for name in MADE.IMAGES:
            with self.subTest(name=name):
                path = os.path.join(FIXTURES, "disks", name)
                if HAVE and MADE.version() == MADE.VERSION:
                    again = os.path.join(self.dir, name)
                    MADE.image(name, again)
                    with open(again, "rb") as f:
                        self.assertEqual(f.read(), self.image(name))
                self.steps_that_save("erofs", path)
                root, files, _, _, wrong = self.read(path)
                self.assertEqual((root["uuid"], root["block_size"], root["size"], root["crtime"], wrong, [e for _, e in files.values() if e]), (MADE.UUID, 4096, os.path.getsize(path), MADE.NOW, [], []))
                self.assertEqual(set(files), {*MADE.FILES, "link", "docs", "docs/deep", "docs/second", "docs/null", "docs/disk", "docs/queue"})
                v = files["hello.txt"][0]
                self.assertEqual((v["mode"], v["uid"], v["gid"], v["mtime"]), (0o640, 100000, 7, MADE.NOW))
                self.assertEqual((files["docs/null"][0]["rdev"], files["docs/disk"][0]["rdev"], files["link"][0]["linkname"]), ([1, 3], [259, 300], MADE.LINK[1]))
                self.assertEqual([files["docs/second"][0][k] for k in ("typeflag", "linkname", "link", "target")], ["hello.txt" if k in ("linkname", "target") else {"typeflag": "hardlink", "link": "hard"}[k] for k in ("typeflag", "linkname", "link", "target")])
                have = {n: {k: self.text(x) for k, x in v["xattrs"].items()} for n, (v, _) in files.items() if "xattrs" in v}
                want = {n: {k: x.encode() for k, x in v.items()} for n, v in {**MADE.XATTRS, "docs/second": MADE.XATTRS["hello.txt"]}.items()}
                self.assertEqual(have, want)
                self.assertEqual(self.data(path), MADE.FILES)
                for n in ("docs/a hundred.txt", "docs/deep/sparse", "docs/noise.bin", "docs/second", "empty"):
                    got = self.same("get", "%s#ns+erofs:/%s" % (path, n.replace(" ", "%20")), "--bytes").stdout
                    self.assertEqual(got, MADE.FILES.get(n, b"hello\n"))
                self.assertEqual(self.same("get", path + "#ns+erofs:/pieces.json#ns+json:/pieces/3", "--bytes").stdout, b"3")

    def text(self, v):
        """Bytes in a dump are written in base 64."""
        return base64.b64decode(v + "=" * (-len(v) % 4))

    def tree(self):
        rng = random.Random(5)
        words = [rng.randbytes(rng.randrange(2, 9)).hex().encode() for _ in range(3000)]
        prose = lambda n: b" ".join(rng.choice(words) for _ in range(n))
        data = {"d/%d.bin" % i: rng.randbytes(n) if i % 3 else prose(n // 8) for i, n in ((i, rng.choice((0, 30, 100, 900, 4096, 5000, 9000))) for i in range(300))}
        shared = prose(20000)
        data.update({"d/a b/ü": b"x", "d/a b/large": rng.randbytes(300000) + prose(60000), "d/a b/" + 250 * "n": b"long", "holes": bytes(700000) + b"middle" + bytes(400000)})
        # The same bytes at another place of a block.
        data.update({"shared": shared, "shared again": b"other" + shared[1000:] + b"end", "zeros": bytes(3 << 20), "same": b"text " * 60000, "d/4096": prose(3000)[:4096], "d/8192": prose(3000)[:8192]})
        return data

    def layouts(self, *layouts, alone=False, large=False):
        """With `alone`, fsck.erofs 1.9 is wrong itself: files of zeros in chunks are empty, and ends of files in the metabox are read elsewhere. Then only the source counts. `large`: only the large files."""
        data = {n: b for n, b in self.tree().items() if not large or len(b) > 100000}
        top = os.path.join(self.dir, "in")
        for name, b in data.items():
            path = os.path.join(top, name)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as f:
                f.write(b)
        os.symlink("d/" + "x" * 300, os.path.join(top, "far"))
        rng = random.Random(8)
        ranges = {n: [(at, 700) for at in (rng.randrange(len(data[n])) for _ in range(6))] for n in ("shared", "d/a b/large", "holes", "same", "shared again")}
        for title, *options in layouts:
            with self.subTest(layout=title):
                path = os.path.join(self.dir, "x.img")
                MADE.make(path, top, *options)
                _, _, got = self.compare(path, top if alone else None)
                self.assertEqual(got, data)
                # Bytes in the middle, before anything else was read.
                self.assertEqual(self.data(path, ranges), {n: [data[n][at : at + k] for at, k in r] for n, r in ranges.items()})

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_nothing_is_packed(self):
        self.layouts(("plain",), ("no ends behind inodes", "-E^inline_data"), ("long inodes", "-Eforce-inode-extended"), ("blocks of 512", "-b512"), ("no checksum", "-Enosbcrc"))

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_chunks(self):
        self.layouts(("a list of blocks", "--chunksize=4096", "-Eforce-inode-blockmap"), ("indexes", "--chunksize=4096", "-Eforce-chunk-indexes"), ("large ones", "--chunksize=65536"), ("48 bits", "--chunksize=4096", "-E48bit"), alone=True)

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_lz4(self):
        self.layouts(("compact", "-zlz4"), ("full indexes", "-zlz4hc", "-Elegacy-compress"), ("small blocks", "-zlz4", "-b1024"), ("ends behind the index", "-zlz4hc", "-Eztailpacking"), ("ends behind a full index", "-zlz4hc", "-Eztailpacking,legacy-compress"))

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_large_clusters(self):
        self.layouts(("compact", "-zlz4hc", "-C65536"), ("full indexes", "-zlz4hc", "-C65536", "-Elegacy-compress"), ("short extents", "-zlz4hc", "-C16384", "--max-extent-bytes=20000"), ("with ends", "-zlz4hc", "-C16384", "-Eztailpacking"))

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_lzma(self):
        self.layouts(("lzma", "-zlzma"), ("large clusters", "-zlzma,level=9,dictsize=1048576", "-C131072"), ("fragments", "-zlzma,dictsize=65536", "-C65536", "-Efragments"), ("other numbers", "-zlzma,lc=1,lp=2,pb=1", "-Eztailpacking"))

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_deflate_and_zstd(self):
        self.layouts(("deflate", "-zdeflate"), ("libdeflate", "-zlibdeflate,level=12", "-C65536", "-Eztailpacking"), ("zstd", "-zzstd"), ("zstd in large clusters", "-zzstd,level=19", "-C65536", "-Eztailpacking"))

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_two_at_once(self):
        self.layouts(("two", "-zlzma:lz4hc", "-C16384"), ("two in fragments", "-zzstd:lz4", "-C65536", "-Efragments"))

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_shared_parts(self):
        self.layouts(("fragments", "-zlz4hc", "-Efragments"), ("whole files", "-zlz4hc", "-Eall-fragments"), ("full indexes", "-zlz4hc", "-Efragments,legacy-compress"), ("both", "-zzstd", "-C32768", "-Eall-fragments,dedupe"))

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_the_same_bytes_once(self):
        """With small files, mkfs.erofs 1.9 writes numbers of inodes that aren't there."""
        self.layouts(("lz4", "-zlz4hc", "-Ededupe"), ("large clusters", "-zzstd", "-C32768", "-Ededupe"), large=True)

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_extents(self):
        """The index of images with 48 bits."""
        self.layouts(("48 bits", "-zzstd", "-E48bit"), ("large clusters", "-zzstd", "-E48bit", "-C65536"), ("lz4", "-zlz4hc", "-E48bit,fragments", "-C32768"), ("no dots", "-zzstd", "-E48bit,dot-omitted"), ("short extents", "-zzstd", "-E48bit", "--max-extent-bytes=8192"))

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_packed_directories_and_inodes(self):
        self.layouts(("directories", "-zlz4hc", "--zD"), ("the metabox", "-zlz4hc", "-m4096"), ("only inodes", "-zzstd", "--MZ=i", "-m4096"), ("all of it", "-zlzma:zstd", "-C65536", "--zD", "--MZ=id", "-m16384:zstd", "-Eall-fragments"), ("the metabox without compression", "--MZ=id"), alone=True)

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_attributes(self):
        """Shared ones, long beginnings of names, and more than a block of them."""
        files = {"d/%d" % i: b"%d" % i for i in range(200)}
        want = {n: {"security.selinux": "u:object_r:system_file:s0", "user.very.long.name.of.something.%d" % (i % 9): "v%d" % i, "trusted.overlay.opaque": "y"} for i, n in enumerate(files)}
        want["d/7"]["user.large"], want["d/7"]["user.larger"] = "x" * 3000, "x" * 5000
        source = MADE.tar(files, xattrs=want)
        for title, *options in (
            ("plain",), ("all shared", "-x0"), ("long beginnings", "--xattr-prefix=user.very.long.name", "--xattr-prefix=trusted.overlay."), ("in the packed file", "-zlz4", "-Efragments", "--xattr-prefix=user.very.long.name"),
            ("on the disk", "-zlz4", "-Efragments,plain-xattr-prefixes", "--xattr-prefix=user.very.long.name"), ("in the metabox", "-zlz4", "-m4096", "--xattr-prefix=user.very.long.name"),
        ):
            with self.subTest(title=title):
                path = os.path.join(self.dir, "x.img")
                MADE.make(path, source, *options)
                _, got, _, _, wrong = self.read(path)
                self.assertEqual((wrong, {n: e for n, (_, e) in got.items() if e}), ([], {}))
                have = {n: {k: x if isinstance(x, int) else self.text(x).decode() for k, x in v["xattrs"].items()} for n, (v, _) in got.items() if "xattrs" in v}
                self.assertEqual(have, {n: {k: x if len(x) <= 4096 else len(x) for k, x in v.items()} for n, v in want.items()})

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_a_large_folder(self):
        files = {"d/%05d with a name that is not short" % i: b"%d" % (i % 50) for i in range(9000)}
        path = os.path.join(self.dir, "x.img")
        MADE.make(path, MADE.tar(files))
        _, got, _, _, wrong = self.read(path)
        self.assertEqual((set(got), wrong), ({"d", *files}, []))

    @unittest.skipUnless(HAVE, "needs mkfs.erofs and fsck.erofs")
    def test_another_device(self):
        """Its blocks are read if they are behind those of the first, and are missing otherwise."""
        path, blob = os.path.join(self.dir, "x.img"), os.path.join(self.dir, "blob")
        data = {"a": b"a" * 9000, "b": bytes(range(256)) * 40}
        with open(blob, "wb"):
            pass
        MADE.make(path, MADE.tar(data), "--chunksize=4096", "--blobdev=" + blob)
        root, files, _, _, wrong = self.read(path)
        self.assertEqual((len(root["devices"]), wrong, set(files)), (1, [], {"a", "b"}))
        got = self.same("get", path + "#ns+erofs:/b", "--bytes")
        self.assertNotEqual(got.returncode, 0)
        self.assertIn(b"another device", got.stderr)
        with open(path, "rb") as f, open(blob, "rb") as g:
            first, more = f.read(), g.read()
        at = struct.unpack_from("<I", first, struct.unpack_from("<H", first, 1024 + 88)[0] * 128 + 68)[0] * 4096
        if at:
            both = self.file(first.ljust(at, b"\0") + more, "both.img")
            self.assertEqual(self.data(both), data)

    def test_features_that_nobody_knows(self):
        whole = unsummed(self.image())
        root, files, _, _, wrong = self.read(self.file(one(whole, 1024 + 80, "<I", 0x4200)))
        self.assertEqual((root["unknown_features"], files, wrong), ("0x4200", {}, ["the file system has features that this parser doesn't know: see unknown_features"]))

    def test_a_wrong_checksum(self):
        _, files, _, _, wrong = self.read(self.file(one(self.image(), 1024 + 64, "<B", 0x41)))
        self.assertEqual((len(files), wrong), (13, ["the checksum of the superblock is wrong"]))

    def test_cut_or_longer(self):
        for name in MADE.IMAGES:
            whole = self.image(name)
            for n in (1200, 5000, len(whole) - 1):
                _, _, _, _, wrong = self.read(self.file(whole[:n]))
                self.assertIn(CUT, wrong)
            self.assertEqual(self.read(self.file(whole + b"x" * 5000))[4], [])

    def test_what_is_no_erofs(self):
        whole = unsummed(self.image())
        for at, form, value in ((0, "<I", 1), (12, "<B", 8), (12, "<B", 17), (36, "<I", 0), (16, "<Q", 0), (32, "<I", 1 << 31), (90, "<B", 1)):
            self.assertNotIn(b'"block_size"', self.same("parse", self.file(one(whole, 1024 + at, form, value))).stdout, at)

    def inode(self, whole, number):
        return struct.unpack_from("<I", whole, 1024 + 40)[0] * 4096 + 32 * number

    def test_tables_that_go_wrong(self):
        whole = unsummed(self.image("erofs-lz4.img"))
        _, files, _, _, _ = self.read(self.file(whole))
        at = lambda n: self.inode(whole, files[n][0]["inode"])
        a, docs = at("docs/a hundred.txt"), at("docs")
        attributes = lambda i: 0 if i == 0 else 12 + 4 * (i - 1)
        head = lambda p: p + (64 if whole[p] & 1 else 32) + attributes(struct.unpack_from("<H", whole, p + 2)[0]) + 7 & ~7
        index = "the index of its clusters is damaged"
        names = whole.index(b"a hundred.txt")
        for title, place, form, value, want in (
            ("no such kind", a + 4, "<H", 0x7000, {"docs/a hundred.txt": ["there is no such inode"]}),
            ("no such layout", a, "<H", 0xE, {"docs/a hundred.txt": ["there is no such inode"]}),
            ("large clusters in one way only", head(a) + 4, "<H", 2, {"docs/a hundred.txt": [index]}),
            ("a name that leads elsewhere", names, "<B", 0x2F, {"docs//" + "a hundred.txt"[1:]: ["a name that can't be one: it is empty, a dot or two, or has a slash or a zero in it"]}),
            ("attributes that are too long", at("hello.txt") + 2, "<H", 0xFFFF, {"hello.txt": ["its attributes are damaged"], "docs/second": None}),
        ):
            with self.subTest(title=title):
                _, got, _, _, wrong = self.read(self.file(one(whole, place, form, value)))
                self.assertEqual(wrong, [])
                for n, e in want.items():
                    if e:
                        self.assertEqual(got[n][1], e)
        self.assertEqual(self.read(self.file(one(whole, docs + 4, "<H", 0x81A4)))[4], [])
        root = self.inode(whole, struct.unpack_from("<H", whole, 1024 + 14)[0])
        self.assertEqual(self.read(self.file(one(whole, root + 4, "<H", 0x81A4)))[4], ["the root is no directory"])

    def test_directories_without_an_end(self):
        """One of 4 GB that is a hole: it is given up soon."""
        whole = unsummed(self.image())
        docs = self.inode(whole, self.read(self.file(whole))[1]["docs"][0]["inode"])
        b = bytearray(whole)
        struct.pack_into("<H", b, docs, struct.unpack_from("<H", b, docs)[0] & ~0xE)
        struct.pack_into("<I", b, docs + 8, 0xFFFFFFFF)
        struct.pack_into("<I", b, docs + 16, 0xFFFFFFFF)
        _, files, _, _, wrong = self.read(self.file(bytes(b)))
        self.assertEqual((set(files), wrong), ({"docs", "empty", "hello.txt", "link", "pieces.json"}, ["a block of the directory is damaged"]))

    def test_damaged_files(self):
        """Any bytes changed: an answer, the same from both hosts."""
        r = random.Random(7)
        for name in MADE.IMAGES:
            whole = unsummed(self.image(name))
            for i in range(8):
                b = bytearray(whole)
                for _ in range(3):
                    b[r.choice((r.randrange(1036, 1152), r.randrange(1152, 5000))) if i % 2 else r.randrange(1152, len(b))] = r.randrange(256)
                self.same("parse", self.file(bytes(b)), "--dump", "json")

    def test_a_hunt(self):
        noise = random.Random(6).randbytes(3001)
        for name in MADE.IMAGES:
            whole = self.image(name)
            said = self.reports(self.file(noise + whole + noise))
            self.assertRegex(said, r"@3001 +erofs, sure, %d bytes" % len(whole))
            self.assertRegex(said, r"pieces.json +json, sure")
            said = self.reports(self.file(noise + whole[:9000]))
            self.assertRegex(said, r"@3001 +erofs, \w+, 9000 bytes, end claimed, cut")
        self.assertNotIn("erofs", self.reports(self.file(noise + whole[:1100] + noise)))


if __name__ == "__main__":
    unittest.main()
