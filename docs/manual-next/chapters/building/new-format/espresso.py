#!/usr/bin/env python3
"""Write a .mug file: espresso.py OUT NAME:TYPE:SHAPE=VALUES ...   (TYPE is F32 or I8, SHAPE is like 2x3)"""
import math
import struct
import sys
import zlib

if len(sys.argv) < 3:
    sys.exit(__doc__)
CODES = {"F32": (1, "f"), "I8": (4, "b")}
head, bodies = b"MUG\x1a" + struct.pack("<HH", 1, len(sys.argv) - 2), []
for arg in sys.argv[2:]:
    what, values = arg.split("=")
    name, dtype, shape = what.split(":")
    shape, values = [int(n) for n in shape.split("x")], [float(v) for v in values.split(",")]
    values = (values * math.prod(shape))[: math.prod(shape)]
    code, letter = CODES[dtype]
    head += struct.pack("<B", len(name)) + name.encode() + struct.pack("<BB", code, len(shape))
    head += struct.pack("<%dI" % len(shape), *shape)
    bodies.append(struct.pack("<%d%s" % (len(values), letter), *(values if letter == "f" else map(int, values))))
out = head
for body in bodies:
    out += b"\0" * (-len(out) % 16) + body
out += struct.pack("<I", zlib.crc32(out))
open(sys.argv[1], "wb").write(out)
