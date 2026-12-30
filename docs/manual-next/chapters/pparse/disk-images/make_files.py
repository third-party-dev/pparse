#!/usr/bin/env python3
"""python3 make_files.py FOLDER: writes the two disks of this chapter, server.qcow2 and server-2.img.

The first is a virtual disk with a GPT. Its second partition belongs to the LVM group `vg0`, as the whole of server-2.img does. `vg0/root` is on the first disk, and `vg0/data` on both.
Both volumes are ext4, which mke2fs makes: without it (Debian's package e2fsprogs) nothing is written.
"""

import importlib.util
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.abspath(__file__))
for _ in range(5):
    ROOT = os.path.dirname(ROOT)
KIB = 1024


def generator(name):
    spec = importlib.util.spec_from_file_location(name, os.path.join(ROOT, "fixtures", "generators", name + ".py"))
    made = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(made)
    return made


def model(size):
    """A tensor `weight` of `size` numbers, and `bias` with 2."""
    head = {"weight": {"dtype": "F32", "shape": [size], "data_offsets": [0, 4 * size]}, "bias": {"dtype": "F32", "shape": [2], "data_offsets": [4 * size, 4 * size + 8]}}
    head = json.dumps(head, separators=(",", ":")).encode()
    head += b" " * (-len(head) % 8)
    return struct.pack("<Q", len(head)) + head + b"".join(struct.pack("<f", i / 8) for i in range(size)) + struct.pack("<2f", 0.5, -0.25)


def ext4(files, kib, number):
    """The bytes of a file system with these files."""
    with tempfile.TemporaryDirectory() as top:
        tree, image = os.path.join(top, "tree"), os.path.join(top, "image")
        os.mkdir(tree)
        for name, data in files.items():
            path = os.path.join(tree, name)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as f:
                f.write(data)
        for folder, _, names in os.walk(tree, topdown=False):
            for path in [os.path.join(folder, n) for n in names] + [folder]:
                os.chmod(path, 0o755 if path == folder else 0o644)
                os.utime(path, (1714567830, 1714567830))
        uuid = "7d1f0a3e-0000-4000-8000-00000000000%d" % number
        options = ["-t", "ext4", "-b", "1024", "-O", "^has_journal,^metadata_csum", "-m", "0", "-N", "32", "-U", uuid, "-E", "hash_seed=" + uuid + ",root_owner=0:0,lazy_itable_init=0"]
        # The same bytes each time, whoever makes them and whenever.
        environment = dict(os.environ, E2FSPROGS_FAKE_TIME="1714567830", SOURCE_DATE_EPOCH="1714567830")
        subprocess.run(["mke2fs", "-q", "-F", *options, "-d", tree, image, "%dk" % kib], check=True, env=environment)
        # Without root, the owner is whoever runs this.
        owned = [n for f in files for n in (f, os.path.dirname(f)) if n]
        lines = "".join("set_inode_field /%s %s 0\n" % (n, k) for n in owned for k in ("uid", "gid"))
        subprocess.run(["debugfs", "-w", "-f", "/dev/stdin", image], input=lines.encode(), check=True, env=environment, capture_output=True)
        with open(image, "rb") as f:
            return f.read()


def main():
    os.environ["PATH"] += os.pathsep + "/usr/sbin" + os.pathsep + "/sbin"
    if not shutil.which("mke2fs"):
        return
    lvm, gpt, qcow2 = generator("lvm"), generator("gpt"), generator("qcow2")
    root = ext4({"etc/hostname": b"server\n", "srv/model.safetensors": model(1000)}, 128, 1)
    data = ext4({"small.json": b'{"answer": 42}\n', "large.safetensors": model(24000)}, 256, 2)
    group = lvm.Group((68, 48), "vg0")
    group.add("root", root, (len(root) // lvm.EXTENT, [(0, 0)]))
    group.add("data", data, (28, [(0, 36)]), (36, [(1, 4)]))
    one, two = group.write()
    parts = [(gpt.EFI, "5e2a9a6c-1f08-4b7d-8c41-0d52aa77f19b", 40, 8, 0, "EFI"), (gpt.LINUX, "a3c1f0de-93b7-4c55-b0a1-7e4f2d9c6812", 48, len(one) // 512, 0, "system")]
    disk = gpt.disk(parts, {48: one}, sectors=48 + len(one) // 512 + 40)
    for name, b in (("server.qcow2", qcow2.make(disk)), ("server-2.img", two)):
        with open(os.path.join(sys.argv[1], name), "wb") as f:
            f.write(b)


if __name__ == "__main__":
    main()
