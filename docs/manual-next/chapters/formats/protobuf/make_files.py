#!/usr/bin/env python3
"""Make the files of the Protocol Buffers chapter. Usage: make_files.py DIRECTORY (standard library only)"""
import struct
import sys
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
point = bytes([8, 3, 16, 4])
message = bytes([8]) + bytes([0xAC, 2]) + bytes([18, 3]) + b"toy" + bytes([26, len(point)]) + point
message += bytes([34, 8]) + struct.pack("<2f", 1.0, 2.0)
Path(sys.argv[1], "toy.pb").write_bytes(message)
