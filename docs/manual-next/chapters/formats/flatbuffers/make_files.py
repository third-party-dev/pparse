#!/usr/bin/env python3
"""Make the file of the FlatBuffers chapter. Usage: make_files.py DIRECTORY (standard library only)"""
import struct
import sys
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
data = struct.pack("<I4s", 20, b"TOY1")                          # 0: where the root table is, identifier
data += struct.pack("<6H", 12, 16, 4, 8, 0, 12)                   # 8: vtable: sizes, then the fields
data += struct.pack("<iiII", 12, 300, 8, 12)                      # 20: table: back to the vtable, size, name, weights
data += struct.pack("<I4s", 3, b"toy\0")                         # 36: a string
data += struct.pack("<I2f", 2, 1.0, 2.0)                          # 44: a vector
Path(sys.argv[1], "toy.fb").write_bytes(data)
