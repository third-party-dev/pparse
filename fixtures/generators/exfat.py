#!/usr/bin/env python3
"""A small exFAT file system.

    python3 fixtures/generators/exfat.py [DIR]

Written byte by byte, so that files can lie in a row or in pieces, have a short valid length, or be deleted, and so that everything can be wrong. `fsck.exfat` finds nothing wrong with the one that is right, and Sleuthkit reads the same
files (python/tests/test_exfat.py).
"""

import importlib.util
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
#: 2024-05-01 12:30:08
STAMP = ((2024 - 1980) << 9 | 5 << 5 | 1) << 16 | 12 << 11 | 30 << 5 | 4
#: Two hours east of UTC, and no time zone.
EAST, NOWHERE = 0x88, 0
SECTOR = 512

_spec = importlib.util.spec_from_file_location("mbr_generator", os.path.join(HERE, "mbr.py"))
mbr = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(mbr)


def rotated(data, bits, skip):
    s = 0
    for i, c in enumerate(data):
        if i not in skip:
            s = ((s >> 1 | s << bits - 1) + c) & (1 << bits) - 1
    return s


def upper(name):
    return "".join(c.upper() if "a" <= c <= "z" else c for c in name)


#: Only a to z have capitals here. `ffff N` stands for N letters that stay as they are.
CAPITALS = struct.pack("<2H26H2H", 0xFFFF, 0x61, *range(0x41, 0x5B), 0xFFFF, 0x10000 - 0x7B)


def entry_set(name, attributes, first, size, valid, row, zone, tens=150):
    units = name.encode("utf-16-le")
    names = [b"\xc1\0" + units[i : i + 30].ljust(30, b"\0") for i in range(0, len(units), 30)]
    stream = struct.pack("<BBBBHHQIIQ", 0xC0, 1 | 2 * row if size else 1, 0, len(units) // 2, rotated(upper(name).encode("utf-16-le"), 16, ()), 0, valid, 0, first, size)
    head = struct.pack("<BBHHHIIIBBBBB7x", 0x85, 1 + len(names), 0, attributes, 0, STAMP, STAMP, STAMP, tens, tens, zone, zone, zone)
    out = bytearray(head + stream + b"".join(names))
    struct.pack_into("<H", out, 2, rotated(out, 16, (2, 3)))
    return bytes(out)


class Volume:
    """`clusters` of `per` sectors. Files are laid out in the order of the calls; `at` says which clusters to take."""

    def __init__(self, clusters, shift=0, label="Größe", total=None):
        self.clusters, self.shift, self.size = clusters, shift, SECTOR << shift
        self.table_at, self.table_size = 24, -(-(clusters + 2) * 4 // SECTOR)
        self.data_at = self.table_at + self.table_size
        self.total = total or self.data_at + (clusters << shift)
        self.table = {0: 0xFFFFFFF8, 1: 0xFFFFFFFF}
        self.data, self.next, self.used = {}, 2, set()
        self.bitmap = self.take(-(-(-(-clusters // 8)) // self.size))
        self.capitals = self.take(1)
        self.places = {"": self.take(2)}
        for c in (self.bitmap, self.capitals, self.places[""]):
            self.chain(c)
        self.flags, self.tables = 0, 1
        n = label.encode("utf-16-le")
        #: Of each directory: its entries.
        self.dirs = {"": bytearray(struct.pack("<BB22s8x", 0x83, len(n) // 2, n) + struct.pack("<BB18xIQ", 0x81, 0, self.bitmap[0], -(-clusters // 8)) + struct.pack("<B3xI12xIQ", 0x82, rotated(CAPITALS, 32, ()), self.capitals[0], len(CAPITALS)))}

    def take(self, count, at=None):
        got = list(range(self.next, self.next + count)) if at is None else at
        self.next = max([self.next, *(c + 1 for c in got)])
        self.used.update(got)
        return got

    def chain(self, clusters):
        for a, b in zip(clusters, [*clusters[1:], 0xFFFFFFFF]):
            self.table[a] = b

    def write(self, clusters, data):
        for i, c in enumerate(clusters):
            self.data[c] = data[i * self.size : (i + 1) * self.size].ljust(self.size, b"\0")

    def file(self, path, data, at=None, row=None, valid=None, size=None, deleted=False, attributes=0x20, zone=EAST):
        """In a row, or with a chain in the table if `at` is given and `row` isn't."""
        parent, _, name = path.rpartition("/")
        clusters = self.take(-(-len(data) // self.size), at)
        self.write(clusters, data)
        row = at is None if row is None else row
        if not row:
            self.chain(clusters)
        size = len(data) if size is None else size
        b = entry_set(name, attributes, clusters[0] if clusters else 0, size, size if valid is None else valid, row, zone)
        if deleted:
            self.used.difference_update(clusters)
            b = b"".join(bytes([b[i] & 0x7F]) + b[i + 1 : i + 32] for i in range(0, len(b), 32))
        self.dirs[parent] += b
        return clusters

    def folder(self, path, at=None, count=1):
        parent, _, name = path.rpartition("/")
        clusters = self.take(count, at)
        if at is not None:
            self.chain(clusters)
        size = len(clusters) * self.size
        self.dirs[parent] += entry_set(name, 0x10, clusters[0], size, size, at is None, EAST)
        self.dirs[path], self.places[path] = bytearray(), clusters
        return clusters

    def region(self):
        boot = b"\xeb\x76\x90EXFAT   " + bytes(53) + struct.pack("<QQIIIIIIHHBBBBB", 0, self.total, self.table_at, self.table_size, self.data_at, self.clusters, self.places[""][0], 0x1A2B3C4D, 0x100, self.flags, 9, self.shift, self.tables, 0x80, 0xFF)
        out = boot.ljust(510, b"\xf4") + b"\x55\xaa" + (bytes(510) + b"\x55\xaa") * 8 + bytes(1024)
        return out + struct.pack("<I", rotated(out, 32, (106, 107, 112))) * 128

    def image(self):
        out = bytearray(self.total * SECTOR)
        put = lambda sector, data: mbr.put(out, sector * SECTOR, data)
        put(0, self.region())
        put(12, self.region())
        for path, entries in self.dirs.items():
            assert len(entries) <= len(self.places[path]) * self.size, "a directory is too small for its entries"
            self.write(self.places[path], bytes(entries))
        self.write(self.capitals, CAPITALS)
        bits = sum(1 << c - 2 for c in self.used)
        self.write(self.bitmap, bits.to_bytes(-(-self.clusters // 8), "little"))
        table = bytearray(self.table_size * SECTOR)
        for c, n in self.table.items():
            struct.pack_into("<I", table, c * 4, n)
        put(self.table_at, table)
        for c, data in self.data.items():
            put(self.data_at + (c - 2 << self.shift), data)
        return bytes(out)


#: What `disk` has in it. The last 1,000 bytes of `docs/started.bin` were never written.
FILES = {
    "hello.txt": b"hello\n",
    "Größe ☃ \U0001f40d.json": b'{"one": 1}',
    "docs/A name that is longer than fifteen letters.txt": bytes(range(256)) * 9,
    "docs/deep/pieces.json": b'{"pieces": [1, 2, 3]}'.ljust(1800),
    "docs/started.bin": b"s" * 800 + bytes(1000),
    "empty": b"",
}


def disk(clusters=90, total=None):
    v = Volume(clusters, total=total)
    v.file("hello.txt", FILES["hello.txt"], zone=NOWHERE)
    v.file("Größe ☃ \U0001f40d.json", FILES["Größe ☃ \U0001f40d.json"], attributes=0x23)
    v.file("gone for good.txt", b"deleted\n", deleted=True)
    v.folder("docs", at=[v.next, v.next + 2])
    v.file("docs/A name that is longer than fifteen letters.txt", FILES["docs/A name that is longer than fifteen letters.txt"])
    v.folder("docs/deep")
    v.file("docs/started.bin", b"s" * 800 + b"old" * 334, size=1800, valid=800)
    n = v.next
    v.file("docs/deep/pieces.json", FILES["docs/deep/pieces.json"], at=[n + 4, n, n + 1, n + 3])
    v.file("empty", b"")
    return v


if __name__ == "__main__":
    top = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "disks")
    os.makedirs(top, exist_ok=True)
    with open(os.path.join(top, "exfat.img"), "wb") as f:
        f.write(disk().image())
