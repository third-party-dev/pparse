#!/usr/bin/env python3
"""python3 make_files.py FOLDER: writes the file systems of this chapter, which are fixtures of the tests."""

import os
import shutil
import sys

ROOT = os.path.dirname(os.path.abspath(__file__))
for _ in range(5):
    ROOT = os.path.dirname(ROOT)

for name in ("fat12.img", "exfat.img", "ext4.img", "tiny.iso", "cd.bin", "cd.cue", "tiny.udf", "squashfs.img", "../flash/journal.ubifs", "../flash/used.jffs2", "../flash/used.yaffs2"):
    shutil.copy(os.path.join(ROOT, "fixtures", "disks", name), sys.argv[1])
