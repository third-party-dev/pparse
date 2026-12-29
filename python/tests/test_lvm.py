"""LVM: volumes with one disk and with all of them, copies, old metadata, and texts that are damaged or hostile. Both hosts have to say the same.

What LVM 2.03.31 itself says of the same disks is in docs/formats/FORMAT-lvm.md: it needs a virtual machine, so no test runs it."""

import os
import random
import unittest

from tests import FIXTURES
from tests.test_disks import Disks, generator
from tests.test_formats import errors, nodes, opened, read
from tests.test_hunt_buried import BURY, MISSING

MADE = generator("lvm")
A, B = (os.path.join(FIXTURES, "disks", "lvm-%s.img" % x) for x in "ab")
ID_A, ID_B = MADE.uid("diskA"), MADE.uid("diskB")


class Lvm(Disks):
    def files(self, disks):
        return [self.file(d, "%d.img" % i) for i, d in enumerate(disks)]

    def bytes_of(self, path, name, driver="lvm"):
        return self.same("get", "%s#dev+lvm:/?id.name=%s" % (path, name), "--bytes")

    def given(self, path, *volumes):
        """(errors of the root, {name: (value, errors, bytes)}) with other volumes beside it."""
        r, root = opened(path, "dev+lvm:/", load=False, volumes=volumes)
        r.node(path, "dev+lvm:/")
        out = {}
        for v, e in nodes(r, root, "entry"):
            data = None
            if v.get("complete") and v.get("visible", True) and not e:
                data = read(r, path, "dev+lvm:/?id.uuid=" + v["uuid"])
            out[v["name"]] = v, e, data
        return errors(r, root), out

    def test_the_fixtures(self):
        for path, want in zip((A, B), MADE.group().write()):
            with open(path, "rb") as f:
                self.assertEqual(f.read(), want)
        root, entries = self.nodes(A, "entry")
        history = root.pop("history")
        self.assertEqual(root, {"uuid": ID_A, "size": os.path.getsize(A), "group": "laptop", "group_uuid": MADE.uid("group"), "seqno": 3, "extent_size": 4096, "volumes": [ID_A, ID_B], "missing": [ID_B]})
        self.assertEqual([(h["seqno"], h["time"], h["description"]) for h in history], [(2, MADE.TIME + 2, "Write from lvcreate -n home."), (1, MADE.TIME + 1, "Write from lvcreate -n root.")])
        self.assertEqual([(v["index"], v["name"], v["size"], v["type"], v["complete"]) for _, _, v, _ in entries], [(1, "laptop/root", 49152, "linear", True), (2, "laptop/home", 65536, "linear", False), (3, "laptop/fast", 16384, "striped", False)])
        self.assertEqual([len(e) for *_, e in entries], [0, 1, 1])
        self.assertEqual(entries[0][1][1:], [MADE.START, 49152])
        root = MADE.contents()["root"]
        for key in ("id.index=1", "id.name=laptop/root", "id.uuid=" + MADE.uid("volumeroot")):
            self.assertEqual(self.same("get", A + "#dev+lvm:/?" + key, "--bytes").stdout, root, key)

    def test_steps_that_save_a(self):
        self.steps_that_save("lvm", A)

    def test_steps_that_save_b(self):
        self.steps_that_save("lvm", B)

    def test_what_is_missing_is_no_zero(self):
        for path, uuid in ((A, ID_B), (B, ID_A)):
            got = self.bytes_of(path, "laptop/fast")
            self.assertNotEqual(got.returncode, 0)
            self.assertIn(("these bytes are on the volume %s, which is not here" % uuid).encode(), got.stderr)
        # The file system begins on B, so it opens, and its files on B can be read.
        self.assertEqual(self.same("get", B + "#dev+lvm:/?id.name=laptop/home#ns+vfat:/HELLO.TXT", "--bytes").stdout, b"hello\n")

    def test_both(self):
        want = {"laptop/" + k: v for k, v in MADE.contents().items()}
        for paths in ((A, B), (B, A)):
            wrong, have = self.given(*paths)
            self.assertEqual((wrong, {n: d for n, (_, _, d) in have.items()}), ([], want))

    def test_on_one_disk(self):
        """Linear in one piece and in several, and striped, with an ext4 on each."""
        data = MADE.image("ext4.img")
        n = len(data) // MADE.EXTENT
        for stripe in (512, 4096):
            g = MADE.Group((4 * n,))
            g.add("one", data, (n, [(0, 3)]))
            g.add("many", data, *[(1, [(0, 4 * n - 1 - i)]) for i in range(n)])
            g.add("striped", data, (n, [(0, n + 3), (0, n + n // 2 + 3)], stripe))
            (path,) = self.files(g.write())
            root, entries = self.nodes(path, "entry")
            self.assertEqual([(v["complete"], e) for _, _, v, e in entries], [(True, [])] * 3)
            self.assertNotIn("missing", root)
            for name in ("one", "many", "striped"):
                self.assertTrue(self.bytes_of(path, "laptop/" + name).stdout == data, name)
                self.assertEqual(self.same("get", path + "#dev+lvm:/?id.name=laptop/%s#ns+ext4:/hello.txt" % name, "--bytes").stdout, b"hello\n")

    def test_a_ring_that_goes_on_at_its_beginning(self):
        for at in (0, 8192, 11264):
            (a, b) = self.files(MADE.group().write(at))
            root, entries = self.nodes(a, "entry")
            self.assertEqual((root["seqno"], len(root["history"]), len(entries)), (3, 2, 3), at)
            self.assertEqual(self.given(a, b)[1]["laptop/home"][2], MADE.contents()["home"])

    def test_older_metadata(self):
        a, b = self.files(MADE.group().write())
        old = MADE.group()
        old.seqno, old.logical = 2, old.logical[:2]
        b = self.file(old.write()[1], "old.img")
        for paths in ((a, b), (b, a)):
            wrong, have = self.given(*paths)
            self.assertEqual(wrong, [("malformed", "the metadata of the volume %s is older: 2, the newest is 3" % ID_B)])
            self.assertEqual({n: d for n, (_, _, d) in have.items()}, {"laptop/" + k: v for k, v in MADE.contents().items()})

    def test_volumes_that_do_not_fit(self):
        a, b = self.files(MADE.group().write())
        copy = self.file(MADE.group().write()[1], "copy.img")
        other = MADE.Group((9,), "other")
        other.ids = [MADE.uid("other")]
        text = other.text
        other.text = lambda *x: text(*x).replace(MADE.uid("group").encode(), MADE.uid("strangers").encode())
        (stranger,) = self.files(other.write())
        a, _ = (self.file(d, n) for d, n in zip(MADE.group().write(), ("a2.img", "b2.img")))
        # Of two copies, none is used. The one that is read itself stays.
        wrong, have = self.given(a, b, copy)
        self.assertEqual(wrong, [("malformed", "the volume %s is there twice: one is a copy, and has to be left out" % ID_B)])
        self.assertFalse(have["laptop/home"][0]["complete"])
        self.assertEqual(self.given(a, a)[0], [("malformed", "the volume %s is there twice: one is a copy, and has to be left out" % ID_A)])
        self.assertEqual(self.given(a, stranger)[0], [("malformed", "the volume %s is of another group" % MADE.uid("other"))])
        self.assertEqual(self.given(a, os.path.join(FIXTURES, "disks", "mbr.img"))[0], [("malformed", "number 1 of the volumes given isn't one")])

    def test_a_volume_without_metadata(self):
        g = MADE.group()
        g.write()
        g.label(1, [])
        a, b = self.files([bytes(d) for d in g.disks])
        root, entries = self.nodes(b, "entry")
        self.assertEqual((root, entries), ({"uuid": ID_B, "size": os.path.getsize(b)}, []))
        for paths in ((a, b), (b, a)):
            wrong, have = self.given(*paths)
            self.assertEqual((wrong, have["laptop/home"][2]), ([], MADE.contents()["home"]))

    def one(self, *extra, status=("READ", "WRITE", "VISIBLE"), segments=()):
        """The errors of a logical volume with these segments on a disk of 10 extents."""
        g = MADE.Group((10,))
        g.add("good", b"[1, 2]".ljust(4096), (1, [(0, 0)]))
        g.add("x", b"", *segments, extra=extra, status=status)
        (path,) = self.files(g.write())
        entries = self.nodes(path, "entry")[1]
        self.assertEqual(entries[0][3], [])
        return path, entries[1]

    def test_wrong_segments(self):
        s = MADE.striped
        for extra, message in (
            ([s(0, 2, [("pv0", 9)])], "a piece of it is behind the end of a physical volume"),
            ([s(0, 1 << 60, [("pv0", 0)])], "its pieces don't lie side by side"),
            ([s(1, 2, [("pv0", 1)])], "its pieces don't lie side by side"),
            ([s(0, 2, [("pv0", 0)])], "it overlaps another part"),
            ([s(0, 1, [("pv7", 1)])], "it is made of something that the group doesn't have"),
            ([s(0, 1, [("x", 0)])], "it is made of itself, or of too many others"),
            ([s(0, 3, [("pv0", 1), ("pv0", 4)], 4096)], "its pieces don't lie side by side"),
            ([s(0, 2, [("pv0", 1), ("pv0", 4)], 0)], "its pieces don't lie side by side"),
            ([["start_extent = 0", "extent_count = 2", 'type = "vdo"']], "it has pieces of a kind that isn't read"),
        ):
            path, (_, _, value, wrong) = self.one(*extra)
            self.assertEqual(wrong, [message])
            self.same("get", path + "#dev+lvm:/?id.name=laptop/x", "--bytes")

    def test_made_of_another(self):
        path, (_, _, value, wrong) = self.one(MADE.striped(0, 1, [("good", 0)]))
        self.assertEqual((wrong, self.bytes_of(path, "laptop/x").stdout), ([], b"[1, 2]".ljust(4096)))

    def test_hidden(self):
        _, (_, span, value, wrong) = self.one(segments=[(2, [(0, 3)])], status=("READ", "WRITE"))
        self.assertEqual((span, value["visible"], value["complete"], wrong), (None, False, True, []))

    def with_text(self, change):
        g = MADE.group()
        text = g.text
        g.text = lambda *x: change(text(*x))
        return self.files(g.write())[0]

    def test_hostile_text(self):
        for change, message in (
            (lambda t: t[:-400], None),
            (lambda t: b"a {" * 2000, "the metadata is damaged"),
            (lambda t: t.replace(b"flags = []", b"flags = [[[[", 1), "the metadata is damaged"),
            (lambda t: t.replace(b"extent_size = 8", b"extent_size = 0", 1), "more logical volumes"),
            (lambda t: t.replace(b"extent_size = 8", b"extent_size = 9223372036854775807", 1), "more logical volumes"),
            (lambda t: t.replace(b"pe_start = 32", b"pe_start = 9223372036854775807", 1), None),
            (lambda t: t.replace(b"seqno = 3", b"seqno = x", 1), "the metadata is damaged"),
        ):
            said = self.same("parse", self.with_text(change)).stdout.decode()
            if message:
                self.assertIn(message, said)
            self.assertIn(ID_A, said)

    def test_damaged(self):
        with open(A, "rb") as f:
            whole = f.read()
        for at, message in ((600, "the checksum of the label is wrong"), (MADE.AREA + 100, "the metadata is damaged"), (MADE.AREA + 9000, None)):
            b = bytearray(whole)
            b[at] ^= 1
            said = self.same("parse", self.file(b)).stdout.decode()
            self.assertIn(message or "seqno", said)
        r = random.Random(1)
        for _ in range(12):
            b = bytearray(whole)
            for _ in range(4):
                b[r.choice((r.randrange(512, 640), r.randrange(4096, 4200), r.randrange(4608, 16384)))] = r.randrange(256)
            self.assertNotIn(b"internal", self.same("parse", self.file(b), "--parser", "lvm").stdout)

    def test_lvm_1(self):
        path = self.file((b"HM\x01\0" + bytes(4) + b"\0\4\0\0").ljust(9000, b"\1"))
        self.assertIn(b"unsupported: a volume of LVM 1", self.same("parse", path).stdout)

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_hunted(self):
        with open(A, "rb") as f:
            whole = f.read()
        noise = random.Random(6).randbytes(5000)
        said = self.reports(self.file(noise + whole + noise, "a.bin"), "--as", "list")
        self.assertIn("5000\t%d\tlvm\t" % len(whole), said)
        said = self.reports(A, "--paths")
        self.assertIn("lvm-a.img#dev+lvm:/?id.index=1#ns+vfat:/docs/deep/pieces.json", said)


if __name__ == "__main__":
    unittest.main()
