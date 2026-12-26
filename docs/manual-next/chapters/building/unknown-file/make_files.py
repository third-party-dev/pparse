#!/usr/bin/env python3
"""Make update.bin: a made-up program with a model and a packed settings file inside. It can't run.
Usage: make_files.py DIRECTORY (uses pparse's fixture tiny.tflite; the same bytes every time)"""
import gzip
import struct
import sys
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
repo = next(p for p in Path(__file__).resolve().parents if (p / "packages/ppnxt").is_dir())
model = (repo / "packages/ppnxt/fixtures/tiny.tflite").read_bytes()
elf = b"\x7fELF\x02\x01\x01" + bytes(9) + struct.pack("<HHIQQQIHHHHHH", 2, 183, 1, 0x400078, 64, 0, 0, 64, 56, 1, 0, 0, 0)
elf += struct.pack("<IIQQQQQQ", 1, 5, 0, 0x400000, 0x400000, 0x200, 0x200, 0x1000)
words = b"\0".join([b"sorter 2.1", b"usage: sorter --camera N", b"cannot open camera", b"loading network", b"belt stopped", b""])
program = (elf + bytes(8) + words).ljust(0x200, b"\0")
settings = gzip.compress(b'{"labels": ["ripe", "unripe"], "report_to": "http://updates.example/belt"}\n', mtime=0)
data = program.ljust(0x400, b"\0") + model
data += b"\0" * (-len(data) % 16) + settings
Path(sys.argv[1], "update.bin").write_bytes(data)
