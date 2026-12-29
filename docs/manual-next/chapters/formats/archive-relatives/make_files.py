#!/usr/bin/env python3
"""python3 make_files.py FOLDER: writes classes.dex, the bytecode that is a fixture of the tests. It is kept encoded, since a virus scanner may stop at a program that nobody knows."""

import os
import sys

ROOT = os.path.dirname(os.path.abspath(__file__))
for _ in range(5):
    ROOT = os.path.dirname(ROOT)
sys.path.insert(0, os.path.join(ROOT, "tools"))
import xor_fixtures  # noqa: E402

with open(os.path.join(sys.argv[1], "classes.dex"), "wb") as f:
    f.write(xor_fixtures.read(os.path.join(ROOT, "fixtures", "dex"), "tiny.dex"))
