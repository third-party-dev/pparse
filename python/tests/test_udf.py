"""UDF beside libudfread, 7-Zip and genisoimage: all kinds of partitions and sizes of blocks, bridge discs, and volumes on which something is wrong. Both hosts have to say the same."""

import ctypes
import os
import shutil
import struct
import subprocess
import unittest

from tests import FIXTURES
from tests.test_disks import Files, generator
from tests.test_hunt_buried import BURY, MISSING

MADE = generator("udf")
FIXTURE = os.path.join(FIXTURES, "disks", "tiny.udf")
MKUDFFS, GENISO, SEVEN = shutil.which("mkudffs", path="/usr/sbin:/sbin:" + os.environ.get("PATH", "")), shutil.which("genisoimage"), shutil.which("7z")
KINDS = [(k, b, r) for k in ("physical", "virtual", "sparable", "metadata") for b, r in ((2048, 0x102), (2048, 0x201), (512, 0x250), (4096, 0x260)) if k != "metadata" or r >= 0x250]
try:
    READER = ctypes.CDLL("libudfread.so.3")
except OSError:
    READER = None


def sparse(block):
    return b"A" * block + bytes((MADE.HOLE[1] - MADE.HOLE[0]) * block) + b"Z" * 100


class DirEntry(ctypes.Structure):
    _fields_ = [("type", ctypes.c_uint), ("name", ctypes.c_char_p)]


def by_reader(path):
    """The files of a volume as libudfread has them."""
    lib, pointer = READER, ctypes.c_void_p
    for name in ("udfread_init", "udfread_opendir", "udfread_readdir", "udfread_file_open"):
        getattr(lib, name).restype = pointer
    lib.udfread_file_size.restype, lib.udfread_file_read.restype = ctypes.c_int64, ctypes.c_ssize_t
    volume, out = pointer(lib.udfread_init()), {}
    assert lib.udfread_open(volume, path.encode()) == 0

    def walk(at):
        folder, entry, names = pointer(lib.udfread_opendir(volume, (at or "/").encode())), DirEntry(), []
        while lib.udfread_readdir(folder, ctypes.byref(entry)):
            names.append((entry.type, entry.name.decode()))
        lib.udfread_closedir(folder)
        for kind, name in names:
            full = at + "/" + name
            if name in (".", ".."):
                continue
            if kind == 1:
                out[full[1:]] = None
                walk(full)
                continue
            file = pointer(lib.udfread_file_open(volume, full.encode()))
            size = lib.udfread_file_size(file)
            data = ctypes.create_string_buffer(size + 1)
            assert lib.udfread_file_read(file, data, ctypes.c_size_t(size)) == size
            lib.udfread_file_close(file)
            out[full[1:]] = data.raw[:size]

    walk("")
    lib.udfread_close(volume)
    return out


class Udf(Files):
    PARSER = "udf"

    def bytes_of(self, path, name, driver="udf"):
        return self.same("get", "%s#ns+%s:/%s" % (path, driver, name.replace("%", "%25").replace(" ", "%20")), "--bytes").stdout

    def files_of(self, path, *more):
        root, files, others, _, wrong = self.read(path, *more)
        self.assertEqual((wrong, {n: e for n, (_, e) in files.items() if e}), ([], {}))
        return root, {n: v for n, (v, _) in files.items()}, others

    def test_the_fixture(self):
        with open(FIXTURE, "rb") as f:
            self.assertEqual(f.read(), MADE.tiny())
        self.steps_that_save("udf", FIXTURE)
        root, files, others = self.files_of(FIXTURE)
        self.assertEqual([root[k] for k in ("variant", "partitions", "label", "volume_set", "block_size", "state", "crtime")], ["2.50", ["physical", "metadata"], "TINY", "0123456789abcdefpparse", 512, "clean", 1714566608])
        self.assertEqual(set(files), {*MADE.FILES, "sparse.bin", "link", "tape", "docs", "docs/again.txt", "docs/deep", "[streams]/hello.txt/note"})
        self.assertEqual((files["link"]["linkname"], files["link"]["typeflag"], files["tape"]["typeflag"], files["tape"]["rdev"]), ("./docs/../hello.txt", "symlink", "chardev", [9, 128]))
        self.assertEqual((files["docs/again.txt"]["typeflag"], files["docs/again.txt"]["target"]), ("hardlink", "hello.txt"))
        big = files["Größe.txt"]
        self.assertEqual((big["mode"], big["uid"], big["gid"], big["atime"], big["atime_ns"], big["mtime"]), (0o4755, 1000, 100, 1714566608, 500000000, "1999-12-31 23:59:58"))
        self.assertEqual((files["sparse.bin"]["attributes"], files["docs"]["mode"]), (["hidden"], 0o755))
        self.assertEqual([(v["name"], v["size"]) for v in others], [("gone.txt", 15)])
        self.assertEqual((self.bytes_of(FIXTURE, "gone.txt"), self.bytes_of(FIXTURE, "[streams]/hello.txt/note")), (b"it was deleted\n", b"beside hello\n"))
        self.assertIn(b"2", self.same("get", FIXTURE + "#ns+udf:/日本.json#ns+json:/pieces/1").stdout)

    def test_all_kinds(self):
        for kind, block, revision in KINDS:
            with self.subTest(kind=kind, block=block, revision=hex(revision)):
                path = self.file(MADE.make(kind, block, revision))
                root, files, others = self.files_of(path)
                self.assertEqual((root["variant"], root["partitions"]), ("%x.%02x" % (revision >> 8, revision & 255), {"virtual": ["physical", kind], "metadata": ["physical", kind]}.get(kind, [kind])))
                self.assertEqual(("[streams]/hello.txt/note" in files, len(others)), (revision >= 0x200, 1))
                self.assertEqual({n: v["size"] for n, v in files.items() if n in MADE.FILES}, {n: len(d) for n, d in MADE.FILES.items()})
                for name, data in {"hello.txt": b"hello\n", "日本.json": MADE.FILES["日本.json"], "sparse.bin": sparse(block)}.items():
                    self.assertEqual(self.bytes_of(path, name), data, name)

    @unittest.skipUnless(READER, "needs libudfread")
    def test_beside_libudfread(self):
        """It knows no virtual and no sparable partitions, and only blocks of 2,048 bytes."""
        for kind, revision in (("physical", 0x102), ("physical", 0x201), ("metadata", 0x250), ("metadata", 0x260)):
            with self.subTest(kind=kind, revision=hex(revision)):
                path = self.file(MADE.make(kind, 2048, revision))
                _, files, _ = self.files_of(path)
                theirs = by_reader(path)
                self.assertEqual({n for n in files if not n.startswith("[streams]")}, set(theirs))
                for name, data in theirs.items():
                    # It gives the target of a link as it is stored, and a device as an empty file. A block with more extents is looked for in the first partition, whatever is written there; Linux looks in the right one.
                    if data is not None and name not in ("link", "tape") and (kind, name) != ("metadata", "sparse.bin"):
                        self.assertEqual(self.bytes_of(path, name), data, name)

    @unittest.skipUnless(GENISO and SEVEN, "needs genisoimage and 7z")
    def test_a_bridge_disc(self):
        for name, data in {"a/b c.txt": b"one\n", "a/größer.bin": MADE.PIECES * 40, "empty": b"", "x/y/z/日本": b"two"}.items():
            full = os.path.join(self.dir, "in", name)
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, "wb") as f:
                f.write(data)
        run = lambda *c: subprocess.run(c, check=True, capture_output=True, cwd=self.dir, env=dict(os.environ, LC_ALL="C.UTF-8")).stdout
        run(GENISO, "-quiet", "-R", "-J", "-udf", "-V", "BRIDGE", "-input-charset", "utf-8", "-o", "b.iso", "in")
        run(SEVEN, "x", "-tudf", "-oout", "b.iso")
        path = os.path.join(self.dir, "b.iso")
        root, files, _ = self.files_of(path)
        self.assertEqual((root["variant"], root["label"], root["hybrid"]), ("1.02", "BRIDGE", ["iso9660"]))
        theirs = {os.path.relpath(os.path.join(at, n), os.path.join(self.dir, "out")) for at, folders, names in os.walk(os.path.join(self.dir, "out")) for n in folders + names}
        self.assertEqual(set(files), theirs)
        for name in theirs:
            full = os.path.join(self.dir, "out", name)
            if os.path.isfile(full):
                with open(full, "rb") as f:
                    data = f.read()
                self.assertEqual((self.bytes_of(path, name), self.bytes_of(path, name, "iso9660")), (data, data), name)
        # It is known as UDF, and the other file system can still be asked for.
        self.assertIn(b'"variant", "1.02"', self.same("parse", path, "--depth", "1").stdout)
        with open(path, "rb") as f:
            disc = f.read()
        if os.path.exists(BURY.PPARSE):
            said = self.reports(self.file(b"\x11" * 777 + disc + b"\x22" * 5000))
            self.assertRegex(said, r"@777 +udf, ")
            self.assertNotIn("iso9660", said)
        # Without its anchors, only ISO 9660 is left.
        gone = bytearray(disc)
        for n in range(256, len(disc) // 2048):
            if disc[n * 2048 : n * 2048 + 2] == b"\2\0":
                gone[n * 2048 : n * 2048 + 16] = bytes(16)
        self.assertIn(b'"rock-ridge"', self.same("parse", self.file(bytes(gone)), "--depth", "1").stdout)

    @unittest.skipUnless(MKUDFFS, "needs mkudffs")
    def test_empty_volumes_of_mkudffs(self):
        for title, options, want in (
            ("hd", ["--utf8", "--blocksize=512", "--udfrev=2.01", "--label=Größe"], ("2.01", ["physical"], "Größe", "clean")),
            ("old", ["--blocksize=2048", "--udfrev=1.02", "--label=x"], ("1.02", ["physical"], "x", "clean")),
            ("long", ["--blocksize=4096", "--ad=long", "--strategy=4096", "--label=x"], ("2.01", ["physical"], "x", "clean")),
            ("cdrw", ["--media-type=cdrw", "--udfrev=2.01", "--label=x"], ("2.01", ["sparable"], "x", "clean")),
            ("cdr", ["--media-type=cdr", "--udfrev=1.50", "--label=x"], ("1.50", ["physical", "virtual"], "x", "dirty")),
        ):
            with self.subTest(title=title):
                path = self.file(b"", title)
                os.truncate(path, 4 << 20)
                said = subprocess.run([MKUDFFS, *options, path], check=True, capture_output=True).stdout.decode()
                if title == "cdr":  # the image ends where the disc was written last
                    os.truncate(path, (int(said.split("vatblock=")[1].split()[0]) + 1) * 2048)
                root, files, _ = self.files_of(path)
                self.assertEqual((root["variant"], root["partitions"], root["label"], root["state"]), want)
                self.assertEqual([n for n in files if not n.startswith("[streams]")], [])

    def damaged(self, change, kind="physical", block=2048, revision=0x201):
        image = bytearray(MADE.make(kind, block, revision))
        change(image, MADE.START * block)
        path = self.file(bytes(image))
        return path, self.read(path)

    def test_damage(self):
        """The rest of the volume is still read."""

        def wipe(*blocks):
            def change(d, at):
                for n in blocks:
                    d[n * 2048 : (n + 1) * 2048] = bytes(2048)
            return change

        def flip(place):
            def change(d, at):
                d[at + place] ^= 1
            return change

        _, (_, files, _, _, wrong) = self.damaged(wipe(96, 97, 98))
        self.assertEqual((wrong, len(files)), (["the descriptors of the volume are damaged: their reserve was read"], 13))
        _, (_, files, _, _, wrong) = self.damaged(wipe(256))
        self.assertEqual((wrong, len(files)), ([], 13))
        # The entry of hello.txt is block 3 of the partition: its number is wrong, and then its checksum.
        _, (_, files, _, _, wrong) = self.damaged(flip(3 * 2048))
        self.assertEqual((wrong, files["hello.txt"][1], files["docs/again.txt"][1]), ([], *[["there is no file entry where the name says it is"]] * 2))
        _, (_, files, _, _, _) = self.damaged(flip(3 * 2048 + 44))
        self.assertEqual(files["hello.txt"][1], ["the checksum of the file entry is wrong"])
        # A name in the root directory, which is block 2: the first one is that of the directory itself.
        _, (_, files, _, _, wrong) = self.damaged(flip(2 * 2048 + 40 + 17))
        self.assertEqual((files["hello.txt"][1], len(files)), (["the checksum of the name is wrong"], 13))
        _, (_, files, _, _, wrong) = self.damaged(flip(2 * 2048 + 40))
        self.assertEqual((wrong, files), (["a name in a directory is damaged, and those behind it are not read"], {}))

        def lead_back(d, at):
            # docs/deep is the root again. Its checksums are left out, as they would be wrong.
            i = d.index(b"\x08deep") - 38
            struct.pack_into("<I", d, i + 24, 1)

        _, (_, files, _, _, _) = self.damaged(lead_back)
        self.assertIn("docs/deep", files)
        self.assertNotIn("docs/deep/docs", files)

        def outside(d, at):
            # The first extent of sparse.bin lies behind the partition.
            struct.pack_into("<I", d, at + 6 * 2048 + 216 + 4, 1 << 30)

        _, (_, files, _, _, _) = self.damaged(outside)
        self.assertEqual(files["sparse.bin"][1], ["the checksum of the file entry is wrong"])
        for change, message in ((wipe(256, *range(256 + 90, 400)), "there is no anchor"), (wipe(96, 98, 112, 114), "the descriptors of the volume or of its partitions"), (wipe(257), "there is no file set")):
            path = self.damaged_file(change)
            self.assertIn(message.encode(), self.same("parse", path, "--parser", "udf").stdout)

    def damaged_file(self, change):
        image = bytearray(MADE.make())
        change(image, MADE.START * 2048)
        return self.file(bytes(image))

    def test_every_byte_can_be_wrong(self):
        """An error, but never one of the plugin."""
        image = MADE.make("metadata", 512, 0x250)
        start = MADE.START * 512
        places = [*range(96 * 512, 100 * 512, 37), *range(start, start + 40 * 512, 211)]
        for at in places[:: max(len(places) // 40, 1)]:
            for value in (0xFF, 0x80):
                broken = bytearray(image)
                broken[at] ^= value
                said = self.run_host("rust", "parse", self.file(bytes(broken)), "--parser", "udf")
                self.assertNotIn(b"trap", said.stdout + said.stderr, at)

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_a_hunt_finds_it(self):
        for kind, block, revision in KINDS:
            with self.subTest(kind=kind, block=block):
                image = MADE.make(kind, block, revision)
                said = self.reports(self.file(b"\x11" * 501 + image + b"\x22" * 9000))
                self.assertRegex(said, r"@501 +udf, .* %d bytes" % (len(image) - (0 if kind == "virtual" else block)))
                self.assertIn("日本.json", said)
