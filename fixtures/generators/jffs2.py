#!/usr/bin/env python3
"""A chip with JFFS2 on which files were changed, cut, renamed and deleted, with every compression.

    python3 fixtures/generators/jffs2.py [DIR]

mkfs.jffs2 writes every file once and has two of the compressions, so this is written node by node. python/tests/test_jffs2.py has images of mkfs.jffs2 beside it.
"""

import lzma
import os
import stat
import struct
import sys
import zlib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import lzo  # noqa: E402
import rtime  # noqa: E402

ERASE = 8192
NOW = 1714566608
LINES = b"".join(b"line %d\n" % i for i in range(1200))
JSON = b'{"one": [1, 2, 3], "two": "' + b"ab" * 400 + b'"}'
D, F, L, C = stat.S_IFDIR | 0o755, stat.S_IFREG | 0o640, stat.S_IFLNK | 0o777, stat.S_IFCHR | 0o666
#: Of OpenWrt, whose numbers for LZMA are not on the chip.
LZMA = [{"id": lzma.FILTER_LZMA1, "lc": 0, "lp": 0, "pb": 0, "dict_size": 1 << 16}]
PACK = {0: bytes, 1: lambda b: b"", 2: rtime.rtime, 3: rtime.rubinmips, 5: rtime.dynrubin, 6: zlib.compress, 7: lzo.raw, 8: lambda b: lzma.compress(b, lzma.FORMAT_RAW, filters=LZMA)}
#: What a reader has to find.
FILES = {
    "hello.txt": b"hello\n", "new name.txt": LINES[:5000] + bytes(1000), "docs/changed.txt": LINES[:1000] + b"X" * 3000 + LINES[4000:4500] + b"new end",
    "docs/holes": b"start".ljust(4096, b".") + bytes(8192) + b"end\n", "docs/empty": b"", "docs/model.json": JSON, **{"packed/%d" % n: LINES[n * 100 :][:4096] for n in (2, 3, 5, 6, 7, 8)},
}


def crc(b):
    return zlib.crc32(b, 0xFFFFFFFF) ^ 0xFFFFFFFF


class Chip:
    def __init__(self, big=True, erase=ERASE, marks=True):
        self.form, self.erase, self.marks = ">" if big else "<", erase, marks
        self.out = bytearray()
        self.block()

    def pack(self, form, *values):
        return struct.pack(self.form + form, *values)

    def head(self, kind, length, counts=True):
        b = self.pack("HHI", 0x1985, kind, length)
        return (b if counts else self.pack("HHI", 0x1985, kind & ~0x2000, length)) + self.pack("I", crc(b))

    def block(self):
        """Begin another erase block."""
        self.out += b"\xff" * (-len(self.out) % self.erase)
        if self.marks:
            self.out += self.head(0x2003, 12)

    def add(self, node):
        """The place of the node."""
        if len(self.out) % self.erase + len(node) > self.erase or self.out and len(self.out) % self.erase == 0:
            self.block()
        at = len(self.out)
        self.out += node + b"\xff" * (-len(node) % 4)
        return at

    def name(self, folder, version, inode, name, counts=True):
        name = name.encode()
        b = self.head(0xE001, 40 + len(name), counts) + self.pack("IIIIBB2x", folder, version, inode, NOW, len(name), 0)
        # The checksum is that of the node while it counted.
        whole = self.head(0xE001, 40 + len(name)) + b[12:]
        return self.add(b + self.pack("II", crc(whole), crc(name)) + name)

    def inode(self, number, version, mode, size=0, at=0, data=b"", codec=0, uid=1000, gid=100):
        packed = PACK[codec](data)
        b = self.head(0xE002, 68 + len(packed)) + self.pack("IIIHHIIIIIIIBBH", number, version, mode, uid, gid, size, NOW, NOW, NOW, at, len(packed), len(data), codec, codec, 0)
        return self.add(b + self.pack("II", crc(packed), crc(b)) + packed)

    def attribute(self, number, version, prefix, name, value):
        data = name + b"\0" + value
        b = self.head(0xE008, 32 + len(data)) + self.pack("IIBBHI", number, version, prefix, len(name), len(value), crc(data))
        return self.add(b + self.pack("I", crc(b)) + data)

    def of(self, inode, number, order):
        b = self.head(0xE009, 28) + self.pack("III", inode, number, order)
        return self.add(b + self.pack("I", crc(b)))

    def image(self):
        return bytes(self.out) + b"\xff" * (-len(self.out) % self.erase)


def image(**options):
    c = Chip(**options)
    # In an order that no reader can count on: names before their folders, and a newer node before an older one.
    c.name(4, 9, 20, "changed.txt")
    c.inode(20, 7, F, 4507, 4500, b"new end")
    c.inode(20, 3, F, 9000, 1000, b"X" * 3000, 2)
    c.inode(20, 1, F, 4096, 0, LINES[:4096], 6)
    c.inode(20, 2, F, 8192, 4096, LINES[4096:8192], 6)
    c.inode(1, 1, D)
    c.name(1, 1, 4, "docs")
    c.name(1, 2, 5, "packed")
    c.name(1, 3, 10, "hello.txt")
    c.inode(4, 1, D)
    c.inode(5, 1, D)
    c.inode(10, 1, F, 6, 0, b"hello\n")
    c.name(4, 1, 10, "second")
    # An attribute that was changed, and one that was taken away.
    c.attribute(1, 1, 1, b"note", b"old")
    c.attribute(1, 2, 1, b"note", b"a note")
    c.attribute(2, 1, 5, b"gone", b"x")
    c.of(10, 1, 2)
    c.of(10, 2, 4)
    c.of(10, 2, 5)
    # A file that was renamed, cut, and made longer again.
    c.name(1, 4, 11, "old name.txt")
    c.inode(11, 1, F, 4096, 0, LINES[:4096], 6)
    c.inode(11, 2, F, 8192, 4096, LINES[4096:8192], 7)
    c.inode(11, 3, F, 5000)
    c.inode(11, 4, F, 6000, 5000, bytes(1000), 1)
    c.name(1, 5, 11, "new name.txt")
    c.name(1, 6, 0, "old name.txt")
    # One that is gone, and an old node that no longer counts.
    c.name(4, 2, 12, "deleted.txt")
    c.inode(12, 1, F, 5, 0, b"gone\n")
    c.name(4, 3, 0, "deleted.txt")
    c.name(4, 99, 12, "never.txt", counts=False)
    for n in PACK:
        if n > 1:
            c.name(5, n, 30 + n, "%d" % n)
            c.inode(30 + n, 1, F, 4096, 0, LINES[n * 100 :][:4096], n)
    c.name(4, 4, 13, "holes")
    c.inode(13, 1, F, 4096, 0, FILES["docs/holes"][:4096], 6)
    c.inode(13, 2, F, 12292, 12288, b"end\n")
    c.name(4, 5, 14, "empty")
    c.inode(14, 1, F)
    c.name(4, 6, 15, "null")
    c.inode(15, 1, C, 0, 0, c.pack("H", 1 << 8 | 3))
    c.name(4, 7, 16, "disk")
    c.inode(16, 1, stat.S_IFBLK | 0o600, 0, 0, c.pack("I", 259 << 8 | 300 & 0xFF | 300 >> 8 << 20))
    c.name(1, 7, 17, "link")
    c.inode(17, 1, L, 15, 0, b"docs/model.json")
    c.name(4, 8, 18, "model.json")
    c.inode(18, 1, F, len(JSON), 0, JSON, 6)
    # A block that is erased and ready.
    c.block()
    return c.image()


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "flash")
    path = os.path.join(out, "used.jffs2")
    with open(path, "wb") as f:
        f.write(image())
    print(path, os.path.getsize(path))


if __name__ == "__main__":
    main()
