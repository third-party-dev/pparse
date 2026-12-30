#!/usr/bin/env python3
"""A small file system of UBIFS whose newest files are only in its journal.

    python3 fixtures/generators/ubifs.py [DIR]

Written node by node, since mkfs.ubifs writes no journal, and other numbers of inodes on each computer. The tables of free space are missing, which only a writer needs. python/tests/test_ubifs.py has images of mkfs.ubifs beside it.
"""

import os
import stat
import struct
import sys
import zlib

ERASE = 8192
NOW = 1714566608
INO, DATA, DENT, XENT, TRUN, PAD, SB, MASTER, REF, INDEX, START = range(11)
LINES = b"".join(b"line %d\n" % i for i in range(1200))
JSON = b'{"one": [1, 2, 3], "two": "' + b"ab" * 400 + b'"}'
#: What a reader has to find, with what the journal says.
FILES = {"hello.txt": b"hello\n", "docs/lines.txt": LINES[:5000], "docs/holes": b"start".ljust(4096, b".") + bytes(8192) + b"end\n", "docs/new.json": JSON, "docs/empty": b""}


def crc(b):
    return zlib.crc32(b) ^ 0xFFFFFFFF


def name_hash(name):
    """The hash "r5"."""
    a = 0
    for c in name:
        c -= 256 if c > 127 else 0
        a = (a + (c << 4) + (c >> 4)) * 11 & 0xFFFFFFFF
    a &= 0x1FFFFFFF
    return a + 3 if a <= 2 else a


def key(inode, kind, rest=0):
    return struct.pack("<II", inode, kind << 29 | rest)


def seal(b):
    """The node with a right checksum."""
    return b[:4] + struct.pack("<I", crc(b[8:])) + b[8:]


class Image:
    def __init__(self, erase=ERASE, compression=2, flags=0, count=16):
        self.erase, self.order, self.compression, self.flags, self.count = erase, 100, compression, flags, count
        self.blocks = {}
        self.leaves = []

    def node(self, kind, body, group=0):
        self.order += 1
        return seal(b"\x31\x18\x10\x06" + bytes(4) + struct.pack("<QIBB2x", self.order, 24 + len(body), kind, group) + body)

    def put(self, block, b):
        """The place of a node that is written behind the others in this block."""
        old = self.blocks.setdefault(block, bytearray())
        old += b"\xce" * (-len(old) % 8)
        assert len(old) + len(b) <= self.erase, "the block %d is full" % block
        old += b
        return len(old) - len(b)

    def inode(self, number, mode, size=0, links=1, data=b"", uid=1000, gid=100, flags=1, attributes=0, group=0):
        body = key(number, INO).ljust(16, b"\0") + struct.pack("<QQQQQIIIIIIIIIII4xIH26x", self.order, size, NOW, NOW, NOW, 0, 0, 250000000, links, uid, gid, mode, flags, len(data), attributes, 0, 0, self.compression)
        return self.node(INO, body + data, group)

    def name(self, folder, name, number, kind=DENT, group=0):
        name = name if isinstance(name, bytes) else name.encode()
        body = key(folder, kind, name_hash(name)).ljust(16, b"\0") + struct.pack("<QBBH4x", number, 0, 0, len(name)) + name + b"\0"
        return self.node(kind, body, group)

    def data(self, number, block, data, pack=True):
        kind, b = 0, data
        if pack:
            z = zlib.compressobj(9, zlib.DEFLATED, -15)
            kind, b = 2, z.compress(data) + z.flush()
        return self.node(DATA, key(number, DATA, block).ljust(16, b"\0") + struct.pack("<IH2x", len(data), kind) + b)

    def add(self, block, node):
        """A node that the index leads to."""
        at = self.put(block, node)
        self.leaves.append((struct.unpack_from("<II", node, 24), block, at, len(node)))

    def index(self, block, fanout=4):
        level, below = 0, sorted(self.leaves)
        while level == 0 or len(below) > 1:
            above = []
            for i in range(0, len(below), fanout):
                some = below[i : i + fanout]
                body = struct.pack("<HH", len(some), level) + b"".join(struct.pack("<IIIII", b, at, n, *k) for k, b, at, n in some)
                node = self.node(INDEX, body)
                above.append((some[0][0], block, self.put(block, node), len(node)))
            below, level = above, level + 1
        return below[0]

    def finish(self, root, log=3, commit=5, dirty=1):
        _, block, at, n = root
        for b in (1, 2):
            for i in range(2):
                # An older one is in front of it.
                body = struct.pack("<QQIIIII", 80, commit - 1 + i, dirty, log, block, at if i else 0, n)
                self.put(b, self.node(MASTER, body.ljust(488, b"\0")))
        body = struct.pack("<2xBBIIIIIQIIIIIIIH2xIIQI16sI", 0, 0, self.flags, 8, self.erase, self.count, self.count, 1 << 16, 2, 1, 1, 1, 8, 0, 4, self.compression, 0, 0, 0, 1, bytes(range(16)), 0)
        self.put(0, self.node(SB, body.ljust(4072, b"\0")))
        return b"".join(bytes(self.blocks.get(i, b"")).ljust(self.erase, b"\xff") for i in range(self.count))


D, F, L, C = stat.S_IFDIR | 0o755, stat.S_IFREG | 0o640, stat.S_IFLNK | 0o777, stat.S_IFCHR | 0o666


def image(journal=True, **options):
    m = Image(**options)
    # What the index leads to.
    for n in (m.inode(1, D, 160, 3), m.name(1, "hello.txt", 65), m.name(1, "docs", 66), m.name(1, "link", 67), m.inode(65, F, 6, 2, attributes=1), m.data(65, 0, b"hello\n", False), m.name(65, "user.note", 90, XENT), m.inode(90, F, 6, data=b"a note", flags=0x20),
              m.inode(67, L, 14, data=b"docs/lines.txt"), m.inode(66, D, 160, 2), m.name(66, "lines.txt", 70), m.name(66, "holes", 71), m.name(66, "old.txt", 72), m.name(66, "null", 73), m.name(66, "second", 65),
              m.inode(73, C, data=struct.pack("<I", 1 << 8 | 3)), m.inode(72, F, 4), m.data(72, 0, b"old\n", False), m.inode(70, F, len(LINES))):
        m.add(6, n)
    for i in range(0, len(LINES), 4096):
        m.add(7, m.data(70, i // 4096, LINES[i : i + 4096]))
    m.add(7, m.inode(71, F, 12292))
    m.add(7, m.data(71, 0, FILES["docs/holes"][:4096]))
    m.add(7, m.data(71, 3, b"end\n", False))
    root = m.index(8)
    # An older commit is still in the other block of the log.
    m.put(4, m.node(START, struct.pack("<Q", 3)))
    m.put(4, m.node(REF, struct.pack("<III28x", 6, 0, 1)))
    m.put(3, m.node(START, struct.pack("<Q", 5)))
    if journal:
        m.put(3, m.node(REF, struct.pack("<III28x", 9, 0, 1)))
        m.put(3, m.node(REF, struct.pack("<III28x", 10, 256, 2)))
        # Behind the last commit: a file is deleted, one is cut, and one is new, whose size was not written any more.
        for n in (m.name(66, "old.txt", 0), m.inode(72, F, 0, 0), m.inode(70, F, 5000), m.node(TRUN, struct.pack("<I12xQQ", 70, len(LINES), 5000))):
            m.put(9, n)
        m.put(10, b"\xce" * 256)
        m.put(10, m.data(70, 1, LINES[4096:5000]))
        for n in (m.name(66, "new.json", 80), m.inode(80, F, 0), m.name(66, "empty", 81), m.inode(81, F, 0)):
            m.put(9, n)
        m.put(10, m.data(80, 0, JSON))
        # The power failed: of two nodes that belong together there is only the first one, and half a node.
        m.put(9, m.name(66, "never", 82, group=1))
        m.put(10, m.data(80, 1, LINES[:4096])[:60])
    return m.finish(root)


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "flash")
    path = os.path.join(out, "journal.ubifs")
    with open(path, "wb") as f:
        f.write(image())
    print(path, os.path.getsize(path))


if __name__ == "__main__":
    main()
