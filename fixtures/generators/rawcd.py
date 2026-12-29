#!/usr/bin/env python3
"""The image of a small CD with whole sectors, and its cue sheet.

    python3 fixtures/generators/rawcd.py [DIR]

The first track is the disc of iso9660.py in mode 1, the second one is a tone. The bytes that repair errors (ECC) are zeros; the checksums are right.
"""

import importlib.util
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SYNC = b"\0" + b"\xff" * 10 + b"\0"
SECTOR = 2352
#: Sectors of the tone.
TONE = 12
FORM2 = 0x20
CUE = """REM made by fixtures/generators/rawcd.py
CATALOG 0000000000000
TITLE "A tone after a disc"
FILE "cd.bin" BINARY
  TRACK 01 MODE1/2352
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Tone"
    PERFORMER "Nobody"
    INDEX 01 00:00:%02d
"""

_spec = importlib.util.spec_from_file_location("iso9660_generator", os.path.join(HERE, "iso9660.py"))
iso9660 = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(iso9660)

TABLE = []
for i in range(256):
    for _ in range(8):
        i = i >> 1 ^ (0xD8018001 if i & 1 else 0)
    TABLE.append(i)


def edc(data):
    c = 0
    for x in data:
        c = c >> 8 ^ TABLE[(c ^ x) & 255]
    return struct.pack("<I", c)


def head(n, mode):
    n += 150
    digits = lambda x: x // 10 << 4 | x % 10
    return SYNC + bytes([digits(n // 4500), digits(n // 75 % 60), digits(n % 75), mode])


def mode1(n, data):
    b = head(n, 1) + data.ljust(2048, b"\0")
    return (b + edc(b)).ljust(SECTOR, b"\0")


def mode2(n, data, submode=8):
    """A sector of CD-ROM/XA. In the second form it has 2,324 bytes."""
    b = bytes([0, 0, submode, 0]) * 2 + data.ljust(2324 if submode & FORM2 else 2048, b"\0")
    return (head(n, 2) + b + edc(b)).ljust(SECTOR, b"\0")


def data_track(iso, sector=mode1, first=0):
    return b"".join(sector(first + i // 2048, iso[i : i + 2048]) for i in range(0, len(iso), 2048))


def tone(sectors):
    """A triangle of 441 Hz, left and right."""
    wave = [abs(i % 100 - 50) * 400 - 10000 for i in range(sectors * SECTOR // 4)]
    return b"".join(struct.pack("<hh", x, x) for x in wave)


def cd():
    return data_track(iso9660.disc()) + tone(TONE)


def cue():
    return (CUE % (len(iso9660.disc()) // 2048)).encode()


def main():
    folder = os.path.join(sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, ".."), "disks")
    os.makedirs(folder, exist_ok=True)
    for name, data in (("cd.bin", cd()), ("cd.cue", cue())):
        with open(os.path.join(folder, name), "wb") as f:
            f.write(data)


if __name__ == "__main__":
    main()
