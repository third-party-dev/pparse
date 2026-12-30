"""GIF, FLAC and TIFF: what is in them, and above all where they end, which none of them says."""

import os
import random
import struct
import subprocess
import tempfile
import unittest

from tests import FIXTURES
from tests.files import generator
from tests.test_disks import Disks

MADE = generator("media")
MEDIA = os.path.join(FIXTURES, "media")
NOISE = random.Random(54).randbytes(5000)


def data(name):
    with open(os.path.join(MEDIA, name), "rb") as f:
        return f.read()


class Media(Disks):
    def look(self, b):
        """The value of the root, and (kind, offset, length, value, errors) of its children, as both hosts say."""
        root, nodes = self.nodes(self.file(b))
        return root, [(kind, *(s[1:] if s else (None, None)), v, e) for kind, s, v, e in nodes]

    def messages(self, b, parser):
        out = self.same("parse", self.file(b), "--parser", parser).stdout.decode()
        return [line.strip(" !").split(": ", 1)[1] for line in out.splitlines() if line.startswith("  !") or line.startswith("    !")]

    def length(self, b):
        out = self.same("parse", self.file(b)).stdout.decode()
        return int(out.split("+", 1)[1].split(" ")[0])


class All(Media):
    def test_the_fixtures_are_what_the_script_makes(self):
        with tempfile.TemporaryDirectory() as d:
            subprocess.run(["python3", MADE.__file__, d], check=True)
            for name in MADE.FILES:
                with open(os.path.join(d, name), "rb") as f:
                    self.assertEqual(f.read(), data(name), name)

    def test_the_end_is_found_between_other_bytes(self):
        for name in MADE.FILES:
            b, parser = data(name), {"gif": "gif", "flac": "flac", "tif": "tiff"}[name.rsplit(".")[-1]]
            self.assertEqual(self.length(b + NOISE), len(b), name)
            for behind, sure in ((NOISE, "likely"), (b"", "sure")):  # the end of the file confirms it
                self.assertRegex(self.reports(self.file(NOISE + b + behind)), r"@5000 +%s[^,]*, %s, %d bytes" % (parser, sure, len(b)), name)

    def test_a_cut_one(self):
        for name in MADE.FILES:
            b = data(name)
            said = self.reports(self.file(NOISE + b[: len(b) - 1]))
            self.assertNotIn(" sure, ", said.replace("# 0 sure, ", ""), name)

    def test_steps_that_save(self):
        for name, parser in (("tiny.gif", "gif"), ("tiny.flac", "flac"), ("pages.tif", "tiff"), ("bigtiff.tif", "tiff")):
            self.steps_that_save(parser, os.path.join(MEDIA, name))

    def test_damage(self):
        """Nothing hangs, and both hosts say the same."""
        r = random.Random(7)
        for name in MADE.FILES:
            for _ in range(6):
                b = bytearray(data(name))
                for _ in range(3):
                    b[r.randrange(4, len(b))] = r.choice((0, 1, 0x7F, 0x80, 0xFF, r.randrange(256)))
                self.same("parse", self.file(bytes(b)), "--dump", "json")


class Gif(Media):
    def test_the_blocks(self):
        root, nodes = self.look(data("tiny.gif"))
        self.assertEqual(root, {"version": "89a", "width": 40, "height": 30, "colors": 4})
        self.assertEqual([(n[0], n[3]) for n in nodes], [
            ("application", {"name": "NETSCAPE2.0"}), ("comment", None),
            ("image", {"left": 0, "top": 0, "width": 40, "height": 30, "interlaced": False, "delay": 50}),
            ("image", {"left": 4, "top": 2, "width": 8, "height": 8, "interlaced": True, "colors": 4, "delay": 7}),
        ])
        at, n = nodes[1][1:3]
        self.assertEqual(data("tiny.gif")[at : at + n], b"\x0ctwo pictures\0")

    def test_long_pictures(self):
        """The pieces go on over many reads."""
        pixels = b"\2" + MADE.pieces(random.Random(1).randbytes(300_000))
        b = data("tiny.gif")[:25] + (b"\x2c" + bytes(4) + b"\x28\0\x1e\0\0" + pixels) * 2 + b"\x3b"
        self.assertEqual([n[2] for n in self.look(b + NOISE)[1]], [len(pixels) - 1] * 2)
        self.assertEqual(self.length(b + NOISE), len(b))

    def test_what_is_wrong(self):
        b = data("tiny.gif")
        self.assertEqual(self.messages(b[:-1] + b"\x99", "gif"), ["a block has a kind that GIF does not have"])
        self.assertEqual(self.messages(b[:78] + b"\x40" + b[79:], "gif"), ["the codes of a picture have an impossible size"])
        self.assertEqual(self.messages(b[:-1], "gif"), ["the file ends before the picture does"])


class Flac(Media):
    def test_the_blocks(self):
        b = data("tiny.flac")
        root, nodes = self.look(b)
        self.assertEqual(root, {"rate": 44100, "channels": 2, "bits": 16, "samples": 306})
        self.assertEqual([n[3] for n in nodes], [{"type": t} for t in ("streaminfo", "vorbis-comment", "padding")] + [{"frames": 5, "samples": 306}])
        self.assertEqual(nodes[3][1:3], (98, len(b) - 98))

    def test_the_number_of_samples_is_not_known(self):
        """Or it is wrong: then the frames go on for as long as there are some."""
        b = data("tiny.flac")
        for samples, wrong in ((0, []), (100, ["the frames have more samples than the file says"])):
            c = b[:22] + struct.pack(">I", samples) + b[26:]
            self.assertEqual(self.length(c + NOISE), len(b))
            self.assertEqual(self.messages(c, "flac"), wrong)

    def test_what_is_wrong(self):
        b = data("tiny.flac")
        self.assertEqual(self.messages(b[:150] + bytes([b[150] ^ 1]) + b[151:], "flac"), ["the checksum of a frame does not match"])
        self.assertEqual(self.messages(b[:98] + bytes(100), "flac"), ["a frame is damaged, or does not begin where the last one ends"])
        self.assertEqual(self.messages(b[:-1], "flac"), ["the file ends before the sound does"])

    def test_the_longest_frame(self):
        """65535 samples of 8 channels, as they are."""
        x = random.Random(2).randbytes(65535 * 2)
        head = b"\xff\xf8\x79\x78\x00\xff\xfe"
        frame = head + MADE.crc(head, 7, 8) + (b"\x02" + x) * 8
        frame += bytes.fromhex("%04x" % sum16(frame))
        info = struct.pack(">HH", 65535, 65535) + bytes(6) + (44100 << 44 | 7 << 41 | 15 << 36 | 2 * 65535).to_bytes(8, "big") + bytes(16)
        b = b"fLaC\x80\0\0\x22" + info + frame * 2
        self.assertEqual(self.length(b + NOISE), len(b))
        self.assertEqual(self.look(b)[1][1][3:], ({"frames": 2, "samples": 2 * 65535}, []))


def sum16(b):
    table = [int.from_bytes(MADE.crc(bytes([i]), 0x8005, 16), "big") for i in range(256)]
    v = 0
    for c in b:
        v = (v << 8 & 0xFFFF) ^ table[v >> 8 ^ c]
    return v


class Tiff(Media):
    PAGE = {"width": 16, "height": 16, "compression": 1, "bits": 8, "samples": 1, "pieces": 4}
    SECOND = {"width": 9, "height": 5, "compression": 1, "bits": 8, "samples": 1, "pieces": 1}

    def test_the_directories(self):
        root, nodes = self.look(data("pages.tif"))
        self.assertEqual(root, {"version": "6.0", "order": "little"})
        self.assertEqual([(n[0], n[3]) for n in nodes], [
            ("page", self.PAGE), ("directory", {"tag": 330, "width": 4, "height": 4, "compression": 1, "bits": 8, "samples": 1}), ("directory", {"tag": 34665}), ("page", self.SECOND),
        ])
        for name, want in (("big-endian.tif", {"version": "6.0", "order": "big"}), ("bigtiff.tif", {"version": "BigTIFF", "order": "little"})):
            root, nodes = self.look(data(name))
            self.assertEqual((root, [n[3] for n in nodes]), (want, [self.PAGE, self.SECOND]))

    def test_the_picture_can_be_last(self):
        """The directory first, as libtiff can write it, too."""
        rows = [(256, 3, 1, 4), (257, 3, 1, 2), (273, 4, 1, 100), (279, 4, 1, 8)]
        b = b"II*\0\x08\0\0\0" + struct.pack("<H", 4) + b"".join(struct.pack("<HHII", *r) for r in rows) + bytes(4)
        b = b.ljust(100, b"\0") + b"pictures"
        self.assertEqual(self.length(b + NOISE), 108)
        self.assertRegex(self.reports(self.file(NOISE + b + NOISE)), r"@5000 +tiff [^,]*, likely, 108 bytes")

    def test_circles(self):
        b = bytearray(data("big-endian.tif"))
        at = struct.unpack_from(">I", b, 4)[0]
        struct.pack_into(">I", b, 70 + 2 + 11 * 12, at)  # behind the second page comes the first
        self.assertEqual(self.messages(bytes(b), "tiff"), ["a directory comes twice"])

    def test_the_same_places_again_and_again(self):
        """Many entries that name the same many places take neither memory nor time."""
        n = 60000
        b = b"II*\0\x08\0\0\0" + struct.pack("<H", n) + struct.pack("<HHII", 330, 4, n, 8) * n + bytes(4)
        self.same("parse", self.file(b), "--dump", "json")

    def test_data_of_a_camera_is_no_picture(self):
        """A hunt doesn't take what a JPEG file has in front for a TIFF."""
        b = b"II*\0\x08\0\0\0" + struct.pack("<H", 1) + struct.pack("<HHII", 274, 3, 1, 1) + bytes(4)
        self.assertNotIn("tiff", self.reports(self.file(NOISE + b + NOISE)))


if __name__ == "__main__":
    unittest.main()
