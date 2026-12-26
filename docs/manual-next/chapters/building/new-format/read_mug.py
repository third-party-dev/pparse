"""Explain every byte of .mug files, or say where it fails: read_mug.py FILE ..."""
import math
import struct
import sys
import zlib

SIZES = {1: 4, 4: 1}

for path in sys.argv[1:]:
    data = open(path, "rb").read()
    assert data[:4] == b"MUG\x1a", "not a .mug file"
    version, count = struct.unpack_from("<HH", data, 4)
    assert version == 1, "version %d" % version
    at, tensors = 8, []
    for _ in range(count):
        n = data[at]
        name = data[at + 1 : at + 1 + n].decode()
        code, dims = data[at + 1 + n], data[at + 2 + n]
        at += 3 + n
        shape = struct.unpack_from("<%dI" % dims, data, at)
        at += 4 * dims
        tensors.append((name, code, shape))
    for name, code, shape in tensors:
        start = at + -at % 16
        assert not any(data[at:start]), "something is hidden in the gap at %d" % at
        at = start + math.prod(shape) * SIZES[code]
        print("%s: %s, type %d, %s at %d" % (path, name, code, list(shape), start))
    checksum = zlib.crc32(data[:at]).to_bytes(4, "little")
    assert data[at : at + 4] == checksum, "the checksum is wrong"
    assert at + 4 == len(data), "%d bytes are left over" % (len(data) - at - 4)
