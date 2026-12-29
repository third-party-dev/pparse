#!/usr/bin/env python3
"""cpio archives in the five variants, and an initramfs of two archives, of which the second is compressed.

    python3 fixtures/generators/cpio.py [DIR]

Written byte by byte, since GNU cpio can't be told the times and numbers of inodes. `cpio -t` and `cpio -i` read them all (python/tests/test_cpio.py).
"""

import gzip
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
MTIME = 1714566608
TRAILER = "TRAILER!!!"

#: name, mode, inode, links, data, device
FILES = [
    ("etc", 0o040755, 1, 2, b"", (0, 0)),
    ("etc/hostname", 0o100644, 2, 1, b"laptop\n", (0, 0)),
    # Two names of one file: newc has the bytes only with the last one.
    ("etc/a.json", 0o100600, 3, 3, b'{"one": 1}', (0, 0)),
    ("etc/b.json", 0o100600, 3, 3, b'{"one": 1}', (0, 0)),
    ("etc/c.json", 0o100600, 3, 3, b'{"one": 1}', (0, 0)),
    ("etc/link", 0o120777, 4, 1, b"../etc/hostname", (0, 0)),
    ("empty", 0o100644, 5, 1, b"", (0, 0)),
    ("dev/null", 0o020666, 6, 1, b"", (1, 3)),
    ("dev/sda", 0o060660, 7, 1, b"", (8, 0)),
    ("run/pipe", 0o010600, 8, 1, b"", (0, 0)),
    ("caf\udce9", 0o100640, 9, 1, b"not UTF-8", (0, 0)),
]


def fill(data, to):
    return data + bytes(-len(data) % to)


def archive(kind, files, first=0):
    """An archive without the zeros at its end."""
    out, seen = b"", {}
    for _, _, inode, *_ in files:
        seen[inode] = seen.get(inode, 0) + 1
    for name, mode, inode, links, data, (major, minor) in [*files, (TRAILER, 0, 0, 1, b"", (0, 0))]:
        raw = name.encode("utf-8", "surrogateescape") + b"\0"
        mtime, user, inode = (0, 0, 0) if name == TRAILER else (MTIME, 1000, inode + first)
        if kind in ("newc", "crc"):
            if name != TRAILER:
                seen[inode - first] -= 1
                data = data if seen[inode - first] == 0 else b""
            check = sum(data) & 0xFFFFFFFF if kind == "crc" and mode & 0o170000 == 0o100000 else 0
            numbers = (inode, mode, user, user, links, mtime, len(data), 8, 1, major, minor, len(raw), check)
            out += fill((b"070702" if kind == "crc" else b"070701") + b"".join(b"%08x" % n for n in numbers) + raw, 4) + fill(data, 4)
        elif kind == "odc":
            numbers = (0o1001, inode, mode, user, user, links, major << 8 | minor)
            out += b"070707" + b"".join(b"%06o" % n for n in numbers) + b"%011o%06o%011o" % (mtime, len(raw), len(data)) + raw + data
        else:
            numbers = (0o070707, 0o1001, inode, mode, user, user, links, major << 8 | minor, mtime >> 16, mtime & 0xFFFF, len(raw), len(data) >> 16, len(data) & 0xFFFF)
            out += fill(struct.pack(("<" if kind == "old-little" else ">") + "13H", *numbers) + raw, 2) + fill(data, 2)
    return out


def initramfs():
    """The microcode first, as it is, then the rest with gzip."""
    early = [("kernel", 0o040755, 1, 2, b"", (0, 0)), ("kernel/x86.bin", 0o100644, 2, 1, bytes(range(200)), (0, 0)), ("init", 0o100755, 3, 1, b"old\n", (0, 0))]
    late = [("init", 0o100755, 1, 1, b"#!/bin/sh\n", (0, 0)), ("etc/fstab", 0o100644, 2, 1, b"# nothing\n", (0, 0))]
    extra = [("init", 0o100755, 1, 1, b"new\n", (0, 0))]
    return fill(archive("newc", early), 512) + fill(archive("newc", extra), 4096) + gzip.compress(fill(archive("newc", late), 512), 9, mtime=0)


def main():
    to = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "cpio")
    os.makedirs(to, exist_ok=True)
    made = {"%s.cpio" % kind: fill(archive(kind, FILES), 512) for kind in ("newc", "crc", "odc", "old-little", "old-big")}
    for name, data in {**made, "initramfs.img": initramfs()}.items():
        with open(os.path.join(to, name), "wb") as f:
            f.write(data)


if __name__ == "__main__":
    main()
