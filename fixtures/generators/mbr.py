#!/usr/bin/env python3
"""A disk with a partition table (MBR): two primary partitions, and an extended one with three logical ones.

    python3 fixtures/generators/mbr.py [DIR]

Written byte by byte, so that the partitions can be a few sectors long. `sfdisk --json` lists the same ones (python/tests/test_disks.py).
"""

import io
import os
import struct
import sys
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))


def zipped(files):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        for name, data in files.items():
            z.writestr(zipfile.ZipInfo(name, (2024, 5, 1, 12, 30, 8)), data)
    return out.getvalue()


def row(status, kind, start, count):
    """A row of a table. What it says in cylinders, heads and sectors is too large for these fields on any disk of today, so it is the value for that."""
    return struct.pack("<B3sB3sII", status, b"\xfe\xff\xff", kind, b"\xfe\xff\xff", start, count) if count else bytes(16)


def sector(rows, code=b"", signature=0):
    rows = b"".join(row(*r) for r in rows).ljust(64, b"\0")
    return code.ljust(440, b"\0") + struct.pack("<IH", signature, 0) + rows + b"\x55\xaa"


def put(disk, at, data):
    disk[at : at + len(data)] = data


def disk():
    """64 sectors:  0 table, 1 to 3 a loader, 4 to 11 number 1, 12 to 15 number 3, 16 to 63 number 4 with 5 (18 to 25), 6 (28 to 31) and 7 (34 to 63)."""
    d = bytearray(64 * 512)
    put(d, 0, sector([(0x80, 0x83, 4, 8), (0, 0, 0, 0), (0, 0x82, 12, 4), (0, 0x05, 16, 48)], b"\xfa\xeb\xfeno loader", 0x0A1B2C3D))
    put(d, 512, b"what a boot loader keeps before the first partition")
    put(d, 4 * 512, zipped({"one.json": b'{"one": 1}'}))
    put(d, 12 * 512 + 4096 - 2048 - 10, b"SWAPSPACE2")
    put(d, 16 * 512, sector([(0, 0x83, 2, 8), (0, 0x05, 10, 6)]))
    put(d, 18 * 512, b'{"one": 1}'.ljust(8 * 512))
    put(d, 26 * 512, sector([(0, 0x0B, 2, 4), (0, 0x05, 16, 32)]))
    put(d, 28 * 512, b"nothing that is known")
    put(d, 32 * 512, sector([(0, 0x8E, 2, 30)]))
    put(d, 34 * 512, zipped({"etc/hostname": b"laptop\n", "etc/x.json": b'{"x": 1}'}))
    return bytes(d)


if __name__ == "__main__":
    top = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "disks")
    os.makedirs(top, exist_ok=True)
    with open(os.path.join(top, "mbr.img"), "wb") as f:
        f.write(disk())
