#!/usr/bin/env python3
"""python3 make_files.py FOLDER: writes the images of this chapter.

super.simg is a super partition as fastboot gets it: both slots, with system_a in two pieces. In system_a is the EROFS of the tests. The others are fixtures of the tests, as they are."""

import importlib.util
import os
import shutil
import sys

ROOT = os.path.dirname(os.path.abspath(__file__))
for _ in range(5):
    ROOT = os.path.dirname(ROOT)


def generator(name):
    spec = importlib.util.spec_from_file_location(name, os.path.join(ROOT, "fixtures", "generators", name + ".py"))
    made = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(made)
    return made


a, s = generator("android_super"), generator("android_sparse")
with open(os.path.join(ROOT, "fixtures", "disks", "erofs-lz4.img"), "rb") as f:
    system = f.read()
size, half = 1 << 20, 12288
groups = [("default", 0, 0), ("main_a", 0, 1 << 19), ("main_b", 0, 1 << 19)]
rows = [("system_a", a.READONLY, 1, [(half // 512, 512, 0), ((len(system) - half) // 512, 256, 0)]), ("vendor_a", a.READONLY, 1, [(8, 640, 0)]), ("system_b", a.READONLY, 2, [])]
table = a.metadata(rows, groups, [("super", 40, size, 0)], 2, 1)
data = {512: system[:half], 256: system[half:], 640: b'{"vendor": "nobody"}'.ljust(4096)}
with open(os.path.join(sys.argv[1], "super.simg"), "wb") as f:
    f.write(s.image(s.pack(a.image([table, table], size, data))))

for name in ("disks/f2fs.simg", "boot/boot.img", "boot/vendor_boot.img", "boot/recovery.img", "boot/vbmeta.img", "boot/payload.bin"):
    shutil.copy(os.path.join(ROOT, "fixtures", name), sys.argv[1])
os.rename(os.path.join(sys.argv[1], "f2fs.simg"), os.path.join(sys.argv[1], "userdata.simg"))
