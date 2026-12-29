#!/usr/bin/env python3
"""A small QCOW2 image with a snapshot, and a cluster of each kind.

    python3 fixtures/generators/qcow2.py [DIR]

`make(disk, before, version)` gives the bytes of an image of `disk` for the tests, with a snapshot that has `before`. Clusters have 512 bytes, the least there is. The fixture has the volume of `fat12.img`.
All tables come before the clusters, so an image that is cut still says what should be in it. `qemu-img check` finds nothing wrong with it.
"""

import os
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
CLUSTER, COPIED, PACKED = 512, 1 << 63, 1 << 62
#: The clusters of the tables: the counts of references, their one block, the list of snapshots.
COUNTS, BLOCK, LIST = 1, 2, 3
SECONDS = 1714567830


def pack(data):
    c = zlib.compressobj(9, zlib.DEFLATED, -12)
    return c.compress(data) + c.flush()


class Image:
    def __init__(self, version):
        self.version, self.out, self.counts = version, bytearray(CLUSTER * 4), {n: 1 for n in range(4)}
        self.known, self.room = {}, 0

    def cluster(self, data=b"", n=1):
        """Room at the end; the number of its first cluster."""
        at = len(self.out) // CLUSTER
        self.out += data.ljust(n * CLUSTER, b"\0")
        return at

    def entry(self, i, data):
        """What the table says of cluster `i` with this content. The same content is there once."""
        if not any(data):
            # Said in two ways: nobody wrote it, or it is all zeros.
            return 1 if self.version == 3 and i % 3 == 0 else 0
        if (i, data) not in self.known:
            packed = pack(data)
            if i % 2 and len(packed) < CLUSTER - 100:
                # Packed clusters lie side by side, and begin anywhere.
                if not self.room or self.room % CLUSTER + len(packed) > CLUSTER:
                    self.room = self.cluster(n=1) * CLUSTER
                at = self.room
                self.out[at : at + len(packed)] = packed
                self.room += len(packed)
                self.known[i, data] = PACKED | at
            else:
                self.known[i, data] = self.cluster(data) * CLUSTER
        e = self.known[i, data]
        n = (e & (1 << 61) - 1) // CLUSTER
        self.counts[n] = self.counts.get(n, 0) + 1
        return e


def make(disk, before=None, version=3):
    im, size = Image(version), len(disk)
    tables = -(-size // (CLUSTER * 64))
    disks = [disk] + ([before] if before is not None else [])
    first = [im.cluster() for _ in disks]
    second = [[im.cluster() for _ in range(tables)] for _ in disks]
    rows = [[im.entry(i, d[i * CLUSTER : (i + 1) * CLUSTER].ljust(CLUSTER, b"\0")) for i in range(-(-size // CLUSTER))] for d in disks]
    for one, two, row in zip(first, second, rows):
        im.counts.update({n: 1 for n in [one] + two})
        im.out[one * CLUSTER : one * CLUSTER + tables * 8] = struct.pack(">%dQ" % tables, *[n * CLUSTER | COPIED for n in two])
        for i, e in enumerate(row):
            if e > 1 and not e & PACKED and im.counts[e // CLUSTER] == 1:
                e |= COPIED
            struct.pack_into(">Q", im.out, two[i // 64] * CLUSTER + i % 64 * 8, e)
    if before is not None:
        name = "before ☃".encode()
        s = struct.pack(">QIHHIIQIIQQ", first[1] * CLUSTER, tables, 1, len(name), SECONDS, 500, 0, 0, 16, 0, size) + b"1" + name
        im.out[LIST * CLUSTER : LIST * CLUSTER + len(s)] = s
    struct.pack_into(">Q", im.out, COUNTS * CLUSTER, BLOCK * CLUSTER)
    for n, c in im.counts.items():
        struct.pack_into(">H", im.out, BLOCK * CLUSTER + n * 2, c)
    head = struct.pack(">4sIQIIQIIQQIIQ", b"QFI\xfb", version, 0, 0, 9, size, 0, tables, first[0] * CLUSTER, COUNTS * CLUSTER, 1, len(disks) - 1, LIST * CLUSTER)
    if version == 3:
        head += struct.pack(">QQQIIQ", 0, 1, 0, 4, 112, 0)
        # An extension with the names of the features, so that others can say what they don't know.
        head += struct.pack(">II", 0x6803F857, 48) + b"\1\0" + b"lazy refcounts".ljust(46, b"\0") + bytes(8)
    im.out[: len(head)] = head
    return bytes(im.out)


def first(disk, bits=12):
    """An image of version 1, the format before QCOW2, with every second cluster packed: qemu-img reads those, but can't write them any more."""
    size, l2 = 1 << bits, 9
    tables = -(-len(disk) // (size << l2))
    out = bytearray(struct.pack(">4sIQIIQBBHIQ", b"QFI\xfb", 1, 0, 0, 0, len(disk), bits, l2, 0, 0, 48) + bytes(tables * 8))
    for t in range(tables):
        out += bytes(-len(out) % size)
        at = len(out)
        struct.pack_into(">Q", out, 48 + t * 8, at)
        out += bytes(8 << l2)
        for i in range(1 << l2):
            data = disk[(t << l2) + i << bits :][:size].ljust(size, b"\0")
            if not any(data):
                continue
            packed = pack(data)
            if i % 2 and len(packed) < size:
                entry = 1 << 63 | len(packed) << 63 - bits | len(out)
                out += packed
            else:
                out += bytes(-len(out) % size)
                entry = len(out)
                out += data
            struct.pack_into(">Q", out, at + i * 8, entry)
    return bytes(out)


def volume():
    with open(os.path.join(HERE, "..", "disks", "fat12.img"), "rb") as f:
        return f.read()


def earlier():
    """The volume when hello.txt still said something else."""
    return volume().replace(b"hello\n", b"HELLO\n")


def tiny():
    return make(volume(), earlier())


def main():
    folder = os.path.join(sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, ".."), "disks")
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, "tiny.qcow2"), "wb") as f:
        f.write(tiny())


if __name__ == "__main__":
    main()
