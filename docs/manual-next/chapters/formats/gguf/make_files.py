#!/usr/bin/env python3
"""Make the files of the GGUF chapter. Usage: make_files.py DIRECTORY (standard library only)"""
import struct
import sys
from pathlib import Path


def text(s):
    return struct.pack("<Q", len(s)) + s.encode()


def gguf(tensors=1):
    head = b"GGUF" + struct.pack("<IQQ", 3, tensors, 2)
    head += text("general.architecture") + struct.pack("<I", 8) + text("toy")
    head += text("toy.layers") + struct.pack("<II", 4, 1)
    head += text("w") + struct.pack("<I2QIQ", 2, 3, 2, 0, 0)
    head += b"\0" * (-len(head) % 32)
    return head + struct.pack("<6f", 1, 2, 3, 4, 5, 6)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = Path(sys.argv[1])
    (folder / "tiny.gguf").write_bytes(gguf())
    (folder / "greedy.gguf").write_bytes(gguf(tensors=1_000_000))
