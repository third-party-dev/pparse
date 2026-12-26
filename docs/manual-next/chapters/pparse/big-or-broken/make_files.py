#!/usr/bin/env python3
"""Make the files of the chapter on big and broken files. Usage: make_files.py DIRECTORY (standard library only)

huge.safetensors has a size of 200 GB but takes up a few KB: the tensor is a hole, which reads as zeros."""
import gzip
import io
import json
import random
import struct
import sys
import tarfile
from pathlib import Path


def safetensors(name, dtype, count, data=b"", size=0):
    size = size or len(data)
    head = json.dumps({name: {"dtype": dtype, "shape": [count], "data_offsets": [0, size]}}, separators=(",", ":")).encode()
    head += b" " * (-len(head) % 8)
    return struct.pack("<Q", len(head)) + head + data


def backup():
    rng = random.Random(1)
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w", format=tarfile.USTAR_FORMAT) as tar:
        for name in ("first", "second", "third"):
            data = safetensors(name, "F32", 1000, struct.pack("<1000f", *(rng.gauss(0, 0.1) for _ in range(1000))))
            entry = tarfile.TarInfo(name + ".safetensors")
            entry.size = len(data)
            tar.addfile(entry, io.BytesIO(data))
    return gzip.compress(out.getvalue(), mtime=0)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = Path(sys.argv[1])
    size = 200_000_000_000
    head = safetensors("large", "U8", size, size=size)
    with open(folder / "huge.safetensors", "wb") as f:
        f.write(head)
        f.truncate(len(head) + size)
    packed = backup()
    (folder / "backup.tar.gz").write_bytes(packed)
    (folder / "backup-cut.tar.gz").write_bytes(packed[: len(packed) * 2 // 3])
    (folder / "cut.json").write_bytes(b'{"name": "tiny", "layers": [1, 2, 3], "done": tr')
