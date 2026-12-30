#!/usr/bin/env python3
"""Small EROFS images, made with mkfs.erofs.

    python3 fixtures/generators/erofs.py [DIR]

It reads the files from a tar archive, so their owners, times, devices and attributes are the same on every computer, and nobody has to be root. Another version of mkfs.erofs or of its libraries can pack them differently.
"""

import io
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile

MKFS = shutil.which("mkfs.erofs")
FSCK = shutil.which("fsck.erofs")
#: Of the one that made the fixtures.
VERSION = "1.9"
NOW = 1714566608
UUID = "8d0c6f0e-5a5e-4c1b-9a53-0d1f3b1e7a42"
FILES = {
    "hello.txt": b"hello\n",
    "empty": b"",
    "pieces.json": b'{"pieces": [' + b", ".join(b"%d" % i for i in range(700)) + b"]}\n",
    "docs/a hundred.txt": b"".join(b"line %d\n" % i for i in range(3000)),
    "docs/deep/sparse": b"start".ljust(4096, b".") + bytes(20000) + b"end\n",
    # Nothing makes it smaller, so it isn't packed.
    "docs/noise.bin": b"".join(((i * 2654435761 >> 7 ^ i * i * 40503) & 0xFFFFFFFF).to_bytes(4, "little") for i in range(1200)),
}
LINK = ("link", "docs/a hundred.txt")
SECOND = ("docs/second", "hello.txt")
XATTRS = {
    "hello.txt": {"user.note": "a note"},
    "docs": {"trusted.long": "v" * 300},
    "pieces.json": {"user.note": "a note", "security.model": "model"},
}
#: name: (type, mode, major, minor)
DEVICES = {"docs/null": (tarfile.CHRTYPE, 0o666, 1, 3), "docs/disk": (tarfile.BLKTYPE, 0o660, 259, 300), "docs/queue": (tarfile.FIFOTYPE, 0o600, 0, 0)}
#: What is in it, and how it is packed.
IMAGES = {
    # Nothing is packed: ends of files behind their inodes, and one in chunks.
    "erofs.img": ("--chunksize=4096", "-L", "plain"),
    # All that a device of Android can have: LZ4 in large clusters, ends behind the index, one file for small parts.
    "erofs-lz4.img": ("-zlz4hc", "-C8192", "-Eztailpacking"),
    "erofs-lzma.img": ("-zlzma,dictsize=65536", "-C16384", "-Efragments,dedupe"),
}


def version():
    out = subprocess.run([MKFS, "-V"], capture_output=True, text=True).stdout
    return out.split()[-1] if out else ""


def tar(files, links=(), devices=None, xattrs=None):
    """An archive of {name: bytes}, `links` as (type, name, target), and `xattrs` as {name: {attribute: text}}."""
    out = io.BytesIO()
    devices, xattrs = devices or {}, xattrs or {}
    folders = sorted({name[:i] for name in [*files, *devices] for i, c in enumerate(name) if c == "/"})
    with tarfile.open(fileobj=out, mode="w", format=tarfile.PAX_FORMAT) as t:

        def add(name, kind, data=b"", mode=0o644, link="", major=0, minor=0):
            i = tarfile.TarInfo(name)
            i.type, i.size, i.mode, i.mtime, i.linkname, i.devmajor, i.devminor = kind, len(data), mode, NOW, link, major, minor
            i.uid, i.gid = (100000, 7) if name == "hello.txt" else (0, 0)
            i.pax_headers = {"SCHILY.xattr." + k: v for k, v in xattrs.get(name, {}).items()}
            t.addfile(i, io.BytesIO(data))

        for name in folders:
            add(name, tarfile.DIRTYPE, mode=0o755)
        for name, data in files.items():
            add(name, tarfile.REGTYPE, data, 0o640 if name == "hello.txt" else 0o644)
        for kind, name, target in links:
            add(name, kind, link=target, mode=0o777)
        for name, (kind, mode, major, minor) in devices.items():
            add(name, kind, mode=mode, major=major, minor=minor)
    return out.getvalue()


def make(path, source, *options):
    """An image of a folder, or of the bytes of an archive."""
    if os.path.exists(path):
        os.remove(path)
    with tempfile.TemporaryDirectory() as t:
        if isinstance(source, bytes):
            archive = os.path.join(t, "a.tar")
            with open(archive, "wb") as f:
                f.write(source)
            options, source = ("--tar=f", *options), archive
        said = subprocess.run([MKFS, "-d0", "-T%d" % NOW, "-U" + UUID, "--workers=1", *options, path, source], stdin=subprocess.DEVNULL, capture_output=True, text=True)
        if said.returncode:
            raise RuntimeError(said.stderr or said.stdout)


def source():
    return tar(FILES, [(tarfile.SYMTYPE, *LINK), (tarfile.LNKTYPE, *SECOND)], DEVICES, XATTRS)


def image(name, path):
    make(path, source(), *IMAGES[name])


def main():
    here = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "disks")
    for name in IMAGES:
        image(name, os.path.join(here, name))
        print(name, os.path.getsize(os.path.join(here, name)))


if __name__ == "__main__":
    main()
