"""LogFS: only the superblock is read, since there is no image to compare more with."""

import random
import struct
import unittest

from tests.test_disks import Files


def image(size=1 << 18):
    b = bytearray(size)
    b[6], b[24:32] = 1, bytes.fromhex("7a3a8e5cb9d5bf67")
    b[36:42] = bytes([4, 4, 1, 17, 12, 0])
    struct.pack_into(">QI", b, 48, size, 1 << 17)
    return bytes(b)


class LogFs(Files):
    PARSER = "logfs"

    def test_the_superblock(self):
        root, files, _, _, wrong = self.read(self.file(image()))
        self.assertEqual((root, files, wrong), ({"block_size": 4096, "segment_size": 1 << 17, "size": 1 << 18}, {}, ["the files of LogFS are not read"]))
        self.assertIn("the disk ends before the file system does", self.read(self.file(image()[:5000]))[4])

    def test_what_is_none(self):
        for at, value in ((6, 2), (5, 1), (24, 0), (40, 3), (39, 40), (43, 1)):
            b = bytearray(image())
            b[at] = value
            self.assertNotIn(b'"block_size"', self.same("parse", self.file(bytes(b))).stdout, at)

    def test_a_hunt(self):
        noise = random.Random(6).randbytes(3001)
        said = self.reports(self.file(noise + image() + noise))
        self.assertRegex(said, r"@3001 +logfs, \w+, %d bytes" % (1 << 18))


if __name__ == "__main__":
    unittest.main()
