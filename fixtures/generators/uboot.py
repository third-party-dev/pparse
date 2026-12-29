#!/usr/bin/env python3
"""Images, environments and a small flash chip as U-Boot has them.

    python3 fixtures/generators/uboot.py [DIR]

`image` writes a legacy image as `mkimage` does, `env` an environment as `mkenvimage` does, and `chip` puts all of it into 40 KiB of flash that `mtdparts` divides.
"""

import gzip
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


def main():
    folder = os.path.join(sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, ".."), "flash")
    os.makedirs(folder, exist_ok=True)
    for name, data in (("multi.uimage", multi()), ("env.bin", env(NEW, 1024)), ("nor.bin", chip())):
        with open(os.path.join(folder, name), "wb") as f:
            f.write(data)


if __name__ == "__main__":
    main()
