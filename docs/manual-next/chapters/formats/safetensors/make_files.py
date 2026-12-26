#!/usr/bin/env python3
"""Make the files of the Safetensors chapter. Usage: make_files.py DIRECTORY (standard library only)"""
import json
import struct
import sys
from pathlib import Path


def f32(*values):
    return struct.pack("<%df" % len(values), *values)


def entry(shape, begin, end):
    return {"dtype": "F32", "shape": shape, "data_offsets": [begin, end]}


def safetensors(header, data):
    text = json.dumps(header, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 8)
    return struct.pack("<Q", len(text)) + text + data


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    values = f32(1, 2, 3, 4)
    tiny = safetensors({"w": entry([2, 2], 0, 16)}, values)
    files = {
        "tiny.safetensors": tiny,
        "cut.safetensors": tiny[:76],
        "cut-early.safetensors": tiny[:40],
        "wrong-shape.safetensors": safetensors({"w": entry([2, 3], 0, 16)}, values),
        "overlap.safetensors": safetensors({"w": entry([2, 2], 0, 16), "b": entry([2], 8, 16)}, values),
        "extra.safetensors": tiny + b"hello, reader\n",
        "model-00001-of-00002.safetensors": safetensors({"a": entry([2], 0, 8)}, f32(1, 2)),
        "model-00002-of-00002.safetensors": safetensors({"b": entry([2], 0, 8)}, f32(3, 4)),
        "model.safetensors.index.json": json.dumps({"metadata": {"total_size": 16}, "weight_map": {
            "a": "model-00001-of-00002.safetensors", "b": "model-00002-of-00002.safetensors"}}).encode(),
    }
    for name, data in files.items():
        (out / name).write_bytes(data)


if __name__ == "__main__":
    main()
