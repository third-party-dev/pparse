#!/usr/bin/env python3
"""Images, environments and a small flash chip as U-Boot has them.

    python3 fixtures/generators/uboot.py [DIR]

`image` writes a legacy image as `mkimage` does, `env` an environment as `mkenvimage` does, and `chip` puts all of it into 40 KiB of flash that `mtdparts` divides.
"""

import gzip
import hashlib
import importlib.util
import os
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
TIME = 1714567830
MULTI, SCRIPT = 4, 6


def generator(name):
    spec = importlib.util.spec_from_file_location(name, os.path.join(HERE, name + ".py"))
    made = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(made)
    return made


def image(parts, name="A test", kind=2, os_=5, arch=2, packer=0, load=0x80008000, entry=0x80008000):
    if kind in (MULTI, SCRIPT):
        data = struct.pack(">%dI" % (len(parts) + 1), *map(len, parts), 0)
        data += b"".join(p.ljust(-(-len(p) // 4) * 4, b"\0") if i + 1 < len(parts) else p for i, p in enumerate(parts))
    else:
        (data,) = parts
    head = lambda crc: struct.pack(">7I4B32s", 0x27051956, crc, TIME, len(data), load, entry, zlib.crc32(data), os_, arch, kind, packer, name.encode())
    return head(zlib.crc32(head(0))) + data


def env(variables, size=4096, flag=None, filler=b"\0", behind=b"", big=False):
    texts = b"".join(k.encode() + b"=" + v.encode() + b"\0" for k, v in variables.items()) + b"\0" + behind
    head = b"" if flag is None else bytes([flag])
    texts = texts.ljust(size - 4 - len(head), filler)
    return struct.pack(">I" if big else "<I", zlib.crc32(texts)) + head + texts


PARTS = "4k(u-boot)ro,8k(env),8k(kernel),4k(dtb)ro,-(data)"
OLD = {"baudrate": "115200", "bootcmd": "bootm 0x9f003000", "bootdelay": "3", "mtdids": "nor0=spi0.0", "mtdparts": "mtdparts=spi0.0:" + PARTS}
NEW = {**OLD, "bootdelay": "1", "serverip": "192.0.2.1"}


def chip(parts=PARTS):
    fdt = generator("fdt")
    kernel = image([gzip.compress(b"This is where a kernel would be.\n" * 40, mtime=0)], "A kernel", packer=1)
    change = lambda v: {**v, "mtdparts": "mtdparts=spi0.0:" + parts}
    pieces = [
        (b"\x10\0\0\xffU-Boot 2024.01 (May 01 2024 - 12:50:30 +0000)\0", 4096),
        (env(change(NEW), flag=2) + env(change(OLD), flag=1), 8192),
        (kernel, 8192),
        (fdt.board(), 4096),
        (b'{"model": [1, 2, 3]}\n', 16384),
    ]
    return b"".join(p.ljust(n, b"\xff") for p, n in pieces)


def multi():
    return image([gzip.compress(b"This is where a kernel would be.\n" * 40, mtime=0), b'{"model": [1, 2, 3]}\n', generator("fdt").board()], "Three parts", kind=MULTI, packer=1)


def esp_table(rows):
    """`rows` are (name, type, subtype, offset, size, flags), as `gen_esp32part.py` writes them."""
    out = b"".join(struct.pack("<2sBBLL16sL", b"\xaa\x50", kind, sub, at, n, name.encode(), flags) for name, kind, sub, at, n, flags in rows)
    return (out + b"\xeb\xeb" + b"\xff" * 14 + hashlib.md5(out).digest()).ljust(0xC00, b"\xff")


def esp32(size=0):
    """The flash of an ESP32: boot loader at 1000h, table at 8000h. `size` is the nibble that says how large the chip is: 1 MiB << size."""
    rows = [("nvs", 1, 2, 0x9000, 0x1000, 0), ("phy_init", 1, 1, 0xA000, 0x1000, 0), ("factory", 0, 0, 0xB000, 0x1000, 0), ("model", 1, 0x40, 0xC000, 0x2000, 3)]
    program = lambda text: bytes([0xE9, 1, 2, size << 4]) + text
    parts = {0x1000: program(b"a boot loader"), 0x8000: esp_table(rows), 0xB000: program(b"a program"), 0xC000: b'{"model": [1, 2, 3]}\n'}
    out = bytearray(b"\xff" * 0xE000)
    for at, data in parts.items():
        out[at : at + len(data)] = data
    return bytes(out)


def qualcomm(block=0x10000, rest=False, page=0x800):
    """A chip with Qualcomm's table, whose numbers are in erase blocks."""
    rows = [("0:SBL1", 0, 1, b"\xd1\xdc\x4b\x84"), ("0:MIBIB", 1, 2, b""), ("0:HLOS", 3, 1, multi()), ("rootfs", 4, 0xFFFFFFFF if rest else 1, b'{"model": [1, 2, 3]}\n')]
    out = bytearray(b"\xff" * block * 5)
    for _, at, _, data in rows:
        out[at * block : at * block + len(data)] = data
    table = struct.pack("<4I", 0x55EE73AA, 0xE35EBDDB, 4, len(rows)) + b"".join(struct.pack("<16s2L4B", n.encode(), at, count, 0xFF, 1, 0, 0) for n, at, count, _ in rows)
    head = struct.pack("<4I", 0xFE569FAC, 0xCD7F127A, 4, 1)
    out[block : block + len(head)] = head
    out[block + page : block + page + len(table)] = table
    return bytes(out)


def redboot(big=True, base=0xBFC00000):
    """A chip with RedBoot's directory in its last block."""
    order = ">" if big else "<"
    block = 0x4000
    rows = [("RedBoot", 0, block, b"a boot loader"), (None, 0, 0, b""), ("linux", block, block, multi()), ("data", 2 * block, block, b'{"model": [1, 2, 3]}\n'), ("FIS directory", 3 * block, block, b"")]
    out = bytearray(b"\xff" * block * 4)
    for i, (name, at, size, data) in enumerate(rows):
        out[at : at + len(data)] = data if name else b""
        row = b"\xff\0" + bytes(254) if name is None else struct.pack(order + "16s5L", name.encode(), base + at, 0x80000000, size, 0, len(data)).ljust(256, b"\0")
        out[3 * block + i * 256 : 3 * block + i * 256 + 256] = row
    return bytes(out)


def main():
    folder = os.path.join(sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, ".."), "flash")
    os.makedirs(folder, exist_ok=True)
    for name, data in (("multi.uimage", multi()), ("env.bin", env(NEW, 1024)), ("nor.bin", chip()), ("esp32.bin", esp32())):
        with open(os.path.join(folder, name), "wb") as f:
            f.write(data)


if __name__ == "__main__":
    main()
