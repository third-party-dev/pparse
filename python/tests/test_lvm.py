"""LVM: volumes with one disk and with all of them, copies, old metadata, and texts that are damaged or hostile. Both hosts have to say the same.

What LVM 2.03.31 itself says of the same disks is in docs/formats/FORMAT-lvm.md: it needs a virtual machine, so no test runs it."""

import json
import os
import random
import struct
import time
import unittest

from tests import FIXTURES
from tests.test_disks import Disks, generator
from tests.test_formats import errors, nodes, opened, read
from tests.test_hunt_buried import BURY, MISSING
from tests.test_hunt_inside import zipped

MADE, GPT = generator("lvm"), generator("gpt")
A, B = (os.path.join(FIXTURES, "disks", "lvm-%s.img" % x) for x in "ab")
ID_A, ID_B = MADE.uid("diskA"), MADE.uid("diskB")


class Lvm(Disks):
    def files(self, disks):
        return [self.file(d, "%d.img" % i) for i, d in enumerate(disks)]

    def bytes_of(self, path, name, driver="lvm"):
        return self.same("get", "%s#dev+lvm:/?id.name=%s" % (path, name), "--bytes")

    def given(self, path, *volumes):
        """(errors of the root, {name: (value, errors, bytes)}) with other volumes beside it."""
        self.same("parse", path, *(a for v in volumes for a in ("--volumes", v)))
        r, root = opened(path, "dev+lvm:/", load=False, volumes=volumes)
        r.node(path, "dev+lvm:/")
        out = {}
        for v, e in nodes(r, root, "entry"):
            data = None
            if v.get("complete") and v.get("visible", True) and not e and not v["type"].endswith("-pool"):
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

    def test_a_hunt_opens_the_disks_of_a_group_together(self):
        with open(A, "rb") as f, open(B, "rb") as g:
            a, b = f.read(), g.read()
        folder = os.path.join(self.dir, "both")
        os.mkdir(folder)
        paths = [os.path.join(folder, n) for n in ("a.img", "b.img")]

        def put(*disks):
            for p, d in zip(paths, disks):
                with open(p, "wb") as f:
                    f.write(d)

        # Two files, and two partitions of one.
        put(a, b)
        one = self.file(two_parts(a, b), "one.img")
        for where, parent in ((folder, "1"), (one, "1")):
            with self.subTest(where):
                records = [json.loads(line) for line in self.reports(where, "--as", "json").splitlines()]
                volumes = [r for r in records if r["record"] == "volume"]
                self.assertEqual([(r["id"], r["parent"], r["name"], r["size"]) for r in volumes], [(parent + ":1", parent, "laptop/home", 65536), (parent + ":2", parent, "laptop/fast", 16384)])
                found = {r["id"]: r for r in records if r["record"] == "finding" and r["id"].startswith(parent + ":")}
                self.assertEqual([(r["format"], r["confidence"]) for r in found.values() if r["parent"] in ("1:1", "1:2")], [("vfat", "sure"), ("json", "likely")])
                # Each path opens what it is said of, with the other disk.
                more = [x for v in volumes[0]["volumes"] for x in ("--volumes", v)]
                for r in records:
                    if r["record"] == "content" and r["id"].startswith(parent + ":"):
                        got = self.same("get", r["path"], "--bytes", *more)
                        self.assertEqual((got.returncode, len(got.stdout)), (0, r["length"]), r["path"])
        tree = self.reports(folder)
        self.assertIn("  a.img with b.img: opened together, and pparse get needs --volumes for what follows\n    laptop/home\n", tree)
        self.assertIn("the rest can be on a volume that is not here: " + ID_B, tree)
        self.assertEqual(self.reports(folder, "--jobs", "3"), tree)
        # Not without all of them, and not if one is there twice.
        put(a, b"nothing")
        self.assertNotIn("opened together", self.reports(folder))
        put(a, b)
        with open(os.path.join(folder, "c.img"), "wb") as f:
            f.write(b)
        self.assertNotIn("opened together", self.reports(folder))

    def test_the_limits_of_a_hunt_in_a_group(self):
        """200 volumes that say that they are on both disks, and have the same bytes: each one gets a record, and all of them together may take no more than one file."""
        g = MADE.Group([20, 20], ring=1 << 19, start=1 << 20)
        data = random.Random(9).randbytes(2 * 4096)
        for n in range(200):
            g.add("v%d" % n, data, (1, [(0, 0)]), (1, [(1, 0)]))
        folder = os.path.join(self.dir, "many")
        os.mkdir(folder)
        for n, d in enumerate(g.write()):
            with open(os.path.join(folder, "%d.img" % n), "wb") as f:
                f.write(d)
        began = time.monotonic()
        records = [json.loads(line) for line in self.reports(folder, "--as", "json", "--decoded", "1").splitlines()]
        self.assertLess(time.monotonic() - began, 60)
        self.assertEqual(len([r for r in records if r["record"] == "volume"]), 200)

    # ---------- mirrors, RAID, thin pools and snapshots ----------

    def test_the_fixture_of_kinds(self):
        path = os.path.join(FIXTURES, "disks", "lvm-kinds.img")
        wrong, have = self.given(path)
        self.assertEqual(wrong, [])
        self.assertEqual({n[4:]: d for n, (v, _, d) in have.items() if d is not None}, MADE.kinds())
        self.assertEqual({n[4:]: (v["type"], v.get("pool"), v.get("origin")) for n, (v, _, _) in have.items() if v.get("visible", True)}, {
            "notes": ("raid1", None, None), "five": ("raid5_ls", None, None), "pool": ("thin-pool", None, None), "home": ("thin", "box/pool", None),
            "before": ("thin", "box/pool", "box/home"), "var": ("linear", None, None), "old": ("snapshot", None, "box/var"),
        })  # fmt: skip
        self.steps_that_save("lvm", path)

    def alone(self, group, name="x", *less):
        """(value, errors, bytes) of a volume, as both hosts say, without the disks in `less`."""
        disks = [p for i, p in enumerate(self.files(group.write())) if i not in less]
        wrong, have = self.given(*disks)
        self.assertEqual(wrong, [])
        v, e, data = have["laptop/" + name]
        got = self.same("get", disks[0] + "#dev+lvm:/?id.name=laptop/" + name, "--bytes", *(a for d in disks[1:] for a in ("--volumes", d)))
        # `read` gives what is there, and the command says that it isn't all.
        self.assertTrue(data is None or got.stdout == data and (len(data) == v["size"]) == (got.returncode == 0), (v, e, got.stderr))
        return v, e, data, got

    def test_raid(self):
        """Every layout: with all disks, and with each one missing in turn."""
        data = random.Random(1).randbytes(24 * 4096)
        for kind, disks in (("raid0", 3), ("raid1", 3), ("raid10", 4), ("raid10", 3), *((k, n) for k in ("raid4", "raid5_n", "raid5_la", "raid5_ra", "raid5_ls", "raid5_rs") for n in (3, 5)),
                            *((k, 5) for k in ("raid6_zr", "raid6_nr", "raid6_nc", "raid6_n_6", "raid6_la_6", "raid6_ra_6", "raid6_ls_6", "raid6_rs_6"))):  # fmt: skip
            with self.subTest(kind=kind, disks=disks):
                g = MADE.Group([30] * disks)
                g.raid("x", data, kind, list(range(disks)), stripe=1024, metas=kind != "raid0")
                v, e, got, _ = self.alone(g)
                self.assertTrue((v["type"], v["complete"], e, got) == (kind, True, [], data))
                last = self.alone(g, "x", disks - 1)
                if kind in ("raid1", "raid10"):
                    self.assertTrue((last[0]["complete"], last[1], last[2]) == (True, [], data))
                elif kind == "raid5_n":
                    # The last disk has only parity.
                    self.assertTrue((last[0]["complete"], last[2]) == (True, data))
                elif kind.endswith("_6"):
                    self.assertTrue((last[0]["complete"], last[2]) == (True, data))
                else:
                    self.assertFalse(last[0]["complete"])
                    self.assertIn("the volume disk%s0-" % "ABCDE"[disks - 1], last[1][0][1])
                    self.assertIn(b"which is not here", last[3].stderr)
                    self.assertTrue(data.startswith(last[3].stdout))

    def test_a_disk_of_a_raid_that_is_out_of_date(self):
        data, stale = random.Random(2).randbytes(8 * 4096), b"old".ljust(4096, b"!")
        for kind, n in (("raid1", 2), ("raid10", 4), ("raid5_ls", 3)):
            with self.subTest(kind=kind):
                g = MADE.Group([30] * n)
                g.raid("x", data, kind, list(range(n)), stripe=4096, events=[3] + [5] * (n - 1))
                # Its bytes are others, and nobody gets to see them.
                name, _, (text,) = next(l for l in g.logical if l[0] == "x_rimage_0")
                at = g.start + int(text[-2].rsplit(", ")[1]) * MADE.EXTENT
                g.disks[0][at : at + 4096] = stale
                v, e, got, said = self.alone(g)
                if kind == "raid5_ls":
                    self.assertEqual((v["complete"], e), (False, [("truncated", "10922 of 32768 bytes are only on a part of the RAID that was out of date")]))
                    self.assertIn(b"a part of the RAID that was out of date", said.stderr)
                else:
                    self.assertTrue((v["complete"], e, got) == (True, [], data))
        # One that is being filled is right up to some place.
        g = MADE.Group([30, 30])
        g.raid("x", data, "raid1", [0, 1], until=[5000 // 512 * 512, -1])
        name, _, (text,) = next(l for l in g.logical if l[0] == "x_rimage_0")
        at = g.start + int(text[-2].rsplit(", ")[1]) * MADE.EXTENT
        g.disks[0][at + 8192 : at + 12288] = stale
        self.assertTrue(self.alone(g)[2] == data)

    def pool_of(self, *volumes, **more):
        g = MADE.Group((200,))
        g.pool("pool", list(volumes), **more)
        return g

    def test_thin(self):
        r = random.Random(3)
        long = bytearray(150 * 4096)
        for i in r.sample(range(150), 60):
            long[i * 4096 : i * 4096 + 5000] = r.randbytes(5000)
        long = bytes(long[: 150 * 4096])
        for fanout in (252, 7, 3):
            with self.subTest(fanout=fanout):
                g = self.pool_of(("x", long, None), ("y", long[4096:], "x"), ("z", bytes(4 * 4096), None), fanout=fanout)
                self.assertTrue(self.alone(g)[2] == long)
                self.assertTrue(self.alone(g, "y")[2] == long[4096:])
                self.assertEqual(self.alone(g, "z")[2], bytes(4 * 4096))
        # What was never written is in the volume that it was made of, up to the end of that.
        behind, thin = r.randbytes(3 * 4096), bytearray(5 * 4096)
        thin[4096:8192] = r.randbytes(4096)
        g = self.pool_of(("x", bytes(thin), None))
        g.hidden("ext", behind, 0)
        text = next(l for l in g.logical if l[0] == "x")[2][0]
        text.append('external_origin = "ext"')
        v, _, got, _ = self.alone(g)
        self.assertEqual(v["origin"], "laptop/ext")
        self.assertTrue(got == behind[:4096] + thin[4096:8192] + behind[8192:] + bytes(8192))

    def test_damaged_pools(self):
        data = random.Random(4).randbytes(12 * 4096)

        def with_blocks(change, **more):
            return self.alone(self.pool_of(("x", data, None), change=change, **more))

        def put(n, at, form, *v):
            return lambda blocks: struct.pack_into(form, blocks[n], at, *v)

        tables = "the tables that say where its bytes are can't be read"
        # The table of the volume is block 1, or the leaves are the first ones and the root is behind them.
        for change, more, want in (
            (put(0, 32, "<Q", 5), {}, "the thin pool has no tables"),
            (put(0, 336, "<I", 128), {}, "the thin pool has chunks of another size than what LVM says"),
            (put(2, 32, "<Q", 9), {}, "the thin pool doesn't know this volume"),
            (put(0, 320, "<Q", 1 << 50), {}, tables),
            (put(2, 16, "<I", 253), {}, tables),
        ):
            with self.subTest(want=want):
                v, e, got, said = with_blocks(change, **more)
                self.assertEqual((e, got), ([("malformed", want)], None))
                self.assertIn(tables.encode(), said.stderr)
        for n, (change, more) in enumerate(((put(1, 8, "<Q", 7), {}), (put(1, 24, "<I", 4), {}), (put(1, 40, "<Q", 0), {}), (put(4, 32 + 8 * 252, "<Q", 4), {"fanout": 4}))):
            v, e, got, said = with_blocks(change, **more)
            self.assertEqual((e, len(got) < len(data)), ([], True), (n, said.stderr))
            self.assertIn(tables.encode(), said.stderr)
        # A place behind the end of the pool.
        got = with_blocks(put(1, 32 + 8 * 252, "<Q", 1 << 63))[3]
        self.assertIn(b"its pieces don't lie side by side", got.stderr)
        # A wrong checksum.
        g = self.pool_of(("x", data, None))
        g.disks[0][g.start + 4096 + 100] ^= 1
        self.assertIn(tables.encode(), self.alone(g)[3].stderr)

    def test_old_snapshots(self):
        r = random.Random(5)
        then = r.randbytes(40 * 4096)
        now = bytearray(then)
        for i in r.sample(range(160), 100):
            now[i * 1024 : i * 1024 + 9] = b"not then!"
        for change in (0, 1, 64, 65, 100):
            with self.subTest(change=change):
                now = bytearray(then)
                for i in r.sample(range(160), change):
                    now[i * 1024 : i * 1024 + 9] = b"not then!"
                g = MADE.Group((120,))
                g.hidden("base", bytes(now), 0)
                g.snapshot("x", "base", bytes(now), then)
                v, e, got, _ = self.alone(g)
                self.assertTrue((v["type"], v["size"], e, got) == ("snapshot", len(then), [], then))
        g = MADE.Group((120,))
        g.hidden("base", bytes(now), 0)
        g.snapshot("x", "base", bytes(now), then, valid=0)
        self.assertEqual(self.alone(g)[1], [("malformed", "the snapshot isn't valid any more: there was no room for what has changed")])
        # Without its store nobody knows what has changed: the bytes of now aren't those of then.
        g = MADE.Group((50, 50))
        g.hidden("base", bytes(now), 0)
        g.snapshot("x", "base", bytes(now), then, disk=1, spare=0)
        v, e, got, said = self.alone(g, "x", 1)
        self.assertEqual((v["complete"], e[0][0], said.stdout), (False, "truncated", b""))
        self.assertIn(b"which is not here", said.stderr)
        # One that was never used has nothing in it.
        g = MADE.Group((120,))
        g.hidden("base", then, 0)
        g.hidden("x", bytes(8192), 0)
        g.snapshot("y", "base", then, then)
        g.logical[-1][2][0][-1] = 'cow_store = "x"'
        self.assertTrue(self.alone(g)[2] == then)

    def test_caches(self):
        data = random.Random(6).randbytes(4096)
        for kind, mode, want in (("cache+CACHE_USES_CACHEVOL", "writeback", True), ("cache", "writethrough", None), ("cache", None, True), ("writecache", None, True)):
            g = MADE.Group((9,))
            g.hidden("base", data, 0)
            g.add("x", b"", extra=[["start_extent = 0", "extent_count = 1", 'type = "%s"' % kind, 'origin = "base"'] + (['cache_mode = "%s"' % mode] if mode else [])])
            v, e, got, _ = self.alone(g)
            self.assertEqual((v["type"], v.get("stale"), e, got == data), (kind.split("+")[0], want, [], True))

    def test_too_much_of_each_other(self):
        """Volumes made of volumes many times over, which takes a program that goes every way forever."""
        for deep in (6, 12):
            g = MADE.Group((9,))
            g.hidden("v0", b"at the bottom".ljust(4096, b"."), 0)
            for i in range(1, deep):
                text = ["start_extent = 0", "extent_count = 200", 'type = "mirror"', "mirror_count = 200", "mirrors = [", ",".join('"v%d", 0' % (i - 1) for _ in range(200)), "]"]
                g.add("x" if i == deep - 1 else "v%d" % i, b"", extra=[text])
            g.ring, g.start = 60 * 4096, 61 * 4096
            for i in range(len(g.disks)):
                g.disks[i] = bytearray(g.start + 9 * 4096)
            path = self.file(g.write()[0])
            at = time.monotonic()
            said = self.same("parse", path, "--depth", "1").stdout.decode()
            self.assertLess(time.monotonic() - at, 20)
            self.assertIn("laptop/x", said)
            self.assertEqual("it is made of itself, or of too many others" in said, deep == 12)

    def test_damaged_kinds(self):
        """Any byte of the tables can be wrong. That is an error or other bytes, and never a crash."""
        with open(os.path.join(FIXTURES, "disks", "lvm-kinds.img"), "rb") as f:
            whole = f.read()
        r = random.Random(7)
        for _ in range(12):
            broken = bytearray(whole)
            for _ in range(6):
                at = r.randrange(45056, len(whole))
                broken[at] = r.randrange(256)
            self.assertNotIn(b"trap", self.same("parse", self.file(bytes(broken))).stderr)

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_the_option(self):
        a, b = self.files(MADE.group().write())
        for name, want in MADE.contents().items():
            for path, other in ((a, b), (b, a)):
                got = self.same("get", "%s#dev+lvm:/?id.name=laptop/%s" % (path, name), "--bytes", "--volumes", other)
                self.assertTrue((got.returncode, got.stdout) == (0, want))
        got = self.same("get", b + "#dev+lvm:/?id.name=laptop/root", "--bytes")
        self.assertIn(b"which is not here (--volumes gives it)", got.stderr)
        # A volume in a part of a disk.
        disk = self.file(two_parts(MADE.group().write()[1]), "disk.img")
        got = self.same("get", a + "#dev+lvm:/?id.name=laptop/home", "--bytes", "--volumes", disk + "#dev+gpt:/?id.index=2")
        self.assertTrue((got.returncode, got.stdout) == (0, MADE.contents()["home"]))
        got = self.same("parse", os.path.join(FIXTURES, "disks", "mbr.img"), "--volumes", a)
        self.assertIn(b"--volumes: no parser that was used takes it", got.stderr)

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_groups(self):
        """What belongs together in a folder, in an archive and in the parts of a disk."""
        a, b = MADE.group().write()
        old = MADE.group()
        old.seqno, old.logical = 2, old.logical[:2]
        c = two_parts(b)

        def groups(files):
            """[(anchor, members, missing, copies)] for a folder and for an archive with the files."""
            top = os.path.join(self.dir, "d%d" % len(os.listdir(self.dir)))
            os.mkdir(top)
            for name, data in files:
                self.file(data, os.path.join(top, name))
            out = []
            for path in (top, self.file(zipped(files), top + ".zip")):
                self.reports(path), self.reports(path, "--as", "list")
                rows = [json.loads(line) for line in self.reports(path, "--as", "json").splitlines()]
                names = {r["id"]: r.get("name", "part") for r in rows if "id" in r}
                found = [r for r in rows if r["record"] == "group"]
                self.assertEqual({(r["format"], *r["by"], r["group"]) for r in found} - {("lvm", "id", MADE.uid("group"))}, set())
                out.append([(names[r["anchor"]], [names[m] for m in r.get("members", [])], r.get("missing", []), [names[m] for m in r.get("copies", [])]) for r in found])
            self.assertEqual(*out)
            return out[0]

        self.assertEqual(groups([("a", a), ("b", b), ("c", b"no disk")]), [("a", ["b"], [], [])])
        self.assertEqual(groups([("a", a), ("c", b"no disk")]), [("a", [], [ID_B], [])])
        self.assertEqual(groups([("a", old.write()[0]), ("b", b)]), [("a", ["b"], [], [])])
        self.assertEqual(groups([("a", a), ("b", b), ("c", b)]), [("a", [], [], ["b", "c"])])
        # The parts of a disk are a list, too, and it misses what is outside of it.
        self.assertEqual(groups([("a", a), ("c", c)]), [("part", [], [ID_A], []), ("a", ["c"], [], [])])
        self.assertEqual(groups([("c", c), ("x", b"no disk")]), [("part", [], [ID_A], [])])
        self.assertEqual(groups([("c", two_parts(a, b)), ("x", b"no disk")]), [("part", ["part"], [], [])])
        self.assertIn("  group: (part 2): lvm, with 1 file\n", self.reports(self.file(two_parts(a, b), "both.img")))


def two_parts(*volumes):
    """A disk with something small and then these volumes in its parts."""
    parts, contents, at = [], {}, 40
    for n, data in enumerate((b"no volume".ljust(4096, b"."), *volumes), 1):
        size = -(-len(data) // 512)
        parts.append((GPT.LINUX, "%08d-0000-4000-8000-000000000000" % n, at, size, 0, "part"))
        contents[at] = data
        at += size
    return GPT.disk(parts, contents, at + 40)


if __name__ == "__main__":
    unittest.main()
