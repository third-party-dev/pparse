#!/usr/bin/env python3
"""A small image of UBI, as a flash chip that was in use has it.

    python3 fixtures/generators/ubi.py [DIR]

Written byte by byte: ubinize writes only new images, in which every block lies in its place. python/tests/test_ubi.py compares with ubinize what it can write.
"""

import os
import struct
import sys
import zlib

LAYOUT = 0x7FFFEFFF
#: The name of the volume, its bytes, and if it is static.
TEXT = b"".join(b"line %d\n" % i for i in range(1500))
JSON = b'{"weights": [' + b", ".join(b"%d" % i for i in range(2500)) + b"]}\n"


def crc(b):
    return zlib.crc32(b) ^ 0xFFFFFFFF


def ec(count, vid, data, image):
    b = struct.pack(">4sB3xQIII32x", b"UBI#", 1, count, vid, data, image)
    return b + struct.pack(">I", crc(b))


def vid(volume, number, order, data=b"", static=False, blocks=0, copy=False, pad=0, wrong=0):
    size = len(data) if static or copy else 0
    b = struct.pack(">4sBBBBIIIIIIIIQ12x", b"UBI!", 1, 2 if static else 1, copy, 5 if volume == LAYOUT else 0, volume, number, 0, size, blocks, pad, crc(data) + wrong if size else 0, 0, order)
    return b + struct.pack(">I", crc(b))


def record(name=b"", blocks=0, static=False, updating=False, flags=0, pad=0):
    b = struct.pack(">IIIBBH128sB23x", blocks, 1 if blocks else 0, pad, (2 if static else 1) if blocks else 0, updating, len(name), name, flags)
    return b + struct.pack(">I", crc(b))


class Chip:
    """Blocks of `size` bytes, whose headers are at 0 and `vid`, and whose bytes begin at `data`."""

    def __init__(self, size=8192, vid=512, data=1024, image=0x1234):
        self.size, self.vid, self.data, self.image, self.blocks = size, vid, data, image, []
        self.each = size - data

    def add(self, header=b"", data=b"", count=3):
        """Another block. Without a header, it's free."""
        b = ec(count + len(self.blocks), self.vid, self.data, self.image).ljust(self.vid, b"\xff") + header
        self.blocks.append((b.ljust(self.data, b"\xff") + data).ljust(self.size, b"\xff"))

    def table(self, records):
        n = min(128, self.each // 172)
        return b"".join((records + [record()] * n)[:n])

    def image_bytes(self):
        return b"".join(self.blocks)


def pieces(data, n):
    return [data[i : i + n] for i in range(0, len(data), n)]


def chip(**changes):
    c = Chip(**changes)
    text, static = pieces(TEXT, c.each), pieces(JSON, c.each)
    table = c.table([record(b"rootfs", 5), record(), record(b"model.json", len(static), True)])
    c.add(vid(0, 1, 9), text[1])
    c.add(vid(LAYOUT, 1, 2), table)
    # Before it was replaced.
    c.add(vid(0, 0, 4), b"old".ljust(c.each, b"-"))
    for i, b in reversed(list(enumerate(static))):
        c.add(vid(2, i, 5, b, True, len(static)), b)
    c.add()
    c.add(vid(0, 0, 11), text[0])
    # A copy that was made while the power failed: the block before it counts.
    c.add(vid(0, 1, 12, text[1], copy=True, wrong=1), text[1][:1000])
    c.add(vid(LAYOUT, 0, 1), table)
    # Block 3 of the first volume was never written.
    c.add(vid(0, 2, 13), b"the end\n")
    return c.image_bytes()


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "flash")
    path = os.path.join(out, "chip.ubi")
    with open(path, "wb") as f:
        f.write(chip())
    print(path, os.path.getsize(path))


if __name__ == "__main__":
    main()
