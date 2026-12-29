"""A small LZO1X encoder for tests (standard library only, deterministic), which uses every kind of instruction. After Documentation/staging/lzo.rst of Linux."""


def raw(data, runs=False):
    """``runs``: as "lzo-rle" of Linux, with an instruction for runs of zeros."""
    out = bytearray(b"\x11\x01" if runs else b"")
    begin = len(out)
    threes, twos = {}, {}
    #: Where the two bits are that count up to three literals; None before the first copy.
    bits = None
    i = start = 0

    def more(n):
        while n > 255:
            out.append(0)
            n -= 255
        out.append(n)

    def literals():
        """What the state is then."""
        text = data[start:i]
        n = len(text)
        if n == 0:
            return 0
        if len(out) == begin and n <= 238:
            out.append(17 + n)
        elif n <= 3 and bits is not None:
            out[bits] |= n
        elif n < 4:
            raise AssertionError("the first byte takes them")
        elif n <= 18:
            out.append(n - 3)
        else:
            out.append(0)
            more(n - 18)
        out.extend(text)
        return min(n, 4)

    def word(op, field, n, d):
        """An instruction with a length of any size and two bytes for the distance."""
        if n <= field:
            out.append(op | n)
        else:
            out.append(op)
            more(n - field)
        out.extend((d << 2).to_bytes(2, "little"))
        return len(out) - 2

    while i < len(data):
        zeros = 0
        if runs and data[i] == 0:
            while i + zeros < len(data) and zeros < 2051 and data[i + zeros] == 0:
                zeros += 1
        if zeros >= 4 and i:
            literals()
            bits = len(out) + 1
            out += bytes([0x18 | (zeros - 4) & 7, 0xFC, 0xFF, (zeros - 4) >> 3])
            i += zeros
            start = i
            continue
        waiting = i - start
        at, two = threes.get(data[i : i + 3]), twos.get(data[i : i + 2])
        threes[data[i : i + 3]] = twos[data[i : i + 2]] = i
        n, distance = 0, i - (at if at is not None else i)
        if len(data) - i >= 3 and 0 < distance <= 49151 - (4 if runs else 0):
            n = 3
            while i + n < len(data) and data[at + n] == data[i + n]:
                n += 1
            if n < 4 and distance > 2048 and not (waiting >= 4 and distance <= 3072):
                n = 0
        if n == 0:
            if len(data) - i >= 2 and bits is not None and 1 <= waiting <= 3 and two is not None and i - two <= 1024:
                literals()
                d = i - two - 1
                out += bytes([(d & 3) << 2, d >> 2])
                bits = len(out) - 2
                i += 2
                start = i
            else:
                i += 1
            continue
        state = literals()
        if n == 3 and state == 4 and 2049 <= distance <= 3072:
            d = distance - 2049
            out += bytes([(d & 3) << 2, d >> 2])
            bits = len(out) - 2
        elif n <= 8 and distance <= 2048:
            d = distance - 1
            out += bytes([(n - 3) * 32 + 64 | (d & 7) << 2, d >> 3])
            bits = len(out) - 2
        elif distance <= 16384:
            bits = word(32, 31, n - 2, distance - 1)
        else:
            d = distance - 16384
            if d == 0:
                raise AssertionError("that is the mark of the end, and a distance of 16384 is of the other kind")
            bits = word(16 | (d >> 14) << 3, 7, n - 2, d & 0x3FFF)
        i += n
        start = i
    literals()
    return bytes(out + b"\x11\0\0")
