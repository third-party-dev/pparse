#!/usr/bin/env python3
"""A small device tree, and a FIT image of U-Boot with its data behind the tree.

    python3 fixtures/generators/fdt.py [DIR]

`tree` writes a tree of (name, properties, nodes) as `dtc` does, and `fit` one with images, as `mkimage` does. In `image.itb` are a gzip file, a JSON file and `board.dtb`. `dtc` and `dumpimage` read both.
"""

import gzip
import hashlib
import os
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
BEGIN, END, PROP, NOP, LAST = 1, 2, 3, 4, 9


def cells(*n):
    return struct.pack(">%dI" % len(n), *n)


def text(*t):
    return b"".join(s.encode() + b"\0" for s in t)


def pad(b, n=4):
    return b.ljust(-(-len(b) // n) * n, b"\0")


def tree(root, reserved=(), version=17, order=("tree", "words")):
    """`root` is (name, {property: bytes}, [nodes])."""
    words, out = bytearray(), bytearray()

    def one(node):
        name, properties, nodes = node
        out.extend(struct.pack(">I", BEGIN) + pad(name.encode() + b"\0"))
        for key, value in properties.items():
            at = (b"\0" + words).find(b"\0" + key.encode() + b"\0")
            if at < 0:
                at = len(words)
                words.extend(key.encode() + b"\0")
            out.extend(struct.pack(">III", PROP, len(value), at) + pad(value))
        for n in nodes:
            one(n)
        out.extend(struct.pack(">I", END))

    one(root)
    out += struct.pack(">I", LAST)
    rows = b"".join(struct.pack(">QQ", *r) for r in [*reserved, (0, 0)])
    head = 40
    parts, at = {"tree": bytes(out), "words": bytes(words)}, {}
    body = rows
    for name in order:
        body = pad(body)
        at[name] = head + len(body)
        body += parts[name]
    return struct.pack(">10I", 0xD00DFEED, head + len(body), at["tree"], at["words"], head, version, 16, 0, len(words), len(out)) + body


def hashed(algorithm, data):
    value = struct.pack(">I", zlib.crc32(data)) if algorithm == "crc32" else hashlib.new(algorithm, data).digest()
    return {"value": value, "algo": text(algorithm)}


def fit(images, where="here", algorithms=("crc32", "sha256"), change=None):
    """`images` are (name, bytes, {property: text or bytes}). `where` is their data: `here` in the tree, `behind` it, or at a `place` in the file."""

    def make(start):
        nodes, behind, at = [], bytearray(), start
        for name, data, more in images:
            p = {k: v if isinstance(v, bytes) else text(v) for k, v in more.items()}
            if where == "here":
                p["data"] = data
            else:
                p.update({"data-size": cells(len(data)), "data-offset" if where == "behind" else "data-position": cells(at)})
                behind += pad(data)
                at = start + len(behind)
            hashes = [("hash-%d" % (i + 1), hashed(a, data), []) for i, a in enumerate(algorithms)]
            nodes.append((name, p, hashes + [("signature-1", {"algo": text("sha256,rsa2048"), "key-name-hint": text("dev")}, [])]))
        conf = ("configurations", {"default": text("conf-1")}, [("conf-1", {images[0][2].get("type", "kernel"): text(images[0][0])}, [])])
        root = ("", {"timestamp": cells(1714567830), "description": text("A test"), "#address-cells": cells(1)}, [("images", {}, nodes), conf])
        return pad(tree(root)), bytes(behind)

    if where == "place":
        first, behind = make(4096)
        return first.ljust(4096, b"\0") + behind
    first, behind = make(0)
    # The length in the header is that of the tree with what fills it up.
    first = first[:4] + struct.pack(">I", len(first)) + first[8:]
    return first + behind


def board():
    memory = ("memory@80000000", {"device_type": text("memory"), "reg": cells(0x80000000, 0x10000000)}, [])
    serial = ("serial@9000000", {"compatible": text("ns16550a", "ns16550"), "reg": cells(0x9000000, 0x100), "clock-frequency": cells(24000000), "status": text("okay"), "id": cells(7)}, [])
    soc = ("soc", {"#address-cells": cells(1), "#size-cells": cells(1), "ranges": b""}, [serial])
    root = {"model": text("A board that nobody built"), "compatible": text("test,board"), "#address-cells": cells(1), "#size-cells": cells(1), "local-mac-address": bytes.fromhex("020000000001")}
    return tree(("", root, [("chosen", {"bootargs": text("console=ttyS0 root=/dev/mtdblock2")}, []), memory, soc]), reserved=[(0x80000000, 0x1000)])


def images():
    hello = gzip.compress(b"This is where a kernel would be.\n" * 40, mtime=0)
    return [
        ("kernel-1", hello, {"description": "A text", "type": "kernel", "arch": "arm64", "os": "linux", "compression": "gzip", "load": cells(0x80080000), "entry": cells(0, 0x80080000)}),
        ("settings", b'{"model": [1, 2, 3]}\n', {"description": "Settings", "type": "firmware", "arch": "arm64", "compression": "none"}),
        ("fdt-1", board(), {"description": "The board", "type": "flat_dt", "arch": "arm64", "compression": "none"}),
    ]


def main():
    folder = os.path.join(sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, ".."), "fdt")
    os.makedirs(folder, exist_ok=True)
    for name, data in (("board.dtb", board()), ("image.itb", fit(images(), "behind"))):
        with open(os.path.join(folder, name), "wb") as f:
            f.write(data)


if __name__ == "__main__":
    main()
