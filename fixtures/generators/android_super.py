#!/usr/bin/env python3
"""A super partition of Android with logical partitions in one piece, in several, and with zeros, with a table for each slot; and one that lies on two devices.

    python3 fixtures/generators/android_super.py [DIR]

lpmake is not in any distribution. The structures are those of liblp/metadata_format.h.
"""

import hashlib
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import android_sparse  # noqa: E402

RESERVED, GEOMETRY, SECTOR = 4096, 4096, 512
READONLY, SUFFIXED, UPDATED, DISABLED = 1, 2, 4, 8


def with_sum(b, at):
    return b[:at] + hashlib.sha256(b[:at] + bytes(32) + b[at + 32 :]).digest() + b[at + 32 :]


def geometry(longest, slots, block=4096):
    return with_sum(b"gDla" + struct.pack("<I", 52) + bytes(32) + struct.pack("<III", longest, slots, block), 8).ljust(GEOMETRY, b"\0")


def metadata(partitions, groups, devices, minor=0, flags=0):
    """``partitions``: (name, attributes, group, extents), and an extent is (sectors, sector or None for zeros, device)."""
    extents, rows = [], []
    for name, attributes, group, own in partitions:
        rows.append(struct.pack("<36sIIII", name.encode(), attributes, len(extents), len(own), group))
        extents += [struct.pack("<QIQI", n, int(at is None), at or 0, device) for n, at, device in own]
    tables = [
        (52, rows),
        (24, extents),
        (48, [struct.pack("<36sIQ", n.encode(), f, most) for n, f, most in groups]),
        (64, [struct.pack("<QIIQ36sI", first, 1 << 20, 0, size, n.encode(), f) for n, first, size, f in devices]),
    ]
    places, body = b"", b""
    for size, each in tables:
        places += struct.pack("<III", len(body), len(each), size)
        body += b"".join(each)
    length = 256 if minor >= 2 else 128
    head = b"0PLA" + struct.pack("<HHI", 10, minor, length) + bytes(32) + struct.pack("<I", len(body)) + hashlib.sha256(body).digest() + places
    return with_sum((head + struct.pack("<I", flags)).ljust(256, b"\0")[:length], 12) + body


def image(tables, size, data, longest=1024):
    """``tables``: the metadata of each slot; ``data``: {sector: bytes}."""
    b = bytearray(size)
    head = bytes(RESERVED) + geometry(longest, len(tables)) * 2 + b"".join(t.ljust(longest, b"\0") for t in tables) * 2
    b[: len(head)] = head
    for at, d in data.items():
        b[at * SECTOR : at * SECTOR + len(d)] = d
    return bytes(b)


JSON = b'{"one": [1, 2, 3], "two": "' + b"ab" * 700 + b'"}'


def content():
    """What the partitions have."""
    v = android_sparse.volume()
    return {"system_a": v[:4096] + v[24576:32768], "vendor_a": JSON.ljust(4096), "product_a": b"product\n".ljust(4096, b"\0") + bytes(8192) + b"the end\n".ljust(4096, b"\0"), "system_b": b"the other slot\n".ljust(4096, b"\0"), "odm_a": b""}


SIZE = 65536


def ab():
    c = content()
    s, p = c["system_a"], c["product_a"]
    devices = [("super", 40, SIZE, 0)]
    groups = [("default", 0, 0), ("main_a", 0, 32768), ("main_b", 0, 32768)]
    one = [("system_a", READONLY, 1, [(16, 48, 0), (8, 80, 0)]), ("vendor_a", READONLY, 1, [(8, 64, 0)]), ("product_a", READONLY, 1, [(8, 96, 0), (16, None, 0), (8, 104, 0)]), ("odm_a", READONLY, 1, [])]
    other = [("system_b", READONLY | UPDATED, 2, [(8, 88, 0)])]
    data = {48: s[:8192], 64: c["vendor_a"], 80: s[8192:], 96: p[:4096], 104: p[12288:], 88: c["system_b"]}
    return image([metadata(one, groups, devices, 2, 1), metadata(one[:2] + other, groups, devices, 2, 1)], SIZE, data)


def two():
    """An older device that got logical partitions with an update: they lie on what were its partitions."""
    c = content()
    devices = [("system", 40, 40960, 1), ("vendor", 8, 20480, 1)]
    t = metadata([("system", READONLY | SUFFIXED, 0, [(8, 48, 0), (16, 8, 1)]), ("vendor", READONLY | SUFFIXED, 0, [(8, 64, 0)])], [("group", 1, 0)], devices)
    one = image([t], 40960, {48: c["system_a"][:4096], 64: c["vendor_a"]})
    b = bytearray(20480)
    b[4096 : 4096 + 8192] = c["system_a"][4096:]
    return one, bytes(b)


def empty():
    """What `fastboot wipe-super` gets."""
    return geometry(65536, 2) + metadata([("system_a", READONLY, 0, []), ("vendor_a", READONLY, 0, [])], [("default", 0, 0)], [("super", 2048, 4 << 30, 0)])


def files():
    one, other = two()
    return {"super.img": ab(), "super-two.img": one, "super-two.1.img": other}


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "disks")
    for name, b in files().items():
        with open(os.path.join(out, name), "wb") as f:
            f.write(b)
        print(os.path.join(out, name), len(b))


if __name__ == "__main__":
    main()
