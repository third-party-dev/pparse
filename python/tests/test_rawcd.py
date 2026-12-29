"""Raw images of CDs: the same tree as that of the plain image, tracks of each kind, damaged sectors, images that are cut anywhere, and cue sheets. Both hosts have to say the same."""

import os
import random
import re
import unittest

from tests import FIXTURES
from tests.test_disks import Disks, generator
from tests.test_hunt_buried import BURY, MISSING
from tests.test_truncation import is_prefix, parse

MADE = generator("rawcd")
ISO = MADE.iso9660.disc()
CD, CUE, PLAIN = (os.path.join(FIXTURES, "disks", n) for n in ("cd.bin", "cd.cue", "tiny.iso"))
SECTOR = MADE.SECTOR


class Cds(Disks):
    def tracks(self, path, *more):
        """The root's value, the values of the tracks, and the errors of the root."""
        root, got = self.nodes(path, "entry", *more)
        return root, [v for _, _, v, _ in got]

    def bytes_of(self, path, rest):
        return self.same("get", path + "#" + rest, "--bytes").stdout


class Rawcd(Cds):
    def same_files(self, path, track=1):
        """The files of a track are those of the plain image."""
        for name, data in MADE.iso9660.FILES.items():
            self.assertEqual(self.bytes_of(path, "dev+rawcd:/?id.index=%d#ns+iso9660:/%s" % (track, name.replace(" ", "%20"))), data, name)

    def test_the_fixture(self):
        with open(CD, "rb") as f, open(CUE, "rb") as g:
            self.assertEqual((f.read(), g.read()), (MADE.cd(), MADE.cue()))
        self.steps_that_save("rawcd", CD)
        self.steps_that_save("cue", CUE)
        root, tracks = self.tracks(CD)
        n = len(ISO) // 2048
        self.assertEqual(root, {"sector_size": SECTOR, "sectors": n + MADE.TONE, "first": 0, "tracks": 2})
        self.assertEqual([(t["index"], t["type"], t.get("mode"), t["first"], t["sectors"]) for t in tracks], [(1, "data", "mode1", 0, n), (2, "audio", None, n, MADE.TONE)])
        self.assertEqual(self.bytes_of(CD, "dev+rawcd:/?id.index=1"), ISO)
        self.assertEqual(self.bytes_of(CD, "dev+rawcd:/?id.index=2"), MADE.tone(MADE.TONE))
        self.same_files(CD)

    def test_the_tree_is_that_of_the_plain_image(self):
        plain, _ = parse("iso9660", ISO)
        raw, _ = parse("rawcd", MADE.cd())
        inside = raw.children[1].children[0].children[0]

        def values(n):
            return n.kind, n.value, n.span and (n.span.offset, n.span.length), [values(c) for c in n.children if c.kind != "node"]

        self.assertEqual(values(inside), values(plain))

    def test_other_sectors(self):
        n = len(ISO) // 2048
        xa = MADE.data_track(ISO, MADE.mode2)
        beside = b"".join(xa[i : i + SECTOR] + bytes(96) for i in range(0, len(xa), SECTOR))
        headless = b"".join(xa[i + 16 : i + SECTOR] for i in range(0, len(xa), SECTOR))
        for title, data, size in (("mode 2", xa, 2352), ("with subchannels", beside, 2448), ("without heads", headless, 2336)):
            with self.subTest(title=title):
                path = self.file(data)
                root, [t] = self.tracks(path)
                self.assertEqual((root["sector_size"], t["mode"], t["sectors"]), (size, "mode2-xa", n))
                self.assertEqual(self.bytes_of(path, "dev+rawcd:/?id.index=1"), ISO)
                self.same_files(path)

    def test_many_tracks(self):
        """Their ends are found to the sector, wherever they are."""
        rng = random.Random(5)
        image, want, n = b"", [], 0
        for i in range(9):
            sectors = rng.randrange(80, 400)
            kind = ("mode1", "audio", "mode2-xa")[i % 3]
            data = MADE.tone(sectors) if kind == "audio" else MADE.data_track(bytes([i]) * (sectors * 2048), MADE.mode1 if kind == "mode1" else MADE.mode2, n)
            image += data
            want.append((n, sectors, kind))
            n += sectors
        path = self.file(image)
        _, tracks = self.tracks(path)
        self.assertEqual([(t["first"], t["sectors"], t.get("mode", t["type"])) for t in tracks], want)
        self.steps_that_save("rawcd", path)

    def test_damaged_sectors(self):
        n = len(ISO) // 2048
        good = MADE.cd()
        self.assertEqual(self.tracks(CD, "--parser", "rawcd-checked")[0]["damaged"], 0)
        image = bytearray(good)
        for sector, at in ((5, 0), (20, 100), (n - 1, 2064)):
            image[sector * SECTOR + at] ^= 1
        path = self.file(bytes(image))
        # Nobody looks at the checksums if he isn't asked to, and one sector without its mark makes no track.
        self.assertEqual([t["sectors"] for t in self.tracks(path)[1]], [n, MADE.TONE])
        root, _ = self.tracks(path, "--parser", "rawcd-checked")
        self.assertEqual((root["damaged"], root["damaged_sectors"]), (3, [5, 20, n - 1]))
        self.assertIn(b"the checksum of some sectors is wrong", self.same("parse", path, "--parser", "rawcd-checked").stdout)
        second = MADE.mode2(0, b"x" * 2324, MADE.FORM2)
        self.assertEqual(self.tracks(self.file(second * 2 + second[:-4] + b"abcd"), "--parser", "rawcd-checked")[0]["damaged"], 1)

    def test_cut_anywhere(self):
        """Nothing in an image says how long it is, so a shorter one is one with fewer sectors. What is in it is the beginning of the same tree."""
        image = MADE.cd()
        whole, _ = parse("rawcd", image)
        for cut in [*range(0, 40, 7), *range(SECTOR - 9, SECTOR + 10, 9), *range(16 * SECTOR, len(image), 3 * SECTOR + 1111)]:
            with self.subTest(cut=cut):
                got, state = parse("rawcd", image[:cut])
                if cut < SECTOR:
                    self.assertNotEqual(state, "done")
                    continue
                self.assertEqual([sum(int(n) for n in re.findall(r"'sectors', (\d+)", v)) for v in (str(got.value), "".join(str(t.value) for t in got.children))], [cut // SECTOR] * 2)
                inside, first = (t.children[1].children[0].children for t in (got, whole))
                if inside:
                    self.assertIsNone(is_prefix(inside[0], first[0], "root"))

    def test_what_is_no_cd(self):
        for data in (b"\0" + b"\xff" * 10 + b"\0" + b"\xaa\0\0\1" + bytes(3000), bytes(5000), MADE.tone(3)):
            self.assertNotEqual(self.run_host("rust", "parse", self.file(data)).returncode, 0)

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_a_hunt_finds_it(self):
        track = MADE.data_track(ISO)
        for title, before, data, behind in (("mode 1", b"\x11" * 701, track, MADE.tone(3)), ("later on the disc", b"", MADE.data_track(ISO, MADE.mode2, 5000), b"\x22" * 9000), ("three sectors", b"\x33" * 50, track[: 3 * SECTOR], b"\x33" * 50)):
            with self.subTest(title=title):
                said = self.reports(self.file(before + data + behind))
                self.assertRegex(said, r"@%d +rawcd \(mode[12]\), sure, %d bytes" % (len(before), len(data)))
                self.assertTrue(title == "three sectors" or "iso9660, sure" in said)


class Cue(Cds):
    def sheet(self, text, **files):
        for name, data in files.items():
            self.file(data, name + ".bin")
        return self.file(text.encode(), "x.cue")

    def test_the_fixture(self):
        root, tracks = self.tracks(CUE)
        self.assertEqual((root["title"], root["catalog"], root["tracks"]), ("A tone after a disc", "0" * 13, 2))
        self.assertEqual([(t["name"], t["type"], t["file"], t["offset"], t.get("length")) for t in tracks], [("01", "data", "cd.bin", 0, 47 * SECTOR), ("02", "audio", "cd.bin", 47 * SECTOR, None)])
        self.assertEqual((tracks[1]["title"], tracks[1]["performer"]), ("Tone", "Nobody"))
        self.assertEqual(self.bytes_of(CUE, "ns+cue:/02"), MADE.tone(MADE.TONE))
        self.assertEqual(self.bytes_of(CUE, "ns+cue:/01#dev+rawcd:/?id.index=1#ns+iso9660:/hello.txt"), b"hello\n")

    def test_files_and_gaps(self):
        text = """\ufefffile "a b.bin" BINARY\r
track 1 MODE1/2048\r
index 1 0:0:0\r
TRACK 2 AUDIO\r
INDEX 00 00:00:10\r
INDEX 01 00:00:12\r
FILE c.bin MOTOROLA\r
TRACK 3 MODE2/2336\r
INDEX 01 00:01:00\r
FILE d.wav WAVE\r
TRACK 4 AUDIO\r
INDEX 01 00:00:00\r
"""
        path = self.sheet(text, **{"a b": bytes(10 * 2048) + b"g" * 2 * SECTOR + b"tone", "c": bytes(75 * 2336) + b"data"})
        _, tracks = self.tracks(path)
        self.assertEqual([(t["file"], t.get("offset"), t.get("length")) for t in tracks], [("a b.bin", 0, 20480), ("a b.bin", 20480 + 2 * SECTOR, None), ("c.bin", 75 * 2336, None), ("d.wav", None, None)])
        self.assertEqual((self.bytes_of(path, "ns+cue:/02"), self.bytes_of(path, "ns+cue:/03")), (b"tone", b"data"))

    def test_what_is_wrong(self):
        head = 'FILE "a.bin" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n'
        for text, message in (
            (head + "NONSENSE\n", "a line that is no command of a cue sheet"),
            (head + "TRACK 02 AUDIO\n", "nothing says where the track begins"),
            (head + "INDEX 01 00:00:99\n", "a line that is no command of a cue sheet"),
            (head + "TRACK 02 MODE9/1\nINDEX 01 00:00:09\n", "a type of track that is not known"),
            (head + "INDEX 01 00:09:00\nTRACK 02 AUDIO\nINDEX 01 00:00:09\n", "the track begins before the one in front of it"),
            ('FILE "a.bin" BINARY\n', "there is no track in it"),
        ):
            with self.subTest(message=message):
                self.assertIn(message.encode(), self.same("parse", self.sheet(text), "--parser", "cue").stdout)
        self.assertIn(b"No such file", self.same("get", self.sheet(head) + "#ns+cue:/01", "--bytes").stderr)
        self.assertNotEqual(self.same("get", self.sheet(head.replace("a.bin", "/etc/hostname")) + "#ns+cue:/01", "--bytes").returncode, 0)

    def test_cut_anywhere(self):
        for cut in range(0, len(MADE.cue()), 11):
            self.same("parse", self.file(MADE.cue()[:cut], "x.cue"), "--parser", "cue")
