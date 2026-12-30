#!/usr/bin/env python3
"""F2FS file systems, written block by block, since mkfs.f2fs and sload.f2fs make only a small part of what Linux does.

    python3 fixtures/generators/f2fs.py [DIR]

The smallest file system has 36 MB, nearly all of it empty, so the fixture is a sparse image of Android. The structures are those of include/linux/f2fs_fs.h of Linux 6.18. fsck.f2fs finds nothing wrong with these images, which tests/test_f2fs.py shows.
"""

import os
import random
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import android_sparse  # noqa: E402
import lz4  # noqa: E402
import lzo  # noqa: E402

#: 2024-05-01 12:30:08 UTC
NOW = 1714566608
MAGIC = 0xF2F52010
SEGMENT = 512
HOT_DATA, WARM_DATA, COLD_DATA, HOT_NODE, WARM_NODE, COLD_NODE = range(6)
ENCRYPT, EXTRA, INODE_SUM, FLEXIBLE, CRTIME, SB_SUM, COMPRESSION = 1, 8, 0x20, 0x40, 0x100, 0x800, 0x2000
FEATURES = EXTRA | INODE_SUM | CRTIME | SB_SUM | COMPRESSION
NEW, PACKED = 0xFFFFFFFF, 0xFFFFFFFE
XATTR_PLACE = 0x1FFFFFFF
UMOUNT, COMPACT, CRC_RECOVERY = 1, 4, 0x40
FSYNC, DENTRY = 2, 4


def crc(data, start=MAGIC):
    return zlib.crc32(data, start ^ 0xFFFFFFFF) ^ 0xFFFFFFFF


def name_hash(name):
    """TEA, as in fs/f2fs/hash.c."""
    if name in (b".", b".."):
        return 0
    m = 0xFFFFFFFF
    a, b, rest = 0x67452301, 0xEFCDAB89, name
    while True:
        pad = len(rest) | len(rest) << 8
        pad |= pad << 16
        words = []
        for i in range(0, 16, 4):
            v = pad
            for c in rest[i : min(i + 4, 16)]:
                v = (c + (v << 8)) & m
            words.append(v)
        s, x, y = 0, a, b
        for _ in range(16):
            s = (s + 0x9E3779B9) & m
            x = (x + (((y << 4) + words[0]) ^ (y + s) ^ ((y >> 5) + words[1]))) & m
            y = (y + (((x << 4) + words[2]) ^ (x + s) ^ ((x >> 5) + words[3]))) & m
        a, b = (a + x) & m, (b + y) & m
        if len(rest) <= 16:
            return a
        rest = rest[16:]


class File:
    def __init__(self, name, mode, data=b"", **more):
        self.name, self.mode, self.data, self.more = name.encode() if isinstance(name, str) else name, mode, data, more
        self.links, self.parent, self.children, self.nid, self.blocks, self.nodes = 1, None, [], None, 0, {}

    def get(self, key, default=None):
        return self.more.get(key, default)


class Image:
    """``size``: bytes of a block. ``journal``: how many of the newest nodes are only in the list beside the table. ``split``: the file is written with other files in between. ``segments``: for files and nodes."""

    def __init__(self, features=FEATURES, size=4096, segments=10, label="small", journal=6, compact=True, flags=UMOUNT, version=7, payload=0, now=NOW):
        self.features, self.size, self.segments, self.label, self.journal, self.compact, self.flags, self.version, self.payload, self.now = features, size, segments, label, journal, compact, flags, version, payload, now
        self.per_node, self.per_inode = (size - 24) // 4, (size - 404) // 4
        self.cp, self.sit, self.nat, self.ssa = SEGMENT, SEGMENT * 3, SEGMENT * 5, SEGMENT * 7
        self.main = SEGMENT * 8
        self.blocks, self.nats, self.used, self.summary = {}, {}, {}, {}
        self.logs = {t: [t, 0] for t in range(6)}
        self.kinds = {t: t for t in range(6)}
        self.next_nid = 4
        self.root = File("", 0o40755)
        self.root.nid, self.root.parent, self.root.links = 3, self.root, 2
        self.count = 0
        self.chain = None

    # What is in it

    def add(self, path, mode=0o100644, data=b"", **more):
        folder = self.root
        *way, name = path.split("/") if isinstance(path, str) else path
        for part in way:
            folder = next(c for c in folder.children if c.name == part.encode())
        f = File(name, mode if mode >> 12 else mode | 0o100000, data, **more)
        f.parent = folder
        folder.children.append(f)
        if f.mode >> 12 == 4:
            f.links = 2
            folder.links += 1
        return f

    def link(self, path, to):
        f = self.add(path)
        f.more["same"] = to
        to.links += 1

    # Blocks

    def place(self, kind):
        """The next block of a log."""
        log = self.logs[kind]
        if log[1] == SEGMENT:
            log[:] = [max(self.kinds) + 1, 0]
            self.kinds[log[0]] = kind
        block = self.main + log[0] * SEGMENT + log[1]
        log[1] += 1
        return block

    def put(self, kind, data, nid, at=0, valid=True):
        block = self.place(kind)
        self.blocks[block] = data.ljust(self.size, b"\0")
        if valid:
            self.used.setdefault((block - self.main) // SEGMENT, set()).add((block - self.main) % SEGMENT)
            self.count += 1
        self.summary[block] = struct.pack("<IBH", nid, 0, at)
        return block

    def footer(self, nid, ino, place, flag=0, version=None, following=0):
        return struct.pack("<IIIQI", nid, ino, place << 3 | flag, self.version if version is None else version, following)

    def node(self, f, kind, place, body, nid=None):
        """A node, in the log for its kind, or in the chain of those after the checkpoint."""
        nid = nid or f.nodes.get(place) or self.number()
        f.nodes[place] = nid
        cold = 0 if f.mode >> 12 == 4 else 1
        if self.chain is not None:
            self.chain.append((nid, f.nid, place, cold | FSYNC | (DENTRY if place == 0 and f.get("fresh") else 0), body))
            return nid
        block = self.put(kind, body.ljust(self.size - 24, b"\0") + self.footer(nid, f.nid, place, cold, self.version), nid)
        self.nats[nid] = (f.nid, block)
        f.blocks += 1
        return nid

    def number(self):
        self.next_nid += 1
        return self.next_nid - 1

    # Files

    def spread(self, f, addresses, room):
        """The nodes for the addresses that don't fit into the inode: {place in the file: number}, and the five numbers in the inode."""
        n, five, rest = self.per_node, [0] * 5, []
        c = 1 << f.get("cluster", 2) if f.get("algorithm") is not None else 1
        per = n // c * c
        parts = [addresses[i : i + per] for i in range(room, len(addresses), per)]

        def leaf(i, place):
            part = parts[i] if i < len(parts) else []
            return self.node(f, WARM_NODE, place, struct.pack("<%dI" % len(part), *part)) if any(part) else 0

        def some(first, count, place):
            """A node with the numbers of others."""
            numbers = [leaf(first + j, place + 1 + j) for j in range(min(count, max(0, len(parts) - first)))]
            return self.node(f, COLD_NODE, place, struct.pack("<%dI" % len(numbers), *numbers)) if any(numbers) else 0

        five[0], five[1] = leaf(0, 1), leaf(1, 2)
        if len(parts) > 2:
            five[2] = some(2, n, 3)
        if len(parts) > 2 + n:
            five[3] = some(2 + n, n, 4 + n)
        first = 2 + 2 * n
        if len(parts) > first:
            rest = [some(first + j * n, n, 6 + 2 * n + j * (n + 1)) for j in range((len(parts) - first + n - 1) // n)]
            five[4] = self.node(f, COLD_NODE, 5 + 2 * n, struct.pack("<%dI" % len(rest), *rest)) if any(rest) else 0
        return five

    def store(self, f, data, room):
        """Addresses of the blocks of ``data``; those with only zeros are holes. ``data`` can be {block: bytes}, too."""
        size, out = self.size, []
        if isinstance(data, dict):
            out = [0] * (max(data) + 1)
            parts = data
        else:
            out = [0] * -(-len(data) // size)
            parts = {i // size: data[i : i + size] for i in range(0, len(data), size)}
        kind = f.get("kind", HOT_DATA if f.mode >> 12 == 4 else WARM_DATA)
        algorithm = f.get("algorithm")
        if algorithm is None:
            for i, b in sorted(parts.items()):
                if any(b):
                    out[i] = self.block(f, kind, b, i, room)
                    f.blocks += 1
            return out
        c = 1 << f.get("cluster", 2)
        out += [0] * (-len(out) % c)
        f.saved = 0
        for i in range(0, len(out), c):
            plain = data[i * size : (i + c) * size].ljust(c * size, b"\0")
            if not any(plain):
                continue
            packed = PACK[algorithm](plain)
            packed = struct.pack("<II", len(packed), crc(packed)).ljust(24, b"\0") + packed
            count = -(-len(packed) // size)
            if count < c - 1:
                out[i] = PACKED
                for j in range(count):
                    if f.get("scatter"):
                        self.place(kind)
                    out[i + 1 + j] = self.block(f, kind, packed[j * size : (j + 1) * size], i + 1 + j, room)
                for j in range(count + 1, c):
                    out[i + j] = 0 if f.get("released") else NEW
                f.blocks += count + 1 if f.get("released") else c
                f.saved += c - count - 1
                # The mark counts as a block, and so does what is kept for the time when the file grows.
                self.count += 1 if f.get("released") else c - count
            else:
                for j in range(c):
                    out[i + j] = self.block(f, kind, plain[j * size : (j + 1) * size], i + j, room)
                f.blocks += c
        while out and not out[-1]:
            out.pop()
        return out

    def block(self, f, kind, data, index, room):
        """Its owner is known when the nodes are written."""
        b = self.put(kind, data, 0, valid=self.chain is None)
        f.owned.append((b, index))
        return b

    def names(self, f):
        """The names of a directory: its bytes if they are all in the inode, else {block: bytes}, and how deep it is."""
        same = lambda c: c.get("same") or c  # noqa: E731
        every = [(b".", f.nid, 2), (b"..", f.parent.nid, 2)] + [(c.name, same(c).nid, TYPES[same(c).mode >> 12]) for c in f.children if not c.get("fresh")]
        count = (self.inside(f) * 8) // (19 * 8 + 1)
        if f.get("inline", True) and sum(-(-len(n) // 8) for n, _, _ in every) <= count:
            t = Names(self.inside(f))
            for n in every:
                t.add(*n)
            return t.bytes(), 1
        out, depth = {}, 1
        for n in every:
            level, first = 0, 0
            while True:
                buckets = 1 << level
                at = first + name_hash(n[0]) % buckets * 2
                if any(out.setdefault(b, Names(self.size)).add(*n) for b in (at, at + 1)):
                    break
                first += buckets * 2
                level += 1
            depth = max(depth, level + 1)
        return {b: t.bytes() for b, t in out.items() if t.used}, depth

    def inline_xattrs(self, f):
        """How many addresses they take."""
        if self.features & FLEXIBLE:
            return f.get("room", 0)
        return 50 if f.get("xattrs") or f.mode >> 12 == 4 else 0

    def extra(self):
        return 36 if self.features & EXTRA else 0

    def inside(self, f):
        """Bytes of a file or of names in the inode."""
        return (self.per_inode - self.extra() // 4 - self.inline_xattrs(f) - 1) * 4

    def write(self, f):
        """The blocks and nodes of a file; its inode comes last."""
        f.blocks, f.owned = 1 if self.chain is None else 0, []
        kind = f.mode >> 12
        depth, inline, five, body = 0, 0, [0] * 5, b""
        extra = self.extra()
        room = self.per_inode - extra // 4 - self.inline_xattrs(f)
        algorithm = f.get("algorithm")
        c = 1 << f.get("cluster", 2) if algorithm is not None else 1
        room = room // c * c
        data = f.data
        length = f.get("size", len(data) if not isinstance(data, dict) else (max(data) + 1) * self.size)
        if kind == 4:
            data, depth = self.names(f)
            length = (max(data) + 1) * self.size if isinstance(data, dict) else self.inside(f)
        attributes = b"".join(struct.pack("<BBH", i, len(n), len(v)) + (n + v).ljust((len(n) + len(v) + 7 & ~3) - 4, b"\0") for i, n, v in f.get("xattrs", ()))
        near, far = b"", 0
        if attributes:
            attributes = struct.pack("<II", 0xF2F52011, 1).ljust(24, b"\0") + attributes
            space = self.inline_xattrs(f) * 4
            near = attributes[:space].ljust(space, b"\0")
            if len(attributes) > space:
                far = self.node(f, COLD_NODE, XATTR_PLACE, attributes[space:])
        if kind in (2, 6):
            body = struct.pack("<II", *(((0, (f.get("device")[1] & 0xFF) | f.get("device")[0] << 8 | (f.get("device")[1] & ~0xFF) << 12)) if max(f.get("device")) > 255 else (f.get("device")[0] << 8 | f.get("device")[1], 0)))
        elif isinstance(data, bytes) and data and f.get("inline", True) and algorithm is None and len(data) <= self.inside(f):
            body, inline = b"\0" * 4 + data, 4 if kind == 4 else 2 | 8
        elif data:
            out = self.store(f, data, room)
            body = struct.pack("<%dI" % len(out[:room]), *out[:room])
            five = self.spread(f, out, room)
            for b, i in f.owned:
                n = self.per_node // c * c
                k = 0 if i < room else 1 + (i - room) // n
                place = 0 if k == 0 else k if k < 3 else 4 + (k - 3) // self.per_node * (self.per_node + 1) + (k - 3) % self.per_node if k < 3 + 2 * self.per_node else 7 + 2 * self.per_node + (k - 3 - 2 * self.per_node) // self.per_node * (self.per_node + 1) + (k - 3 - 2 * self.per_node) % self.per_node
                self.summary[b] = struct.pack("<IBH", f.nodes.get(place, f.nid) if place else f.nid, 0, i if k == 0 else (i - room) % n)
        if near:
            inline |= 1
        if extra:
            inline |= 0x20
        when = f.get("time", self.now)
        flags = f.get("flags", 0) | (4 if algorithm is not None else 0)
        head = struct.pack("<HBBIIIQQqqqIIIIIIIII", f.mode, f.get("advice", 0), inline, f.get("uid", 0), f.get("gid", 0), f.links, length, f.blocks, when, when, when, 0, 0, f.get("nanoseconds", 0), f.nid * 7, depth, far, flags, f.parent.nid, len(f.name))
        head = (head + f.name).ljust(347, b"\0") + b"\0" + bytes(12)
        if extra:
            head += struct.pack("<HHIIqIQBBH", extra, self.inline_xattrs(f) if self.features & FLEXIBLE else 0, 0, 0, when - 100, 0, getattr(f, "saved", 0) if algorithm is not None else 0, algorithm or 0, f.get("cluster", 2) if algorithm is not None else 0, 1 if algorithm is not None else 0)
        end = 360 + self.per_inode * 4
        b = bytearray((head + body).ljust(end - len(near), b"\0") + near + struct.pack("<5I", *five))
        assert len(b) == end + 20, f.name
        if self.features & INODE_SUM:
            nid = struct.pack("<I", f.nid)
            whole = bytes(b) + self.footer(f.nid, f.nid, 0, 0, 0)
            f.sum = lambda footer: struct.pack_into("<I", b, 368, crc(bytes(b) + footer, crc(whole[68:72], crc(nid, crc(UUID, 0xFFFFFFFF)))))
        if self.chain is not None:
            self.node(f, WARM_NODE, 0, b, f.nid)
            self.chain[-1] += (f,)
            return
        if self.features & INODE_SUM:
            f.sum(self.footer(f.nid, f.nid, 0, 0 if kind == 4 else 1, self.version))
        self.node(f, HOT_NODE if kind == 4 else WARM_NODE, 0, bytes(b), f.nid)

    def every(self, f=None):
        f = f or self.root
        yield f
        for c in f.children:
            if not c.get("same"):
                yield from self.every(c)

    # What leads there

    def bits(self, n, on=()):
        """The first bit of a byte is its highest one."""
        b = bytearray(n)
        for i in on:
            b[i // 8] |= 0x80 >> i % 8
        return bytes(b)

    def tables(self, moved=(), old=()):
        """The table of nodes and that of segments. ``moved``: blocks of the first one whose second version counts."""
        per, size = self.size // 9, self.size
        entries = {1: (1, 1), 2: (2, 1), **self.nats}
        late = sorted(self.nats)[-self.journal :] if self.journal else []
        table = {}
        for nid, (ino, block) in entries.items():
            # What is wrong in the table is right in the list.
            here = (ino, 0) if nid in late else (ino, block)
            table.setdefault(nid // per, bytearray(size))[nid % per * 9 : nid % per * 9 + 9] = struct.pack("<BII", 0, *here)
        for i, b in table.items():
            self.blocks[self.nat + i + (SEGMENT if i in moved else 0)] = bytes(b)
            if i in moved:
                self.blocks[self.nat + i] = b"\x01" * size
        per = size // 74
        table = {}
        for s in range(self.segments):
            entry = struct.pack("<H", len(self.used.get(s, ())) | self.kinds.get(s, 0) << 10) + self.bits(64, self.used.get(s, ())) + struct.pack("<Q", 0)
            table.setdefault(s // per, bytearray(size))[s % per * 74 : s % per * 74 + 74] = entry
        for i, b in table.items():
            self.blocks[self.sit + i] = bytes(b)
        for s in range(self.segments):
            entries = b"".join(self.summary.get(self.main + s * SEGMENT + i, bytes(7)) for i in range(SEGMENT))
            kind = 1 if self.kinds.get(s, 0) >= HOT_NODE else 0
            self.blocks[self.ssa + s] = entries.ljust(size - 5, b"\0") + struct.pack("<BI", kind, 0)
        return late

    def checkpoint(self, second=False, late=(), moved=(), version=None):
        size, room = self.size, self.size - 5 - self.size // 8 * 7
        version = self.version if version is None else version
        nats = struct.pack("<H", len(late)) + b"".join(struct.pack("<IBII", n, 0, *self.nats[n]) for n in late)
        nats = nats.ljust(room, b"\0")
        summaries = [b"".join(self.summary.get(self.main + self.logs[t][0] * SEGMENT + i, bytes(7)) for i in range(SEGMENT)) for t in range(6)]
        whole = lambda t: summaries[t].ljust(size - 5 - room, b"\0") + (nats if t == HOT_DATA else bytes(room)) + struct.pack("<BI", t >= HOT_NODE, 0)  # noqa: E731
        umount = self.flags & UMOUNT
        if self.compact:
            data, b = [], nats + bytes(room)
            for t in (HOT_DATA, WARM_DATA, COLD_DATA):
                for i in range(self.logs[t][1]):
                    if len(b) + 7 > size - 5:
                        data.append(b.ljust(size, b"\0"))
                        b = b""
                    b += summaries[t][i * 7 : i * 7 + 7]
            data.append(b.ljust(size, b"\0"))
        else:
            data = [whole(t) for t in (HOT_DATA, WARM_DATA, COLD_DATA)]
        middle = data + ([whole(t) for t in (HOT_NODE, WARM_NODE, COLD_NODE)] if umount else [])
        nodes, datas = [self.logs[t] for t in (3, 4, 5)] + [[0xFFFFFFFF, 0]] * 5, [self.logs[t] for t in (0, 1, 2)] + [[0xFFFFFFFF, 0]] * 5
        busy = {s for s, u in self.used.items() if u} | {log[0] for log in self.logs.values()}
        reserved = 2
        maps, nat_map = 64, 64
        head = struct.pack("<QQQIII", version, (self.segments - reserved) * SEGMENT, self.count, reserved, reserved, self.segments - len(busy))
        head += struct.pack("<8I8H", *(n[0] for n in nodes), *(n[1] for n in nodes)) + struct.pack("<8I8H", *(n[0] for n in datas), *(n[1] for n in datas))
        first = 1 + self.payload
        flags = self.flags | CRC_RECOVERY | (COMPACT if self.compact else 0)
        head += struct.pack("<IIIIIIIIIQ", flags, len(middle) + first + 1, first, len(self.nats), sum(1 for i, (n, _) in self.nats.items() if i == n), self.next_nid, maps, nat_map, size - 4, 0)
        head += bytes(16)
        first_map, second_map = self.bits(maps), self.bits(nat_map, moved)
        head += (second_map if self.payload else first_map + second_map)
        b = head.ljust(size - 4, b"\0")
        self.cp_sum = crc(b)
        b += struct.pack("<I", self.cp_sum)
        at = self.cp + (SEGMENT if second else 0)
        for i, x in enumerate([b, *([first_map.ljust(size, b"\0")] * self.payload), *middle, b]):
            self.blocks[at + i] = x
        self.cp_blocks = len(middle) + first + 1

    def superblock(self, **more):
        bits = self.size.bit_length() - 1
        blocks = self.main + self.segments * SEGMENT
        b = struct.pack("<IHHIIIIIII", MAGIC, 1, 16, 9, bits - 9, bits, 9, 1, 1, 3068)
        b += struct.pack("<QIIIIIIIIIIIIIIII", blocks, self.segments, self.segments + 7, 2, 2, 2, 1, self.segments, self.cp, self.cp, self.sit, self.nat, self.ssa, self.main, 3, 1, 2) + UUID
        b += self.label.encode("utf-16-le").ljust(1024, b"\0") + struct.pack("<I", 0) + bytes(512) + struct.pack("<I", self.payload)
        b += b"Linux version 6.18".ljust(256, b"\0") * 2 + struct.pack("<I", self.features) + bytes(17)
        b += b"".join(n.ljust(64, b"\0") + struct.pack("<I", s) for n, s in more.get("devices", ()))
        b = b.ljust(3068, b"\0")
        b += struct.pack("<I", crc(b) if self.features & SB_SUM else 0)
        for i in (0, 1):
            self.blocks[i] = (bytes(1024) + b).ljust(self.size, b"\0")

    def later(self, files):
        """Files that were written after the checkpoint: a chain of nodes behind the last one of its log."""
        self.chain = []
        for f in files:
            if f.nid is None:
                f.nid = self.number()
            self.write(f)
        version = self.version | self.cp_sum << 32
        log = self.logs[WARM_NODE]
        first = self.main + log[0] * SEGMENT + log[1]
        for i, (nid, ino, place, flag, body, *owner) in enumerate(self.chain):
            footer = self.footer(nid, ino, place, flag, version, first + i + 1)
            if owner and self.features & INODE_SUM:
                owner[0].sum(footer)
            self.blocks[first + i] = bytes(body).ljust(self.size - 24, b"\0") + footer
        self.chain = None

    def finish(self, moved=(), older=True, **more):
        """Everything but what comes later. ``older``: the other checkpoint is there, too, one version back."""
        for f in self.every():
            if f.nid is None and not f.get("fresh"):
                f.nid = self.number()
        for f in self.every():
            if not f.get("fresh"):
                self.write(f)
        late = self.tables(moved)
        if older:
            self.checkpoint(True, late, moved, self.version - 1)
        self.checkpoint(False, late, moved)
        self.superblock(**more)
        return self

    # As a file

    def length(self):
        return (self.main + self.segments * SEGMENT) * self.size

    def save(self, path):
        with open(path, "wb") as f:
            f.truncate(self.length())
            for i, b in sorted(self.blocks.items()):
                f.seek(i * self.size)
                f.write(b)
        return path

    def sparse(self):
        chunks, at = [], 0
        for i, b in sorted(self.blocks.items()):
            if not any(b):
                continue
            if i > at:
                chunks.append(i - at)
            for c in android_sparse.pack(b):
                if chunks and isinstance(c, bytes) and isinstance(chunks[-1], bytes):
                    chunks[-1] += c
                else:
                    chunks.append(c)
            at = i + 1
        chunks.append(self.length() // self.size - at)
        return android_sparse.image(chunks, self.size, sums=False)


class Names:
    """A block of a directory, or the part of an inode that is one."""

    def __init__(self, size):
        self.size, self.count, self.used, self.all = size, size * 8 // 153, 0, []

    def add(self, name, nid, kind):
        n = -(-len(name) // 8)
        if self.used + n > self.count:
            return False
        self.all.append((self.used, name, nid, kind))
        self.used += n
        return True

    def bytes(self):
        b, first, texts = bytearray(self.size), self.size - self.count * 19, self.size - self.count * 8
        for at, name, nid, kind in self.all:
            for i in range(at, at - (-len(name) // 8)):
                b[i // 8] |= 1 << i % 8
            struct.pack_into("<IIHB", b, first + at * 11, name_hash(name), nid, len(name), kind)
            b[texts + at * 8 : texts + at * 8 + len(name)] = name
        return bytes(b)


def zstd(data):
    from compression.zstd import compress

    return compress(data, 3)


PACK = {0: lzo.raw, 1: lz4.raw, 2: zstd, 3: lambda b: lzo.raw(b, True)}
TYPES = {8: 1, 4: 2, 2: 3, 6: 4, 1: 5, 12: 6, 10: 7}
UUID = bytes.fromhex("2f1c7a4e5b0d4c6f9a8b3e2d1c0b9a87")

TEXT = b"".join(b"line %d of a text that is long enough\n" % i for i in range(3000))
NOISE = random.Random(3).randbytes(9000)
SPARSE = bytes(20000) + b"middle" + bytes(30000) + b"end"


def fill(m, algorithms=(1, 0)):
    """What the tests want to see in every image."""
    m.add("docs", 0o40755)
    m.add("docs/deep", 0o40700, time=NOW - 5)
    hello = m.add("hello.txt", 0o640, b"hello\n", uid=1000, gid=7, nanoseconds=120000000)
    m.add("empty")
    m.add("pieces.json", data=b'{"pieces": [1, 2, 3]}'.ljust(9000))
    m.add("docs/link", 0o120777, b"../hello.txt")
    m.add("docs/long link", 0o120777, b"/a/very/long/way" * 200, inline=False)
    m.link("docs/second", hello)
    m.add("docs/deep/sparse", data=SPARSE)
    m.add("docs/noise.bin", data=NOISE, xattrs=[(1, b"color", b"blue"), (6, b"selinux", b"u:object_r:system_file:s0\0"), (2, b"", bytes.fromhex("01000000 01000600 02000700 e8030000 04000400 10000400 20000400"))])
    m.add("docs/null", 0o20666, device=(1, 3))
    m.add("docs/disk", 0o60660, device=(259, 300))
    m.add("docs/queue", 0o10600)
    for a in algorithms:
        m.add("docs/packed %d.txt" % a, data=TEXT, algorithm=a, released=a == 0, scatter=a == 0, cluster=2 + a % 2)
    return m


def fixture():
    """The last checkpoint is not that of a clean end: a file was changed after it, and one is new."""
    m = fill(Image(journal=5, flags=0, compact=False))
    late = m.add("docs/deep/late.txt", data=b"written after the checkpoint\n" * 300, fresh=True)
    m.finish(moved=(0,))
    changed = next(f for f in m.every() if f.name == b"pieces.json")
    changed.data = b'{"pieces": [4, 5, 6, 7]}'.ljust(9100)
    m.later([changed, late])
    return m


def main():
    top = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "disks")
    os.makedirs(top, exist_ok=True)
    with open(os.path.join(top, "f2fs.simg"), "wb") as f:
        f.write(fixture().sparse())


if __name__ == "__main__":
    main()
