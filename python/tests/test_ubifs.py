"""UBIFS beside the folder that mkfs.ubifs got: every compression, inside UBI, a journal that was never committed, a damaged index, and other damage. Both hosts have to say the same."""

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

MADE = generator("ubifs")
WHERE = os.environ.get("PATH", "") + ":/usr/sbin:/sbin"
MKFS, UBINIZE = shutil.which("mkfs.ubifs", path=WHERE), shutil.which("ubinize", path=WHERE)
PATH = os.path.join(FIXTURES, "flash", "journal.ubifs")
NO_INDEX = "the index is damaged; the files were collected from all nodes, and can be older ones"
NO_MASTER = "both copies of the master node are damaged; the files were collected from all nodes, and can be older ones"


class UbiFs(Files):
    PARSER = "ubifs"

    def data(self, path):
        """{path: bytes} of the ordinary files."""
        reg = registry()
        plugins, _ = reg.plugin_set()
        store, sources = Store(), SourceSet()
        driver = Driver(store, plugins, sources, ScanPolicy(), Config())
        span = cbor.Span(sources.add_file(store, path), 0, os.path.getsize(path))
        root, _ = reg.scanner().open(driver, reg.scanner().match_for("ubifs"), span, None)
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

    def tree(self):
        """A folder, and {path: bytes}."""
        rng = random.Random(5)
        top = os.path.join(self.dir, "in")
        data = {"d/%d.bin" % i: rng.randbytes(n) if i % 3 else b"%d " % i * (n // 3) for i, n in ((i, rng.choice((0, 30, 100, 900, 9000))) for i in range(500))}
        data.update({"d/a b/ü": b"x", "d/a b/large": rng.randbytes(300000) + b"text " * 60000, "d/a b/" + 250 * "n": b"long", "holes": bytes(700000) + b"middle" + bytes(400000), "short hole": b"a" * 5000 + bytes(9000)})
        for n, b in data.items():
            p = os.path.join(top, n)
            os.makedirs(os.path.dirname(p), exist_ok=True)
            with open(p, "wb") as f:
                f.write(b)
            os.utime(p, ns=(10**18, 1234567890987654321))
        os.symlink("../holes", os.path.join(top, "d", "link"))
        os.link(os.path.join(top, "holes"), os.path.join(top, "d", "again"))
        os.mkfifo(os.path.join(top, "d", "queue"))
        os.chmod(os.path.join(top, "d", "a b"), 0o1751)
        return top, data

    def compare(self, path, top, data):
        root, files = self.clean(path)
        want = {os.path.relpath(os.path.join(at, n), top) for at, folders, names in os.walk(top) for n in folders + names}
        self.assertEqual(set(files), want)
        for n, (v, _) in files.items():
            s = os.lstat(os.path.join(top, n))
            self.assertEqual((v["mode"], v["uid"], v["gid"], v["mtime"]), (s.st_mode & 0o7777, s.st_uid, s.st_gid, int(s.st_mtime)), n)
        self.assertEqual((files["d/link"][0]["linkname"], files["d/queue"][0]["typeflag"]), ("../holes", "fifo"))
        there = self.data(path)
        second = [n for n, (v, _) in files.items() if v["typeflag"] == "hardlink"]
        self.assertEqual([len(second), files[second[0]][0]["target"], second[0]], [1, *({"holes", "d/again"} - set(second)), second[0]])
        there["holes"] = there.pop("d/again", None) or there["holes"]
        self.assertEqual([n for n in data if there.get(n) != data[n]], [])
        return root

    def test_the_fixture(self):
        with open(PATH, "rb") as f:
            self.assertEqual(f.read(), MADE.image())
        self.steps_that_save("ubifs", PATH)
        root, files = self.clean(PATH)
        self.assertEqual({k: root[k] for k in ("version", "compression", "block_size", "erase_size", "size", "state", "journal")}, {"version": 4, "compression": "zlib", "block_size": 4096, "erase_size": 8192, "size": 131072, "state": "dirty", "journal": "replayed"})
        self.assertEqual(set(files), {*MADE.FILES, "docs", "link", "docs/null", "docs/second"})
        v = files["hello.txt"][0]
        self.assertEqual((v["mode"], v["uid"], v["gid"], v["mtime"], v["mtime_ns"], base64.b64decode(v["xattrs"]["user.note"])), (0o640, 1000, 100, MADE.NOW, 250000000, b"a note"))
        self.assertEqual((files["docs/null"][0]["rdev"], files["link"][0]["linkname"]), ([1, 3], "docs/lines.txt"))
        self.assertEqual([files["docs/second"][0][k] for k in ("typeflag", "linkname", "link", "target")], ["hardlink", "hello.txt", "hard", "hello.txt"])
        self.assertEqual(self.data(PATH), MADE.FILES)
        for n in ("docs/lines.txt", "docs/holes", "hello.txt"):
            self.assertEqual(self.same("get", "%s#ns+ubifs:/%s" % (PATH, n), "--bytes").stdout, MADE.FILES[n])
        self.assertEqual(self.same("get", PATH + "#ns+ubifs:/docs/new.json#ns+json:/one/2", "--bytes").stdout, b"3")

    def test_the_program(self):
        out = subprocess.run(["python3", os.path.join(FIXTURES, "generators", "ubifs.py"), self.dir], capture_output=True, check=True).stdout
        self.assertIn(b"journal.ubifs", out)

    def test_without_what_is_in_the_journal(self):
        path = self.file(MADE.image(journal=False))
        root, files = self.clean(path)
        self.assertEqual((root["journal"], "docs/new.json" in files), ("clean", False))
        there = self.data(path)
        self.assertEqual((there["docs/lines.txt"], there["docs/old.txt"]), (MADE.LINES, b"old\n"))

    def by_mkfs(self, compression):
        top, data = self.tree()
        path = os.path.join(self.dir, "x.ubifs")
        subprocess.run([MKFS, "-r", top, "-m", "2048", "-e", "126976", "-c", "300", "-x", compression, "-o", path], check=True, capture_output=True)
        root = self.compare(path, top, data)
        self.assertEqual((root["compression"], root["size"]), (compression, os.path.getsize(path)))
        with open(path, "rb") as f:
            whole = f.read()
        # Without the index: every node of it is damaged.
        b = bytearray(whole)
        at = b.find(b"\x31\x18\x10\x06")
        while at >= 0:
            if b[at + 20] == MADE.INDEX:
                b[at + 30] ^= 1
            at = b.find(b"\x31\x18\x10\x06", at + 8)
        broken = self.file(bytes(b), "broken.ubifs")
        _, files, _, _, wrong = self.read(broken)
        self.assertEqual((wrong, [e for _, e in files.values() if e], set(files)), ([NO_INDEX], [], set(self.read(path)[1])))
        there = self.data(broken)
        self.assertEqual([n for n in data if n in there and there[n] != data[n]], [])
        return path, top, data

    @unittest.skipUnless(MKFS, "needs mkfs.ubifs")
    def test_lzo(self):
        self.by_mkfs("lzo")

    @unittest.skipUnless(MKFS, "needs mkfs.ubifs")
    def test_zlib(self):
        self.by_mkfs("zlib")

    @unittest.skipUnless(MKFS, "needs mkfs.ubifs")
    def test_nothing_is_packed(self):
        self.by_mkfs("none")

    @unittest.skipUnless(MKFS and UBINIZE, "needs mkfs.ubifs and ubinize")
    def test_zstd_and_inside_ubi(self):
        path, _, data = self.by_mkfs("zstd")
        ini, chip = self.file(b"[a]\nmode=ubi\nimage=%s\nvol_id=0\nvol_size=20MiB\nvol_type=dynamic\nvol_name=rootfs\nvol_flags=autoresize\n" % path.encode(), "a.ini"), os.path.join(self.dir, "x.ubi")
        subprocess.run([UBINIZE, "-o", chip, "-p", "128KiB", "-m", "2048", ini], check=True, capture_output=True)
        for n in ("d/a b/large", "holes", "d/3.bin"):
            got = self.same("get", "%s#dev+ubi:/?id.name=rootfs#ns+ubifs:/%s" % (chip, n.replace(" ", "%20")), "--bytes")
            self.assertEqual(got.stdout, data[n], (n, got.stderr))

    def test_older_and_damaged(self):
        whole = MADE.image()

        def without(*gone):
            return self.file(b"".join(b"\xff" * 8192 if i in gone else whole[i * 8192 :][:8192] for i in range(16)))

        # One master node is enough.
        self.assertEqual(self.data(without(1)), MADE.FILES)
        self.assertEqual(self.data(without(2)), MADE.FILES)
        for gone, said in (((1, 2), NO_MASTER), ((8,), NO_INDEX)):
            path = without(*gone)
            _, files, _, _, wrong = self.read(path)
            self.assertEqual((wrong, [e for _, e in files.values() if e]), ([said], []))
            self.assertEqual(self.data(path), MADE.FILES)
        # Without the log, only what the index leads to is there.
        self.assertEqual(self.data(without(3))["docs/lines.txt"], MADE.LINES)
        # A block of files is gone: they keep their names.
        _, files, _, _, wrong = self.read(without(7))
        self.assertEqual((wrong, files["docs/holes"][1], files["docs/lines.txt"][1]), ([], ["its inode is missing or damaged"], ["the nodes with its bytes are damaged"]))
        _, files, _, _, wrong = self.read(without(6, 9))
        self.assertEqual((wrong, len(files)), (["the root directory is missing", "names in a directory are damaged"], 0))

    def test_a_tree_that_lies(self):
        """The index leads back to itself."""
        m = MADE.Image()
        m.add(6, m.inode(1, MADE.D, 160))
        k, block, at, n = m.index(8)
        node = m.node(MADE.INDEX, struct.pack("<HH", 1, 1) + struct.pack("<IIIII", 8, len(m.blocks[8]) + -len(m.blocks[8]) % 8, 48, 0, 0))
        root = (k, 8, m.put(8, node), len(node))
        m.put(3, m.node(MADE.START, struct.pack("<Q", 5)))
        _, files, _, _, wrong = self.read(self.file(m.finish(root)))
        self.assertEqual((files, wrong), ({}, [NO_INDEX]))

    def test_encrypted(self):
        """Names and bytes stay as they are, and nobody takes them for the real ones."""
        m = MADE.Image(compression=0, flags=16)
        for n in (m.inode(1, MADE.D, 160, 3), m.name(1, "safe", 65), m.inode(65, MADE.D, 160, 2, flags=0x41), m.name(65, b"\0/\x80\xff", 66), m.inode(66, MADE.F, 100, flags=0x41), m.data(66, 0, b"?" * 112, False)):
            m.add(6, n)
        root = m.index(8)
        m.put(3, m.node(MADE.START, struct.pack("<Q", 5)))
        path = self.file(m.finish(root))
        root, files = self.clean(path)
        self.assertEqual((root["features"], [(v["typeflag"], v["encrypted"]) for v, _ in files.values()], list(self.data(path).values())), (["encryption"], [("directory", True), ("regular", True)], [None]))

    def test_cut(self):
        whole = MADE.image()
        for n in (4095, 4096, 9000, 20000, 60000, 70000, 80000, len(whole) - 1):
            with self.subTest(n=n):
                _, files, _, _, wrong = self.read(self.file(whole[:n]))
                self.assertIn("the disk ends before the file system does", wrong)
                self.assertLessEqual(set(files), {*MADE.FILES, "docs", "link", "docs/null", "docs/second", "docs/old.txt"})
        self.assertEqual(self.data(self.file(whole + b"x" * 5000)), MADE.FILES)

    def test_damage(self):
        whole = MADE.image()
        r = random.Random(8)
        for i in range(10):
            b = bytearray(whole)
            for _ in range(3):
                at = r.randrange(len(b))
                b[at] = r.randrange(256)
                # With a right checksum, so that a reader believes it.
                node = b.rfind(b"\x31\x18\x10\x06", 0, at)
                n = struct.unpack_from("<I", b, node + 16)[0]
                if i % 2 and at < node + n < node + 5000:
                    b[node : node + n] = MADE.seal(bytes(b[node : node + n]))
            self.same("parse", self.file(bytes(b)), "--dump", "json")

    def test_a_hunt(self):
        noise = random.Random(6).randbytes(3001)
        whole = MADE.image()
        said = self.reports(self.file(noise + whole + noise))
        self.assertRegex(said, r"@3001 +ubifs, sure, %d bytes" % len(whole))
        self.assertRegex(said, r"new.json +json, sure")
        self.assertEqual(said.count(" ubifs"), 1)
        self.assertRegex(self.reports(self.file(noise + whole[:70000])), r"@3001 +ubifs")


if __name__ == "__main__":
    unittest.main()
