#!/usr/bin/env python3
"""A small UDF volume, with each kind of partition that there is.

    python3 fixtures/generators/udf.py [DIR]

`make(kind, block, revision)` gives the bytes of a volume for the tests: `kind` is physical, virtual (discs that are written once), sparable (discs that wear out) or metadata (from 2.50 on). The fixture has a metadata partition.
Everything is written in the order in which it is read, so one that is cut has the first files.
"""

import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
#: Blocks for what isn't the bytes of a file, blocks of a packet, and blocks in front of the partition.
META, PACKET, START = 48, 32, 257
TIME = struct.pack("<HhBBBBBBBB", 0x1000 | 60, 2024, 5, 1, 13, 30, 8, 50, 0, 0)
NO_ZONE = struct.pack("<HhBBBBBBBB", 0x1000 | (-2047 & 0xFFF), 1999, 12, 31, 23, 59, 58, 0, 0, 0)
PIECES = b"".join(b"%06d\n" % i for i in range(700))
#: Where the hole in `sparse.bin` begins and ends, in blocks.
HOLE = (1, 5)

FILES = {
    "hello.txt": b"hello\n",
    "Größe.txt": b"a name in Latin-1\n",
    "日本.json": b'{"pieces": [1, 2, 3], "note": "in two extents"}' + b" " * 1500 + b"\n",
    "docs/numbers.txt": PIECES,
    "docs/empty": b"",
    "docs/deep/file.txt": b"three levels\n",
}


def crc(b):
    c = 0
    for x in b:
        c ^= x << 8
        for _ in range(8):
            c = (c << 1 ^ 0x1021 if c & 0x8000 else c << 1) & 0xFFFF
    return c


def tagged(kind, at, body, version=3):
    """A descriptor; `body` is what follows its tag."""
    t = struct.pack("<HHBBHHHI", kind, version, 0, 0, 1, crc(body), len(body), at)
    return t[:4] + bytes([(sum(t[:4]) + sum(t[5:])) & 255]) + t[5:] + body


def text(s):
    try:
        return b"\x08" + s.encode("latin-1")
    except UnicodeEncodeError:
        return b"\x10" + s.encode("utf-16-be")


def field(s, n):
    b = text(s)
    return b.ljust(n - 1, b"\0") + bytes([len(b)])


def regid(name, suffix=b""):
    return b"\0" + name.encode().ljust(23, b"\0") + suffix.ljust(8, b"\0")


CHARSET = b"\0" + b"OSTA Compressed Unicode".ljust(63, b"\0")


class Volume:
    def __init__(self, kind, block, revision):
        self.kind, self.block, self.revision = kind, block, revision
        self.new = revision >= 0x200
        self.version = 3 if self.new else 2
        self.meta = {}  # descriptors and directories by their logical block
        self.data = []  # the blocks of files
        self.ref = 1 if kind in ("virtual", "metadata") else 0
        self.unique = 16
        self.next = 1  # the first one is the file set

    def descriptor(self, kind, at, body):
        return tagged(kind, at, body, self.version)

    def take(self):
        n = self.next
        self.next += 1
        assert n < META - 6
        self.meta[n] = b""
        return n

    def store(self, data):
        """Put bytes into the space of files: the block in the partition."""
        n = self.first + len(self.data)
        data = data.ljust(-(-len(data) // self.block) * self.block, b"\0")
        self.data += [data[i : i + self.block] for i in range(0, len(data), self.block)]
        return n

    #: What lies before the files in the partition.
    first = 2 * META

    def long(self, length, at, ref=None, use=b"\0" * 6):
        return struct.pack("<IIH", length, at, self.ref if ref is None else ref) + use

    def entry(self, at, kind, size, ads, form, links=1, mode=0o644, flags=0, streams=None, extra=b"", times=(TIME, TIME, TIME), strategy=4):
        """A file entry in block `at`. `form`: 0 for short extents, 1 for long ones, 2 for extended ones, 3 for the bytes themselves."""
        permissions = mode & 7 | (mode & 0o70) << 2 | (mode & 0o700) << 4
        self.unique += 1
        icb = struct.pack("<IHHHBB6sH", 0, strategy, 0, 1, 0, kind, bytes(6), form | flags)
        head = icb + struct.pack("<IIIHBBI", 1000, 100, permissions, links, 0, 0, 0)
        blocks = 0 if form == 3 else -(-size // self.block)
        if self.new:
            body = head + struct.pack("<QQQ", size, size, blocks) + times[0] + times[1] + TIME + times[2] + struct.pack("<II", 1, 0)
            body += bytes(16) + (self.long(self.block, streams) if streams is not None else bytes(16)) + regid("*pparse") + struct.pack("<QII", self.unique, len(extra), len(ads))
        else:
            body = head + struct.pack("<QQ", size, blocks) + b"".join(times) + struct.pack("<I", 1) + bytes(16) + regid("*pparse") + struct.pack("<QII", self.unique, len(extra), len(ads))
        self.meta[at] = self.descriptor(266 if self.new else 261, at, body + extra + ads)
        assert len(self.meta[at]) <= self.block

    def name(self, name, icb, flags=0, at=0):
        b = b"" if name is None else text(name)
        if flags & 4:
            b = bytes([254 if b[0] == 8 else 255]) + b[1:]
        body = struct.pack("<HBB", 1, flags, len(b)) + self.long(self.block, icb) + struct.pack("<H", 0) + b
        body = body.ljust((len(body) + 16 + 3) // 4 * 4 - 16, b"\0")
        return self.descriptor(257, at, body)

    def directory(self, at, names, kind=4, inside=False):
        b = b"".join(names)
        if inside:
            self.entry(at, kind, len(b), b, 3, mode=0o755)
            return
        blocks = [self.take() for _ in range(-(-len(b) // self.block))]
        # The first block apart from the others: a name can go over the end of an extent.
        ads = b""
        for i, n in enumerate(blocks):
            self.meta[n] = b[i * self.block : (i + 1) * self.block]
            ads += struct.pack("<II", len(self.meta[n]), n)
        self.entry(at, kind, len(b), ads, 0, mode=0o755)

    def file(self, at, data, form=1, **more):
        """In two extents, with a block of something else between them, if it is longer than one block."""
        if form == 3:
            self.entry(at, 5, len(data), data, 3, **more)
            return
        n = self.block
        parts = [data[:n], data[n:]] if len(data) > n else [data] if data else []
        ads = b""
        for i, p in enumerate(parts):
            if i:
                self.store(b"\xee" * n)
            ads += self.extent(len(p), self.store(p), form)
        self.entry(at, 5, len(data), ads, form, **more)

    def extent(self, length, block, form=1):
        if form == 0:
            return struct.pack("<II", length, block)
        if form == 2:
            return struct.pack("<IIIIHH", length, length, length, block, 0, 0)
        return self.long(length, block, 0)

    def fill(self):
        """The files. What has a number is taken in the order in which a reader comes to it."""
        b, files = self.block, FILES
        # An extent with 8 bytes is in the same partition as the entry.
        short = 1 if self.ref else 0
        root = self.take()
        names = ["hello.txt", "Größe.txt", "日本.json", "sparse.bin", "link", "tape", "docs", "gone.txt"]
        size = sum(len(self.name(n, 0)) for n in names) + len(self.name(None, 0))
        dir_blocks = -(-size // b)
        at = {}
        after = root + 1 + dir_blocks
        for n in names[:-1]:
            at[n] = after
            after += 1
        at["gone.txt"] = META - 6
        listed = [self.name(None, root, 10)]
        listed += [self.name(n, at[n], {"docs": 2, "gone.txt": 4, "sparse.bin": 1}.get(n, 0)) for n in names]
        self.directory(root, listed)
        for n in names[:-1]:
            assert self.take() == at[n]
        docs = at["docs"]
        numbers, empty, deep, inner = (self.take() for _ in range(4))
        streams = self.next
        self.file(at["hello.txt"], files["hello.txt"], 3, links=2, streams=streams if self.new else None)
        self.file(at["Größe.txt"], files["Größe.txt"], short, times=(TIME, NO_ZONE, TIME), mode=0o4755, flags=64)
        self.file(at["日本.json"], files["日本.json"], 2)
        # A hole, and a part that has a place but was never written.
        start, end = self.store(b"A" * b), self.store(b"Z" * 100)
        self.store(b"\xee" * b)
        ads = self.extent(HOLE[0] * b, start) + self.long(2 << 30 | 2 * b, 0, 0) + self.long(1 << 30 | (HOLE[1] - HOLE[0] - 2) * b, end + 1, 0)
        more = self.take_extents(self.extent(100, end)) if self.new else None
        ads += self.long(3 << 30 | b, more) if more is not None else self.extent(100, end)
        self.entry(at["sparse.bin"], 5, HOLE[1] * b + 100, ads, 1)
        part = lambda s: bytes([5, len(text(s)), 0, 0]) + text(s)
        target = b"\4\0\0\0" + part("docs") + b"\3\0\0\0" + part("hello.txt")
        self.entry(at["link"], 12, len(target), target, 3, mode=0o777)
        device = struct.pack("<IB3xIIII", 12, 1, 24, 0, 9, 128)
        extra = self.descriptor(262, at["tape"], struct.pack("<II", 24 + 24, 24 + 24)) + device
        self.entry(at["tape"], 7, 0, b"", 3, extra=extra)
        listed = [self.name(None, root, 10), self.name("numbers.txt", numbers), self.name("empty", empty), self.name("again.txt", at["hello.txt"]), self.name("deep", deep, 2)]
        self.directory(docs, listed, inside=sum(map(len, listed)) < b - 250)
        self.file(numbers, files["docs/numbers.txt"], short)
        self.file(empty, b"", 1)
        self.directory(deep, [self.name(None, docs, 10), self.name("file.txt", inner)], inside=True)
        self.file(inner, files["docs/deep/file.txt"], 3)
        if self.new:
            self.stream(streams)
        gone = self.store(b"it was deleted\n")
        self.entry(at["gone.txt"], 5, 15, self.extent(15, gone), 1, links=0)
        return root

    def take_extents(self, ads):
        """A block with more extents."""
        n = META - 5
        self.meta[n] = self.descriptor(258, n, struct.pack("<II", 0, len(ads)) + ads)
        return n

    def stream(self, at):
        assert self.take() == at
        n = self.take()
        self.directory(at, [self.name(None, at, 10), self.name("note", n, 0)], 13, inside=True)
        self.file(n, b"beside hello\n", 3)

    def maps(self):
        part = struct.pack("<HH", 1, 0)
        kind = {"virtual": "*UDF Virtual Partition", "sparable": "*UDF Sparable Partition", "metadata": "*UDF Metadata Partition"}
        first = b"\1\6" + part
        if self.kind == "physical":
            return [first]
        long = b"\2\x40\0\0" + regid(kind[self.kind], struct.pack("<H", self.revision)) + part
        if self.kind == "sparable":
            return [(long + struct.pack("<HBBII", PACKET, 1, 0, 56 + 8 * 4, 140)).ljust(64, b"\0")]
        if self.kind == "metadata":
            long += struct.pack("<IIIIHB", 0, 1, 0xFFFFFFFF, PACKET, 1, 0)
        return [first, long.ljust(64, b"\0")]

    def bytes(self):
        """The whole volume."""
        b, kind = self.block, self.kind
        root = self.fill()
        body = TIME + struct.pack("<HHIIII", 3, 3, 1, 1, 0, 0) + CHARSET + field("TINY", 128) + CHARSET + field("TINY", 32) + bytes(64)
        body += self.long(b, root) + regid("*OSTA UDF Compliant", struct.pack("<H", self.revision)) + bytes(16)
        self.meta[0] = self.descriptor(256, 0, body.ljust(496, b"\0"))
        inside = {}  # by the block in the partition
        for n, x in self.meta.items():
            inside[self.where(n)] = x
        for i, x in enumerate(self.data):
            inside[self.first + i] = x
        count = self.first + len(self.data)
        if kind == "metadata":
            ads = struct.pack("<IIII", PACKET * b, self.where(0), (META - PACKET) * b, self.where(PACKET))
            for n, file_type in ((0, 250), (1, 251)):
                self.entry(n, file_type, META * b, ads, 0)
                inside[n] = self.meta[n]
        if kind == "virtual":
            table = b"".join(struct.pack("<I", self.where(n) if n in self.meta else 0xFFFFFFFF) for n in range(max(self.meta) + 1))
            if self.new:
                table = struct.pack("<HH", 152, 0) + field("TINY", 128) + struct.pack("<IIIHHHH", 0xFFFFFFFF, 9, 3, self.revision, self.revision, self.revision, 0) + table
            else:
                table += regid("*UDF Virtual Alloc Tbl", struct.pack("<H", self.revision)) + struct.pack("<I", 0xFFFFFFFF)
            at = self.store(table)
            inside.update({self.first + i: x for i, x in enumerate(self.data)})
            count = self.first + len(self.data) + 1
            self.entry(count - 1, 248 if self.new else 0, len(table), struct.pack("<II", len(table), at), 0)
            inside[count - 1] = self.meta[count - 1]
        disk = {START + n: x for n, x in inside.items()}
        if kind == "sparable":
            # The first packet is bad, and is now at 160.
            for n in range(PACKET):
                disk[160 + n] = disk.pop(START + n, b"")
                disk[START + n] = b"\xbd" * b
            entries = struct.pack("<8I", 0, 160, 0xFFFFFFFF, 192, 0xFFFFFFFF, 224, 0xFFFFFFF0, 224)
            disk[140] = self.descriptor(0, 140, regid("*UDF Sparing Table") + struct.pack("<HHI", 4, 0, 1) + entries)
        step = max(2048, b)
        for i, mark in enumerate((b"BEA01", b"NSR03" if self.new else b"NSR02", b"TEA01")):
            at = 32768 + i * step
            disk[at // b] = disk.get(at // b, b"") + bytes(at % b) + b"\0" + mark + b"\1"
        maps = b"".join(self.maps())
        domain = regid("*OSTA UDF Compliant", struct.pack("<H", self.revision))
        volume = [
            (1, struct.pack("<II", 0, 0) + field("TINY", 32) + struct.pack("<HHHHII", 1, 1, 2, 3, 1, 1) + field("0123456789abcdefpparse", 128) + CHARSET * 2 + bytes(16) + regid("*pparse") + TIME + regid("*pparse") + bytes(74)),
            (5, struct.pack("<IHH", 1, 1, 0) + regid("+NSR03" if self.new else "+NSR02") + bytes(128) + struct.pack("<III", 1, START, count) + regid("*pparse") + bytes(284)),
            (6, struct.pack("<I", 2) + CHARSET + field("TINY", 128) + struct.pack("<I", b) + domain + self.long(2 * b, 0) + struct.pack("<II", len(maps), len(self.maps())) + regid("*pparse") + bytes(128) + struct.pack("<II", 2 * b, 136) + maps),
            (7, struct.pack("<II", 3, 0)),
            (8, bytes(496)),
        ]
        for first in (96, 112):
            for i, (n, x) in enumerate(volume):
                disk[first + i] = self.descriptor(n, first + i, x)
        use = regid("*pparse") + struct.pack("<IIHHH", 9, 3, self.revision, self.revision, self.revision)
        parts = len(self.maps())
        integrity = TIME + struct.pack("<III", 1, 0, 0) + struct.pack("<Q", 100).ljust(32, b"\0") + struct.pack("<II", parts, len(use)) + bytes(4 * parts) + struct.pack("<I", count) * parts + use
        disk[136], disk[137] = self.descriptor(9, 136, integrity), self.descriptor(8, 137, bytes(496))
        last = START + count
        for n in (256,) if kind == "virtual" else (256, last):
            disk[n] = self.descriptor(2, n, struct.pack("<IIII", 16 * b, 96, 16 * b, 112).ljust(496, b"\0"))
        return b"".join(disk.get(n, b"").ljust(b, b"\0") for n in range(max(disk) + 1))

    def where(self, n):
        """The block in the partition of a block of descriptors."""
        if self.kind == "metadata":
            return n + (2 if n < PACKET else 4)
        if self.kind == "virtual":
            return META - 1 - n
        return n


def make(kind="physical", block=2048, revision=0x201):
    return Volume(kind, block, revision).bytes()


def tiny():
    return make("metadata", 512, 0x250)


def main():
    folder = os.path.join(sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, ".."), "disks")
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, "tiny.udf"), "wb") as f:
        f.write(tiny())


if __name__ == "__main__":
    main()
