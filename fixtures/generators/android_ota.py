#!/usr/bin/env python3
"""payload.bin, the update of an Android device: the header, a manifest in Protocol Buffers, and the data of the operations.

    python3 fixtures/generators/android_ota.py [DIR]

The fields are those of update_metadata.proto of Android. No signature here is one.
"""

import bz2
import hashlib
import lzma
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
FIXTURES = os.path.join(HERE, "..")
BLOCK = 4096
REPLACE, BZ, MOVE, BSDIFF, SOURCE_COPY, SOURCE_BSDIFF, ZERO, DISCARD, XZ, PUFFDIFF, BROTLI_BSDIFF, ZUCCHINI, LZ4DIFF_BSDIFF, LZ4DIFF_PUFFDIFF, ZSTD = range(15)


def number(n):
    out = b""
    while n > 127:
        out += bytes([n & 127 | 128])
        n >>= 7
    return out + bytes([n])


def message(*fields):
    """``fields``: (number, integer or bytes)."""
    return b"".join(number(k << 3) + number(v) if isinstance(v, int) else number(k << 3 | 2) + number(len(v)) + v for k, v in fields)


def zstd(data):
    """A frame that packs only what is the same byte 4096 times, so that no library is needed."""
    out, blocks = struct.pack("<IBI", 0xFD2FB528, 0xA0, len(data)), [data[i : i + BLOCK] for i in range(0, len(data), BLOCK)]
    for i, b in enumerate(blocks):
        same = len(set(b)) == 1
        out += (len(b) << 3 | same << 1 | (i == len(blocks) - 1)).to_bytes(3, "little") + (b[:1] if same else b)
    return out


PACK = {REPLACE: bytes, BZ: bz2.compress, XZ: lambda b: lzma.compress(b, check=lzma.CHECK_CRC32), ZSTD: zstd}


def info(data):
    return message((1, len(data)), (2, hashlib.sha256(data).digest()))


class Payload:
    def __init__(self, minor=0, block=BLOCK, signature=b"no signature", more=(), version=2):
        self.minor, self.block, self.signature, self.more, self.version, self.data, self.partitions = minor, block, signature, more, version, b"", []

    def operation(self, kind, extents, data=b"", source=()):
        """``extents``: (first block, number) of what it writes. ``data`` is as it is in the package."""
        fields = [(1, kind)]
        if data:
            fields += [(2, len(self.data)), (3, len(data))]
            self.data += data
        fields += [(4, message((1, a), (2, n))) for a, n in source] + [(6, message((1, a), (2, n))) for a, n in extents]
        return message(*fields, *([(8, hashlib.sha256(data).digest())] if data else []))

    def partition(self, name, new, operations, old=None, version=b""):
        """``new``: its bytes."""
        fields = [(1, name)] + ([(6, info(old))] if old is not None else []) + [(7, info(new))]
        self.partitions.append(message(*fields, *((8, o) for o in operations), *([(17, version)] if version else [])))

    def full(self, name, data, plan, **more):
        """``plan``: (kind, extents) for each operation. The bytes are packed for them."""
        whole = data + bytes(-len(data) % self.block)
        part = lambda extents: b"".join(whole[a * self.block : (a + n) * self.block] for a, n in extents)
        self.partition(name, data, [self.operation(kind, extents, PACK[kind](part(extents)) if kind in PACK else b"") for kind, extents in plan], **more)

    def bytes(self):
        ends = message((1, message((2, self.signature)))) if self.signature else b""
        fields = [(3, self.block)] + ([(4, len(self.data)), (5, len(ends))] if ends else []) + [(12, self.minor)] + [(13, p) for p in self.partitions]
        manifest = message(*fields, *self.more)
        return struct.pack(">4sQQI", b"CrAU", self.version, len(manifest), len(ends)) + manifest + ends + self.data + ends


GROUPS = (15, message((1, message((1, b"group_a"), (2, 1 << 30), (3, b"system"))), (2, 1)))


def read(name):
    with open(os.path.join(FIXTURES, name), "rb") as f:
        return f.read()


def fixture():
    p = Payload(more=[(14, 1714566608), GROUPS])
    p.full(b"boot", read("boot/boot.img"), [(BZ, [(0, 3)])])
    # 15 blocks, not in their order, and two of them for one operation.
    p.full(b"system", read("disks/erofs.img"), [(XZ, [(8, 4)]), (ZSTD, [(0, 1), (5, 2)]), (BZ, [(1, 4)]), (REPLACE, [(7, 1)]), (REPLACE, [(12, 3)])], version=b"1714566608")
    p.full(b"misc", b"text".ljust(BLOCK, b"\0") + bytes(6 * BLOCK), [(REPLACE, [(0, 1)]), (ZERO, [(1, 2), (5, 2)]), (DISCARD, [(3, 2)])])
    p.full(b"vbmeta", read("boot/vbmeta.img").ljust(BLOCK, b"\0"), [(REPLACE, [(0, 1)])])
    return p.bytes()


def main():
    top = sys.argv[1] if len(sys.argv) > 1 else os.path.join(FIXTURES, "boot")
    os.makedirs(top, exist_ok=True)
    with open(os.path.join(top, "payload.bin"), "wb") as f:
        f.write(fixture())


if __name__ == "__main__":
    main()
