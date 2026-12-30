#!/usr/bin/env python3
"""Fixtures that are programs are committed encoded, so that virus scanners don't stop at them and nobody runs them by accident.

    python3 tools/xor_fixtures.py encode FILE [--key HEX] [--remove]     writes FILE.KEY.xor beside it
    python3 tools/xor_fixtures.py decode FILE.KEY.xor --to OUT           writes the plain file; only where it is told to
    python3 tools/xor_fixtures.py list FOLDER                            the encoded files, and what they are

The name has the key: lowercase hexadecimal, two digits for each byte, any number of bytes. The first byte of the key is for the first byte of
the file, and the key repeats: a.dll with the key 0x01ab23cd is a.dll.01ab23cd.xor, and with 0xfe a.dll.fe.xor. This is no secret and no
protection. Without --key, a file gets four bytes made from its name, none of them zero, since a zero leaves its bytes as they are.

Tests use path(), which gives an encoded one its plain name in a file that is only in memory. The Rust tests have pparse_sdk::trial::plain and pparse_testing::fixture.
"""

import argparse
import atexit
import hashlib
import os
import re
import shutil
import sys
import tempfile
import threading

NAME = re.compile(r"(.+)\.((?:[0-9a-f]{2})+)\.xor")
#: Not in every Python: a file in memory that is closed on exec, and that can never be run.
MFD_CLOEXEC, MFD_NOEXEC_SEAL = 1, 8


def split(name):
    """(plain name, key) of the name of an encoded file, or None for another file. A name that ends in .xor and has no good key is an error."""
    if not name.endswith(".xor"):
        return None
    m = NAME.fullmatch(name)
    if not m or not any(bytes.fromhex(m[2])):
        raise ValueError("%s: not FILENAME.KEY.xor, with a key in lowercase hexadecimal that is not only zeros" % name)
    return m[1], bytes.fromhex(m[2])


def xor(data, key):
    """The same function encodes and decodes."""
    n = len(data)
    return (int.from_bytes(data, "big") ^ int.from_bytes((key * (n // len(key) + 1))[:n], "big")).to_bytes(n, "big")


def key_for(name):
    """Four bytes, none of them zero, from the plain name."""
    return bytes(b for b in hashlib.sha256(os.path.basename(name).encode()).digest() if b)[:4]


def encoded(folder):
    """{plain path: (path, key)} of the encoded files in a folder, relative to it."""
    out = {}
    for d, dirs, names in os.walk(folder):
        dirs.sort()
        for n in sorted(names):
            found = split(n)
            if found:
                at = os.path.relpath(d, folder)
                plain = os.path.normpath(os.path.join(at, found[0]))
                if plain in out or os.path.lexists(os.path.join(folder, plain)):
                    raise ValueError("%s is there more than once" % plain)
                out[plain] = (os.path.normpath(os.path.join(at, n)), found[1])
    return out


def read(folder, name):
    """The plain bytes of a fixture, encoded or not."""
    path = os.path.join(folder, name)
    if not os.path.exists(path):
        there = encoded(os.path.dirname(path)).get(os.path.basename(path))
        if there:
            with open(os.path.join(os.path.dirname(path), there[0]), "rb") as f:
                return xor(f.read(), there[1])
    with open(path, "rb") as f:
        return f.read()


def in_memory(data, name="fixture"):
    """The path of a file that is only in memory, for this process and those it starts, for as long as this process runs. It can't be run."""
    if not hasattr(os, "memfd_create"):
        raise OSError("files in memory need Linux; decode them with tools/xor_fixtures.py, at your own risk")
    try:
        fd = os.memfd_create(name, MFD_CLOEXEC | MFD_NOEXEC_SEAL)
    except OSError:  # before Linux 6.3
        fd = os.memfd_create(name, MFD_CLOEXEC)
    with open(fd, "wb", closefd=False) as f:
        f.write(data)
    return "/proc/%d/fd/%d" % (os.getpid(), fd)


def link(data, path):
    """The same with a name of its own: ``path`` becomes a link to it, in place of what was there."""
    if os.path.lexists(path):
        forget(path) if os.path.islink(path) else os.unlink(path)
    os.symlink(in_memory(data, os.path.basename(path)), path)
    return path


def forget(path):
    """Gives the memory back before the process ends. For a path of in_memory() or link(), which can be gone already."""
    if not path.startswith("/proc/"):
        if not os.path.islink(path):
            return
        at = os.readlink(path)
        os.unlink(path)
        path = at
    os.close(int(os.path.basename(path)))


_links = {}
# Tests ask for paths from several threads.
_one = threading.Lock()


def path(folder, name):
    """The path of a fixture. For an encoded one it is a link with the plain name to a file in memory, which is gone at exit."""
    real = os.path.join(folder, name)
    if os.path.exists(real):
        return real
    with _one:
        if not _links:
            top, owner = tempfile.mkdtemp(prefix="fixtures-"), os.getpid()
            atexit.register(lambda: os.getpid() == owner and shutil.rmtree(top, ignore_errors=True))
            _links[None] = top
        if real not in _links:
            d = os.path.join(_links[None], str(len(_links)), os.path.dirname(name))
            os.makedirs(d)
            _links[real] = link(read(folder, name), os.path.join(d, os.path.basename(name)))
    return _links[real]


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="what", required=True)
    e = sub.add_parser("encode")
    e.add_argument("file")
    e.add_argument("--key", metavar="HEX")
    e.add_argument("--remove", action="store_true", help="delete the plain file afterwards")
    d = sub.add_parser("decode")
    d.add_argument("file")
    d.add_argument("--to", metavar="OUT", required=True)
    sub.add_parser("list").add_argument("folder")
    a = p.parse_args()
    if a.what == "list":
        for plain, (path, key) in encoded(a.folder).items():
            print("%s\t%s" % (path, read(a.folder, plain)[:4].hex()))
        return
    with open(a.file, "rb") as f:
        data = f.read()
    if a.what == "encode":
        to = "%s.%s.xor" % (a.file, a.key.lower().removeprefix("0x") if a.key else key_for(a.file).hex())
        _, key = split(to)
    else:
        found = split(os.path.basename(a.file))
        if not found:
            raise ValueError("%s is not encoded" % a.file)
        to, key = a.to, found[1]
    with open(to, "wb") as f:
        f.write(xor(data, key))
    if a.what == "encode" and a.remove:
        os.unlink(a.file)
    print(to)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError) as e:
        sys.exit("xor_fixtures: %s" % e)
