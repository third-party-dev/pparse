#!/usr/bin/env python3
"""Make the files of the chapter on saving. Usage: make_files.py DIRECTORY (standard library only)"""
import sys
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
Path(sys.argv[1], "report.json").write_bytes(b'{"name": "tiny", "layers": [1, 2, 3], "done": true}')
