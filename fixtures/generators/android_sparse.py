#!/usr/bin/env python3
"""A sparse image of Android with every kind of chunk, and the same in two parts, as fastboot sends a large one.

    python3 fixtures/generators/android_sparse.py [DIR]

The structures are those of libsparse/sparse_format.h. img2simg writes no checksum and never splits.
"""

import os
import struct
import sys
import zlib

RAW, FILL, NOTHING, CRC = range(0xCAC1, 0xCAC5)


def image(chunks, block=4096, head=28, own=12, sums=True):
    """``chunks``: bytes to be stored, ``(4 bytes, blocks)`` or a number of blocks of which nothing is said."""
    out, blocks, crc, count = [], 0, 0, 0
    for c in chunks:
        if isinstance(c, int):
            kind, n, data, all_ = NOTHING, c, b"", bytes(c * block)
        elif isinstance(c, tuple):
            kind, n, data, all_ = FILL, c[1], c[0], c[0] * (c[1] * block // 4)
        else:
            data = all_ = c + bytes(-len(c) % block)
            kind, n = RAW, len(data) // block
        out.append(struct.pack("<HHII", kind, 0, n, own + len(data)).ljust(own, b"\0") + data)
        blocks, count, crc = blocks + n, count + 1, zlib.crc32(all_, crc)
    if sums:
        out.append(struct.pack("<HHII", CRC, 0, 0, own + 4).ljust(own, b"\0") + struct.pack("<I", crc))
        count += 1
    return struct.pack("<IHHHHIIII", 0xED26FF3A, 1, 0, head, own, block, blocks, count, crc if sums else 0).ljust(head, b"\0") + b"".join(out)


def pack(data, block=4096, empty=NOTHING):
    """The chunks of ``data``, as img2simg makes them. A block of zeros is said, or not."""
    out = []
    for i in range(0, len(data), block):
        b = data[i : i + block].ljust(block, b"\0")
        if b != b[:4] * (block // 4):
            if out and isinstance(out[-1], bytes):
                out[-1] += b
            else:
                out.append(b)
        elif not any(b) and empty == NOTHING:
            out.append((out.pop() if out and isinstance(out[-1], int) else 0) + 1)
        else:
            n = out.pop()[1] if out and isinstance(out[-1], tuple) and out[-1][0] == b[:4] else 0
            out.append((b[:4], n + 1))
    return out


def volume():
    """A partition: an MBR's worth of nothing, text, a pattern, erased flash, and a JSON file in a TAR archive."""
    import io
    import tarfile

    f = io.BytesIO()
    with tarfile.open(fileobj=f, mode="w", format=tarfile.USTAR_FORMAT) as t:
        body = b'{"one": [1, 2, 3], "two": "' + b"ab" * 600 + b'"}'
        i = tarfile.TarInfo("model.json")
        i.size = len(body)
        t.addfile(i, io.BytesIO(body))
    return f.getvalue()[:2048].ljust(4096, b"\0") + bytes(8192) + b"\xff" * 4096 + b"\1\2\3\4" * 2048 + b"".join(b"line %d\n" % i for i in range(900)).ljust(8192, b"\0") + bytes(4096)


def split(data, at):
    """Two images of the size of the whole, each without what the other one has."""
    n = len(data) // 4096
    return image([*pack(data[: at * 4096]), n - at], sums=False), image([at, *pack(data[at * 4096 :])], sums=False)


def files():
    data = volume()
    one, two = split(data, 5)
    return {"tiny.simg": image(pack(data)), "split.0.simg": one, "split.1.simg": two}


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "disks")
    for name, b in files().items():
        with open(os.path.join(out, name), "wb") as f:
            f.write(b)
        print(os.path.join(out, name), len(b))


if __name__ == "__main__":
    main()
