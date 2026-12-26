#!/usr/bin/env python3
"""Make the file of the chapter on loading. Usage: make_files.py DIRECTORY (standard library only)"""
import pickle
import sys
from pathlib import Path


class Jar:
    def __reduce__(self):
        return print, ("Hello! This file is now running code.",)


if len(sys.argv) != 2:
    sys.exit(__doc__)
Path(sys.argv[1], "jar.pkl").write_bytes(pickle.dumps({"weights": [0.1, 0.2], "note": Jar()}, protocol=2))
