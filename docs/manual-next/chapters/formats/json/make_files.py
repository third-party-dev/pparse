#!/usr/bin/env python3
"""Make the file of the JSON chapter. Usage: make_files.py DIRECTORY (standard library only)"""
import sys
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
Path(sys.argv[1], "toy.json").write_text('{"name": "toy", "w": [1.0, 2.5e-3], "w": [7]}')
