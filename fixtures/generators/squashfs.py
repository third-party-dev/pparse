#!/usr/bin/env python3
"""Small SquashFS images, made with mksquashfs.

    python3 fixtures/generators/squashfs.py [DIR]

The files, their owners and times, the devices and the attributes are the same on every computer. Another version of mksquashfs or of its libraries can pack them differently.
"""

import os
import shutil
import subprocess
import sys
import tempfile

MKSQUASHFS = shutil.which("mksquashfs")
UNSQUASHFS = shutil.which("unsquashfs")
#: Of the one that made the fixtures.
VERSION = "4.7.5"
NOW = 1714566608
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
#: Fields of the definitions of mksquashfs: what isn't in a folder of an ordinary user.
EXTRA = """
docs/null c 666 0 0 1 3
docs/disk b 660 0 6 259 300
docs/queue i 600 5 5 f
hello.txt x user.note=0sYSBub3Rl
docs x trusted.long=%s
pieces.json x user.note=0sYSBub3Rl
pieces.json x security.model=0s%s
""" % ("v" * 300, "AAECAw==")


def version():
    out = subprocess.run([MKSQUASHFS, "-version"], capture_output=True, text=True).stdout
    return out.split()[2] if out else ""


def tree(top, files):
    for name, data in files.items():
        path = os.path.join(top, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as f:
            f.write(data)


def make(path, top, *options, extra=""):
    """An image of the folder `top`."""
    with tempfile.TemporaryDirectory() as t:
        more = os.path.join(t, "extra")
        with open(more, "w") as f:
            f.write(extra)
        cmd = [MKSQUASHFS, top, path, "-noappend", "-quiet", "-no-progress", "-mkfs-time", str(NOW), "-all-time", str(NOW), "-processors", "2", "-pf", more, *options]
        env = {k: v for k, v in os.environ.items() if k != "SOURCE_DATE_EPOCH"}
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, env=env)


OPTIONS = {
    "squashfs.img": ("-comp", "gzip", "-b", "4096"),
    "squashfs-xz.img": ("-comp", "xz", "-b", "16384", "-always-use-fragments"),
}


def image(name, path):
    with tempfile.TemporaryDirectory() as top:
        tree(top, FILES)
        os.link(os.path.join(top, SECOND[1]), os.path.join(top, SECOND[0]))
        os.symlink(LINK[1], os.path.join(top, LINK[0]))
        for folder, _, names in os.walk(top):
            os.chmod(folder, 0o755)
            for n in names:
                if not os.path.islink(os.path.join(folder, n)):
                    os.chmod(os.path.join(folder, n), 0o640)
        make(path, top, *OPTIONS[name], "-force-uid", "100000", "-force-gid", "7", extra=EXTRA)


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "disks")
    for name in OPTIONS:
        path = os.path.join(out, name)
        image(name, path)
        print(path, os.path.getsize(path))


if __name__ == "__main__":
    main()
