"""Files of bzip2, xz, lzma and zlib with the same text as ``text.sz`` (standard library only)."""

import bz2
import lzma
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def _number(n):
    out = b""
    while n > 127:
        out, n = out + bytes([n & 127 | 128]), n >> 7
    return out + bytes([n])


def xz_blocks(data, size, **options):
    """An xz file of one stream with a block for every ``size`` bytes, as ``xz -T`` writes it (but without their sizes in the blocks)."""
    head, blocks, records = b"", b"", b""
    pieces = [data[i : i + size] for i in range(0, len(data), size)]
    for p in pieces:
        one = lzma.compress(p, **options)
        index = (int.from_bytes(one[-8:-4], "little") + 1) * 4
        head, body = one[:12], one[12 : -12 - index]
        i = len(one) - 12 - index + 2
        unpadded, shift = 0, 0
        while True:
            unpadded |= (one[i] & 127) << shift
            shift += 7
            i += 1
            if one[i - 1] < 128:
                break
        blocks += body
        records += _number(unpadded) + _number(len(p))
    index = b"\0" + _number(len(pieces)) + records
    index += bytes(-len(index) % 4)
    index += zlib.crc32(index).to_bytes(4, "little")
    end = (len(index) // 4 - 1).to_bytes(4, "little") + head[6:8]
    return head + blocks + index + zlib.crc32(end).to_bytes(4, "little") + end + b"YZ"


if __name__ == "__main__":
    text = b"".join(b"line %d of the text\n" % (i * i) for i in range(60))
    (ROOT / "text.bz2").write_bytes(bz2.compress(text))
    (ROOT / "text.xz").write_bytes(xz_blocks(text, 500, check=lzma.CHECK_CRC32))
    (ROOT / "text.lzma").write_bytes(lzma.compress(text, lzma.FORMAT_ALONE))
    (ROOT / "text.zlib").write_bytes(zlib.compress(text))
