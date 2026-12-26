"""A small LZ4 encoder for tests (standard library only, deterministic)."""

from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
_P = (2654435761, 2246822519, 3266489917, 668265263, 374761393)


def xxh32(data):
    rol = lambda x, n: (x << n | (x & 0xFFFFFFFF) >> (32 - n)) & 0xFFFFFFFF
    m, at = 0xFFFFFFFF, 0
    if len(data) >= 16:
        v = [(_P[0] + _P[1]) & m, _P[1], 0, -_P[0] & m]
        while at + 16 <= len(data):
            for i in range(4):
                v[i] = rol((v[i] + int.from_bytes(data[at + 4 * i : at + 4 * i + 4], "little") * _P[1]) & m, 13) * _P[0] & m
            at += 16
        h = rol(v[0], 1) + rol(v[1], 7) + rol(v[2], 12) + rol(v[3], 18)
    else:
        h = _P[4]
    h = (h + len(data)) & m
    while at + 4 <= len(data):
        h = rol((h + int.from_bytes(data[at : at + 4], "little") * _P[2]) & m, 17) * _P[3] & m
        at += 4
    for b in data[at:]:
        h = rol((h + b * _P[4]) & m, 11) * _P[0] & m
    h = (h ^ h >> 15) * _P[1] & m
    h = (h ^ h >> 13) * _P[2] & m
    return h ^ h >> 16


def raw(data, before=b""):
    """One block, which may refer to the 64 kB before it."""
    before = before[-65535:]
    whole, out, last = before + data, bytearray(), {}
    for k in range(max(0, len(before) - 3)):
        last[whole[k : k + 4]] = k
    i = start = len(before)

    def more(n):
        while n >= 255:
            out.append(255)
            n -= 255
        out.append(n)

    def sequence(text, distance=0, n=0):
        out.append(min(len(text), 15) << 4 | (min(n - 4, 15) if n else 0))
        if len(text) >= 15:
            more(len(text) - 15)
        out.extend(text)
        if n:
            out.extend(distance.to_bytes(2, "little"))
            if n - 4 >= 15:
                more(n - 4 - 15)

    while i < len(whole) - 12:
        key = whole[i : i + 4]
        at = last.get(key)
        last[key] = i
        if at is None or i - at > 65535:
            i += 1
            continue
        n = 4
        while i + n < len(whole) - 5 and whole[at + n] == whole[i + n]:
            n += 1
        sequence(whole[start:i], i - at, n)
        i += n
        start = i
    sequence(whole[start:])
    return bytes(out)


def frame(data, linked=False, blocks=False, content=True, size=False, stored=0):
    """``blocks``, ``content``: with those checksums. Every ``stored``-th block is not compressed."""
    head = bytes([0x40 | (not linked) << 5 | blocks << 4 | size << 3 | content << 2, 0x40]) + (len(data).to_bytes(8, "little") if size else b"")
    out = bytearray(b"\x04\x22\x4d\x18" + head + bytes([xxh32(head) >> 8 & 255]))
    for k, i in enumerate(range(0, len(data), 65536)):
        piece = data[i : i + 65536]
        plain = stored and k % stored == 0
        body = piece if plain else raw(piece, data[:i] if linked else b"")
        out += (len(body) | plain << 31).to_bytes(4, "little") + body + (xxh32(body).to_bytes(4, "little") if blocks else b"")
    return bytes(out + bytes(4) + (xxh32(data).to_bytes(4, "little") if content else b""))


def frames(data):
    """Of every kind, one after the other."""
    n = len(data) // 5
    skipped = (0x184D2A53).to_bytes(4, "little") + b"\x05\0\0\0" + b"stuff"
    return (frame(data[:n], blocks=True) + skipped + frame(data[n : 2 * n], linked=True, content=False)
            + frame(data[2 * n : 3 * n], size=True, stored=2) + legacy(data[3 * n : 4 * n]) + frame(data[4 * n :], linked=True, stored=3))


def legacy(data):
    out = bytearray(b"\x02\x21\x4c\x18")
    for i in range(0, len(data), 8 << 20):
        body = raw(data[i : i + (8 << 20)])
        out += len(body).to_bytes(4, "little") + body
    return bytes(out)


if __name__ == "__main__":
    text = b"".join(b"line %d of the text\n" % (i * i) for i in range(60))
    (ROOT / "text.lz4").write_bytes(frame(text, blocks=True, size=True))
