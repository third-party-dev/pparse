"""F2FS beside fsck.f2fs and sload.f2fs: nodes of every level, compressed files, both checkpoints, what was written after them, attributes, and what is damaged. Both hosts have to say the same."""

import os
import random
import re
import shutil
import struct
import subprocess
import unittest

from tests import test_truncation
from tests.test_disks import Files, generator

MADE = generator("f2fs")
PATH = os.environ.get("PATH", "") + ":/usr/sbin:/sbin"
MKFS, FSCK, SLOAD = (shutil.which(n, path=PATH) for n in ("mkfs.f2fs", "fsck.f2fs", "sload.f2fs"))
CUT = "the disk ends before the file system does"
KINDS = {1: "fifo", 2: "chardev", 4: "directory", 6: "blockdev", 8: "regular", 10: "symlink", 12: "socket"}
BLOCK = 4096


def content(f, size):
    """The bytes that a file was made of."""
    if isinstance(f.data, dict):
        return b"".join(f.data.get(i, b"").ljust(size, b"\0") for i in range(max(f.data) + 1))
    return f.data


class F2fs(Files):
    PARSER = "f2fs"

    def small(self, **more):
        return MADE.fill(MADE.Image(**more))

    def path(self, m, name="a.img", sound=True):
        """The image as a file, in which fsck.f2fs finds nothing wrong."""
        path = m.save(os.path.join(self.dir, name))
        if sound and FSCK and m.size == BLOCK:
            said = subprocess.run([FSCK, "--dry-run", path], capture_output=True, text=True, stdin=subprocess.DEVNULL).stdout
            wrong = [x for x in said.splitlines() if re.search(r"\[Fail\]|ASSERT|\[FIX\]|Can't", x)]
            self.assertEqual((wrong, "Done" in said), ([], True), said[-2000:])
        return path

    def compare(self, m, path, errors=(), but=()):
        """Everything is there, with the same bytes."""
        root, files, _, areas, wrong = self.read(path)
        self.assertEqual((wrong, {n: e for n, (_, e) in files.items() if e}), (list(errors), {}))
        names = {}
        for f in m.every():
            names[f] = names[f.parent] + "/" + f.name.decode() if f.parent is not m.root and f is not m.root else f.name.decode()
        links = {c: (names[f] + "/" if f is not m.root else "") + c.name.decode() for f in m.every() for c in f.children if c.get("same")}
        every = {n: f for f, n in names.items() if f is not m.root}
        self.assertEqual(set(files), set(every) | set(links.values()))
        for n, f in every.items():
            v, kind = files[n][0], f.mode >> 12
            if n in but:
                continue
            self.assertEqual((v["mode"], v["uid"], v["gid"], v["mtime"], v["inode"]), (f.mode & 0o7777, f.get("uid", 0), f.get("gid", 0), f.get("time", m.now), f.nid), n)
            if f.links == 1 or kind == 4:
                self.assertEqual(v["typeflag"], KINDS[kind], n)
            if kind == 10:
                self.assertEqual(v["linkname"], f.data.decode(), n)
            if f.get("device"):
                self.assertEqual(v["rdev"], list(f.get("device")))
        got, n = self.data(path), 0
        for name, b in got.items():
            if name in every and name not in but:
                f, n = every[name], n + 1
                self.assertEqual((b or b"") == content(f, m.size), True, name)
        self.assertGreater(n, 0)
        # What is free is what nobody has.
        used = {b * m.size for b, x in m.blocks.items() if b >= m.main and any(x)}
        for w, at, length in areas:
            if w == "free":
                self.assertFalse(any(at <= b < at + length for b in used), at)
        return root, files

    def test_the_fixture(self):
        m = MADE.fixture()
        root, files = self.compare(m, self.path(m))
        self.assertEqual((root["state"], root["journal"], root["label"], root["block_size"], root["size"]), ("dirty", "replayed", "small", 4096, m.length()))
        self.assertEqual(root["features"], ["extra_attr", "inode_checksum", "inode_crtime", "sb_checksum", "compression"])
        self.assertEqual({k: v for k, v in files["docs/second"][0].items() if k in ("typeflag", "linkname")}, {"typeflag": "hardlink", "linkname": "hello.txt"})
        self.assertEqual((files["hello.txt"][0]["mtime_ns"], files["hello.txt"][0]["crtime"]), (120000000, m.now - 100))
        self.assertEqual(sorted(files["docs/noise.bin"][0]["xattrs"]), ["security.selinux", "system.posix_acl_access", "user.color"])
        with open(os.path.join(os.path.dirname(MADE.HERE), "disks", "f2fs.simg"), "rb") as f:
            self.assertEqual(f.read(), m.sparse())

    def test_layouts(self):
        """Other sizes of a block, tables in their second version, all new nodes in the table or in the list, more blocks for a checkpoint, and inodes of older versions."""
        plain = MADE.SB_SUM
        for title, more, moved in (
            ("the first version counts", {}, ()),
            ("nothing in the list", {"journal": 0, "compact": False}, (0,)),
            ("all in the list", {"journal": 30}, (0,)),
            ("a longer checkpoint", {"payload": 1}, (0,)),
            ("no additions to inodes", {"features": plain, "journal": 2}, ()),
            ("no checksums", {"features": 0}, ()),
            ("blocks of 16 KiB", {"size": 16384, "journal": 20}, (0,)),
        ):
            with self.subTest(title):
                m = MADE.fill(MADE.Image(**more), algorithms=(1, 0) if "features" not in more else ()).finish(moved=moved)
                # fsck.f2fs wants a longer checkpoint only for a larger file system.
                root, _ = self.compare(m, self.path(m, sound="payload" not in more))
                self.assertEqual((root["state"], "journal" in root), ("clean", False))

    def test_nodes_of_every_level(self):
        """Blocks at both ends of what an inode, two nodes, two nodes of nodes and a node of these can have. The largest file has 3.9 GB in it, all but some blocks being holes."""
        m = MADE.Image(segments=12)
        n, first = m.per_node, m.per_inode - 9
        places = [0, first - 1, first, first + n - 1, first + n, first + 2 * n, first + 2 * n + n * n - 1, first + 2 * n + n * n, first + 2 * n + 2 * n * n - 1, first + 2 * n + 2 * n * n, first + 2 * n + 2 * n * n + 3 * n + 5]
        data = {p: b"block %d;" % p * 250 for p in places}
        m.add("far", data=data)
        path = self.path(m.finish())
        got = self.data(path, {"far": [(p * BLOCK, 4096) for p in places] + [(p * BLOCK + 4096, 10) for p in places[:-1]]})["far"]
        for p, b in zip(places, got):
            self.assertEqual(b, data[p].ljust(4096, b"\0"), p)
        self.assertEqual([b for p, b in zip(places, got[len(places):]) if p + 1 not in places], [bytes(10)] * sum(p + 1 not in places for p in places[:-1]))

    def test_compressed(self):
        text, noise = MADE.TEXT * 5, random.Random(5).randbytes(70000)
        mixed = text[:200000] + noise + bytes(300000) + text[:100001]
        for algorithm in MADE.PACK:
            if algorithm == 2:
                try:
                    import compression.zstd  # noqa: F401
                except ImportError:
                    continue
            m = MADE.Image(segments=30)
            for cluster in (2, 3, 5, 8):
                for scatter in (False, True):
                    m.add("%d %s" % (cluster, scatter), data=mixed, algorithm=algorithm, cluster=cluster, scatter=scatter, released=scatter)
            m.add("large", data=text * 10, algorithm=algorithm, cluster=2, scatter=True)
            m.finish()
            path = self.path(m)
            self.compare(m, path)
            # From the middle of a cluster, and over its end.
            r = random.Random(1)
            ranges = [(at, 5000) for at in (r.randrange(len(mixed) - 5000) for _ in range(20))]
            got = self.data(path, {"3 True": ranges, "8 False": ranges})
            for name in got:
                self.assertEqual([b == mixed[at : at + n] for b, (at, n) in zip(got[name], ranges)], [True] * 20, name)

    def test_a_damaged_cluster(self):
        m = MADE.Image()
        m.add("a", data=MADE.TEXT, algorithm=1)
        m.finish()
        block = min(b for b, x in m.blocks.items() if b >= m.main and x[8:24] == bytes(16) and x[24:40].count(b"line"))
        for value in (0, 60000):
            m.blocks[block] = struct.pack("<I", value) + m.blocks[block][4:]
            path = self.path(m, sound=False)
            self.read(path)
            self.assertEqual(self.data(path, {"a": [(0, 100), (16384, 100)]})["a"], [b"", MADE.TEXT[16384:16484]])

    def test_a_file_in_many_pieces(self):
        """More than what a tree says of a file: it is a source of its own, and the parser looks for each block when it is read."""
        m = MADE.Image(segments=40)
        data = random.Random(2).randbytes(4500 * BLOCK)
        m.add("other", data=b"x" * 100, inline=False)
        place = m.place

        def apart(kind):
            if kind == MADE.WARM_DATA:
                place(kind)
            return place(kind)

        m.place = apart
        m.add("pieces", data=data)
        m.finish()
        self.compare(m, self.path(m))

    def test_directories(self):
        """Names in hashed blocks of several levels, long ones, and any bytes."""
        m = MADE.Image(segments=14, journal=3)
        m.add("many", 0o40755)
        for i in range(3000):
            m.add("many/%d %s" % (i, "n" * (i % 240)), data=b"%d" % i if i % 50 == 0 else b"")
        m.add("many/" + "ü☃" * 40)
        m.finish(moved=(0,))
        _, files = self.compare(m, self.path(m))
        self.assertEqual(len(files), 3002)
        self.assertGreater(m.root.children[0].blocks, 40)

    def test_attributes(self):
        """In the inode, in a node of their own, one that lies in both, and more or less room for them."""
        big = bytes(range(256)) * 12
        for title, features, room in (("50 words", MADE.FEATURES, None), ("as many as the inode says", MADE.FEATURES | MADE.FLEXIBLE, 30), ("much", MADE.FEATURES | MADE.FLEXIBLE, 200)):
            with self.subTest(title):
                m = MADE.Image(features=features)
                one = [(1, b"a", b"1"), (4, b"overlay.opaque", b"y"), (6, b"capability", bytes(20))]
                m.add("few", data=b"few", xattrs=one, room=room or 0)
                m.add("many", data=b"many" * 700, xattrs=one + [(1, b"big", big), (1, b"last", b"end")], room=room or 0)
                m.finish()
                _, files = self.compare(m, self.path(m))
                text = lambda v: v if isinstance(v, str) else bytes.fromhex(v["hex"]) if "hex" in v else v
                self.assertEqual(sorted(files["few"][0]["xattrs"]), ["security.capability", "trusted.overlay.opaque", "user.a"])
                self.assertEqual(sorted(files["many"][0]["xattrs"]), ["security.capability", "trusted.overlay.opaque", "user.a", "user.big", "user.last"])
                self.assertEqual(files["many"][0]["xattrs"]["user.a"], files["few"][0]["xattrs"]["user.a"])
                self.assertIsNotNone(text)

    def two(self):
        """Two checkpoints between which a file was changed: the first is the newer one."""
        m = self.small(journal=8).finish()
        f = next(f for f in m.every() if f.name == b"hello.txt")
        old = m.nats[f.nid]
        b = bytearray(m.blocks[old[1]])
        at = b.index(b"hello\n")
        b[at : at + 6] = b"HELLO\n"
        struct.pack_into("<I", b, 368, 0)
        block = m.main + m.segments * 512 - 1
        nid = struct.pack("<I", f.nid)
        struct.pack_into("<I", b, 368, MADE.crc(bytes(b), MADE.crc(bytes(b[68:72]), MADE.crc(nid, MADE.crc(MADE.UUID, 0xFFFFFFFF)))))
        m.blocks[block] = bytes(b)
        m.nats[f.nid] = (f.nid, block)
        late = sorted(m.nats)[-8:]
        self.assertIn(f.nid, late)
        m.checkpoint(False, late)
        return m

    def test_two_checkpoints(self):
        m = self.two()
        hello = lambda m: (self.data(self.path(m, sound=False))["hello.txt"], self.read(os.path.join(self.dir, "a.img"))[4])
        self.assertEqual(hello(m), (b"HELLO\n", []))
        one = "one of the two checkpoints is damaged: if it was the newer one, then what is here is old"
        for block in (m.cp, m.cp + m.cp_blocks - 1):
            whole = m.blocks[block]
            m.blocks[block] = whole[:200] + b"\1" + whole[201:]
            self.assertEqual(hello(m), (b"hello\n", [one]))
            m.blocks[block] = whole
        # The other one is older, so nothing is lost with it but that.
        second = m.cp + 512
        whole, m.blocks[second] = m.blocks[second], bytes(BLOCK)
        self.assertEqual(hello(m), (b"HELLO\n", [one]))
        first, m.blocks[m.cp] = m.blocks[m.cp], bytes(BLOCK)
        self.assertEqual(self.read(self.path(m, sound=False))[4], ["both checkpoints are damaged, so nobody knows where the files are"])
        # Their numbers go on from 0 again.
        m.blocks[m.cp], m.blocks[second] = first, whole
        m.checkpoint(False, sorted(m.nats)[-8:], version=1)
        m.checkpoint(True, sorted(m.nats)[-8:], version=(1 << 64) - 2)
        self.assertEqual(hello(m), (b"HELLO\n", []))

    def test_the_copy_of_the_superblock(self):
        m = self.small().finish()
        whole = m.blocks[0]
        m.blocks[0] = whole[:1024 + 40] + b"\xff" + whole[1024 + 41 :]
        copy = "the first superblock is damaged; its copy was used"
        self.compare(m, self.path(m, sound=False), [copy])
        m.blocks[0] = whole[:1024 + 1700] + b"\xff" + whole[1024 + 1701 :]
        self.compare(m, self.path(m, sound=False), [copy])
        m.blocks[1] = m.blocks[0]
        self.compare(m, self.path(m, sound=False), ["the checksum of the superblock is wrong"])

    def test_nodes_after_the_checkpoint(self):
        """What programs wanted to be sure of: a file that grew without its inode, one with a new name, one that is new and has nodes of its own, and nodes that nobody waited for."""
        m = self.small(flags=0, segments=16)
        n = m.per_inode - 9 - 50
        long = m.add("long.bin", data=random.Random(4).randbytes(1200 * BLOCK))
        new = m.add("docs/new.bin", data=random.Random(6).randbytes((n + 2100) * BLOCK), fresh=True)
        # Another file got a name that was there.
        other = m.add("empty", data=b"not empty any more", fresh=True)
        m.finish()
        long.data += random.Random(7).randbytes(3 * BLOCK)
        m.later([long, new, other])
        # Of the long file, only the node with addresses was written: its size follows from its last block.
        log = m.logs[MADE.WARM_NODE]
        first = m.main + log[0] * 512 + log[1]
        inode = next(i for i in range(first, first + 20) if m.blocks[i][-24:-16] == struct.pack("<II", long.nid, long.nid))
        flag = lambda i, v: m.blocks.__setitem__(i, m.blocks[i][:-16] + struct.pack("<I", v) + m.blocks[i][-12:])
        flag(inode, 1)
        path = self.path(m, sound=False)
        root, files, _, _, wrong = self.read(path)
        self.assertEqual((root["journal"], wrong, [e for _, e in files.values() if e]), ("replayed", [], []))
        got = self.data(path)
        self.assertEqual((files["long.bin"][0]["size"], got["long.bin"] == long.data, got["docs/new.bin"] == new.data), (1203 * BLOCK, True, True))
        self.assertEqual((got["empty"], files["empty"][0]["inode"]), (b"not empty any more", other.nid))
        # A chain of another time has no meaning.
        first_block = m.blocks[first]
        m.blocks[first] = first_block[:-12] + struct.pack("<Q", 5) + first_block[-4:]
        root, files, _, _, _ = self.read(self.path(m, sound=False))
        self.assertEqual(("journal" in root, "docs/new.bin" in files, files["long.bin"][0]["size"]), (False, False, 1200 * BLOCK))

    def test_encrypted(self):
        """Without the key, names and bytes mean nothing. They are not called damaged."""
        m = MADE.Image(features=MADE.FEATURES | MADE.ENCRYPT)
        context = [(9, b"c", bytes(28))]
        m.add("plain.txt", data=b"plain")
        m.add("secret", 0o40700, advice=4, xattrs=context)
        m.add(["secret", b"\x01/\x00\xff" + bytes(range(100, 112))], data=b"?" * 5000, advice=12, xattrs=context, size=4321)
        m.add(["secret", b"\x02" * 16], 0o120777, data=b"?" * 40, advice=12, xattrs=context)
        root, files, _, _, wrong = self.read(self.path(m.finish(), sound=False))
        self.assertIn("encrypt", root["features"])
        self.assertEqual((wrong, [e for _, e in files.values() if e]), ([], []))
        secret = [v for n, (v, _) in files.items() if v.get("encrypted")]
        self.assertEqual(sorted((v["typeflag"], v.get("size"), "linkname" in v) for v in secret), [("directory", None, False), ("regular", 4321, False), ("symlink", None, False)])
        self.assertEqual([b for b in self.data(os.path.join(self.dir, "a.img")).values()], [b"plain", None])

    def test_several_devices(self):
        """Files on the second device are cut, unless its bytes follow in the same file."""
        m = MADE.Image(segments=20)
        m.add("near", data=b"n" * 5000)
        m.logs[MADE.COLD_DATA][0] = 15
        m.kinds[15] = MADE.COLD_DATA
        m.add("far", data=b"f" * 5000, kind=MADE.COLD_DATA)
        m.finish(devices=[(b"/dev/sda1", 17), (b"/dev/sdb", 10)])
        path = self.path(m, sound=False)
        root, _ = self.compare(m, path)
        self.assertEqual(root["devices"], [{"name": "/dev/sda1", "size": 18 * 512 * BLOCK}, {"name": "/dev/sdb", "size": 10 * 512 * BLOCK}])
        os.truncate(path, 18 * 512 * BLOCK)
        root, files, _, _, wrong = self.read(path)
        self.assertEqual((wrong, files["near"][1], files["far"][1]), ([], [], ["the disk ends before the file does"]))

    @unittest.skipUnless(MKFS and SLOAD, "needs mkfs.f2fs and sload.f2fs")
    def test_beside_sload(self):
        """A folder that sload.f2fs has put into an image."""
        top = os.path.join(self.dir, "in")
        r = random.Random(9)
        for i in range(400):
            folder = os.path.join(top, *("d%d" % r.randrange(4) for _ in range(r.randrange(4))))
            os.makedirs(folder, exist_ok=True)
            with open(os.path.join(folder, "f%d" % i), "wb") as f:
                f.write(r.randbytes(r.choice((0, 5, 3000, 3700, 5000, 200000))))
        with open(os.path.join(top, "big"), "wb") as f:
            f.write(r.randbytes(14 << 20))
        os.symlink("d1/x" * 50, os.path.join(top, "link"))
        path = os.path.join(self.dir, "s.img")
        with open(path, "wb") as f:
            f.truncate(160 << 20)
        subprocess.run([MKFS, "-f", "-q", "-O", "extra_attr,inode_checksum,sb_checksum,lost_found", path], check=True, capture_output=True)
        subprocess.run([SLOAD, "-f", top, "-T", "1714566608", path], check=True, capture_output=True)
        root, files, _, _, wrong = self.read(path)
        self.assertEqual((wrong, [e for _, e in files.values() if e], root["state"]), ([], [], "clean"))
        got, n = self.data(path), 0
        for t, folders, names in os.walk(top):
            for name in folders + names:
                p = os.path.join(t, name)
                v = files.pop(os.path.relpath(p, top))[0]
                self.assertEqual((v["mode"], v["mtime"]), (os.lstat(p).st_mode & 0o7777, 1714566608), p)
                if os.path.islink(p):
                    self.assertEqual(v["linkname"], os.readlink(p))
                elif os.path.isfile(p):
                    with open(p, "rb") as f:
                        self.assertEqual((got[v["name"]] or b"") == f.read(), True, p)
                    n += 1
        self.assertEqual((n, list(files)), (401, ["lost+found"]))

    def test_what_goes_wrong(self):
        m = self.small(journal=0)
        blocks = m.finish().blocks.copy()
        nid = {f.name.decode(): f.nid for f in m.every()}
        at = lambda name: m.nats[nid[name]][1]
        node, place = "a node with addresses of the file is damaged", "a block of the file is where no files are"

        def after(*changes, table=()):
            m.blocks = blocks.copy()
            for block, where, form, value in changes:
                b = bytearray(m.blocks[block])
                struct.pack_into(form, b, where, value)
                m.blocks[block] = bytes(b)
            _, files, _, _, wrong = self.read(self.path(m, sound=False))
            return {n: e for n, (_, e) in files.items() if e}, wrong

        first = 360 + 36
        self.assertEqual(after((at("noise.bin"), first, "<I", 5)), ({"docs/noise.bin": [place]}, []))
        self.assertEqual(after((at("noise.bin"), first + 4, "<I", 0xFFFFFFF0)), ({"docs/noise.bin": [place]}, []))
        self.assertEqual(after((at("noise.bin"), 4, "<I", 1)), ({"docs/noise.bin": ["the checksum of the inode is wrong"]}, []))
        self.assertEqual(after((at("noise.bin"), 16, "<Q", 1 << 60)), ({"docs/noise.bin": ["the file is larger than what its nodes can have"]}, []))
        self.assertEqual(after((at("noise.bin"), 16, "<Q", 1 << 23), (at("noise.bin"), 4096 - 44, "<I", nid["docs"])), ({"docs/noise.bin": [node]}, []))
        self.assertEqual(after((at("noise.bin"), 76, "<I", nid["docs"])), ({"docs/noise.bin": ["the checksum of the inode is wrong"]}, []))
        self.assertEqual(after((at("hello.txt"), 16, "<Q", 5000)), ({"hello.txt": ["it is said to be in its inode, but is larger than the room there"], "docs/second": ["the checksum of the inode is wrong"]}, []))
        self.assertEqual(after((at("deep"), 4096 - 24, "<I", 3)), ({"docs/deep": ["there is no such inode"]}, []))
        self.assertEqual(after((at("hello.txt"), 12, "<I", 1)), ({"hello.txt": ["the checksum of the inode is wrong"], "docs/second": ["the checksum of the inode is wrong"]}, []))
        packed = next(n for n in nid if n.startswith("packed 1"))
        self.assertEqual(after((at(packed), 360 + 32, "<B", 9)), ({"docs/" + packed: ["the file is compressed in a way that is not known"]}, []))
        self.assertEqual(after((m.nats[3][1], 4096 - 20, "<I", 9)), ({}, ["the root directory is damaged"]))
        # A directory inside of itself.
        b = blocks[at("docs")]
        entries = b.index(struct.pack("<IHB", nid["deep"], 4, 2))
        self.assertEqual(after((at("docs"), entries, "<I", 0))[1], ["a block of a directory is damaged"])
        m = self.small(journal=0, features=MADE.COMPRESSION | MADE.EXTRA)
        blocks = m.finish().blocks.copy()
        entries = blocks[at("docs")].index(struct.pack("<IHB", nid["deep"], 4, 2))
        self.assertEqual(after((at("docs"), entries, "<I", nid["docs"])), ({"docs/deep": ["the directory was there already: it has a second name, or is inside of itself"]}, []))

    def test_directories_without_an_end(self):
        """One of 2 ^ 60 bytes, whose nodes lead to themselves: it is given up soon."""
        m = MADE.Image(journal=0)
        m.add("d", 0o40755, inline=False)
        m.add("d/x", data=b"x")
        m.finish()
        d = m.root.children[0]
        b = bytearray(m.blocks[m.nats[d.nid][1]])
        struct.pack_into("<Q", b, 16, 1 << 60)
        struct.pack_into("<5I", b, BLOCK - 44, *[d.nid] * 5)
        m.blocks[m.nats[d.nid][1]] = bytes(b)
        _, files, _, _, wrong = self.read(self.path(m, sound=False))
        self.assertEqual((sorted(files), wrong), (["d", "d/x"], ["a node with addresses of the file is damaged"]))
        # And without any nodes, all of it is a hole.
        struct.pack_into("<5I", b, BLOCK - 44, *[0] * 5)
        m.blocks[m.nats[d.nid][1]] = bytes(b)
        self.assertEqual(self.read(self.path(m, sound=False))[4], ["the file is larger than what its nodes can have"])

    def test_cut_or_longer(self):
        m = self.small().finish()
        path = self.path(m)
        with open(path, "ab") as f:
            f.write(b"x" * 5000)
        self.compare(m, path)
        for n, want in ((m.length() - 1, [CUT]), (m.main * BLOCK, [CUT]), (m.cp * BLOCK + 100, ["the disk ends before the checkpoints"])):
            os.truncate(path, n)
            self.assertIn(want[0], self.read(path)[4], n)

    def test_prefixes(self):
        """What is said of a part is what is said of the whole. Only of an image that was unmounted: without its end, nobody knows that something came after the checkpoint."""
        m = self.small().finish()
        with open(self.path(m), "rb") as f:
            data = f.read()
        whole, _ = test_truncation.parse("f2fs", data)
        used = sorted(b * BLOCK for b in m.blocks if any(m.blocks[b]))
        cuts = sorted({max(at + n, 0) for at in used[::5] for n in (-1, 0, 1000)} | {used[-1] + BLOCK, len(data) - 1})
        for cut in cuts:
            part, state = test_truncation.parse("f2fs", data[:cut])
            self.assertIsNone(test_truncation.is_prefix(part, whole, "root") or test_truncation.spans_inside(part, 1, cut, "root"), cut)
            self.assertTrue(part.cut or state != test_truncation.DONE or test_truncation.any_cut(part), cut)

    def test_what_is_no_f2fs(self):
        m = self.small(features=0).finish()
        whole = m.blocks[0]
        for at, form, value in ((0, "<I", 1), (16, "<I", 11), (20, "<I", 8), (76, "<I", 513), (52, "<I", 3), (96, "<I", 4), (36, "<Q", 1000), (68, "<I", 1 << 31), (1664, "<I", 512)):
            b = bytearray(whole)
            struct.pack_into(form, b, 1024 + at, value)
            m.blocks[0] = m.blocks[1] = bytes(b)
            self.assertNotIn(b'"block_size"', self.same("parse", self.path(m, sound=False)).stdout, at)

    def test_damaged_files(self):
        """Any bytes changed: an answer, the same from both hosts."""
        r = random.Random(7)
        m = MADE.fixture()
        whole = m.blocks
        inner = [b for b, x in whole.items() if any(x)]
        for _ in range(24):
            m.blocks = whole.copy()
            for _ in range(4):
                at = r.choice(inner)
                b = bytearray(m.blocks[at])
                b[r.choice((r.randrange(len(b)), r.randrange(500), len(b) - 1 - r.randrange(60)))] = r.randrange(256)
                m.blocks[at] = bytes(b)
            self.same("parse", self.path(m, sound=False), "--dump", "json")

    def test_a_hunt(self):
        noise = random.Random(6).randbytes(3001)
        m = MADE.fixture()
        with open(self.path(m), "rb") as f:
            whole = f.read()
        said = self.reports(self.file(noise + whole + noise))
        self.assertRegex(said, r"@3001 +f2fs, sure, %d bytes" % len(whole))
        self.assertRegex(said, r"pieces.json +json, sure")
        # Its superblock is damaged, and the copy tells where the file system begins.
        said = self.reports(self.file(noise + bytes(3000) + whole[3000:] + noise))
        self.assertRegex(said, r"@3001 +f2fs, sure, %d bytes" % len(whole))
        said = self.reports(self.file(noise + whole[: 25 << 20]))
        self.assertRegex(said, r"@3001 +f2fs, \w+, %d bytes, end claimed, cut" % (25 << 20))
        self.assertNotIn("f2fs", self.reports(self.file(noise + whole[:1100] + noise)))


if __name__ == "__main__":
    unittest.main()
