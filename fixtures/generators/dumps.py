#!/usr/bin/env python3
"""Memory dumps for tests, always the same bytes for the same input (standard library only).

    python3 fixtures/generators/dumps.py FOLDER            writes the built dumps, which are never committed: they are ELF files
    python3 fixtures/generators/dumps.py --pid PID FILE    writes a core file of a running program, as gcore does. Only for a program of our own tests

``core`` makes a core file from regions; ``built`` has those that are difficult: gaps, regions that touch, the upper half of 64 bits, parts that were not
written, 32 bits, the other byte order, damaged headers."""

import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
PAGE = 4096
R, W, X = 4, 2, 1


def core(regions, files=(), wide=True, big=False, many=False, page=PAGE):
    """A core file. ``regions`` are (address, bytes, flags) or (address, bytes, flags, length in memory); ``files`` are (from, to, name) of mapped files. ``many``
    writes their number as it is written when there are 65,535 or more."""
    e = ">" if big else "<"
    word = "Q" if wide else "I"
    note = struct.pack(e + 2 * word, len(files), page) + b"".join(struct.pack(e + 3 * word, a, b, 0) for a, b, _ in files)
    note += b"".join(name + b"\0" for _, _, name in files)
    note = struct.pack(e + "III", 5, len(note), 0x46494C45) + b"CORE\0\0\0\0" + note + bytes(-len(note) % 4)
    head, each, section = (64, 56, 64) if wide else (52, 32, 40)
    count = len(regions) + 1
    at = head + each * count + (section if many else 0)
    table = []

    def row(kind, flags, offset, start, there, length):
        if wide:
            table.append(struct.pack(e + "IIQQQQQQ", kind, flags, offset, start, 0, there, length, 1))
        else:
            table.append(struct.pack(e + "IIIIIIII", kind, offset, start, 0, there, length, flags, 1))

    row(4, 0, at, 0, len(note), 0)
    body, at = [note], at + len(note)
    for start, data, flags, *length in regions:
        pad = -at % 16
        body.append(bytes(pad) + data)
        row(1, flags, at + pad, start, len(data), length[0] if length else len(data))
        at += pad + len(data)
    ident = b"\x7fELF" + bytes([2 if wide else 1, 2 if big else 1, 1]) + bytes(9)
    machine = (62 if wide else 3) if not big else (21 if wide else 8)
    sections = head + each * count if many else 0
    out = ident + struct.pack(e + "HHI" + 3 * word + "IHHHHHH", 4, machine, 1, 0, head, sections, 0, head, each, 0xFFFF if many else count, section, int(many), 0)
    extra = b""
    if many:
        # The number of segments is in sh_info of the first section.
        extra = struct.pack(e + ("IIQQQQIIQQ" if wide else "10I"), 0, 0, 0, 0, 0, 0, 0, count, 0, 0)
    return out + b"".join(table) + extra + b"".join(body)


def fixture(name):
    with open(os.path.join(HERE, "..", name), "rb") as f:
        return f.read()


def filled(data, size, at=0):
    """``size`` bytes with ``data`` at ``at``, and what resembles nothing around it."""
    out = bytearray((i * 197 + (i >> 8) * 31 + 13) & 255 for i in range(size))
    out[at : at + len(data)] = data
    return bytes(out)


def built():
    """{name: (bytes, list of regions or None)}. What is in them is said in python/tests/test_dump.py."""
    model, archive, text = fixture("model.safetensors"), fixture("stored.zip"), fixture("nested.json")
    low, high = 0x7F12_0000_0000, 0xFFFF_8880_0000_0000
    zipped = filled(archive, 2 * PAGE, PAGE - 60)
    regions = [
        (0x40_0000, filled(model, PAGE, 0), R | X),
        # These two touch, and the archive is in both.
        (low, zipped[:PAGE], R | W),
        (low + PAGE, zipped[PAGE:], R | W),
        # Behind a gap of a page. Half of it was not written.
        (low + 3 * PAGE, filled(text, PAGE, 512), R, 2 * PAGE),
        (high, filled(model, PAGE, 1024), R | W),
    ]
    files = [(0x40_0000, 0x40_0000 + PAGE, b"/usr/bin/a"), (low + 3 * PAGE, low + 5 * PAGE, b"/tmp/\xff model")]
    whole = core(regions, files)
    top = core([(2**64 - PAGE - 1, filled(model, PAGE, 128), R)])
    small = {0: 0, low: 0x7000_0000, high: 0xF000_0000}
    narrow = [(next(n + a - b for b, n in sorted(small.items(), reverse=True) if a >= b), *r) for a, *r in regions]
    at = whole.index(filled(text, PAGE, 512))
    plain = filled(model, PAGE, 0) + zipped
    listed = b"# address length offset label\n0x7f1200000000 0x2000 4096 [heap]\n4194304 4096 0 /usr/bin/a\n\n0x7f1200003000 0x1000 - [stack] of a thread\n"
    return {
        "gaps.core": (whole, None),
        "many.core": (core(regions, files, many=True), None),
        "narrow.core": (core(narrow, [], wide=False), None),
        "big.core": (core(narrow, [], wide=False, big=True), None),
        "big64.core": (core(regions, files, big=True), None),
        "top.core": (top, None),
        "cut.core": (whole[: at + 512 + len(text) + 10], None),
        "plain.bin": (plain, listed),
    }


def write(folder):
    out = {}
    for name, (data, regions) in built().items():
        out[name] = os.path.join(folder, name)
        with open(out[name], "wb") as f:
            f.write(data)
        if regions is not None:
            with open(out[name] + ".regions", "wb") as f:
                f.write(regions)
    return out


def of_process(pid, path):
    """A core file of a program that is halted or waits, from /proc. Regions that can't be read are in it without their bytes."""
    regions, files = [], []
    with open("/proc/%d/maps" % pid, "rb") as f:
        lines = f.read().splitlines()
    with open("/proc/%d/mem" % pid, "rb", 0) as mem:
        for line in lines:
            fields = line.split(None, 5)
            start, end = (int(x, 16) for x in fields[0].split(b"-"))
            flags = (R if fields[1][:1] == b"r" else 0) | (W if fields[1][1:2] == b"w" else 0) | (X if fields[1][2:3] == b"x" else 0)
            name = fields[5] if len(fields) > 5 else b""
            data = b""
            if flags & R and not name.startswith((b"[vvar", b"[vsyscall")) and end <= 2**63:
                try:
                    mem.seek(start)
                    while len(data) < end - start:
                        more = mem.read(end - start - len(data))
                        if not more:
                            break
                        data += more
                except OSError:
                    pass
            regions.append((start, data, flags, end - start))
            if name.startswith(b"/"):
                files.append((start, end, name))
    with open(path, "wb") as f:
        f.write(core(regions, files))


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--pid":
        of_process(int(sys.argv[2]), sys.argv[3])
    elif len(sys.argv) == 2:
        os.makedirs(sys.argv[1], exist_ok=True)
        for name in write(sys.argv[1]):
            print(name)
    else:
        sys.exit(__doc__)
