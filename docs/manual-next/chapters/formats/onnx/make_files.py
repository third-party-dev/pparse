#!/usr/bin/env python3
"""Make the files of the ONNX chapter. Usage: make_files.py DIRECTORY (standard library only)

tiny.onnx computes y = x * w. The field numbers are those of onnx.proto."""
import struct
import sys
from pathlib import Path


def varint(n):
    out = b""
    while n > 127:
        out += bytes([n & 127 | 128])
        n >>= 7
    return out + bytes([n])


def field(number, value):
    if isinstance(value, int):
        return varint(number << 3) + varint(value)
    value = value.encode() if isinstance(value, str) else value
    return varint(number << 3 | 2) + varint(len(value)) + value


def value_info(name):
    shape = field(1, field(1, 2))
    return field(1, name) + field(2, field(1, field(1, 1) + field(2, shape)))


def model():
    node = field(1, "x") + field(1, "w") + field(2, "y") + field(3, "scale") + field(4, "Mul")
    w = field(1, 2) + field(2, 1) + field(8, "w") + field(9, struct.pack("<2f", 2.0, 0.5))
    graph = field(1, node) + field(2, "toy") + field(5, w) + field(11, value_info("x")) + field(12, value_info("y"))
    return field(1, 8) + field(2, "by hand") + field(7, graph) + field(8, field(2, 17))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    Path(sys.argv[1], "tiny.onnx").write_bytes(model())
