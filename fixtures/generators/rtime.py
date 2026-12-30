"""Encoders for the compressions that only JFFS2 has, for tests (standard library only, deterministic). Written after what the decoders of Linux and U-Boot do: no other encoder for "rubin" was at hand to compare with."""


def rtime(data):
    out, last, i = bytearray(), [0] * 256, 0
    while i < len(data):
        c = data[i]
        i += 1
        start, last[c] = last[c], i
        n = 0
        while n < 255 and i + n < len(data) and data[start + n] == data[i + n]:
            n += 1
        out += bytes([c, n])
        i += n
    return bytes(out)


HALF = 1 << 15
MIPS = (277, 249, 290, 267, 229, 341, 212, 241)


def _rubin(data, ones, whole):
    """``ones``: how many of ``whole`` times each of the eight bits is 1."""
    bits, low, size = [], 0, 2 * HALF

    def shift():
        nonlocal low
        bits.append(low >> 15 & 1)
        low = (low & (HALF - 1)) << 1

    for byte in data:
        for i in range(8):
            while low >= HALF or low + size <= HALF:
                shift()
                size <<= 1
            part = min(max((whole - ones[i]) * size // whole, 1), size - 1)
            if byte >> i & 1:
                low += part
                size -= part
            else:
                size = part
    for _ in range(16):
        shift()
    bits += [0] * (-len(bits) % 8)
    return bytes(int("".join(map(str, bits[i : i + 8])), 2) for i in range(0, len(bits), 8))


def rubinmips(data):
    return _rubin(data, MIPS, 1043)


def dynrubin(data):
    ones = [min(max(sum(b >> i & 1 for b in data) * 256 // max(1, len(data)), 1), 255) for i in range(8)]
    return bytes(ones) + _rubin(data, ones, 256)
