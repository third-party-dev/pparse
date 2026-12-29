"""ISO 9660 beside xorriso and genisoimage: names of each kind, files in several extents and compressed ones, sessions, boot images, discs that are partitioned disks as well, and discs on which something is wrong. Both hosts have to say
the same."""

import os
import shutil
import struct
import subprocess
import unittest

from tests import FIXTURES
from tests.test_disks import Files, generator
from tests.test_hunt_buried import BURY, MISSING

MADE = generator("iso9660")
XORRISO, GENISO = shutil.which("xorriso"), shutil.which("genisoimage")
FIXTURE = os.path.join(FIXTURES, "disks", "tiny.iso")
FAT = os.path.join(FIXTURES, "disks", "fat12.img")
SECTOR = MADE.SECTOR
DEEP = "a/b/c/d/e/f/g/h/i/j"


class Iso(Files):
    PARSER = "iso9660"

    def bytes_of(self, path, name, driver="iso9660"):
        return self.same("get", "%s#ns+%s:/%s" % (path, driver, name.replace("%", "%25").replace(" ", "%20")), "--bytes").stdout

    def run_in(self, *command):
        return subprocess.run(command, check=True, capture_output=True, cwd=self.dir, env=dict(os.environ, SOURCE_DATE_EPOCH=str(MADE.NOW), LC_ALL="C.UTF-8")).stdout

    def folder(self, name, files):
        for path, data in files.items():
            full = os.path.join(self.dir, name, path)
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, "wb") as f:
                f.write(data)
        return name

    def files_of(self, path, *more):
        root, files, others, _, wrong = self.read(path, *more)
        self.assertEqual((wrong, {n: e for n, (_, e) in files.items() if e}), ([], {}))
        return root, {n: v for n, (v, _) in files.items()}, others

    def test_the_fixture(self):
        with open(FIXTURE, "rb") as f:
            self.assertEqual(f.read(), MADE.disc())
        self.steps_that_save("iso9660", FIXTURE)
        root, files, others = self.files_of(FIXTURE)
        self.assertEqual([root[k] for k in ("variant", "views", "label", "publisher", "mtime")], ["rock-ridge", ["plain", "rock-ridge", "joliet"], "TINY", "NOBODY", MADE.NOW])
        self.assertEqual(set(files), {*MADE.FILES, "docs", "docs/second.txt", "link", "[boot]/1-x86.img"})
        self.assertEqual((files["docs/second.txt"]["typeflag"], files["docs/second.txt"]["target"], files["link"]["linkname"]), ("hardlink", "hello.txt", "docs/../hello.txt"))
        self.assertEqual((files["docs/a file with a long name.text"]["mode"], files["docs/a file with a long name.text"]["short_name"]), (0o600, "A_FILE_W.TEX"))
        self.assertEqual([(v["name"], v["view"], v["attributes"]) for v in others], [("Nur für Windows.txt", "joliet", ["hidden"])])
        for name, data in {**MADE.FILES, "docs/second.txt": b"hello\n", "[boot]/1-x86.img": MADE.BOOT, "Nur für Windows.txt": MADE.ONLY_JOLIET}.items():
            self.assertEqual(self.bytes_of(FIXTURE, name), data, name)
        self.assertIn(b"1", self.same("get", FIXTURE + "#ns+iso9660:/pieces.json#ns+json:/pieces/1").stdout)

    def test_other_views(self):
        root, files, others = self.files_of(FIXTURE, "--parser", "iso9660-joliet")
        self.assertEqual((root["variant"], root["label"], others), ("joliet", "Größe", []))
        self.assertIn("Nur für Windows.txt", files)
        root, files, others = self.files_of(FIXTURE, "--parser", "iso9660-plain")
        self.assertEqual((root["variant"], "DOCS/A_FILE_W.TEX" in files, len(others)), ("plain", True, 1))
        self.assertEqual(self.bytes_of(FIXTURE, "Nur für Windows.txt", "iso9660-joliet"), MADE.ONLY_JOLIET)
        self.assertEqual(self.bytes_of(FIXTURE, "HELLO.TXT", "iso9660-plain"), b"hello\n")

    @unittest.skipUnless(XORRISO, "needs xorriso")
    def test_the_fixture_beside_xorriso(self):
        self.run_in(XORRISO, "-osirrox", "on", "-indev", FIXTURE, "-extract", "/", "out")
        for name, data in MADE.FILES.items():
            with open(os.path.join(self.dir, "out", name), "rb") as f:
                self.assertEqual(f.read(), data, name)

    @unittest.skipUnless(XORRISO and GENISO, "needs xorriso and genisoimage")
    def test_names(self):
        files = {"hello.txt": b"hello\n", "docs/A name with 'spaces', äöü €.text": b"long\n" * 900, "docs/empty": b"", "docs/numbers.bin": bytes(range(256)) * 90, **{"many/file number %03d.dat" % i: b"%d" % i for i in range(150)}}
        src = self.folder("src", files)
        flat = {"HELLO.TXT": b"hello\n", "DOCS/NUMBERS.BIN": bytes(range(256)) * 90}
        path = os.path.join(self.dir, "x.iso")
        for title, command, variant in (
            ("Rock Ridge", (GENISO, "-quiet", "-R"), "rock-ridge"),
            ("Joliet", (GENISO, "-quiet", "-J", "-joliet-long"), "joliet"),
            ("both, by xorriso", (XORRISO, "-as", "mkisofs", "-quiet", "-R", "-J"), "rock-ridge"),
        ):
            with self.subTest(title=title):
                self.run_in(*command, "-o", path, src)
                root, got, others = self.files_of(path)
                self.assertEqual((root["variant"], others), (variant, []))
                self.assertEqual({n: v["size"] for n, v in got.items() if v["typeflag"] == "regular"}, {n: len(d) for n, d in files.items()})
                self.assertEqual(self.contents(path), files)
        self.run_in(GENISO, "-quiet", "-iso-level", "1", "-o", path, self.folder("flat", {k.lower(): v for k, v in flat.items()}))
        self.assertEqual((self.files_of(path)[0]["variant"], self.contents(path)), ("plain", flat))

    @unittest.skipUnless(XORRISO and GENISO, "needs xorriso and genisoimage")
    def test_kinds_of_files(self):
        src = os.path.join(self.dir, self.folder("src", {"one": b"one", DEEP + "/deep.txt": b"deep"}))
        os.link(os.path.join(src, "one"), os.path.join(src, "two"))
        os.mkfifo(os.path.join(src, "pipe"))
        targets = {"l1": "one", "l2": "/etc/x/../y", "l3": "../../.", "l4": "x" * 90 + "/" + "y" * 60}
        for name, target in targets.items():
            os.symlink(target, os.path.join(src, name))
        os.chmod(os.path.join(src, "one"), 0o4751)
        path = os.path.join(self.dir, "x.iso")
        for command in ((GENISO, "-quiet", "-R"), (XORRISO, "-as", "mkisofs", "-quiet", "-R")):
            with self.subTest(command=os.path.basename(command[0])):
                if command[0] == XORRISO:
                    # genisoimage makes entries for this one that are damaged.
                    targets["l5"] = "x" * 240 + "/" + "y" * 200
                    os.symlink(targets["l5"], os.path.join(src, "l5"))
                self.run_in(*command, "-o", path, src)
                _, files, _ = self.files_of(path)
                self.assertEqual((files["pipe"]["typeflag"], files["one"]["mode"], files["two"]["typeflag"], files["two"]["target"]), ("fifo", 0o4751, "hardlink", "one"))
                self.assertEqual({n: files[n]["linkname"] for n in targets}, targets)
                # Plain names go eight levels deep. What is deeper was moved elsewhere, and is where it belongs all the same.
                self.assertEqual({n for n in files if n.split("/")[0] == "a"}, {DEEP[: i * 2 + 1] for i in range(10)} | {DEEP + "/deep.txt"})

    @unittest.skipUnless(XORRISO and GENISO, "needs xorriso and genisoimage")
    def test_sessions(self):
        one, two = self.folder("one", {"stays.txt": b"stays", "gone.txt": b"gone", "new.txt": b"old"}), self.folder("two", {"new.txt": b"new!", "more.txt": b"more"})
        path = os.path.join(self.dir, "x.iso")
        self.run_in(XORRISO, "-outdev", path, "-map", one, "/", "-commit", "-rm", "/gone.txt", "--", "-map", two + "/new.txt", "/new.txt", "-map", two + "/more.txt", "/more.txt", "-commit")
        appended = os.path.join(self.dir, "y.iso")
        self.run_in(GENISO, "-quiet", "-R", "-o", appended, one)
        first = os.path.getsize(appended) // SECTOR
        start = -(-first // 32) * 32
        self.run_in(GENISO, "-quiet", "-R", "-M", appended, "-C", "0,%d" % start, "-o", "z.iso", two)
        with open(appended, "ab") as f, open(os.path.join(self.dir, "z.iso"), "rb") as g:
            f.write(bytes((start - first) * SECTOR) + g.read())
        for name, stays, old in ((path, {"stays.txt": b"stays"}, {"gone.txt", "new.txt"}), (appended, {"stays.txt": b"stays", "gone.txt": b"gone"}, {"new.txt"})):
            with self.subTest(name=os.path.basename(name)):
                root, _, others = self.files_of(name)
                self.assertEqual((root["sessions"], self.contents(name)), (2, {**stays, "new.txt": b"new!", "more.txt": b"more"}))
                self.assertEqual({(v["name"], v["view"]) for v in others}, {(n, "session-1") for n in old})
                self.steps_that_save("iso9660", name)

    @unittest.skipUnless(XORRISO, "needs xorriso")
    def test_a_disc_that_is_a_disk(self):
        path = os.path.join(self.dir, "x.iso")
        self.run_in(XORRISO, "-as", "mkisofs", "-quiet", "-R", "-append_partition", "2", "0xef", FAT, "-appended_part_as_gpt", "-e", "--interval:appended_partition_2:all::", "-no-emul-boot", "-o", path, self.folder("src", {"hello.txt": b"hello"}))
        root, files, _ = self.files_of(path)
        self.assertEqual((root["hybrid"], files["[boot]/1-efi.img"]["platform"]), (["mbr", "gpt"], "efi"))
        inside = self.same("get", FAT + "#ns+vfat:/hello.txt", "--bytes").stdout
        self.assertEqual(self.same("get", path + "#ns+iso9660:/[boot]/1-efi.img#ns+vfat:/hello.txt", "--bytes").stdout, inside)
        self.assertEqual(self.same("get", path + "#dev+gpt:/?id.index=2#ns+vfat:/hello.txt", "--bytes").stdout, inside)
        if os.path.exists(BURY.PPARSE):
            said = self.reports(path)
            self.assertRegex(said, r"@0 +iso9660, sure")
            self.assertNotIn("gpt", said)

    @unittest.skipUnless(GENISO, "needs genisoimage")
    def test_boot_images(self):
        path = os.path.join(self.dir, "x.iso")
        src = self.folder("src", {"boot/loader.bin": MADE.BOOT, "floppy.img": bytes(1474560)})
        self.run_in(GENISO, "-quiet", "-R", "-b", "boot/loader.bin", "-no-emul-boot", "-boot-load-size", "4", "-c", "boot/catalog", "-eltorito-alt-boot", "-b", "floppy.img", "-o", path, src)
        rows = [v for k, _, v, _ in self.nodes(path, "area")[1] if v["area"] == "boot" and "index" in v]
        self.assertEqual([(v["index"], v["platform"], v["emulation"], v["file"]) for v in rows], [(1, "x86", "none", "boot/loader.bin"), (2, "x86", "floppy-1.44M", "floppy.img")])

    def test_what_is_wrong(self):
        at = lambda sector, offset=0: sector * SECTOR + offset
        with open(FIXTURE, "rb") as f:
            good = f.read()
        hello, long = good.index(b"HELLO.TXT;1") - 33, good.index(b"A_FILE_W.TEX;1") - 33
        docs = good.index(b"\x04DOCS") - 32
        second = good.index(b"PIECES.JSO;1", good.index(b"PIECES.JSO;1") + 1) - 33
        le = lambda n: struct.pack("<I", n)
        zf = good.index(b"ZF\x10")
        for title, where, data, name, message in (
            ("numbers that differ", hello + 10, le(5), "hello.txt", "a number is there in both byte orders, and they don't agree"),
            ("a file outside", hello + 2, MADE.both(5000), "hello.txt", "it lies behind the end of the disc"),
            ("a directory that is none", docs + 2, MADE.both(33), None, "a directory whose first record is not that of itself"),
            ("a directory in itself", docs + 2, MADE.both(24), "docs", "the directory was there already: it has a second name, or is inside of itself"),
            ("a record that is too short", hello, b"\x20", None, "a record of a directory is damaged"),
            ("entries that lead nowhere", good.index(b"CE\x1c", long) + 4, MADE.both(9000), "docs/a file wit", "the entries of Rock Ridge behind the name are damaged"),
            ("entries that lead to themselves", at(28, 18), MADE.ce(28, 18, 28), "docs/a file wit", "the entries of Rock Ridge behind the name are damaged"),
            ("a last part of another file", second + 33, good[second + 33 : second + 150].replace(b"PIECES", b"QIECES").replace(b"pieces", b"qieces"), "pieces.json", "the last part of the file is missing"),
            ("a table of blocks that goes back", at(36, 20), le(1 << 30), "docs/small.txt", "the file is marked as compressed with zisofs, but its blocks make no sense"),
            ("another compression", zf + 4, b"PZ", "docs/small.txt", "the file is marked as compressed with zisofs, but its blocks make no sense"),
            ("a catalog without its mark", at(29, 30), b"\0\0", None, "the boot catalog is damaged"),
            ("a catalog with a wrong sum", at(29, 5), b"x", None, "the boot catalog is damaged"),
            ("no end", at(19), b"\3", None, "the list of volume descriptors has no end"),
        ):
            with self.subTest(title=title):
                image = bytearray(good)
                image[where : where + len(data)] = data
                path = self.file(bytes(image), "wrong.iso")
                _, files, _, _, wrong = self.read(path)
                self.assertIn(message, files[name][1] if name else wrong)
                self.assertIn("docs", files)

    def test_a_damaged_block(self):
        with open(FIXTURE, "rb") as f:
            image = bytearray(f.read())
        image[36 * SECTOR + 60] ^= 0xFF
        got = self.same("get", self.file(bytes(image)) + "#ns+iso9660:/docs/small.txt", "--bytes")
        self.assertNotEqual(got.stdout, MADE.FILES["docs/small.txt"])
        self.assertTrue(got.stderr)

    def test_cut_or_longer(self):
        with open(FIXTURE, "rb") as f:
            good = f.read()
        root, files, _, areas, wrong = self.read(self.file(good[: 37 * SECTOR]))
        self.assertEqual((wrong, areas[1:]), (["the disk ends before the file system does"], []))
        self.assertIn("docs/small.txt", files)
        _, _, _, areas, wrong = self.read(self.file(good + bytes(5000)))
        self.assertEqual((wrong, areas[-1]), ([], ("slack", len(good), 5000)))
        self.assertEqual(self.read(self.file(good[: 16 * SECTOR + 100]), "--parser", "iso9660")[1], {})

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_a_hunt_finds_it(self):
        with open(FIXTURE, "rb") as f:
            good = f.read()
        said = self.reports(self.file(b"\x11" * 5001 + good + b"\x22" * 3000))
        self.assertRegex(said, r"@5001 +iso9660, sure, %d bytes" % len(good))
        said = self.reports(self.file(b"\x11" * 77 + good[:60000]))
        self.assertRegex(said, r"@77 +iso9660, \w+")
