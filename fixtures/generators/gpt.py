#!/usr/bin/env python3
"""A disk with GPT: partitions 1, 2 and 4, and the copy of the table at the end.

    python3 fixtures/generators/gpt.py [DIR]

Written byte by byte, so that the partitions can be a few sectors long, and sectors can have 4096 bytes. `sfdisk --json` lists the same ones (python/tests/test_disks.py).
"""

import importlib.util
import os
import struct
import sys
import uuid
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
DISK = "5b0f6c2e-7d1a-4c0b-9a35-2f6e1d4c8b70"
EFI, LINUX, OWN = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "0fc63daf-8483-4772-8e79-3d69d8477de4", "11111111-2222-3333-4444-555555555555"

_spec = importlib.util.spec_from_file_location("mbr_generator", os.path.join(HERE, "mbr.py"))
mbr = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(mbr)

#: type, own GUID, first sector, sectors, attributes, label; None for a row that is not used
PARTS = [
    (EFI, "5e2a9a6c-1f08-4b7d-8c41-0d52aa77f19b", 40, 4, 1, "EFI system"),
    (LINUX, "a3c1f0de-93b7-4c55-b0a1-7e4f2d9c6812", 48, 6, 0, "root"),
    None,
    (OWN, "0b9d7c64-52e8-4f2a-a1c3-6d5e4f3a2b19", 54, 2, 1 << 60 | 4, "Daten \u2603 \U0001f40d"),
]


def rows(parts, count=128):
    out = b""
    for p in parts:
        if p is None:
            out += bytes(128)
            continue
        kind, own, start, length, bits, label = p
        out += uuid.UUID(kind).bytes_le + uuid.UUID(own).bytes_le + struct.pack("<QQQ", start, start + length - 1, bits) + label.encode("utf-16-le").ljust(72, b"\0")
    return out.ljust(count * 128, b"\0")


def header(here, other, table_at, table, sectors, reserved, disk=DISK):
    """`reserved`: the sectors that a header and its rows take at each end, without the first one."""
    head = lambda crc: struct.pack("<8sIIIIQQQQ16sQIII", b"EFI PART", 0x10000, 92, crc, 0, here, other, 1 + reserved, sectors - 1 - reserved - 1, uuid.UUID(disk).bytes_le, table_at, len(table) // 128, 128, zlib.crc32(table))
    return head(zlib.crc32(head(0)))


def disk(parts=PARTS, contents=None, sectors=96, size=512, count=128):
    d = bytearray(sectors * size)
    table = rows(parts, count)
    n = -(-len(table) // size)
    mbr.put(d, 0, mbr.sector([(0, 0xEE, 1, sectors - 1)]))
    mbr.put(d, size, header(1, sectors - 1, 2, table, sectors, n + 1))
    mbr.put(d, 2 * size, table)
    mbr.put(d, (sectors - 1 - n) * size, table)
    mbr.put(d, (sectors - 1) * size, header(sectors - 1, 1, sectors - 1 - n, table, sectors, n + 1))
    for sector, data in ({48: mbr.zipped({"etc/hostname": b"laptop\n", "a.json": b'{"one": 1}'}), 54: b'{"two": 2}'.ljust(1024)} if contents is None else contents).items():
        mbr.put(d, sector * size, data)
    return bytes(d)


if __name__ == "__main__":
    top = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "disks")
    os.makedirs(top, exist_ok=True)
    with open(os.path.join(top, "gpt.img"), "wb") as f:
        f.write(disk())
