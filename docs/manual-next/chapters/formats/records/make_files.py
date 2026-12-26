#!/usr/bin/env python3
"""Make the record file of the chapter on stores and records. Usage: make_files.py DIRECTORY (standard library only)"""
import struct
import sys
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)


def crc32c(data):
    crc = 0xffffffff
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = crc >> 1 ^ (0x82f63b78 if crc & 1 else 0)
    return crc ^ 0xffffffff


def masked(data):
    crc = crc32c(data)
    return struct.pack("<I", ((crc >> 15 | crc << 17) + 0xa282ead8) & 0xffffffff)


def record(data):
    length = struct.pack("<Q", len(data))
    return length + masked(length) + data + masked(data)


Path(sys.argv[1], "toy.tfrecord").write_bytes(record(b"hello") + record(b"goodbye"))
