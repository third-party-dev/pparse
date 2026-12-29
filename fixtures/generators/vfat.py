#!/usr/bin/env python3
"""FAT file systems of the three kinds, a few hundred sectors long.

    python3 fixtures/generators/vfat.py [DIR]

Written byte by byte, so that files can be in pieces, chains can be wrong, and entries can be deleted. `fsck.fat` finds nothing wrong with the ones that are right, and mtools reads the same files (python/tests/test_vfat.py).
"""

import importlib.util
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
#: 2024-05-01 12:30:08
DATE, TIME = (2024 - 1980) << 9 | 5 << 5 | 1, 12 << 11 | 30 << 5 | 4

_spec = importlib.util.spec_from_file_location("mbr_generator", os.path.join(HERE, "mbr.py"))
mbr = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(mbr)


def short_name(name):
    base, _, end = name.partition(b".")
    return base.ljust(8) + end.ljust(3)


def checksum(short):
    s = 0
    for c in short:
        s = ((s >> 1 | s << 7) + c) & 0xFF
    return s


def long_entries(name, short):
    units = name.encode("utf-16-le")
    if len(units) % 26:
        units = (units + b"\0\0").ljust(-(-(len(units) + 2) // 26) * 26, b"\xff")
    parts = [units[i : i + 26] for i in range(0, len(units), 26)]
    out = b""
    for i, p in reversed(list(enumerate(parts, 1))):
        out += bytes([i | 0x40 * (i == len(parts))]) + p[:10] + b"\x0f\0" + bytes([checksum(short)]) + p[10:22] + b"\0\0" + p[22:]
    return out


class Volume:
    """`clusters` of `per` sectors. Files are laid out in the order of the calls; `gap` leaves clusters free, `at` says which clusters to take."""

    def __init__(self, bits, clusters, per=1, label=b"PPARSE", entries=32):
        self.bits, self.clusters, self.per = bits, clusters, per
        self.reserved, self.entries = (32, 0) if bits == 32 else (1, entries)
        self.table_size = -(-((clusters + 2) * bits) // (8 * 512))
        self.root_at = self.reserved + 2 * self.table_size
        self.data_at = self.root_at + self.entries * 32 // 512
        self.total = self.data_at + clusters * per
        self.table = {0: (1 << min(bits, 28)) - 256 + 0xF8, 1: (1 << min(bits, 28)) - 1}
        self.data, self.next = {}, 2
        self.label = label
        #: Of each directory: where its entries are kept, and its clusters.
        self.dirs = {"": bytearray(label.ljust(11) + b"\x08" + bytes(10) + struct.pack("<HHHI", TIME, DATE, 0, 0))}
        self.places = {"": [self.take(1)[0]] if bits == 32 else []}

    def take(self, count, gap=0):
        self.next += gap
        got = list(range(self.next, self.next + count))
        self.next += count
        return got

    def chain(self, clusters):
        end = (1 << min(self.bits, 28)) - 1
        for a, b in zip(clusters, [*clusters[1:], end]):
            self.table[a] = b

    def write(self, clusters, data):
        size = self.per * 512
        for i, c in enumerate(clusters):
            self.data[c] = data[i * size : (i + 1) * size].ljust(size, b"\0")

    def entry(self, parent, name, short, attributes, clusters, size, deleted=False, flags=0):
        s = short_name(short)
        first = clusters[0] if clusters else 0
        e = s + struct.pack("<BBBHHHHHHHI", attributes, flags, 150, TIME, DATE, DATE, first >> 16, TIME, DATE, first & 0xFFFF, size)
        longs = long_entries(name, s) if name else b""
        if deleted:
            longs = b"".join(b"\xe5" + longs[i + 1 : i + 32] for i in range(0, len(longs), 32))
            e = b"\xe5" + e[1:]
        self.dirs[parent] += longs + e

    def file(self, path, short, data, at=None, gap=0, deleted=False, size=None, chain=True, attributes=0x20, flags=0):
        """`path` has the long name, or ends with a slash if there is none."""
        parent, _, name = path.rpartition("/")
        clusters = self.take(-(-len(data) // (self.per * 512)), gap) if at is None else at
        self.write(clusters, data)
        if chain and not deleted:
            self.chain(clusters)
        self.entry(parent, name, short, attributes, clusters, len(data) if size is None else size, deleted, flags)
        return clusters

    def folder(self, path, short, count=1, name=True):
        parent, _, last = path.rpartition("/")
        clusters = self.take(count)
        self.chain(clusters)
        self.entry(parent, last if name else "", short, 0x10, clusters, 0, flags=0 if name else 8)
        up = self.places[parent][0] if parent else 0
        self.dirs[path], self.places[path] = bytearray(), clusters
        dots = lambda n, c: n.ljust(11) + struct.pack("<BBBHHHHHHHI", 0x10, 0, 0, TIME, DATE, DATE, c >> 16, TIME, DATE, c & 0xFFFF, 0)
        self.dirs[path] += dots(b".", clusters[0]) + dots(b"..", up)
        return clusters

    def boot(self):
        kind = b"FAT%d   " % self.bits
        end = struct.pack("<BBBI", 0x80, 0, 0x29, 0x1A2B3C4D) + self.label.ljust(11) + kind
        small = self.total < 65536
        b = b"\xeb\x3c\x90pparse  " + struct.pack("<HBHBHHBHHHII", 512, self.per, self.reserved, 2, self.entries, self.total if small else 0, 0xF8, 0 if self.bits == 32 else self.table_size, 32, 2, 0, 0 if small else self.total)
        if self.bits == 32:
            b += struct.pack("<IHHIHH12x", self.table_size, 0, 0, self.places[""][0], 1, 6)
        return (b + end).ljust(510, b"\0") + b"\x55\xaa"

    def image(self):
        out = bytearray(self.total * 512)
        put = lambda sector, data: mbr.put(out, sector * 512, data)
        put(0, self.boot())
        if self.bits == 32:
            put(6, self.boot())
        for path, entries in self.dirs.items():
            if self.places[path]:
                self.chain(self.places[path])
                self.write(self.places[path], bytes(entries))
            else:
                put(self.root_at, bytes(entries))
        if self.bits == 32:
            free = self.clusters - len([c for c in self.table if c > 1])
            put(1, struct.pack("<I480xIII12xI", 0x41615252, 0x61417272, free, 0xFFFFFFFF, 0xAA550000))
        table = bytearray(self.table_size * 512)
        for c, n in self.table.items():
            if self.bits == 12:
                at = c * 3 // 2
                v = struct.unpack_from("<H", table, at)[0]
                struct.pack_into("<H", table, at, v & 0x000F | n << 4 if c % 2 else v & 0xF000 | n)
            else:
                struct.pack_into("<H" if self.bits == 16 else "<I", table, c * self.bits // 8, n)
        put(self.reserved, table)
        put(self.reserved + self.table_size, table)
        for c, data in self.data.items():
            put(self.data_at + (c - 2) * self.per, data)
        return bytes(out)


#: What `disk` has in it.
FILES = {
    "HELLO.TXT": b"hello\n",
    "readme.md": b"small letters without a long name\n",
    "Größe ☃ \U0001f40d.json": b'{"one": 1}',
    "docs/A name that is longer than thirteen letters.txt": bytes(range(256)) * 9,
    "docs/deep/pieces.json": b'{"pieces": [1, 2, 3]}'.ljust(1800),
    "empty": b"",
}


def disk(bits, clusters):
    v = Volume(bits, clusters)
    v.file("", b"HELLO.TXT", FILES["HELLO.TXT"])
    v.file("", b"README.MD", FILES["readme.md"], flags=0x18)
    v.file("Größe ☃ \U0001f40d.json", b"GRE~1.JSO", FILES["Größe ☃ \U0001f40d.json"], attributes=0x23)
    v.file("gone for good.txt", b"GONEFO~1.TXT", b"deleted\n", deleted=True)
    v.file("", b"OLD.TXT", b"too\n", deleted=True)
    v.folder("docs", b"DOCS", 2, name=False)
    v.file("docs/A name that is longer than thirteen letters.txt", b"ANAMET~1.TXT", FILES["docs/A name that is longer than thirteen letters.txt"])
    v.folder("docs/deep", b"DEEP")
    a = v.take(6)
    v.file("docs/deep/pieces.json", b"PIECES~1.JSO", FILES["docs/deep/pieces.json"], at=[a[4], a[0], a[1], a[3]])
    v.file("", b"EMPTY", b"", flags=8)
    return v


KINDS = {12: 90, 16: 4200, 32: 90}

if __name__ == "__main__":
    top = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "disks")
    os.makedirs(top, exist_ok=True)
    for bits in (12, 32):
        with open(os.path.join(top, "fat%d.img" % bits), "wb") as f:
            f.write(disk(bits, KINDS[bits]).image())
