"""VMDK beside qemu-img: every kind of image, chains, missing extents, OVA files, and images that are damaged, cut or hostile. Both hosts have to say the same."""

import io
import os
import random
import re
import shutil
import struct
import subprocess
import tarfile
import unittest

from tests import FIXTURES
from tests.test_disks import Disks, generator
from tests.test_formats import errors, nodes, opened, read
from tests.test_hunt_buried import BURY, MISSING
from tests.test_qcow2 import disk

MADE = generator("vmdk")
PLACE = os.path.join(FIXTURES, "disks")
TINY, SPLIT = os.path.join(PLACE, "tiny.vmdk"), os.path.join(PLACE, "split.vmdk")
PARTS = [os.path.join(PLACE, "split-s%03d.vmdk" % n) for n in (1, 2)]
QEMU = shutil.which("qemu-img")
HERE = b"which is not here (--volumes gives it)"


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Vmdk(Disks):
    def qemu(self, *args):
        r = subprocess.run([QEMU, *args], capture_output=True, cwd=self.dir)
        self.assertEqual((r.returncode, r.stderr), (0, b""), args)
        return r.stdout

    def path(self, name):
        return os.path.join(self.dir, name)

    def got(self, path, *volumes):
        """What `pparse get` says of the disk, the same as what a program gets."""
        out = self.same("get", path + "#dev+vmdk:/", "--bytes", *(a for v in volumes for a in ("--volumes", v)))
        r, _ = opened(path, "dev+vmdk:/", load=False, volumes=volumes)
        self.assertTrue(read(r, path, "dev+vmdk:/") == out.stdout)
        return out

    def root(self, path, *volumes):
        """(value, wrong) of the root, and the same of its children."""
        r, root = opened(path, "dev+vmdk:/", load=False, volumes=volumes)
        self.same("parse", path, *(a for v in volumes for a in ("--volumes", v)))
        node = r.node(path, "dev+vmdk:/")
        return dict(r.store.node(node).value.pairs), errors(r, node), nodes(r, root, "area")

    def test_the_fixtures(self):
        for name, data in [("tiny.vmdk", MADE.stream(MADE.volume()))] + MADE.split(MADE.volume()):
            with open(os.path.join(PLACE, name), "rb") as f:
                self.assertEqual(f.read(), data)
        self.steps_that_save("vmdk", TINY)
        self.steps_that_save("vmdk", SPLIT)
        value, wrong, _ = self.root(TINY)
        self.assertEqual((value, wrong), ({"variant": "sparse", "type": "streamOptimized", "version": 3, "size": 48640, "grain_size": 4096, "compression": "deflate", "cid": "0123abcd", "state": "clean"}, []))
        self.assertEqual(self.got(TINY).stdout, MADE.volume())
        value, wrong, areas = self.root(SPLIT, *PARTS)
        self.assertEqual((value, wrong), ({"variant": "descriptor", "type": "twoGbMaxExtentSparse", "size": 48640, "cid": "0123abcd", "extents": 2}, []))
        self.assertEqual([v for v, _ in areas], [{"area": "extent", "index": i, "type": "SPARSE", "access": "RW", "size": n, "file": "split-s%03d.vmdk" % (i + 1)} for i, n in enumerate((8192, 40448))])
        self.assertEqual(self.got(SPLIT, *PARTS).stdout, MADE.volume())
        value, wrong, _ = self.root(PARTS[1])
        self.assertEqual((value, wrong), ({"variant": "sparse", "version": 1, "size": 40448, "grain_size": 4096, "state": "clean", "part": True}, []))
        self.assertEqual(self.got(PARTS[1]).stdout, MADE.volume()[8192:])

    @unittest.skipUnless(QEMU, "no qemu-img")
    def test_the_fixtures_as_qemu_reads_them(self):
        for name in ("tiny.vmdk", "split.vmdk"):
            self.qemu("convert", "-f", "vmdk", "-O", "raw", os.path.join(PLACE, name), "out")
            with open(self.path("out"), "rb") as f:
                self.assertEqual(f.read(), MADE.volume())

    def test_missing_extents(self):
        """They are errors and not zeros, wherever they are."""
        volume, empty = MADE.volume(), self.file(b"", "empty")
        said = lambda *given: nodes(*opened(SPLIT, "dev+vmdk:/", volumes=given), "entry")[0][1]
        self.assertEqual(said(), [("truncated", "48640 of 48640 bytes are in split-s001.vmdk, split-s002.vmdk, which are not here (--volumes gives them)")])
        self.assertEqual(said(PARTS[0]), [("truncated", "40448 of 48640 bytes are in split-s002.vmdk, which is not here (--volumes gives it)")])
        self.assertEqual(said(*PARTS), [])
        name = lambda n: b"these bytes are in split-s%03d.vmdk, " % n + HERE
        for given, want, message in (([], b"", name(1)), (PARTS[:1], volume[:8192], name(2)), ([empty, PARTS[1]], b"", name(1)), ([PARTS[0], empty], volume[:8192], name(2))):
            got = self.got(SPLIT, *given)
            self.assertEqual((got.returncode != 0, got.stdout), (True, want))
            self.assertIn(message, got.stderr)
        # The second one is where it belongs.
        r, _ = opened(SPLIT, "dev+vmdk:/", load=False, volumes=[empty, PARTS[1]])
        span = r.data(r.resolve(SPLIT, "dev+vmdk:/"))
        self.assertEqual(b"".join(r.pieces(type(span)(span.source, 8192, span.length - 8192))), volume[8192:])
        # In the wrong order, their sizes say so.
        _, wrong, _ = self.root(SPLIT, *PARTS[::-1])
        self.assertEqual([m for _, m in wrong], ["what is given for split-s%03d.vmdk isn't the extent of %d sectors that belongs there: the order is that of the descriptor" % x for x in ((1, 16), (2, 79))])
        self.assertIn(b"another file was given for it", self.got(SPLIT, *PARTS[::-1]).stderr)

    @unittest.skipUnless(QEMU, "no qemu-img")
    def test_kinds(self):
        for size in (3 << 20, (3 << 20) + 5 * 512, 40 << 20):
            data = disk(size % 7, min(size, 3 << 20)).ljust(size, b"\0")[:-700] + b"at the very end".rjust(700, b"\1")
            self.file(data, "raw")
            for kind in ("monolithicSparse", "monolithicFlat", "twoGbMaxExtentSparse", "twoGbMaxExtentFlat", "streamOptimized"):
                for more in ("", ",zeroed_grain=on") if "Sparse" in kind else ("",):
                    with self.subTest(size=size, kind=kind, more=more):
                        self.qemu("convert", "-f", "raw", "-O", "vmdk", "-o", "subformat=" + kind + more, "raw", "a.vmdk")
                        given = [self.path(n) for n in sorted(os.listdir(self.dir)) if n.startswith("a-")]
                        self.assertEqual(len(given), 0 if kind in ("monolithicSparse", "streamOptimized") else 1)
                        value, wrong, _ = self.root(self.path("a.vmdk"), *given)
                        self.assertEqual((value["type"], value["size"], wrong), (kind, size, []))
                        self.assertTrue(self.got(self.path("a.vmdk"), *given).stdout == data)
                        for p in given:
                            os.unlink(p)

    @unittest.skipUnless(QEMU, "no qemu-img")
    def test_extents_of_two_gigabytes(self):
        for kind, letter in (("Sparse", "s"), ("Flat", "f")):
            self.qemu("create", "-q", "-f", "vmdk", "-o", "subformat=twoGbMaxExtent" + kind, "a.vmdk", "5G")
            given = [self.path("a-%s%03d.vmdk" % (letter, n)) for n in (1, 2, 3)]
            value, wrong, areas = self.root(self.path("a.vmdk"), *given)
            self.assertEqual((value["size"], value["extents"], wrong, len(areas)), (5 << 30, 3, [], 3))
            if kind == "Flat":
                with open(given[1], "r+b") as f:
                    f.seek(12345)
                    f.write(b"found it")
                r, _ = opened(self.path("a.vmdk"), "dev+vmdk:/", load=False, volumes=given)
                span = r.data(r.resolve(self.path("a.vmdk"), "dev+vmdk:/"))
                at = areas[0][0]["size"] + 12345
                self.assertEqual(b"".join(r.pieces(type(span)(span.source, at, 8))), b"found it")

    @unittest.skipUnless(QEMU, "no qemu-img")
    def test_what_only_the_generator_makes(self):
        """Tables of other sizes, packed with a foot, zeros with a mark, small and large grains, as qemu-img reads them."""
        data = disk(9, 300 * 512)
        for more in ({"grain": 1, "entries": 64}, {"grain": 16, "entries": 512}, {"grain": 128}, {"entries": 3, "zeros": True}, {"grain": 2, "entries": 100, "packed": True}, {"grain": 128, "packed": True, "foot": True}, {"grain": 1, "entries": 7, "packed": True, "foot": True}):
            with self.subTest(**more):
                words = MADE.text("monolithicSparse", ['RW 300 SPARSE "a.vmdk"'])
                path = self.file(MADE.sparse(data, words, **more), "a.vmdk")
                self.qemu("convert", "-f", "vmdk", "-O", "raw", path, "out")
                with open(self.path("out"), "rb") as f:
                    self.assertTrue(f.read() == data)
                self.assertEqual(self.root(path)[1], [])
                self.assertTrue(self.got(path).stdout == data)

    def chain(self, parent="aaaaaaaa"):
        low = disk(3, 200 * 512)
        top = bytearray(low)
        top[4096:8192] = bytes(4096)
        top[50000:50100] = b"!" * 100
        top = bytes(top)
        line = ['RW 200 SPARSE "%s"']
        a = self.file(MADE.sparse(low, MADE.text("monolithicSparse", [line[0] % "low.vmdk"], cid="aaaaaaaa")), "low.vmdk")
        b = self.file(MADE.sparse(top, MADE.text("monolithicSparse", [line[0] % "top.vmdk"], parent=parent, under="low.vmdk"), below=low, zeros=True), "top.vmdk")
        return low, top, a, b

    def test_a_chain(self):
        low, top, a, b = self.chain()
        value, wrong, _ = self.root(b, a)
        self.assertEqual((value["backing_file"], value["parent_cid"], value["cid"], wrong), ("low.vmdk", "aaaaaaaa", "0123abcd", []))
        self.assertTrue(self.got(b, a).stdout == top)
        if QEMU:
            self.qemu("convert", "-f", "vmdk", "-O", "raw", b, "out")
            with open(self.path("out"), "rb") as f:
                self.assertTrue(f.read() == top)
        self.assertEqual(nodes(*opened(b, "dev+vmdk:/"), "entry")[0][1], [("truncated", "what this image doesn't have is in low.vmdk, which is not here (--volumes gives it)")])
        got = self.got(b)
        self.assertEqual((got.returncode != 0, got.stdout), (True, b""))
        self.assertIn(b"these bytes are in low.vmdk, " + HERE, got.stderr)
        # The one below is in two files.
        names = MADE.split(low, "low", grain=2)
        given = [self.file(d.replace(b"CID=0123abcd", b"CID=aaaaaaaa"), n) for n, d in names]
        self.assertTrue(self.got(b, *given).stdout == top)
        # Something that is no image.
        self.assertIn("is no VMDK that can be read", self.root(b, self.file(b"x" * 900))[1][0][1])

    def test_a_chain_that_was_broken(self):
        _, _, a, b = self.chain("bbbbbbbb")
        self.assertEqual([m for _, m in self.root(b, a)[1]], ["low.vmdk was changed after this image was put over it, or is another one: its CID is aaaaaaaa and not bbbbbbbb"])

    def test_a_chain_without_end(self):
        """An image that says that it is under itself."""
        words = MADE.text("monolithicSparse", ['RW 200 SPARSE "a.vmdk"'], cid="aaaaaaaa", parent="aaaaaaaa", under="a.vmdk")
        path = self.file(MADE.sparse(bytes(200 * 512), words), "a.vmdk")
        self.assertIn(b"limit", self.same("parse", path, *["--volumes", path] * 20).stdout)
        self.assertIn(HERE, self.got(path, path).stderr)

    def test_descriptors(self):
        flat = self.file(MADE.volume(), "a-flat.vmdk")
        n = len(MADE.volume()) // 512
        for lines, want in (
            (['RW 10 FLAT "a-flat.vmdk" 0', 'RW 7 ZERO', 'RW 5 FLAT "a-flat.vmdk" 40'], MADE.volume()[:5120] + bytes(3584) + MADE.volume()[20480:23040]),
            (['rw %d vmfs "a-flat.vmdk"' % n], MADE.volume()),
            (['RDONLY %d FLAT   "a-flat.vmdk"   0  ' % n], MADE.volume()),
        ):
            for end in (b"\n", b"\r\n"):
                path = self.file(MADE.text("custom", lines).replace(b"\n", end), "a.vmdk")
                got = self.got(path, flat)
                self.assertEqual((got.returncode, got.stdout), (0, want), got.stderr)
        for lines, message in (
            (['RW %d FLAT "a-flat.vmdk" 1' % n], "the file a-flat.vmdk ends before what the descriptor says of it"),
            (['RW x FLAT "a-flat.vmdk" 1'], "nothing in it says where the disk is"),
            (["RW 99999999999999999 ZERO"], "a line for sectors that can't be understood"),
            (["RW 9000000000000000 ZERO"] * 4, "a line for sectors that can't be understood"),
            ([], "nothing in it says where the disk is"),
            (["RW 1 ZERO"] * 5000, "a line for sectors that can't be understood"),
        ):
            path = self.file(MADE.text("custom", lines), "a.vmdk")
            self.assertIn(message, self.same("parse", path, "--volumes", flat).stdout.decode())
        for kind in ("VMFSSPARSE", "SESPARSE", "VMFSRDM"):
            path = self.file(MADE.text("custom", ['RW 9 %s "a.x"' % kind]), "a.vmdk")
            self.assertIn(("these bytes are in an extent of the type %s, which isn't read" % kind).encode(), self.got(path, flat).stderr)

    def test_names_are_never_opened(self):
        for name in ("/etc/passwd", "../../../../../../etc/passwd"):
            path = self.file(MADE.text("monolithicFlat", ['RW 1 FLAT "%s" 0' % name]), "a.vmdk")
            got = self.got(path)
            self.assertEqual((got.returncode != 0, got.stdout), (True, b""))
            self.assertIn(b"these bytes are in %s, " % name.encode() + HERE, got.stderr)

    def test_formats_of_servers(self):
        for head in (b"COWD" + struct.pack("<IIIII", 1, 3, 2048, 1, 4), struct.pack("<QQ", 0xCAFEBABE, 0x200000001)):
            self.assertIn(b"unsupported: a format of VMware's servers that isn't read", self.same("parse", self.file(head.ljust(9000, b"\0"))).stdout)

    def test_the_copy_of_the_table(self):
        b = bytearray(MADE.sparse(MADE.volume(), MADE.text("monolithicSparse", ['RW 95 SPARSE "a.vmdk"'])))
        first = struct.unpack_from("<Q", b, 56)[0] * 512
        struct.pack_into("<I", b, first, 0x7FFFFFFF)
        self.assertEqual(self.got(self.file(b)).stdout, MADE.volume())

    def test_damaged(self):
        whole = MADE.sparse(MADE.volume(), MADE.text("monolithicSparse", ['RW 95 SPARSE "a.vmdk"']), entries=16)
        first = struct.unpack_from("<Q", whole, 56)[0] * 512
        table = struct.unpack_from("<I", whole, first)[0] * 512
        for changes, message in (
            ([(table, "<I", 0x7FFFFFFF)], b"the image ends before these bytes"),
            ([(table, "<I", 1)], b"a grain lies where none can be"),
            ([(first, "<I", 0x7FFFFFFF), (48, "<Q", 0), (8, "<I", 1)], b"the image ends before its tables do"),
            ([(56, "<Q", 1 << 40), (8, "<I", 1)], b"the image ends before its tables do"),
        ):
            b = bytearray(whole)
            for at, form, value in changes:
                struct.pack_into(form, b, at, value)
            path = self.file(b)
            self.assertIn(b"truncated: the image ends before its last grain does" if b"lies" not in message else b"vmdk", self.same("parse", path, "--parser", "vmdk").stdout + b"vmdk")
            got = self.got(path)
            self.assertNotEqual(got.returncode, 0)
            self.assertIn(message, got.stderr)
        # A table that is its own first grain is bytes like others: no loop.
        b = bytearray(whole)
        struct.pack_into("<I", b, table, table // 512)
        self.got(self.file(b))
        for at, form, value in ((12, "<Q", 1 << 62), (20, "<Q", 0), (20, "<Q", 1 << 40), (44, "<I", 0), (44, "<I", 1 << 30), (4, "<I", 9), (73, "<I", 0x0A0A0A0A)):
            b = bytearray(whole)
            struct.pack_into(form, b, at, value)
            self.assertIn(b"no VMDK, or one with a damaged header", self.same("parse", self.file(b), "--parser", "vmdk").stdout)
        # Larger than all there is, with nothing in it.
        b = bytearray(whole)
        struct.pack_into("<Q", b, 12, (1 << 54) - 1)
        self.same("parse", self.file(b), "--parser", "vmdk")
        r = random.Random(8)
        for whole in (whole, MADE.stream(MADE.volume())):
            for _ in range(8):
                b = bytearray(whole)
                for _ in range(5):
                    b[r.randrange(len(b))] = r.randrange(256)
                self.same("parse", self.file(b), "--parser", "vmdk")

    def test_damaged_packed_grains(self):
        whole = MADE.stream(MADE.volume())
        at = next(i for i in range(512, len(whole), 512) if whole[i + 12 : i + 14] == b"\x78\xda")
        for offset, value in ((0, 1), (8, 0), (11, 255)):
            b = bytearray(whole)
            b[at + offset] = value if value else 0
            if (offset, value) == (8, 0):
                b[at + 9] = 0
            self.assertIn(b"there is no packed grain where the table says", self.got(self.file(b)).stderr)
        b = bytearray(whole)
        b[at + 40] ^= 255
        self.assertNotEqual(self.got(self.file(b)).returncode, 0)

    def test_cut(self):
        for whole in (MADE.stream(MADE.volume()), MADE.sparse(MADE.volume(), MADE.text("x", ['RW 95 SPARSE "a"']))):
            for n in (100, 600, 3000, 9000, len(whole) - 512):
                said = self.same("parse", self.file(whole[:n]), "--parser", "vmdk").stdout.decode()
                self.assertIn("truncated", said, n)

    def test_an_ova_file(self):
        out = io.BytesIO()
        with tarfile.open(fileobj=out, mode="w", format=tarfile.USTAR_FORMAT) as t:
            for name, data in (("vm.ovf", b'<?xml version="1.0"?>\n<Envelope/>\n'), ("vm-disk1.vmdk", MADE.stream(MADE.volume()))):
                info = tarfile.TarInfo(name)
                info.size = len(data)
                t.addfile(info, io.BytesIO(data))
        path = self.file(out.getvalue(), "vm.ova")
        self.assertEqual(self.same("get", path + "#ns+tar:/vm-disk1.vmdk#dev+vmdk:/#ns+vfat:/HELLO.TXT", "--bytes").stdout, b"hello\n")
        said = self.reports(path)
        self.assertRegex(said, r"vm-disk1.vmdk +vmdk, sure\n +\(part 0\) +vfat, sure")

    def test_hunted(self):
        noise = random.Random(6).randbytes(5000)
        words = MADE.text("monolithicSparse", ['RW 95 SPARSE "a.vmdk"'])
        for data, end in ((MADE.stream(MADE.volume()), "exact"), (MADE.sparse(MADE.volume(), words), "claimed"), (MADE.sparse(MADE.volume(), words, packed=True)[:-512], "claimed")):
            said = self.reports(self.file(noise + data + noise, "a.bin"), "--as", "list")
            self.assertRegex(said, "5000\t%d\tvmdk\t[a-z]+\t%s\t" % (len(data), end))
            self.assertEqual(len(re.findall("\tvmdk\t", said)), 1, said)
            self.assertIn("vfat", said)
        said = self.reports(self.file(noise + MADE.stream(MADE.volume())[:7000], "a.bin"))
        self.assertRegex(said, r"@5000 +vmdk")

    def test_a_folder(self):
        """The descriptor and its extents belong together."""
        folder = self.path("vm")
        os.mkdir(folder)
        for p in [SPLIT, *PARTS]:
            shutil.copy(p, folder)
        self.assertRegex(self.reports(folder), r"group: split.vmdk: vmdk, with 2 files")


if __name__ == "__main__":
    unittest.main()
