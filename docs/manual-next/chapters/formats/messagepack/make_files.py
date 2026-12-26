#!/usr/bin/env python3
"""Make the file of the MessagePack chapter. Usage: make_files.py DIRECTORY (standard library only)"""
import struct
import sys
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
text = lambda s: bytes([0xa0 | len(s)]) + s.encode()
data = b"\x83" + text("name") + text("toy") + text("layers") + b"\x05" + text("w") + b"\x92"
data += b"\xca" + struct.pack(">f", 1.0) + b"\xca" + struct.pack(">f", 2.0)
Path(sys.argv[1], "toy.msgpack").write_bytes(data)
