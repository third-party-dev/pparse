#!/usr/bin/env python3
"""Make the files of the pickle chapter. Usage: make_files.py DIRECTORY (standard library only)"""
import pickle
import sys
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
out = Path(sys.argv[1])


class Surprise:
    """Asks to be rebuilt by calling print."""

    def __reduce__(self):
        return print, ("Hello from inside the file!",)


toy = pickle.dumps({"name": "toy", "w": [1.0, 2.0]}, protocol=2)
surprise = pickle.dumps({"name": "toy", "w": Surprise()}, protocol=2)
(out / "toy.pkl").write_bytes(toy)
(out / "surprise.pkl").write_bytes(surprise)
(out / "broken.pkl").write_bytes(surprise[:-2] + b"\xff\xff")     # the end is spoiled
