#!/usr/bin/env python3
"""Make the files of the ZIP and tar chapter. Usage: make_files.py DIRECTORY (standard library only)"""
import io
import sys
import tarfile
import zipfile
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
out = Path(sys.argv[1])
members = [("a.txt", b"hello"), ("b.txt", b"world")]
with zipfile.ZipFile(out / "toy.zip", "w") as z:
    for name, data in members:
        z.writestr(zipfile.ZipInfo(name), data)
with tarfile.open(out / "toy.tar", "w", format=tarfile.USTAR_FORMAT) as t:
    for name, data in members:
        info = tarfile.TarInfo(name)
        info.size = len(data)
        t.addfile(info, io.BytesIO(data))
with zipfile.ZipFile(out / "twice.zip", "w") as z:                 # an entry that the directory doesn't list
    z.writestr(zipfile.ZipInfo("a.txt"), b"old text")
    z.filelist.clear()
    z.NameToInfo.clear()
    z.writestr(zipfile.ZipInfo("a.txt"), b"new text")
