#!/usr/bin/env python3
"""Make the file of the chapter on bytes. Usage: make_files.py DIRECTORY (standard library only)"""
import struct
import sys
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
data = b"score" + struct.pack("<I", 1000) + struct.pack(">I", 1000) + struct.pack("<h", -2) + struct.pack("<f", 0.1)
Path(sys.argv[1], "mystery.dat").write_bytes(data)
