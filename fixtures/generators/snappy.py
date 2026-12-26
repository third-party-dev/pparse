"""A small Snappy encoder for tests (standard library only, deterministic): it uses every kind of element."""

import random
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
_TABLE = []
for _n in range(256):
    for _ in range(8):
        _n = (_n >> 1) ^ 0x82F63B78 if _n & 1 else _n >> 1
    _TABLE.append(_n)


def crc32c(data, crc=0):
    crc ^= 0xFFFFFFFF
    for b in data:
        crc = _TABLE[(crc ^ b) & 255] ^ (crc >> 8)
    return crc ^ 0xFFFFFFFF


def masked(data):
    c = crc32c(data)
    return ((c >> 15 | c << 17) + 0xA282EAD8) & 0xFFFFFFFF


def varint(n):
    out = b""
    while n > 127:
        out, n = out + bytes([n & 127 | 128]), n >> 7
    return out + bytes([n])


def raw(data, seed=1):
    """One block. ``seed`` chooses between the spellings of an element where there are several."""
    rng, out, last, i, start = random.Random(seed), bytearray(varint(len(data))), {}, 0, 0

    def literal(b):
        while b:
            n = min(len(b), rng.choice((60, 256, 65536, 1 << 24)))
            width = 0 if n <= 60 and rng.random() < 0.9 else min(4, max(1, ((n - 1).bit_length() + 7) // 8) + (rng.random() < 0.1))
            out.append((n - 1 if not width else 59 + width) << 2)
            out.extend((n - 1).to_bytes(4, "little")[:width])
            out.extend(b[:n])
            b = b[n:]

    while i < len(data):
        key = data[i : i + 4]
        at = last.get(key)
        last[key] = i
        if at is None or len(key) < 4 or i - at > 65535:
            i += 1
            continue
        n = 4
        while i + n < len(data) and data[at + n] == data[i + n] and n < 1000:
            n += 1
        literal(data[start:i])
        distance, left = i - at, n
        while left:
            if 4 <= left <= 11 and distance < 2048 and rng.random() < 0.8:
                m = left
                out.extend(((distance >> 8) << 5 | (m - 4) << 2 | 1, distance & 255))
            else:
                m = min(left, 64)
                wide = rng.random() < 0.2
                out.append((m - 1) << 2 | (3 if wide else 2))
                out.extend(distance.to_bytes(4 if wide else 2, "little"))
            left -= m
        i += n
        start = i
    literal(data[start:])
    return bytes(out)


def framed(data, seed=1):
    out = bytearray(b"\xff\x06\x00\x00sNaPpY")
    for k, i in enumerate(range(0, len(data), 65536)):
        piece = data[i : i + 65536]
        kind, body = (1, piece) if k % 3 == 2 else (0, raw(piece, seed + k))
        out += bytes([kind]) + (len(body) + 4).to_bytes(3, "little") + masked(piece).to_bytes(4, "little") + body
        if k % 2:
            out += b"\xfe\x03\x00\x00pad"
    return bytes(out)


if __name__ == "__main__":
    (ROOT / "text.sz").write_bytes(framed(b"".join(b"line %d of the text\n" % (i * i) for i in range(60))))
