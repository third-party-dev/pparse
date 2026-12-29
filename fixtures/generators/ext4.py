#!/usr/bin/env python3
"""An ext4 and an ext2 file system.

    python3 fixtures/generators/ext4.py [DIR]

They are made by mke2fs and debugfs of e2fsprogs, which need no rights and mount nothing. The times, the UUID and the order of all steps are given, so the same version makes the same bytes; the fixtures are of 1.47.2.
"""

import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
PATH = os.environ.get("PATH", "") + ":/usr/sbin:/sbin"
MKE2FS, DEBUGFS, E2FSCK = (shutil.which(n, path=PATH) for n in ("mke2fs", "debugfs", "e2fsck"))
UUID = "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9"
#: 2024-05-01 12:30:08 UTC
NOW = 1714566608
VERSION = "1.47.2"


#: Instead of the settings of the computer.
SETTINGS = """[defaults]
base_features = sparse_super,large_file,filetype,resize_inode,dir_index,ext_attr
blocksize = 4096
inode_size = 256
inode_ratio = 16384
[fs_types]
ext3 = {
features = has_journal
}
ext4 = {
features = has_journal,extent,huge_file,flex_bg,metadata_csum,64bit,dir_nlink,extra_isize
}
"""


def run(*command, **more):
    with tempfile.NamedTemporaryFile("w", suffix=".conf") as f:
        f.write(SETTINGS)
        f.flush()
        env = dict(os.environ, E2FSPROGS_FAKE_TIME=str(NOW), SOURCE_DATE_EPOCH=str(NOW), LC_ALL="C.UTF-8", TZ="UTC", MKE2FS_CONFIG=f.name, DEBUGFS_PAGER="cat")
        return subprocess.run(command, check=True, capture_output=True, env=env, **more).stdout


def version():
    return subprocess.run([MKE2FS, "-V"], capture_output=True, text=True).stderr.split()[1] if MKE2FS else None


def make(path, kind, kib, *options):
    """An empty file system of `kib` KiB."""
    with open(path, "wb") as f:
        f.truncate(kib << 10)
    run(MKE2FS, "-q", "-F", "-t", kind, "-U", UUID, "-E", "hash_seed=" + UUID + ",root_owner=0:0", *options, path)


def debugfs(path, commands, files=()):
    """Run commands of debugfs. `files`: {name: bytes}, which `write` finds under these names."""
    with tempfile.TemporaryDirectory() as d:
        for name, data in dict(files).items():
            with open(os.path.join(d, name), "wb") as f:
                f.write(data)
            os.chmod(os.path.join(d, name), 0o644)
        with open(os.path.join(d, "commands"), "w", encoding="utf-8") as f:
            f.write("\n".join(commands) + "\n")
        return run(DEBUGFS, "-w", "-f", "commands", path, cwd=d)


#: What both have in them; `pieces.json` is where files were before. In `sparse`, only the third block and the last bytes were written.
SPARSE = bytes(2048) + b"middle".ljust(1024, b"m") + bytes(6000) + b"end"
FILES = {
    "hello.txt": b"hello\n",
    "Größe ☃.json": b'{"one": 1}',
    "docs/deep/pieces.json": b'{"pieces": [1, 2, 3]}'.ljust(5000),
    "docs/a hundred.txt": b"0123456789" * 10,
    "docs/deep/sparse": SPARSE,
    "empty": b"",
}
TARGETS = {"docs/link": "../hello.txt", "docs/long link": "/a/very/long/way" * 6}


def fill(path):
    files = {"h": FILES["hello.txt"], "g": FILES["Größe ☃.json"], "p": FILES["docs/deep/pieces.json"], "t": FILES["docs/a hundred.txt"], "s": SPARSE, "e": b"", "b": b"\xff" * 1024}
    many = range(6)
    debugfs(path, [
        "mkdir docs", "mkdir docs/deep", "write h hello.txt", 'write g "Größe ☃.json"', "write e empty", *("write b gone%d" % i for i in many), "write b last",
        *("rm gone%d" % i for i in many if i % 2), "write p docs/deep/pieces.json", *("rm gone%d" % i for i in many if not i % 2), 'write t "docs/a hundred.txt"', "write s docs/deep/sparse", "rm last",
        "symlink docs/link ../hello.txt", 'symlink "docs/long link" ' + TARGETS["docs/long link"], "link hello.txt docs/second", "sif hello.txt links_count 2", "cd docs", "mknod null c 1 3", "mknod disk b 259 300", "mknod queue p", "cd /",
        "sif hello.txt mode 0100640", "sif hello.txt uid 100000", "sif hello.txt gid 7", "sif empty mtime @-5",
    ], files)


KINDS = {
    "ext4.img": ("ext4", 192, "-b", "1024", "-I", "256", "-N", "32", "-O", "^has_journal,^resize_inode,inline_data,metadata_csum,64bit", "-m", "0", "-L", "small"),
    "ext2.img": ("ext2", 128, "-b", "1024", "-I", "128", "-N", "32", "-O", "^resize_inode", "-m", "0", "-L", "old"),
}


def image(name, path):
    make(path, *KINDS[name])
    fill(path)


if __name__ == "__main__":
    top = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "disks")
    os.makedirs(top, exist_ok=True)
    for name in KINDS:
        image(name, os.path.join(top, name))
