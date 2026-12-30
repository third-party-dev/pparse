#!/usr/bin/env python3
"""Small pictures and sounds: a GIF, a FLAC file, and TIFF files in both byte orders and as BigTIFF.

    python3 fixtures/generators/media.py [DIR]

Written byte by byte, so that each kind of block, subframe and directory is in one of them. Pillow, ImageMagick and ffmpeg read them all.
"""

import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


# ----- GIF -----


def pieces(data):
    """Data in pieces of up to 255 bytes, each behind its length, and a zero."""
    return b"".join(bytes([len(data[i : i + 255])]) + data[i : i + 255] for i in range(0, len(data), 255)) + b"\0"


def codes(pixels):
    """Pixels of 2 bits as LZW that never uses its table: a code to clear it comes before it would grow."""
    out, n, have = bytearray(), 0, 0
    for i, p in enumerate([c for i, p in enumerate(pixels) for c in ([4, p] if i % 2 == 0 else [p])] + [5]):
        n |= p << have
        have += 3
        while have >= 8:
            out.append(n & 255)
            n, have = n >> 8, have - 8
    return bytes(out + bytes([n]) if have else out)


def gif():
    table = bytes([0, 0, 0, 255, 0, 0, 0, 255, 0, 255, 255, 255])
    out = b"GIF89a" + struct.pack("<HHBBB", 40, 30, 0x81, 0, 0) + table
    out += b"\x21\xff\x0bNETSCAPE2.0" + pieces(b"\1\0\0") + b"\x21\xfe" + pieces(b"two pictures")
    out += b"\x21\xf9\4\0" + struct.pack("<HB", 50, 0) + b"\0"
    out += b"\x2c" + struct.pack("<HHHHB", 0, 0, 40, 30, 0) + b"\2" + pieces(codes([(x // 8 + y // 8) % 4 for y in range(30) for x in range(40)]))
    # One with its own colors, in the order of interlaced lines.
    out += b"\x21\xf9\4\0" + struct.pack("<HB", 7, 0) + b"\0"
    return out + b"\x2c" + struct.pack("<HHHHB", 4, 2, 8, 8, 0xC1) + table[::-1] + b"\2" + pieces(codes([1] * 64)) + b"\x3b"


# ----- FLAC -----


def crc(data, poly, width):
    v = 0
    for b in data:
        v ^= b << (width - 8)
        for _ in range(8):
            v = (v << 1 ^ (poly if v >> (width - 1) & 1 else 0)) & ((1 << width) - 1)
    return v.to_bytes(width // 8, "big")


class Bits:
    def __init__(self):
        self.text = []

    def put(self, value, width):
        if width:
            self.text.append(format(value & ((1 << width) - 1), "0%db" % width))

    def rice(self, value, k):
        n = value * 2 if value >= 0 else -value * 2 - 1
        self.text.append("0" * (n >> k) + "1")
        self.put(n, k)

    def done(self):
        t = "".join(self.text)
        t += "0" * (-len(t) % 8)
        return int(t, 2).to_bytes(len(t) // 8, "big")


def residual(b, values, order, parts, k, raw=()):
    """`raw`: the partitions whose values are written with 9 bits each."""
    b.put(0, 2)
    b.put(parts, 4)
    each = len(values) >> parts
    for p in range(1 << parts):
        some = values[max(p * each, order) : (p + 1) * each]
        b.put(15 if p in raw else k, 4)
        if p in raw:
            b.put(9, 5)
        for v in some:
            b.put(v, 9) if p in raw else b.rice(v, k)


def flac_frame(number, channels, mode=None):
    """`channels`: (kind, samples, bits). Blocks of 64 samples of 16 bits."""
    n = len(channels[0][1])
    head = bytes([0xFF, 0xF8, 0x60 | 9, (len(channels) - 1 if mode is None else mode) << 4 | 4 << 1]) + chr(number).encode() + bytes([n - 1])
    b = Bits()
    for kind, x, bits in channels:
        if kind == "constant":
            b.put(0, 8)
            b.put(x[0], bits)
        elif kind == "verbatim":
            b.put(1 << 1, 8)
            for v in x:
                b.put(v, bits)
        elif kind == "wasted":  # the two lowest bits are always 0
            b.put(1 << 1 | 1, 8)
            b.put(1, 2)
            for v in x:
                b.put(v >> 2, bits - 2)
        elif kind == "fixed":  # each is said to be as the last one
            b.put(9 << 1, 8)
            b.put(x[0], bits)
            residual(b, [0] + [x[i] - x[i - 1] for i in range(1, n)], 1, 2, 3, raw=(1,))
        else:  # a predictor with two factors, 2 and -1
            b.put(33 << 1, 8)
            b.put(x[0], bits)
            b.put(x[1], bits)
            b.put(5 - 1, 4)
            b.put(0, 5)
            b.put(2, 5)
            b.put(-1, 5)
            residual(b, [0, 0] + [x[i] - 2 * x[i - 1] + x[i - 2] for i in range(2, n)], 2, 0, 2)
    whole = head + crc(head, 0x07, 8) + b.done()
    return whole + crc(whole, 0x8005, 16)


def flac():
    a, b = [(i % 32 - 16) * 9 for i in range(64)], [i * i // 3 for i in range(64)]
    frames = [
        flac_frame(0, [("verbatim", a, 16), ("constant", [-7] * 64, 16)]),
        flac_frame(1, [("fixed", a, 16), ("lpc", b, 16)]),
        flac_frame(2, [("fixed", a, 16), ("lpc", [0] * 64, 17)], mode=8),  # the second channel is the difference, with a bit more
        flac_frame(200, [("wasted", [v * 4 for v in a], 16), ("verbatim", b, 16)]),  # a number of two bytes
        flac_frame(4, [("lpc", b[:50], 16), ("verbatim", a[:50], 16)]),
    ]
    info = struct.pack(">HH", 64, 64) + bytes(6) + (44100 << 44 | 1 << 41 | 15 << 36 | 64 * 4 + 50).to_bytes(8, "big") + bytes(16)
    comment = struct.pack("<I", 6) + b"pparse" + struct.pack("<I", 1) + struct.pack("<I", 10) + b"TITLE=tiny"
    block = lambda kind, data: bytes([kind]) + len(data).to_bytes(3, "big") + data  # noqa: E731
    return b"fLaC" + block(0, info) + block(4, comment) + block(0x81, bytes(20)) + b"".join(frames)


# ----- TIFF -----

SHORT, LONG, RATIONAL, LONG8 = 3, 4, 5, 16


def tiff(order, big=False, pages=((16, 16, 4), (9, 5, 5)), extra=False):
    """Pages of grey pixels: (width, height, rows of a strip). `extra`: the first has a smaller picture and data of a camera below it."""
    e, at = {"II": "<", "MM": ">"}[order], [16 if big else 8]
    body = []

    def put(data):
        data += bytes(len(data) % 2)
        body.append(data)
        at[0] += len(data)
        return at[0] - len(data)

    def directory(entries, following):
        """Its place. `following` is where the next one is."""
        rows = []
        for tag, kind, values in entries:
            data = struct.pack(e + str(len(values)) + {SHORT: "H", LONG: "I", RATIONAL: "I", LONG8: "Q"}[kind], *values)
            count = len(values) // (2 if kind == RATIONAL else 1)
            if len(data) > (8 if big else 4):
                data = struct.pack(e + ("Q" if big else "I"), put(data))
            rows.append(struct.pack(e + ("HHQ" if big else "HHI"), tag, kind, count) + data.ljust(8 if big else 4, b"\0"))
        return put(struct.pack(e + ("Q" if big else "H"), len(rows)) + b"".join(rows) + struct.pack(e + ("Q" if big else "I"), following))

    def picture(width, height, rows, more=()):
        strips = [bytes((x * 16 + y * 3) % 256 for y in range(top, min(top + rows, height)) for x in range(width)) for top in range(0, height, rows)]
        places = [put(s) for s in strips]
        return sorted(
            [(256, SHORT, [width]), (257, SHORT, [height]), (258, SHORT, [8]), (259, SHORT, [1]), (262, SHORT, [1]), (273, LONG8 if big else LONG, places), (277, SHORT, [1]), (278, SHORT, [rows]),
             (279, LONG, [len(s) for s in strips]), (282, RATIONAL, [72, 1]), (283, RATIONAL, [72, 1])] + list(more)
        )

    following = 0
    for n, (width, height, rows) in reversed(list(enumerate(pages))):
        more = []
        if extra and n == 0:
            small = directory(picture(4, 4, 4), 0)
            camera = directory([(33434, RATIONAL, [1, 250]), (34855, SHORT, [100])], 0)
            more = [(330, LONG, [small]), (34665, LONG, [camera])]
        following = directory(picture(width, height, rows, more), following)
    head = order.encode() + (struct.pack(e + "HHHQ", 43, 8, 0, following) if big else struct.pack(e + "HI", 42, following))
    return head + b"".join(body)


FILES = {"tiny.gif": gif, "tiny.flac": flac, "pages.tif": lambda: tiff("II", extra=True), "big-endian.tif": lambda: tiff("MM"), "bigtiff.tif": lambda: tiff("II", big=True)}


def main():
    folder = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "media")
    os.makedirs(folder, exist_ok=True)
    for name, make in FILES.items():
        with open(os.path.join(folder, name), "wb") as f:
            f.write(make())


if __name__ == "__main__":
    main()
