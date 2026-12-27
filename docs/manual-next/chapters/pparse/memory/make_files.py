"""The sample of the chapter: a dump of a small program that never was, with the list of its regions beside it. Standard library only."""

import io
import json
import os
import random
import struct
import sys
import zipfile

os.chdir(sys.argv[1] if len(sys.argv) > 1 else ".")
PAGE = 4096
noise = random.Random(7)


def model():
    data = struct.pack("<256f", *(noise.gauss(0, 1) for _ in range(256)))
    text = json.dumps({"fur": {"dtype": "F32", "shape": [16, 16], "data_offsets": [0, len(data)]}}).encode()
    text += b" " * (-len(text) % 8)
    return struct.pack("<Q", len(text)) + text + data


def archive():
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        z.writestr(zipfile.ZipInfo("labels.json"), '["cat", "dog"]')
    return out.getvalue()


def page(count, **at):
    """Pages of zeros with something in them."""
    out = bytearray(count * PAGE)
    for where, data in at.items():
        out[int(where[1:]) : int(where[1:]) + len(data)] = data
    return bytes(out)


weights = struct.pack("<8192f", *(noise.gauss(0, 0.05) for _ in range(8192)))
regions = [
    (0x7F3A10000000, page(2, _0=model()), "r-- /srv/cat.safetensors"),
    (0x7F3A20000000, page(4, _4880=archive()), "rw- [heap]"),
    (0x7F3A30000000, weights, "rw-"),
    (0x7F3A40000000, None, "r-- /srv/dog.safetensors"),
]
with open("cats.dump", "wb") as f, open("cats.dump.regions", "w") as names:
    names.write("# address  length  offset in the dump  label\n")
    for address, data, label in regions:
        names.write("%#x %d %s %s\n" % (address, len(data or page(3)), f.tell() if data else "-", label))
        f.write(data or b"")
