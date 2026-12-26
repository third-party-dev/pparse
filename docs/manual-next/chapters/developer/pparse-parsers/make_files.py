#!/usr/bin/env python3
"""make_files.py OUTDIR: a Safetensors file with four tensors, three of which claim something that can't be; and deeply nested JSON."""
import json
import struct
import sys
from pathlib import Path

header = json.dumps({
    "fine": {"dtype": "F32", "shape": [2], "data_offsets": [0, 8]},
    "huge": {"dtype": "F32", "shape": [2**40, 2**40], "data_offsets": [0, 8]},
    "over": {"dtype": "F32", "shape": [2], "data_offsets": [4, 12]},
    "short": {"dtype": "F32", "shape": [3], "data_offsets": [12, 20]},
}).encode()
(Path(sys.argv[1]) / "lies.safetensors").write_bytes(struct.pack("<Q", len(header)) + header + bytes(20))
(Path(sys.argv[1]) / "deep.json").write_text("[" * 200000)
