#!/usr/bin/env python3
"""python3 make_files.py FOLDER: writes the disks of this chapter, mbr.img, gpt.img, tiny.qcow2, split.vmdk and its two parts, lvm-a.img, lvm-b.img and lvm-kinds.img, which are fixtures of the tests."""

import importlib.util
import os
import shutil
import sys

ROOT = os.path.dirname(os.path.abspath(__file__))
for _ in range(5):
    ROOT = os.path.dirname(ROOT)

for name in ("mbr", "gpt"):
    spec = importlib.util.spec_from_file_location(name, os.path.join(ROOT, "fixtures", "generators", name + ".py"))
    made = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(made)
    with open(os.path.join(sys.argv[1], name + ".img"), "wb") as f:
        f.write(made.disk())

for name in ("tiny.qcow2", "split.vmdk", "split-s001.vmdk", "split-s002.vmdk", "lvm-a.img", "lvm-b.img", "lvm-kinds.img"):
    shutil.copy(os.path.join(ROOT, "fixtures", "disks", name), sys.argv[1])
