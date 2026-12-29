"""QCOW2 and QCOW beside qemu-img: every kind of cluster, chains of images, snapshots, and images that are damaged, cut or hostile. Both hosts have to say the same."""

import os
import random
import shutil
import struct
import subprocess
import unittest

from tests import FIXTURES
from tests.test_disks import Disks, generator
from tests.test_formats import nodes, opened, read
from tests.test_hunt_buried import BURY, MISSING

MADE = generator("qcow2")
FIXTURE = os.path.join(FIXTURES, "disks", "tiny.qcow2")
QEMU = shutil.which("qemu-img")
KB = 1024
#: (format, options, packed)
KINDS = [("qcow2", "compat=%s,cluster_size=%d" % (v, c), packed) for v in ("0.10", "1.1") for c in (512, 4 * KB, 64 * KB) for packed in (False, True)]
KINDS += [("qcow2", "compat=1.1,compression_type=zstd,cluster_size=%d" % c, True) for c in (4 * KB, 64 * KB)]
KINDS += [("qcow2", "extended_l2=on,cluster_size=%d" % c, packed) for c in (16 * KB, 64 * KB) for packed in (False, True)]
KINDS += [("qcow2", "cluster_size=2M", False), ("qcow2", "refcount_bits=1,cluster_size=4096", False), ("qcow2", "refcount_bits=64,cluster_size=4096", False), ("qcow", "", False)]


def disk(seed=1, size=3 * 1024 * KB + 5 * 512):
    """Text, noise and nothing, in pieces of all sizes."""
    r, out = random.Random(seed), bytearray()
    while len(out) < size:
        n = r.choice((512, 3 * KB, 20 * KB, 130 * KB))
        out += r.choice((bytes(n), r.randbytes(n), b"some text that is packed well %d\n" % r.randrange(99) * (n // 30)))
    return bytes(out[:size])


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Qcow2(Disks):
    def qemu(self, *args):
        r = subprocess.run([QEMU, *args], capture_output=True, cwd=self.dir)
        self.assertEqual((r.returncode, r.stderr), (0, b""), args)
        return r.stdout

    def made(self, data, name="a.qcow2", kind="qcow2", options="", *more):
        """An image of the data that qemu-img wrote."""
        self.file(data, name + ".raw")
        self.qemu("convert", "-f", "raw", "-O", kind, *(["-o", options] if options else []), *more, name + ".raw", name)
        return os.path.join(self.dir, name)

    def bytes_of(self, path, query=""):
        return self.same("get", path + "#dev+qcow2:/" + query, "--bytes").stdout

    def given(self, path, *volumes, query=""):
        r, _ = opened(path, "dev+qcow2:/", load=False, volumes=volumes)
        data = read(r, path, "dev+qcow2:/" + query)
        self.assertTrue(self.same("get", path + "#dev+qcow2:/" + query, "--bytes", *(a for v in volumes for a in ("--volumes", v))).stdout == data, "the option gives the same")
        return data

    def test_the_fixture(self):
        with open(FIXTURE, "rb") as f:
            self.assertEqual(f.read(), MADE.tiny())
        self.steps_that_save("qcow2", FIXTURE)
        root, entries = self.nodes(FIXTURE, "entry")
        self.assertEqual(root, {"variant": "qcow2", "version": 3, "size": 48640, "cluster_size": 512, "compression": "deflate", "state": "clean", "features": ["lazy-refcounts"], "snapshots": 1})
        self.assertEqual([(v, e) for _, _, v, e in entries], [({"index": 0, "size": 48640}, []), ({"index": 1, "id": "1", "name": "before ☃", "size": 48640, "crtime": MADE.SECONDS, "crtime_ns": 500}, [])])
        for query, want in (("", MADE.volume()), ("?id.index=0", MADE.volume()), ("?id.index=1", MADE.earlier()), ("?id.name=before%20%E2%98%83", MADE.earlier())):
            self.assertEqual(self.bytes_of(FIXTURE, query), want, query)
        self.assertEqual(self.same("get", FIXTURE + "#dev+qcow2:/?id.index=1#ns+vfat:/HELLO.TXT", "--bytes").stdout, b"HELLO\n")

    @unittest.skipUnless(QEMU, "no qemu-img")
    def test_the_fixture_as_qemu_reads_it(self):
        for version in (2, 3):
            path = self.file(MADE.make(MADE.volume(), MADE.earlier(), version), "%d.qcow2" % version)
            self.qemu("check", path)
            for query, more in (("", []), ("?id.index=1", ["-l", "snapshot.id=1"])):
                self.qemu("convert", *more, "-O", "raw", path, "out")
                with open(os.path.join(self.dir, "out"), "rb") as f:
                    self.assertEqual(self.bytes_of(path, query), f.read())

    def kinds(self, part):
        if not QEMU:
            self.skipTest("no qemu-img")
        data = disk()
        for i, (kind, options, packed) in list(enumerate(KINDS))[part::4]:
            with self.subTest(kind=kind, options=options, packed=packed):
                path = self.made(data, "%d.img" % i, kind, options, *(["-c"] if packed else []))
                have = self.bytes_of(path)
                self.assertTrue(have == data, len(have))
                self.assertEqual([e for *_, e in self.nodes(path)[1] if e], [])
                os.unlink(path)

    def test_kinds_1(self):
        self.kinds(0)

    def test_kinds_2(self):
        self.kinds(1)

    def test_kinds_3(self):
        self.kinds(2)

    def test_kinds_4(self):
        self.kinds(3)

    @unittest.skipUnless(QEMU, "no qemu-img")
    def test_packed_in_version_1(self):
        data = disk(7)
        for bits in (9, 12, 16):
            path = self.file(MADE.first(data, bits), "a.qcow")
            self.qemu("convert", "-f", "qcow", "-O", "raw", path, "out")
            with open(os.path.join(self.dir, "out"), "rb") as f:
                self.assertTrue(f.read() == data, bits)
            self.assertTrue(self.bytes_of(path) == data, bits)

    @unittest.skipUnless(QEMU, "no qemu-img")
    def test_snapshots(self):
        path = self.made(disk(2), options="cluster_size=4096")
        self.qemu("snapshot", "-c", "first", path)
        self.qemu("resize", path, "8M")
        self.qemu("snapshot", "-c", "second", path)
        root, entries = self.nodes(path, "entry")
        self.assertEqual((root["snapshots"], [(v["index"], v.get("name"), v["size"]) for _, _, v, _ in entries]), (2, [(0, None, 8 << 20), (1, "first", len(disk(2))), (2, "second", 8 << 20)]))
        self.assertTrue(self.bytes_of(path, "?id.name=first") == disk(2))
        self.assertTrue(self.bytes_of(path, "?id.index=2") == disk(2).ljust(8 << 20, b"\0"))

    @unittest.skipUnless(QEMU, "no qemu-img")
    def test_a_chain(self):
        base, r = disk(3, 1 << 20), random.Random(4)
        middle = bytearray(base.ljust(2 << 20, b"\0"))
        for _ in range(9):
            at = r.randrange(len(middle) - 9000)
            middle[at : at + 9000] = r.randbytes(9000)
        top = bytearray(middle)
        # What is zero above isn't what is below.
        top[100 * KB : 300 * KB] = bytes(200 * KB)
        top[1500 * KB : 1501 * KB] = r.randbytes(KB)
        low = self.file(base, "base.raw")
        for options in ("cluster_size=4096", "extended_l2=on", "compat=0.10"):
            with self.subTest(options=options):
                self.file(middle, "middle.raw"), self.file(top, "top.raw")
                for name, under, form in (("middle", "base.raw", "raw"), ("top", "middle.qcow2", "qcow2")):
                    # An empty image over the disk as it should be, which gets what is different when it is put over another.
                    self.qemu("create", "-q", "-f", "qcow2", "-o", options, "-b", name + ".raw", "-F", "raw", name + ".qcow2")
                    self.qemu("rebase", "-b", under, "-F", form, name + ".qcow2")
                a, b = (os.path.join(self.dir, n) for n in ("top.qcow2", "middle.qcow2"))
                self.assertTrue(self.given(a, b, low) == bytes(top))
                self.assertTrue(self.given(b, low) == bytes(middle))
                root, _ = self.nodes(a)
                self.assertEqual((root["backing_file"], root["backing_format"]), ("middle.qcow2", "qcow2"))
                # Without what is under it, these bytes are missing and not zero. What is in the image can be read.
                got = self.same("get", a + "#dev+qcow2:/", "--bytes")
                self.assertNotEqual(got.returncode, 0)
                self.assertIn(b"middle.qcow2, which is not here", got.stderr)
                r, _ = opened(a, "dev+qcow2:/", load=False, volumes=[b])
                span = r.data(r.resolve(a, "dev+qcow2:/"))
                done = sum(map(len, r.pieces(span)))
                self.assertLess(done, len(top))
                self.assertIn("base.raw, which is not here", str(r.why_short(type(span)(span.source, done, span.length - done))))

    @unittest.skipUnless(QEMU, "no qemu-img")
    def test_a_name_that_leads_out_is_only_said(self):
        for name in ("/etc/passwd", "../../../../../../../etc/passwd", "json:{\"file.filename\": \"/etc/passwd\"}"):
            path = os.path.join(self.dir, "a.qcow2")
            self.qemu("create", "-q", "-u", "-f", "qcow2", "-b", name, "-F", "raw", path, "1M")
            self.assertEqual(self.nodes(path)[0]["backing_file"], name)
            got = self.same("get", path + "#dev+qcow2:/", "--bytes")
            self.assertEqual((got.returncode != 0, got.stdout), (True, b""))
            self.assertIn(b"which is not here", got.stderr)

    @unittest.skipUnless(QEMU, "no qemu-img")
    def test_clusters_in_a_file_of_their_own(self):
        data = disk(5)
        path = self.made(data, options="data_file=a.data,cluster_size=4096")
        root, _ = self.nodes(path)
        self.assertEqual((root["data_file"], root["features"]), ("a.data", ["data-file"]))
        self.assertTrue(self.given(path, os.path.join(self.dir, "a.data")) == data)
        self.assertIn(b"a.data, which is not here", self.same("get", path + "#dev+qcow2:/", "--bytes").stderr)

    @unittest.skipUnless(QEMU, "no qemu-img")
    def test_encrypted(self):
        path = os.path.join(self.dir, "a.qcow2")
        self.qemu("create", "-q", "--object", "secret,id=s,data=abc", "-f", "qcow2", "-o", "encrypt.format=luks,encrypt.key-secret=s,encrypt.iter-time=10", path, "1M")
        rows = self.same("parse", path).stdout.decode()
        self.assertIn("unsupported: the disk is encrypted", rows)
        self.assertEqual(self.nodes(path), (dict(self.nodes(path)[0], encryption="luks"), []))

    def damaged(self, *changes):
        """The fixture with other numbers in it: (offset, form, value)."""
        b = bytearray(MADE.tiny())
        for at, form, value in changes:
            struct.pack_into(form, b, at, value)
        return self.file(b)

    def test_damaged(self):
        with open(FIXTURE, "rb") as f:
            b = f.read()
        l1 = struct.unpack_from(">Q", b, 40)[0]
        l2 = struct.unpack_from(">Q", b, l1)[0] & MADE.COPIED - 1
        # In the header: what is said in the root, and nothing of the disk is there.
        for at, form, value, message in (
            (36, ">I", 1, "the table of the first level"),
            (36, ">I", 0xFFFFFFFF, "the table of the first level"),
            (40, ">Q", 777, "the table of the first level"),
            (24, ">Q", (1 << 64) - 1, "the table of the first level"),
            (72, ">Q", 1 << 40, "something that isn't known here"),
            (32, ">I", 1, "the disk is encrypted"),
        ):
            path = self.damaged((at, form, value))
            self.assertIn(message, self.same("parse", path).stdout.decode())
            self.assertEqual(self.nodes(path)[1], [])
        self.assertIn(b"clusters of a size", self.same("parse", self.damaged((20, ">I", 40)), "--parser", "qcow2").stdout)
        for bit, message in ((1, None), (2, "marked as corrupt")):
            path = self.damaged((72, ">Q", bit))
            self.assertEqual((self.nodes(path)[0]["state"], self.bytes_of(path) == MADE.volume()), ("dirty", True))
            self.assertEqual("marked as corrupt" in self.same("parse", path).stdout.decode(), message is not None)
        # In the tables: these bytes can't be read, and the others can.
        for at, value, message in (
            (l1, l1, b"a table lies where none can be"),
            (l1, 512 * 0 + 256 * 512 * 512, b"ends before"),
            (l1, 700, None),
            (l2, 1 << 50, b"ends before"),
            (l2, MADE.PACKED | 1 << 50, b"ends before"),
        ):
            path = self.damaged((at, ">Q", value))
            got = self.same("get", path + "#dev+qcow2:/", "--bytes")
            if message:
                self.assertNotEqual(got.returncode, 0, (at, value))
                self.assertIn(message, got.stderr)
            self.assertEqual(self.bytes_of(path, "?id.index=1"), MADE.earlier())
        # A table that is its own cluster is bytes like others: no loop.
        self.bytes_of(self.damaged((l2, ">Q", l2)))
        for count in (2, 0xFFFFFFFF):
            path = self.damaged((60, ">I", count))
            self.assertIn("the list of snapshots is damaged", self.same("parse", path).stdout.decode())
            self.assertEqual(len(self.nodes(path, "entry")[1]), 2)
            self.assertEqual(self.bytes_of(path), MADE.volume())

    def test_cut(self):
        whole = MADE.tiny()
        for n in (30, 60, 100, 600, 2000, 2060, 4000, 7000, len(whole) - 700):
            path = self.file(whole[:n])
            said = self.same("parse", path, "--parser", "qcow2").stdout.decode()
            self.assertIn("truncated", said, n)

    def test_hunted(self):
        noise = random.Random(6).randbytes(5000)
        for version in (2, 3):
            data = MADE.make(MADE.volume(), MADE.earlier(), version)
            said = self.reports(self.file(noise + data + noise, "a.bin"), "--as", "list")
            self.assertRegex(said, "5000\t%d\tqcow2\t" % len(data))
            self.assertIn("before ☃", said)

    @unittest.skipUnless(QEMU, "no qemu-img")
    def test_hunted_version_1(self):
        path = self.made(MADE.volume(), "a.img", "qcow")
        with open(path, "rb") as f:
            said = self.reports(self.file(bytes(5000) + f.read(), "a.bin"))
        self.assertRegex(said, r"@5000 +qcow2 \(qcow\)")
        self.assertIn("vfat", said)


if __name__ == "__main__":
    unittest.main()
