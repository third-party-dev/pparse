#!/usr/bin/env python3
"""Make the files of the chapter on files inside files. Usage: make_files.py DIRECTORY (standard library only)"""
import gzip
import io
import json
import struct
import sys
import tarfile
import zipfile
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
head = json.dumps({"bias": {"dtype": "F32", "shape": [2], "data_offsets": [0, 8]}}, separators=(",", ":")).encode()
head += b" " * (-len(head) % 8)
model = struct.pack("<Q", len(head)) + head + struct.pack("<2f", 0.5, -0.25)

packed = io.BytesIO()
with zipfile.ZipFile(packed, "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr(zipfile.ZipInfo("model.safetensors"), model, zipfile.ZIP_DEFLATED)

archive = io.BytesIO()
with tarfile.open(fileobj=archive, mode="w", format=tarfile.USTAR_FORMAT) as tar:
    entry = tarfile.TarInfo("release.zip")
    entry.size = len(packed.getvalue())
    tar.addfile(entry, io.BytesIO(packed.getvalue()))
deep = b"hello"
for _ in range(20):
    deep = gzip.compress(deep, mtime=0)
Path(sys.argv[1], "deep.gz").write_bytes(deep)
Path(sys.argv[1], "delivery.tar.gz").write_bytes(gzip.compress(archive.getvalue(), mtime=0))
