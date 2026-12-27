"""The sample of the chapter: an image of a disk that has lost its file system. Standard library only."""

import gzip
import io
import sys
import tarfile
import zipfile


def archive(files):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        for name, data in files:
            z.writestr(zipfile.ZipInfo(name), data)
    return out.getvalue()


def tar(files):
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w", format=tarfile.USTAR_FORMAT) as t:
        for name, data in files:
            info = tarfile.TarInfo(name)
            info.size = len(data)
            t.addfile(info, io.BytesIO(data))
    return out.getvalue()


weights = b"\x00\x00\x80\x3f" * 25
photos = archive([("weights.bin", weights), ("labels.txt", b"cat\ndog\n")])
backup = gzip.compress(tar([("old/photos.zip", photos), ("readme.txt", b"do not lose this\n")]), mtime=0)
empty = b"\xff"
disk = empty * 4096 + photos + empty * 3000 + photos[:200] + empty * 2000 + backup + empty * 1000
with open((sys.argv[1] if len(sys.argv) > 1 else ".") + "/disk.bin", "wb") as f:
    f.write(disk)
