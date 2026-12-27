"""A program that has models in its memory, for the tests of hunting there.

    python3 memory_target.py WAY:FILE...

WAY is how the file gets there: ``mapped`` (mmap, as most loaders do), ``read`` (all of it into a buffer) or ``tensors`` (only what is behind the header of a
safetensors file). It writes a line for each, ``WAY ADDRESS LENGTH FILE``, then ``ready``, and waits until its input ends."""

import ctypes
import mmap
import os
import struct
import sys


def buffer(f, at, length):
    b = (ctypes.c_char * length)()
    f.seek(at)
    f.readinto(b)
    return b, ctypes.addressof(b)


def load(way, path):
    size = os.path.getsize(path)
    with open(path, "rb", 0) as f:
        if way == "mapped":
            # Private, so that ctypes takes it; nothing is written.
            m = mmap.mmap(f.fileno(), size, access=mmap.ACCESS_COPY)
            view = (ctypes.c_char * size).from_buffer(m)
            return (m, view), ctypes.addressof(view), size
        if way == "read":
            b, at = buffer(f, 0, size)
            return b, at, size
        if way == "tensors":
            skip = 8 + struct.unpack("<Q", f.read(8))[0]
            b, at = buffer(f, skip, size - skip)
            return b, at, size - skip
    sys.exit("no such way: " + way)


def main():
    kept = []
    for arg in sys.argv[1:]:
        way, path = arg.split(":", 1)
        what, at, length = load(way, path)
        kept.append(what)
        print(way, hex(at), length, path)
    print("ready", flush=True)
    sys.stdin.buffer.read()


if __name__ == "__main__":
    main()
