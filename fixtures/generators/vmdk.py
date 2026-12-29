#!/usr/bin/env python3
"""Small VMDK images: one as it is in an OVA file, and one in two parts with a descriptor.

    python3 fixtures/generators/vmdk.py [DIR]

`sparse` gives an extent that grows, packed or not, and `text` a descriptor. `tiny.vmdk` is packed, and the place of its tables is said at the end, as VMware's tools do it; `qemu-img` can't write that, but reads it. `split.vmdk` names `split-s001.vmdk` and `split-s002.vmdk`.
All have the volume of `fat12.img`. `qemu-img convert` makes the same bytes of them.
"""

import os
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
SECTOR, NEVER = 512, "ffffffff"
RGD, ZEROS, PACKED, MARKS = 2, 4, 1 << 16, 1 << 17


def pad(b):
    return bytes(b).ljust(-(-len(b) // SECTOR) * SECTOR, b"\0")


def text(kind, extents, cid="0123abcd", parent=NEVER, under=None):
    """A descriptor. An extent is a line such as `RW 95 SPARSE "a.vmdk"`."""
    out = ["# Disk DescriptorFile", "version=1", 'encoding="UTF-8"', "CID=" + cid, "parentCID=" + parent, 'createType="%s"' % kind]
    out += ['parentFileNameHint="%s"' % under] if under else []
    out += ["", "# Extent description", *extents, "", "# The Disk Data Base", "#DDB", "", 'ddb.adapterType = "ide"', 'ddb.virtualHWVersion = "4"', ""]
    return "\n".join(out).encode()


def header(size, grain, entries, first, copy, words, overhead, flags, version, dirty=0):
    return struct.pack("<4sIIQQQQIQQQB4sH", b"KDMV", version, flags, size, grain, 1 if words else 0, words, entries, copy, first, overhead, dirty, b"\n \r\n", 1 if flags & PACKED else 0).ljust(SECTOR, b"\0")


def mark(value, kind):
    return struct.pack("<QII", value, 0, kind).ljust(SECTOR, b"\0")


def sparse(disk, words=b"", grain=8, entries=512, packed=False, foot=False, below=None, zeros=False, version=None):
    """An extent with this part of a disk. `grain` is in sectors. Grains that `below` has as well have no place; nor have those with zeros, or a mark if `zeros`. `foot`: the place of the first table is said at the end."""
    size, step = len(disk) // SECTOR, grain * SECTOR
    tables = -(-size // (grain * entries))
    flags = 1 | (PACKED | MARKS if packed else 0) | (ZEROS if zeros else 0) | (0 if foot else RGD)
    version = version or (3 if packed else 2 if zeros else 1)
    words = pad(words)
    first, wide = pad(bytes(tables * 4)), len(pad(bytes(entries * 4))) // SECTOR
    out = bytearray(SECTOR) + words
    at = {}
    if not foot:
        # The copy, and then the first table, each with the tables behind it.
        for name in ("copy", "first"):
            at[name] = len(out) // SECTOR
            begin = at[name] + len(first) // SECTOR
            out += pad(struct.pack("<%dI" % tables, *[begin + t * wide for t in range(tables)])) + bytes(tables * wide * SECTOR)
    out += bytes(-len(out) % step)
    overhead, rows = len(out) // SECTOR, []
    for i in range(0, len(disk), step):
        piece = disk[i : i + step]
        if below is not None and below[i : i + step] == piece or below is None and not any(piece) and not zeros:
            rows.append(0)
        elif not any(piece) and zeros:
            rows.append(1)
        else:
            rows.append(len(out) // SECTOR)
            if packed:
                small = zlib.compress(piece.ljust(step, b"\0"), 9)
                piece = pad(struct.pack("<QI", i // SECTOR, len(small)) + small)
            out += piece
    rows += [0] * (tables * entries - len(rows))
    parts = [pad(struct.pack("<%dI" % entries, *rows[t * entries : (t + 1) * entries])) for t in range(tables)]
    if not foot:
        for name in ("copy", "first"):
            begin = at[name] * SECTOR + len(first)
            out[begin : begin + tables * wide * SECTOR] = b"".join(parts)
        out[:SECTOR] = header(size, grain, entries, at["first"], at["copy"], len(words) // SECTOR, overhead, flags, version)
        return bytes(out) + (bytes(SECTOR) if packed else b"")
    places = []
    for p in parts:
        out += mark(wide, 1)
        # A table with nothing in it isn't written.
        places.append(len(out) // SECTOR if any(p) else 0)
        out += p
    out += mark(len(first) // SECTOR, 2)
    place = len(out) // SECTOR
    out += pad(struct.pack("<%dI" % tables, *places))
    out[:SECTOR] = header(size, grain, entries, (1 << 64) - 1, 0, len(words) // SECTOR, overhead, flags, version)
    out += mark(1, 3) + header(size, grain, entries, place, 0, len(words) // SECTOR, overhead, flags, version) + bytes(SECTOR)
    return bytes(out)


def volume():
    with open(os.path.join(HERE, "..", "disks", "fat12.img"), "rb") as f:
        return f.read()


def stream(disk, name="tiny.vmdk", **more):
    return sparse(disk, text("streamOptimized", ['RW %d SPARSE "%s"' % (len(disk) // SECTOR, name)]), packed=True, foot=True, **more)


def split(disk, name="split", at=16 * SECTOR, **more):
    """(name, bytes) of the descriptor and of its two parts."""
    parts = [disk[:at], disk[at:]]
    names = ["%s-s%03d.vmdk" % (name, i + 1) for i in range(2)]
    lines = ['RW %d SPARSE "%s"' % (len(p) // SECTOR, n) for p, n in zip(parts, names)]
    return [(name + ".vmdk", text("twoGbMaxExtentSparse", lines))] + [(n, sparse(p, entries=64, **more)) for n, p in zip(names, parts)]


def main():
    folder = os.path.join(sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, ".."), "disks")
    os.makedirs(folder, exist_ok=True)
    for name, data in [("tiny.vmdk", stream(volume()))] + split(volume()):
        with open(os.path.join(folder, name), "wb") as f:
            f.write(data)


if __name__ == "__main__":
    main()
