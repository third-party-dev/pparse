"""The sample of the chapter: a drive with files that say little about themselves. Standard library only."""

import gzip
import io
import json
import os
import random
import struct
import sys
import tarfile
import zipfile
import zlib

os.chdir(sys.argv[1] if len(sys.argv) > 1 else ".")


def write(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)


def model(**tensors):
    header, data = {}, b""
    for name, values in tensors.items():
        more = struct.pack("<%df" % len(values), *values)
        header[name] = {"dtype": "F32", "shape": [len(values)], "data_offsets": [len(data), len(data) + len(more)]}
        data += more
    text = json.dumps(header).encode()
    text += b" " * (-len(text) % 8)
    return struct.pack("<Q", len(text)) + text + data


def zipped(files):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        for name, data in files:
            z.writestr(zipfile.ZipInfo(name), data)
    return out.getvalue()


def tar(files):
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w", format=tarfile.USTAR_FORMAT) as t:
        for name, data in files:
            info = tarfile.TarInfo(name)
            info.size = len(data)
            t.addfile(info, io.BytesIO(data))
    return out.getvalue()


shard = "model-%05d-of-00003.safetensors"
write("drive/llm/" + shard % 1, model(embed=[0.5] * 8))
write("drive/llm/" + shard % 3, model(head=[0.25] * 8))
write("drive/llm/model.safetensors.index.json", json.dumps({"metadata": {}, "weight_map": {"embed": shard % 1, "layer": shard % 2, "head": shard % 3}}).encode())
write("drive/notes.txt", b"call the lab about the camera model\n")
write("drive/holiday.jpg", zipped([("cat.safetensors", model(paw=[1.0, 2.0])), ("readme.txt", b"do not share\n")]))
# What a disk holds when its table of files is gone: old data, and random bytes in between.
other = random.Random(2007).randbytes
archive = zipped([("fur.safetensors", model(fur=[3.0] * 4)), ("labels.json", b'["cat", "dog"]')])
backup = gzip.compress(tar([("old/fur.zip", archive)]), mtime=0)
write("drive/disk.img", other(4096) + archive + other(3000) + backup + other(1500) + archive[:190] + other(700))
# What no parser reads: a picture of one pixel, a table, and both the picture and the first page of a database in a file of random bytes.
part = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
png = b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 0, 0, 0, 0)) + part(b"IDAT", zlib.compress(b"\0\x80")) + part(b"IEND", b"")
page = b"SQLite format 3\0" + struct.pack(">HBBBBBBIII", 4096, 1, 1, 0, 64, 32, 32, 1, 1, 0) + bytes(4060)
write("attic/pixel.png", png)
write("attic/rent.csv", b"month,paid\nmay,yes\njune,no\n")
write("attic/cover.jpg", png)
write("attic/old.bin", other(1000) + png + other(2000) + archive + other(500) + page)
# What a program held in memory: weights without a header, twice, between an archive and random bytes.
draw = random.Random(7)
weights = [draw.gauss(0, 0.05) for _ in range(1 << 16)]
write("dump/heap.bin", archive + struct.pack("<65536f", *weights) + archive + struct.pack("<65536e", *weights) + archive + other(50000))
