#!/usr/bin/env python3
"""python3 make_files.py FOLDER: writes the files of this chapter, board.dtb, image.itb, nor.bin, esp32.bin, chip.ubi and chip.nand, which are fixtures of the tests."""

import os
import shutil
import sys

ROOT = os.path.dirname(os.path.abspath(__file__))
for _ in range(5):
    ROOT = os.path.dirname(ROOT)

for name in ("fdt/board.dtb", "fdt/image.itb", "flash/nor.bin", "flash/esp32.bin", "flash/chip.ubi", "flash/chip.nand"):
    shutil.copy(os.path.join(ROOT, "fixtures", name), sys.argv[1])
