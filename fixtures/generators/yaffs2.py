#!/usr/bin/env python3
"""A NAND chip with YAFFS2 on which files were changed, cut, renamed and deleted, and dumps of any chip with the spare bytes of its pages.

    python3 fixtures/generators/yaffs2.py [DIR]

Written page by page: mkyaffs2image is no part of a distribution. The structures are those of yaffs_guts.h and yaffs_packedtags2.c.
"""

import os
import stat
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import ubi  # noqa: E402

NOW = 1714566608
FILE, LINK, FOLDER, HARD, SPECIAL = range(1, 6)
LINES = b"".join(b"line %d\n" % i for i in range(1200))
JSON = b'{"one": [1, 2, 3], "two": "' + b"ab" * 1400 + b'"}'
#: What a reader has to find.
FILES = {"hello.txt": b"hello\n", "docs/changed.txt": LINES[:2048] + b"X" * 2048 + LINES[4096:5000], "docs/shorter.txt": LINES[:1000] + bytes(5000), "docs/holes": b"start".ljust(2048, b".") + bytes(4096) + b"end\n", "docs/empty": b"", "docs/model.json": JSON, "docs/no header yet": LINES[:3000]}


class Chip:
    """``tags``: where they are in the spare bytes. ``extra``: a header has its parent and its kind in them, too."""

    def __init__(self, page=2048, spare=64, tags=2, big=False, extra=True, block=8):
        self.page, self.spare, self.tags, self.extra, self.block = page, spare, tags, extra, block
        self.form = ">" if big else "<"
        self.pages, self.sequence = [], 0x1000
        #: Of the first version: the pages that count, and how often each piece was written.
        self.newest, self.copies = {}, {}

    def pack(self, form, *values):
        return struct.pack(self.form + form, *values)

    def put(self, data, sequence, number, piece, length):
        spare = bytearray(b"\xff" * self.spare)
        if self.page == 512:
            # The first version: no sequence, but a number of the copy. A page that no longer counts is marked.
            copy = self.copies[number, piece] = self.copies.get((number, piece), -1) + 1
            self.drop(number, piece)
            self.newest[number, piece] = len(self.pages)
            t = struct.pack("<II", piece | (copy & 3) << 20 | (length & 1023) << 22, number | 0xFFF << 18 | 3 << 30)
            for i, at in enumerate((0, 1, 2, 3, 6, 7, 11, 12)):
                spare[at] = t[i]
        else:
            spare[self.tags : self.tags + 16] = self.pack("IIII", sequence, number, piece, length)
        self.pages.append(data.ljust(self.page, b"\xff") + bytes(spare))

    def drop(self, number, piece):
        old = self.newest.pop((number, piece), None)
        if old is not None:
            b = self.pages[old]
            self.pages[old] = b[:516] + b"\0" + b[517:]

    def add(self, *a, sequence=None):
        if sequence is None:
            sequence = self.sequence + len(self.pages) // self.block
        self.put(a[0], sequence, *a[1:])

    def header(self, number, kind, parent, name, mode=0o644, size=0, target=0, alias=b"", rdev=0, shrinks=False, replaces=0, **more):
        mode |= {FILE: stat.S_IFREG, LINK: stat.S_IFLNK, FOLDER: stat.S_IFDIR}.get(kind, 0)
        name = name if isinstance(name, bytes) else name.encode()
        b = self.pack("II", kind, parent) + b"\xff\xff" + name.ljust(256, b"\0") + b"\xff\xff" + self.pack("IIIIIIIi", mode, 1000, 100, NOW, NOW, NOW, size if kind == FILE else 0xFFFFFFFF, target) + alias.ljust(160, b"\0")
        b += self.pack("I", rdev) + bytes(24) + self.pack("IIIIII", 0, 0, 0xFFFFFFFF, 0xFFFFFFFF, replaces, int(shrinks))
        assert len(b) == 512
        if self.extra and self.page > 512:
            self.add(b, number | kind << 28, 0x80000000 | int(shrinks) << 30 | parent, size if kind == FILE else target, **more)
        else:
            self.add(b, number, 0, 0xFFFF if self.page > 512 else 0, **more)

    def data(self, number, data, first=1, **more):
        for i in range(0, len(data), self.page):
            self.add(data[i : i + self.page], number, first + i // self.page, len(data[i : i + self.page]), **more)

    def empty(self, n=1):
        self.pages += [b"\xff" * (self.page + self.spare)] * n

    def image(self):
        self.empty(-len(self.pages) % self.block)
        return b"".join(self.pages)

    def file(self, number, parent, name, data, **more):
        """As mkyaffs2image does it: the header, and then the bytes."""
        self.header(number, FILE, parent, name, size=len(data), **more)
        self.data(number, data)


def changed(c, number, name, start, end):
    """The pages that have these bytes of the file."""
    for i in range(start // c.page, -(-end // c.page)):
        c.data(number, FILES[name][i * c.page : (i + 1) * c.page], i + 1)


def used(**options):
    c = Chip(**options)
    p = c.page
    c.header(1, FOLDER, 1, "", 0o755)
    # Files before their folder. Then a file with one page that was written again.
    c.header(260, FILE, 257, "changed.txt", 0o640, size=5000)
    c.data(260, LINES[:5000])
    c.header(257, FOLDER, 1, "docs", 0o755)
    c.header(258, FILE, 1, "hello.txt", 0o640, size=6)
    c.data(258, b"hello\n")
    changed(c, 260, "docs/changed.txt", 2048, 4096)
    # One that was made shorter, and then longer: what was behind the cut is gone, though its page is still there.
    c.header(261, FILE, 257, "long name.txt", size=6000)
    c.data(261, LINES[:6000])
    c.header(261, FILE, 257, "long name.txt", size=1000, shrinks=True)
    if p > 1000:
        c.data(261, LINES[:1000])
    else:
        c.data(261, LINES[p:1000], 2)
        for i in range(3, 13):
            c.drop(261, i)
    c.header(261, FILE, 257, "shorter.txt", size=6000)
    # Deleted, and replaced by another file that took its name.
    c.file(262, 257, "deleted.txt", b"gone\n")
    c.header(262, FILE, 4, "deleted", size=0)
    if p == 512:
        c.drop(262, 1)
    c.file(263, 257, "model.json", b'"old"')
    c.file(264, 257, "model.json", JSON, replaces=263)
    c.header(265, FILE, 257, "holes", size=6148)
    changed(c, 265, "docs/holes", 0, 2048)
    if p < 8192:
        changed(c, 265, "docs/holes", 6144, 6148)
    c.header(266, FILE, 257, "empty")
    c.header(267, SPECIAL, 257, "null", stat.S_IFCHR | 0o666, rdev=1 << 8 | 3)
    c.header(268, LINK, 1, "link", 0o777, alias=b"docs/model.json")
    c.header(269, HARD, 257, "second", target=258)
    # The power failed before the size was written.
    c.header(270, FILE, 257, "no header yet", size=0)
    if p > 512:
        c.data(270, LINES[:3000])
    else:
        c.file(270, 257, "no header yet", LINES[:3000])
    c.empty(c.block)
    return c.image()


def nand(data, page=2048, spare=64):
    """A dump of a chip that has ``data``, with a checksum of our own making behind each page."""
    out = bytearray()
    for i in range(0, len(data), page):
        b = data[i : i + page].ljust(page, b"\xff")
        used = b != b"\xff" * page
        tail = bytearray(b"\xff" * spare)
        if used:
            n = min(24, spare // 2)
            tail[-n:] = bytes((sum(b[k::n]) * 7 + k) & 255 for k in range(n))
        out += b + tail
    return bytes(out)


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "flash")
    for name, b in (("used.yaffs2", used()), ("chip.nand", nand(ubi.chip()))):
        with open(os.path.join(out, name), "wb") as f:
            f.write(b)
        print(os.path.join(out, name), len(b))


if __name__ == "__main__":
    main()
