#!/usr/bin/env python3
"""A small disc: ISO 9660 with Rock Ridge, Joliet and El Torito.

    python3 fixtures/generators/iso9660.py [DIR]

Written byte by byte, so that a file can lie in two places, be compressed with zisofs, or be there in one view alone, and so that everything can be wrong. xorriso and isoinfo read the same files (python/tests/test_iso9660.py).
"""

import calendar
import os
import struct
import sys
import zlib

SECTOR = 2048
#: 2024-05-01 12:30:08, two hours east of UTC.
STAMP = bytes([124, 5, 1, 12, 30, 8, 8])
NOW = calendar.timegm((2024, 5, 1, 10, 30, 8))
ZISOFS = bytes.fromhex("37e45396c9dbd607")

#: The files as Rock Ridge has them.
FILES = {
    "hello.txt": b"hello\n",
    "pieces.json": b'{"pieces": [' + b", ".join(b"%d" % i for i in range(700)) + b"]}\n",
    "docs/a file with a long name.text": b"a long name\n",
    "docs/small.txt": b"".join(b"line %d\n" % i for i in range(9000)) + bytes(40000),
}
ONLY_JOLIET = b"only Windows shows this\n"
BOOT = b"\xeb\xfe" + bytes(508) + b"\x55\xaa" + b"not in any tree".ljust(1536, b"\0")


def both(n, size=4):
    return n.to_bytes(size, "little") + n.to_bytes(size, "big")


def text(s, n):
    return s.encode().ljust(n)


def wide(s, n):
    return s.ljust(n).encode("utf-16-be")[:n]


def record(name, lba, size, flags=0, system=b"", stamp=STAMP, unit=0, gap=0):
    b = both(lba) + both(size) + stamp + bytes([flags, unit, gap]) + both(1, 2) + bytes([len(name)]) + name
    b += b"\0" * (len(b) % 2) + system
    b += b"\0" * (len(b) % 2)
    return bytes([len(b) + 2, 0]) + b


def su(sign, data, version=1):
    return sign + bytes([len(data) + 4, version]) + data


def px(mode, links=1):
    return su(b"PX", both(mode) + both(links) + both(1000) + both(100))


def nm(name):
    return su(b"NM", b"\0" + name)


def sl(*parts):
    """A target: text, or a number for the flags of a part without one."""
    return su(b"SL", b"\0" + b"".join(bytes([p, 0]) if isinstance(p, int) else bytes([0, len(p)]) + p for p in parts))


def ce(lba, offset, length):
    return su(b"CE", both(lba) + both(offset) + both(length))


SP = su(b"SP", b"\xbe\xef\0")
ER = su(b"ER", bytes([10, 0, 0, 1]) + b"RRIP_1991A")


def zisofs(data, block=15):
    """A file in blocks, and what its entry says. A block of zeros takes no place."""
    size = 1 << block
    blocks = [data[i : i + size] for i in range(0, len(data), size)]
    packed = [zlib.compress(b, 9) if any(b) else b"" for b in blocks]
    at, places = 16 + 4 * (len(blocks) + 1), []
    for p in [*packed, b""]:
        places.append(at)
        at += len(p)
    head = ZISOFS + struct.pack("<IBBH", len(data), 4, block, 0)
    return head + struct.pack("<%dI" % len(places), *places) + b"".join(packed), su(b"ZF", b"pz" + bytes([4, block]) + both(len(data)))


def descriptor(kind, version, label, root, blocks, paths=(0, 0, 0), escape=b"", say=text):
    """A volume descriptor whose root directory is the record ``root``."""
    b = bytearray(SECTOR)
    b[:7] = bytes([kind]) + b"CD001" + bytes([version])
    b[8:40], b[40:72] = say("PPARSE", 32), say(label, 32)
    b[80:88] = both(blocks)
    b[88 : 88 + len(escape)] = escape
    b[120:132] = both(1, 2) * 2 + both(SECTOR, 2)
    b[132:140] = both(paths[0])
    b[140:144], b[148:152] = struct.pack("<I", paths[1]), struct.pack(">I", paths[2])
    b[156:190] = root
    for at in (190, 318, 446, 574):
        b[at : at + 128] = say("", 128)
    b[318:446] = say("NOBODY", 128)
    b[702:813] = say("", 112)[:111]
    for at, when in ((813, b"2024050112300850\x08"), (830, b"2024050112300850\x08"), (847, b"0" * 16 + b"\0"), (864, b"0" * 16 + b"\0")):
        b[at : at + 17] = when
    b[881] = 1
    return bytes(b)


END = b"\xffCD001\x01".ljust(SECTOR, b"\0")


def path_table(rows, order):
    """(name, block, number of the directory above) of each directory."""
    out = b""
    for name, lba, above in rows:
        out += struct.pack(order + "BBIH", len(name), 0, lba, above) + name + b"\0" * (len(name) % 2)
    return out


def catalog(lba, platform=0, sectors=4, media=0):
    head = bytearray(struct.pack("<BBH24sH", 1, 0, 0, b"pparse", 0) + b"\x55\xaa")
    struct.pack_into("<H", head, 28, -sum(struct.unpack("<16H", head)) & 0xFFFF)
    first = struct.pack("<BBHBBHI", 0x88, media, 0, 0, 0, sectors, lba).ljust(32, b"\0")
    more = struct.pack("<BBH", 0x91, platform, 1).ljust(32, b"\0") + first if platform else b""
    return (bytes(head) + first + more).ljust(SECTOR, b"\0")


def disc(**wrong):
    """The disc. ``wrong`` puts other bytes at a place: ``at=(offset, bytes)``."""
    sectors = {}

    def put(lba, data):
        for i in range(0, max(len(data), 1), SECTOR):
            assert lba + i // SECTOR not in sectors, lba
            sectors[lba + i // SECTOR] = data[i : i + SECTOR].ljust(SECTOR, b"\0")

    packed, zf = zisofs(FILES["docs/small.txt"])
    pieces = FILES["pieces.json"]
    # The blocks: descriptors, path tables, directories, more entries, the catalog, and files. One file is in two extents, and another one lies between them.
    primary, docs, jroot, jdocs, more, boot, image, hello, first, only, second, long, small = 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36
    size = small + -(-len(packed) // SECTOR) + 1
    times = su(b"TF", b"\x0e" + STAMP * 3)
    here = lambda lba, name, system=b"": record(name, lba, SECTOR, 2, system)
    long_name = b"a file with a long name.text"
    rest = nm(long_name[10:]) + times
    put(
        primary,
        here(primary, b"\0", SP + px(0o40755, 3) + times + ce(more, 0, len(ER)))
        + here(primary, b"\1", px(0o40755, 3))
        + here(docs, b"DOCS", px(0o40755, 2) + nm(b"docs") + times)
        + record(b"HELLO.TXT;1", hello, 6, 0, px(0o100644) + nm(b"hello.txt") + times)
        + record(b"LINK.;1", 0, 0, 0, px(0o120777) + nm(b"link") + sl(b"docs", 4, b"hello.txt") + times)
        + record(b"PIECES.JSO;1", first, SECTOR, 0x80, px(0o100644) + nm(b"pieces.json") + times)
        + record(b"PIECES.JSO;1", second, len(pieces) - SECTOR, 0, px(0o100644) + nm(b"pieces.json") + times),
    )
    put(
        docs,
        here(docs, b"\0", px(0o40755, 2))
        + here(primary, b"\1", px(0o40755, 3))
        + record(b"A_FILE_W.TEX;1", long, len(FILES["docs/a file with a long name.text"]), 0, px(0o100600) + su(b"NM", b"\1" + long_name[:10]) + ce(more, len(ER), len(rest)))
        + record(b"SECOND.TXT;1", hello, 6, 0, px(0o100644) + nm(b"second.txt") + times)
        + record(b"SMALL.TXT;1", small, len(packed), 0, px(0o100644) + nm(b"small.txt") + zf + times),
    )
    j = lambda s: s.encode("utf-16-be")
    put(
        jroot,
        here(jroot, b"\0")
        + here(jroot, b"\1")
        + here(jdocs, j("docs"))
        + record(j("hello.txt;1"), hello, 6)
        + record(j("Nur für Windows.txt;1"), only, len(ONLY_JOLIET), 1)
        + record(j("pieces.json;1"), first, SECTOR, 0x80)
        + record(j("pieces.json;1"), second, len(pieces) - SECTOR),
    )
    put(jdocs, here(jdocs, b"\0") + here(jroot, b"\1") + record(j("a file with a long name.text;1"), long, 12) + record(j("small.txt;1"), small, len(packed)))
    put(more, ER + rest)
    put(boot, catalog(image))
    put(image, BOOT)
    put(hello, FILES["hello.txt"])
    put(first, pieces[:SECTOR])
    put(only, ONLY_JOLIET)
    put(second, pieces[SECTOR:])
    put(long, FILES["docs/a file with a long name.text"])
    put(small, packed)
    rows, wide_rows = [(b"\0", primary, 1), (b"DOCS", docs, 1)], [(b"\0", jroot, 1), (j("docs"), jdocs, 1)]
    for lba, table, order in ((20, rows, "<"), (21, rows, ">"), (22, wide_rows, "<"), (23, wide_rows, ">")):
        put(lba, path_table(table, order))
    put(16, descriptor(1, 1, "TINY", here(primary, b"\0"), size, (len(path_table(rows, "<")), 20, 21)))
    put(17, (b"\0CD001\x01" + b"EL TORITO SPECIFICATION".ljust(64, b"\0") + struct.pack("<I", boot)).ljust(SECTOR, b"\0"))
    put(18, descriptor(2, 1, "Größe", here(jroot, b"\0"), size, (len(path_table(wide_rows, "<")), 22, 23), b"%/E", wide))
    put(19, END)
    out = bytearray(b"".join(sectors.get(i, bytes(SECTOR)) for i in range(size)))
    for at, data in wrong.values():
        out[at : at + len(data)] = data
    return bytes(out)


def main():
    folder = os.path.join(sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."), "disks")
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, "tiny.iso"), "wb") as f:
        f.write(disc())


if __name__ == "__main__":
    main()
