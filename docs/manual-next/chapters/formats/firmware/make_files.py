#!/usr/bin/env python3
"""python3 make_files.py FOLDER: writes the files of this chapter, board.dtb, image.itb and nor.bin, which are fixtures of the tests."""

import os
import shutil
import sys

ROOT = os.path.dirname(os.path.abspath(__file__))
for _ in range(5):
    ROOT = os.path.dirname(ROOT)

for name in ("fdt/board.dtb", "fdt/image.itb", "flash/nor.bin"):
    shutil.copy(os.path.join(ROOT, "fixtures", name), sys.argv[1])
