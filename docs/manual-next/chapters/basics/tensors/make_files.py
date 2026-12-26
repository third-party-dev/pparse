#!/usr/bin/env python3
"""Make the files of the chapter on tensors. Usage: make_files.py DIRECTORY (standard library only)"""
import struct
import sys
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
Path(sys.argv[1], "seats.dat").write_bytes(struct.pack("<12h", *(100 * row + seat for row in range(1, 4) for seat in range(1, 5))))
