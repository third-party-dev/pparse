"""ext2, ext3 and ext4 beside debugfs and dumpe2fs: every way to keep the blocks of a file, holes, links, and what is damaged. Both hosts have to say the same."""

import base64
import json
import os
import random
import re
import shutil
import struct
import subprocess
import unittest

from tests import FIXTURES
from tests.test_disks import Files, generator
from tests.test_hunt_buried import BURY, MISSING

MADE = generator("ext4")
DUMPE2FS = shutil.which("dumpe2fs", path=MADE.PATH)
HAVE = MADE.MKE2FS and MADE.DEBUGFS and DUMPE2FS and MADE.E2FSCK
#: What the tests of whole file systems try: the kind, KiB, and options.
LAYOUTS = (
    ("ext2, 1 KiB", "ext2", 9000, "-b", "1024"),
    ("ext2 without types", "ext2", 5000, "-b", "2048", "-O", "^filetype,^sparse_super,^resize_inode", "-N", "1000"),
    ("ext3, 4 KiB", "ext3", 12000, "-b", "4096"),
    ("ext4, 4 KiB", "ext4", 12000, "-b", "4096"),
    ("ext4, 1 KiB, in the inode", "ext4", 9000, "-b", "1024", "-O", "inline_data"),
    ("ext4, old checksums", "ext4", 20000, "-b", "1024", "-O", "^metadata_csum,uninit_bg,^64bit"),
    ("ext4, tables in all groups", "ext4", 20000, "-b", "1024", "-O", "meta_bg,^resize_inode,^flex_bg"),
    ("ext4, clusters", "ext4", 20000, "-b", "1024", "-O", "bigalloc", "-C", "8192"),
    ("ext4, 64 KiB", "ext4", 40000, "-b", "65536"),
)


class Ext4(Files):
    PARSER = "ext4"

    def bytes_of(self, path, name):
        return self.same("get", "%s#ns+ext4:/%s" % (path, name.replace(" ", "%20")), "--bytes").stdout

    def image(self, name="ext4.img"):
        with open(os.path.join(FIXTURES, "disks", name), "rb") as f:
            return bytearray(f.read())

    def test_the_fixtures(self):
        for name, variant in (("ext4.img", "ext4"), ("ext2.img", "ext2")):
            with self.subTest(name=name):
                path = os.path.join(FIXTURES, "disks", name)
                if HAVE and MADE.version() == MADE.VERSION:
                    again = os.path.join(self.dir, name)
                    MADE.image(name, again)
                    with open(again, "rb") as f:
                        self.assertEqual(f.read(), self.image(name))
                self.steps_that_save("ext4", path)
                root, files, _, areas, wrong = self.read(path)
                self.assertEqual((root["variant"], root["uuid"], root["state"], wrong, [e for _, e in files.values() if e]), (variant, MADE.UUID, "clean", [], []))
                self.assertEqual(set(files), {*MADE.FILES, *MADE.TARGETS, "docs", "docs/deep", "docs/second", "docs/null", "docs/disk", "docs/queue", "lost+found"})
                self.assertEqual({n: files[n][0]["linkname"] for n in MADE.TARGETS}, MADE.TARGETS)
                v = files["hello.txt"][0]
                self.assertEqual((v["mode"], v["uid"], v["gid"], v["mtime"], "crtime" in v), (0o640, 100000, 7, MADE.NOW, variant == "ext4"))
                self.assertEqual((files["empty"][0]["mtime"], files["docs/null"][0]["rdev"], files["docs/disk"][0]["rdev"]), (-5, [1, 3], [259, 300]))
                self.assertEqual([files["docs/second"][0][k] for k in ("typeflag", "linkname", "link", "target")], ["hardlink", "hello.txt", "hard", "hello.txt"])
                self.assertEqual(sum(n for word, _, n in areas if word == "free"), root["free"])
                self.assertEqual(self.contents(path), MADE.FILES)
                for n in ("docs/a hundred.txt", "docs/deep/sparse", "docs/second"):
                    self.assertEqual(self.bytes_of(path, n), MADE.FILES.get(n, b"hello\n"))
        self.assertEqual(self.same("get", path + "#ns+ext2:/?is.variant=ext2").returncode, 0)

    def tree_of_files(self):
        rng = random.Random(5)
        top = os.path.join(self.dir, "in")
        data = {"d/%d.bin" % i: rng.randbytes(rng.choice((0, 30, 100, 900, 5000))) for i in range(400)}
        data.update({"d/a b/ü": b"x", "d/a b/large": rng.randbytes(1500000), "d/a b/" + 250 * "n": b"long"})
        for name, b in data.items():
            path = os.path.join(top, name)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as f:
                f.write(b)
        return top, data

    def layouts(self, layouts):
        top, data = self.tree_of_files()
        for title, kind, kib, *options in layouts:
            with self.subTest(layout=title):
                path = os.path.join(self.dir, "x.img")
                MADE.make(path, kind, kib, "-d", top, *options)
                gone = ["d/%d.bin" % i for i in range(0, 400, 3)]
                pieces, holes = random.Random(1).randbytes(500000), bytes(300000) + b"middle" + bytes(400000) + b"end"
                # The blocks of the files that are gone are used for the one that comes next.
                MADE.debugfs(path, ["rm " + n for n in gone] + ["write p pieces", "write h d/holes"], {"p": pieces, "h": holes})
                subprocess.run([MADE.E2FSCK, "-fn", path], check=True, capture_output=True)
                left = {**{n: b for n, b in data.items() if n not in gone}, "pieces": pieces, "d/holes": holes}
                root, files, _, areas, wrong = self.read(path)
                self.assertEqual((wrong, {n: e for n, (_, e) in files.items() if e}), ([], {}))
                self.assertEqual({n for n, (v, _) in files.items() if v["typeflag"] == "directory"}, {"lost+found", "d", "d/a b"})
                there = self.contents(path)
                self.assertEqual(set(there), set(left))
                self.assertEqual([n for n in left if there[n] != left[n]], [])
                said = subprocess.run([DUMPE2FS, "-h", path], check=True, capture_output=True, text=True).stdout
                field = lambda name: int(re.search(name + r": +(\d+)", said).group(1))
                free = field("Free blocks")
                self.assertEqual((root["free"], root["blocks"], root["inodes"]), (free * root["block_size"], field("Block count"), field("Inode count")))
                self.assertGreater(root["free_areas"], 0)
                self.assertEqual(root["size"], sum(n for word, _, n in areas if word == "free") + root["size"] - free * root["block_size"])

    @unittest.skipUnless(HAVE, "needs mke2fs, debugfs and dumpe2fs")
    def test_beside_debugfs_with_lists_of_blocks(self):
        self.layouts(LAYOUTS[:3])

    @unittest.skipUnless(HAVE, "needs mke2fs, debugfs and dumpe2fs")
    def test_beside_debugfs_with_extents(self):
        self.layouts(LAYOUTS[3:6])

    @unittest.skipUnless(HAVE, "needs mke2fs, debugfs and dumpe2fs")
    def test_beside_debugfs_with_other_groups(self):
        self.layouts(LAYOUTS[6:])

    @unittest.skipUnless(HAVE, "needs mke2fs and debugfs")
    def test_a_damaged_superblock(self):
        path = os.path.join(self.dir, "x.img")
        MADE.make(path, "ext4", 20000, "-b", "1024")
        MADE.debugfs(path, ["write a a"], {"a": b"abc"})
        with open(path, "rb") as f:
            data = bytearray(f.read())
        # One wrong bit, and none at all.
        for damage in (slice(1024 + 0x90, 1024 + 0x91), slice(1024, 2048)):
            data[damage] = bytes(b ^ 1 for b in data[damage])
            root, files, _, _, wrong = self.read(self.file(bytes(data)), "--parser", "ext4")
            self.assertEqual((root["superblock"], set(files)), (8193, {"a", "lost+found"}))
            self.assertIn("the first superblock is damaged", wrong[0])

    def inode(self, data, number):
        """The place of an inode of ext4.img."""
        table = struct.unpack_from("<I", data, 2048 + 8)[0]
        return table * 1024 + (number - 1) * 256

    def test_features(self):
        data = self.image("ext2.img")
        for bit, says in ((0x1, ["compression"]), (0x80000, ["incompat-0x80000"])):
            struct.pack_into("<I", data, 1024 + 0x60, 2 | bit)
            root, files, _, _, wrong = self.read(self.file(bytes(data)))
            self.assertEqual((root["unsupported"], files, wrong), (says, {}, ["a feature is not supported: see `unsupported`"]))
        # What only says that a writer has to know it doesn't matter.
        struct.pack_into("<III", data, 1024 + 0x5C, 0x80000000, 2, 0x80000000)
        root, files, _, _, wrong = self.read(self.file(bytes(data)))
        self.assertEqual((wrong, "ro_compat-0x80000000" in root["features"], len(files)), ([], True, 15))
        struct.pack_into("<I", data, 1024 + 0x60, 8)
        root, files, _, _, wrong = self.read(self.file(bytes(data)))
        self.assertEqual((root["variant"], files, wrong), ("journal", {}, ["this is the journal of another file system"]))

    def damaged(self, change, name="ext2.img"):
        data = self.image(name)
        change(data)
        _, files, _, _, wrong = self.read(self.file(bytes(data)))
        return {n: e for n, (_, e) in files.items() if e}, wrong, files

    def test_encrypted_files(self):
        """Without the key, the bytes mean nothing. The file is listed, and has none."""
        data = self.image("ext2.img")
        at = struct.unpack_from("<I", data, 2048 + 8)[0] * 1024 + 17 * 128 + 0x20
        struct.pack_into("<I", data, at, 0x800)
        path = self.file(bytes(data))
        _, files, _, _, wrong = self.read(path)
        v, errors = files["docs/deep/pieces.json"]
        self.assertEqual((v["encrypted"], v["size"], errors, wrong), (True, 5000, [], []))
        self.assertIsNone(self.contents(path)["docs/deep/pieces.json"])

    def test_maps_that_go_wrong(self):
        """In ext2.img, inode 18 is `pieces.json`, with five blocks, and 19 is `sparse`."""
        at = struct.unpack_from("<I", self.image("ext2.img"), 2048 + 8)[0] * 1024
        blocks = lambda number: at + (number - 1) * 128 + 0x28
        size = lambda number: at + (number - 1) * 128 + 4
        pieces = "docs/deep/pieces.json"

        def put(*places):
            return lambda data: [struct.pack_into("<I", data, a, v) for a, v in places]

        first = struct.unpack_from("<I", self.image("ext2.img"), blocks(18))[0]
        for title, change, says in (
            ("outside", put((blocks(18) + 4, 5000)), "outside"),
            ("twice", put((blocks(18) + 8, first)), "is there twice"),
            ("a map of maps that leads to itself", put((size(18), 1 << 30), (blocks(18) + 4 * 14, 120), (120 * 1024, 120)), "is there twice"),
            ("a map in the map", put((size(18), 1 << 30), (blocks(18) + 4 * 13, first)), "outside|twice"),
        ):
            with self.subTest(title=title):
                errors, wrong, files = self.damaged(change)
                self.assertIn(pieces, errors)
                self.assertRegex(errors[pieces][0], says)
                self.assertEqual(len(files), 15)
        errors, _, files = self.damaged(put((size(18), 1 << 31)))
        self.assertEqual((errors, files[pieces][0]["size"]), ({}, 1 << 31))

    def test_extents_that_go_wrong(self):
        image = self.image()
        at = self.inode(image, 18) + 0x28
        self.assertEqual(struct.unpack_from("<HH", image, at), (0xF30A, 4))
        pieces = "docs/deep/pieces.json"
        for title, place, form, value, says in (
            ("no tree", at, "<H", 1, "map of its blocks is damaged"),
            ("too many", at + 2, "<H", 200, "map of its blocks is damaged"),
            ("a tree without an end", at + 6, "<H", 1, "map of its blocks is damaged|outside"),
            ("backwards", at + 12 + 12, "<I", 0, "map of its blocks is damaged"),
            ("outside", at + 12 + 8, "<I", 9999, "outside"),
            ("no length", at + 12 + 4, "<H", 0, "map of its blocks is damaged"),
        ):
            with self.subTest(title=title):
                errors, wrong, files = self.damaged(lambda data, a=place, f=form, v=value: struct.pack_into(f, data, a, v), "ext4.img")
                self.assertEqual((list(errors), wrong, len(files)), ([pieces], [], 15))
                self.assertRegex(errors[pieces][0], says)

    def test_checksums(self):
        def flip(place):
            def change(data):
                data[place] ^= 1

            return change

        image = self.image()
        errors, wrong, _ = self.damaged(flip(self.inode(image, 14) + 8), "ext4.img")
        self.assertEqual((errors, wrong), ({n: ["the checksum of the inode is wrong"] for n in ("hello.txt", "docs/second")}, []))
        errors, wrong, _ = self.damaged(flip(1024 + 0x90), "ext4.img")
        self.assertEqual((errors, wrong), ({}, ["the checksum of the superblock is wrong"]))
        errors, wrong, _ = self.damaged(flip(2048 + 0xC), "ext4.img")
        self.assertEqual((errors, wrong), ({}, ["the checksum of a group's descriptor is wrong"]))

    def test_directories_that_go_wrong(self):
        data = self.image("ext2.img")
        table = struct.unpack_from("<I", data, 2048 + 8)[0] * 1024
        block = lambda number: struct.unpack_from("<I", data, table + (number - 1) * 128 + 0x28)[0] * 1024
        docs, deep = block(12), block(13)
        entry = data.index(b"pieces.json", deep) - 8

        def change(place, form, *values):
            def f(data):
                struct.pack_into(form, data, place, *values)

            return f

        errors, wrong, files = self.damaged(change(entry, "<I", 12))
        self.assertEqual((list(errors), wrong), (["docs/deep/pieces.json"], []))
        errors, wrong, files = self.damaged(change(entry, "<I", 99999))
        self.assertEqual((errors, files["docs/deep/pieces.json"][0]["typeflag"]), ({"docs/deep/pieces.json": ["there is no such inode, or no file uses it"]}, "other"))
        for n in (0, 7, 6000):
            errors, wrong, files = self.damaged(change(entry + 4, "<H", n))
            self.assertEqual((errors, wrong, "docs/deep/sparse" in files, "docs/queue" in files), ({}, ["a block of a directory is damaged"], False, True))
        _, wrong, files = self.damaged(change(table + 128, "<H", 0o100644))
        self.assertEqual((wrong, files), (["the root directory is damaged"], {}))
        self.assertNotEqual(docs, deep)

    def test_cut_or_longer(self):
        whole = bytes(self.image())
        _, files, _, areas, wrong = self.read(self.file(whole[: 30 * 1024]))
        self.assertEqual((files, areas, wrong), ({}, [], ["the disk ends before the file system does"] * 2))
        _, files, _, areas, wrong = self.read(self.file(whole[: 60 * 1024]))
        self.assertEqual((len(files), areas, wrong), (15, [], ["the disk ends before the file system does"]))
        _, _, _, areas, wrong = self.read(self.file(whole + bytes(5000)))
        self.assertEqual((areas[-1], wrong), (("slack", len(whole), 5000), []))

    def test_what_is_no_ext(self):
        whole = self.image()
        for at, form, value in ((0x38, "<H", 0xEF54), (0x18, "<I", 7), (0x20, "<I", 0), (0x28, "<I", 24), (0, "<I", 31), (0x58, "<H", 100), (4, "<I", 0)):
            data = whole[:]
            struct.pack_into(form, data, 1024 + at, value)
            self.assertNotIn(b'"variant"', self.same("parse", self.file(bytes(data))).stdout, at)

    def crashed(self, options, how, broken=None):
        """An image whose newest blocks are only in its journal, and what it would be with them in their places: the same as pparse has to show."""
        old, new = (os.path.join(self.dir, n) for n in ("old.img", "new.img"))
        MADE.make(old, *options)
        MADE.debugfs(old, ["write a a", "mkdir d", "write a d/b", "write a gone"], {"a": b"old" * 700})
        shutil.copy(old, new)
        # Some blocks begin with the mark of the journal, and can't be written there as they are.
        marked = (b"\xc0\x3b\x39\x98" + bytes(1020)) * 9
        MADE.debugfs(new, ["rm gone", "write a d/c", "write m d/marked", "write j d/x.json", "mkdir d/e", "sif a mode 0100600", "ln a d/e/a2"], {"a": b"new" * 900, "m": marked, "j": b'{"one": 1}'})
        with open(old, "rb") as f, open(new, "rb") as g:
            a, b = f.read(), g.read()
        size = 1024 << struct.unpack_from("<I", a, 1024 + 0x18)[0]
        blocks = [i for i in range(len(a) // size) if a[i * size : (i + 1) * size] != b[i * size : (i + 1) * size]]
        some = blocks[: len(blocks) // 2]
        with open(os.path.join(self.dir, "x"), "wb") as f:
            f.write(b"\xee" * size * len(blocks))
        join = lambda l: ",".join(map(str, l))
        data = {"all": b"".join(b[i * size : (i + 1) * size] for i in blocks), "junk": b"\xee" * size * len(some)}
        # Older copies of some of them, which the second transaction replaces, and one block that is taken back.
        free = next(i for i in range(len(b) // size - 1, 0, -1) if not any(b[i * size : (i + 1) * size]))
        MADE.debugfs(old, ["jo " + how, "jw -b %s junk" % join(some), "jw -b %s all" % join(blocks), "jw -b %d one" % free, "jw -r %d" % free, "jc"], {**data, "one": b"\xee" * size})
        return old, new

    @unittest.skipUnless(HAVE, "needs mke2fs and debugfs")
    def test_a_journal(self):
        for title, options, how in (
            ("ext3", ("ext3", 8000, "-b", "1024"), ""),
            ("checksums", ("ext4", 16000, "-b", "4096"), "-c"),
            ("the second kind of checksums", ("ext4", 8000, "-b", "1024", "-O", "^64bit"), "-c -v 2"),
        ):
            with self.subTest(title=title):
                old, new = self.crashed(options, how)
                (root, files, _, areas, wrong), (root2, files2, _, areas2, wrong2) = self.read(old), self.read(new)
                self.assertEqual((root["journal"], root["state"], root2["journal"], wrong, wrong2), ("replayed", "dirty", "clean", [], []))
                self.assertIn("d/x.json", files)
                self.assertNotIn("gone", files)
                self.assertEqual(files, files2)
                self.assertEqual(self.contents(old), self.contents(new))
                self.assertEqual((root["free"], areas), (root2["free"], areas2))
                self.steps_that_save("ext4", old)
                # e2fsprogs says the same when it writes the blocks to their places.
                MADE.debugfs(old, ["jo", "jr", "jc"])
                self.assertEqual(self.read(old)[1], files)

    @unittest.skipUnless(HAVE, "needs mke2fs and debugfs")
    def test_a_damaged_journal(self):
        old, _ = self.crashed(("ext4", 16000, "-b", "4096"), "-c")
        with open(old, "rb") as f:
            data = f.read()
        log = [i for i in range(0, len(data), 4096) if data[i : i + 4] == b"\xc0\x3b\x39\x98"]
        kind = lambda i: struct.unpack_from(">I", data, i + 4)[0]
        commits = [i for i in log if kind(i) == 2]
        for title, place in (("the superblock", log[0] + 0x10), ("the first descriptor", log[1] + 12), ("a copy", log[1] + 4096 + 50), ("the second transaction's end", commits[1] + 60)):
            with self.subTest(title=title):
                image = bytearray(data)
                image[place] ^= 1
                root, files, _, _, wrong = self.read(self.file(bytes(image)))
                self.assertEqual(root["journal"], "damaged")
                self.assertIn("the journal is damaged, so what is on the disk can be old", wrong)
                if not title.startswith("the second"):
                    self.assertEqual((files["gone"][0]["size"], "d/x.json" in files), (2100, False))

    @unittest.skipUnless(HAVE, "needs mke2fs and debugfs")
    def test_a_journal_elsewhere(self):
        path = os.path.join(self.dir, "x.img")
        MADE.make(path, "ext3", 8000, "-b", "1024")
        with open(path, "rb") as f:
            data = bytearray(f.read())
        struct.pack_into("<I", data, 1024 + 0xE0, 0)
        struct.pack_into("<I", data, 1024 + 0x60, struct.unpack_from("<I", data, 1024 + 0x60)[0] | 4)
        root, files, _, _, wrong = self.read(self.file(bytes(data)))
        self.assertEqual((root["journal"], root["state"], list(files), len(wrong)), ("external", "dirty", ["lost+found"], 1))

    @unittest.skipUnless(HAVE, "needs mke2fs and debugfs")
    def test_attributes(self):
        rng = random.Random(3)
        path = os.path.join(self.dir, "x.img")
        want = {"user.small": b"hello", "user.none": b"", "security.selinux": b"system_u:object_r:etc_t:s0\0", "trusted.block": rng.randbytes(700), "user.binary": bytes(range(256))}
        for kind, *options in (("ext4", "-b", "4096"), ("ext2", "-b", "4096", "-I", "128"), ("ext4", "-b", "4096", "-O", "ea_inode")):
            with self.subTest(options=options):
                all_of_it = dict(want)
                MADE.make(path, kind, 16000, *options)
                if "ea_inode" in options:
                    all_of_it.update({"user.far%d" % i: rng.randbytes(3000) for i in range(2)})
                names = {"v%d" % i: v for i, v in enumerate(all_of_it.values())}
                # An access list as programs have it: 2, then (kind, rights, number).
                acl = struct.pack("<I", 2) + b"".join(struct.pack("<HHI", *e) for e in ((1, 6, 0xFFFFFFFF), (2, 4, 1000), (4, 4, 0xFFFFFFFF), (16, 4, 0xFFFFFFFF), (32, 0, 0xFFFFFFFF)))
                MADE.debugfs(path, ["write v0 a", *("ea_set a %s -f v%d" % (n, i) for i, n in enumerate(all_of_it) if all_of_it[n]), "ea_set a system.posix_acl_access -f acl", "link a b", "sif a links_count 2"], {**names, "acl": acl})
                all_of_it = {n: v for n, v in all_of_it.items() if v}
                all_of_it["system.posix_acl_access"] = acl
                _, files, _, _, wrong = self.read(path)
                self.assertEqual((wrong, files["a"][1], files["lost+found"][0].get("xattrs")), ([], [], None))
                # debugfs leaves out what it finds no room for, without a word.
                said = subprocess.run([MADE.DEBUGFS, "-R", "ea_list a", path], check=True, capture_output=True, text=True).stdout
                there = re.findall(r"^  (\S+) \(\d+\)", said, re.M)
                self.assertGreater(len(there), 4)
                self.assertTrue("ea_inode" not in options or "user.far0" in there)
                all_of_it = {n: v for n, v in all_of_it.items() if n in there}
                self.assertEqual({n: base64.urlsafe_b64decode(v + "=" * (-len(v) % 4)) for n, v in files["a"][0]["xattrs"].items()}, all_of_it)
                self.assertEqual(files["b"][0]["xattrs"], files["a"][0]["xattrs"])

    @unittest.skipUnless(HAVE, "needs mke2fs and debugfs")
    def test_deleted_files(self):
        path = os.path.join(self.dir, "x.img")
        for kind, *options in (("ext2", "-b", "1024"), ("ext4", "-b", "1024"), ("ext4", "-b", "1024", "-O", "inline_data,^metadata_csum,uninit_bg")):
            with self.subTest(options=options):
                MADE.make(path, kind, 8000, *options)
                back, over, small, other = b"back " * 9000, b"over " * 400, b"small", b"other" * 400
                MADE.debugfs(path, ["mkdir d", "write s d/stays", "write a first", "write b d/back", "write o over", "write s d/small", "write a last", "rm d/back", "rm d/small", "rm over"], {"a": other, "b": back, "o": over, "s": small})
                root, files, deleted, _, wrong = self.read(path)
                self.assertEqual((wrong, set(files)), ([], {"d", "d/stays", "first", "last", "lost+found"}))
                self.assertEqual({v["name"]: v["size"] for v in deleted}, {"d/back": len(back), "over": len(over), "d/small": 5})
                self.assertEqual({v["dtime"] for v in deleted}, {MADE.NOW})
                self.assertEqual(self.bytes_of(path, "d/back"), back)
                # Another file has the blocks of one of them, and nobody can give it back.
                with open(path, "rb") as f:
                    data = bytearray(f.read())
                at = data.index(b"over over")
                MADE.debugfs(path, ["setb %d" % (at // 1024), "find_free_block 1"])
                _, _, deleted, _, _ = self.read(path)
                self.assertEqual(len(deleted), 3)
                self.assertNotEqual(self.same("get", path + "#ns+ext4:/over", "--bytes").stdout, over)
                self.assertEqual(self.bytes_of(path, "d/back"), back)

    @unittest.skipUnless(HAVE, "needs mke2fs and debugfs")
    def test_files_that_were_open(self):
        """They have no name any more, but nobody gave their blocks back."""
        path = os.path.join(self.dir, "x.img")
        MADE.make(path, "ext4", 8000, "-b", "1024")
        data = {"a": b"a" * 3000, "b": b"b" * 3000}
        MADE.debugfs(path, ["write a a", "write b b", "sif a links_count 0", "sif b links_count 0", "sif a dtime 13", "unlink a", "unlink b", "ssv last_orphan 12"], data)
        _, files, deleted, _, _ = self.read(path)
        self.assertEqual((set(files), [(v["name"], v["orphan"], v.get("dtime")) for v in deleted]), ({"lost+found"}, [("a", True, None), ("b", True, None)]))
        self.assertEqual(self.bytes_of(path, "b"), data["b"])

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_a_hunt_finds_it(self):
        for name in ("ext4.img", "ext2.img"):
            data = bytes(self.image(name))
            path = self.file(b"\x11" * 700 + data + b"\x11" * 900)
            rows = [json.loads(line) for line in self.reports(path, "--as", "json").splitlines()]
            found = [r for r in rows if r["record"] == "finding" and r["parent"] == "1"]
            self.assertEqual([(r["offset"], r["length"], r["format"], r["confidence"], r["end"]) for r in found], [(700, len(data), "ext4", "sure", "exact")])
            self.assertIn("#ns+ext4:/docs/deep/pieces.json", [r["path"] for r in rows if r["record"] == "finding" and r["format"] == "json"][-1])

    @unittest.skipUnless(HAVE and os.path.exists(BURY.PPARSE), "needs mke2fs and the build for hunting")
    def test_a_hunt_does_not_find_the_copies(self):
        path = os.path.join(self.dir, "x.img")
        MADE.make(path, "ext4", 30000, "-b", "1024")
        rows = [json.loads(line) for line in self.reports(path, "--as", "json", "--all").splitlines()]
        self.assertEqual([(r["offset"], r["format"]) for r in rows if r["record"] == "finding"], [(0, "ext4")])


if __name__ == "__main__":
    unittest.main()
