#!/usr/bin/env python3
"""Make the files of the chapter on text and weights. Usage: make_files.py DIRECTORY (standard library only)"""
import struct
import sys
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
folder = Path(sys.argv[1])
(folder / "toy.cfg").write_text("""[net]
width=8
height=8
channels=3

[convolutional]
filters=2
size=3
stride=1

[convolutional]
filters=1
size=1
stride=1
""")
count = (2 + 2 * 3 * 3 * 3) + (1 + 1 * 2 * 1 * 1)
(folder / "toy.weights").write_bytes(struct.pack("<3iQ", 0, 2, 0, 64000) + struct.pack(f"<{count}f", *(i / 100 for i in range(count))))
