"""Zip archives with every method that pparse decodes, some of which Python's ``zipfile`` does not write (standard library only).

    python3 fixtures/generators/zip_methods.py     writes fixtures/methods.zip (Python 3.14 or newer, for zstd)
"""

import bz2
import lzma
import struct
import zlib
from pathlib import Path


TEXT = b"".join(b"%d bottles, " % n for n in range(40, 0, -1))
#: TEXT as LZMA without a mark at the end, from the 7z program: Python only writes it with one. Properties 5d00100000.
SIZED = bytes.fromhex(
    "001a0c00260561564e0fd01de3f5776c61d359305d80a2216f65fa92906eb86d105e547d66a7045422fe69a536e32c00286edefad9a5d6b244a6cb3c"
    "acc9b6c1315a267673db3cbf4c2456606540fe1d4893e4ab74f0d55d8edd"
)


def lzma_member(data):
    """The method's own header, then the raw stream, which has a mark at its end."""
    f = {"id": lzma.FILTER_LZMA1, "dict_size": 1 << 16}
    return struct.pack("<BBHBI", 9, 4, 5, 0x5D, 1 << 16) + lzma.compress(data, lzma.FORMAT_RAW, filters=[f])


def pack(method, data, flags=2):
    if method == 14 and flags == 0:
        assert data == TEXT
        return struct.pack("<BBH", 9, 4, 5) + bytes.fromhex("5d00100000") + SIZED
    if method == 0:
        return data
    if method == 8:
        return zlib.compress(data, 9)[2:-4]
    if method == 12:
        return bz2.compress(data)
    if method == 14:
        return lzma_member(data)
    if method in (20, 93):
        try:
            from compression import zstd
        except ImportError:
            # Before Python 3.14, for tests: a frame with its size and one block that is not compressed (RFC 8878), which has 128 KiB at most.
            assert len(data) < 1 << 17
            return struct.pack("<IBI", 0xFD2FB528, 0xA0, len(data)) + (len(data) << 3 | 1).to_bytes(3, "little") + data
        return zstd.compress(data)
    return lzma.compress(data)


def archive(files, descriptors=False, directory=True):
    """``files``: (name, method, flags, data)."""
    out, central = b"", b""
    for name, method, flags, data in files:
        packed, name = pack(method, data, flags), name.encode()
        flags |= 8 if descriptors else 0
        sizes = struct.pack("<III", zlib.crc32(data), len(packed), len(data))
        head = struct.pack("<HHHHH", 63, flags, method, 0x1864, 0x5822)
        central += b"PK\1\2" + struct.pack("<H", 63) + head + sizes + struct.pack("<HHHHHII", len(name), 0, 0, 0, 0, 0, len(out)) + name
        out += b"PK\3\4" + head + (bytes(12) if descriptors else sizes) + struct.pack("<HH", len(name), 0) + name + packed
        out += b"PK\7\x08" + sizes if descriptors else b""
    end = b"PK\5\6" + struct.pack("<HHHHIIH", 0, 0, len(files), len(files), len(central), len(out), 0)
    return out + (central + end if directory else b"")


#: (method, flags): with LZMA the flag 2 says that the data has a mark at its end.
METHODS = [(0, 0), (8, 0), (12, 0), (14, 2), (14, 0), (20, 0), (93, 0), (95, 0)]


def files(data):
    return [("%d-%d.txt" % m, *m, data) for m in METHODS if m != (14, 0) or data == TEXT]


if __name__ == "__main__":
    import compression.zstd  # noqa: F401  the fixture has data that is compressed

    (Path(__file__).resolve().parent.parent / "methods.zip").write_bytes(archive(files(TEXT)))
