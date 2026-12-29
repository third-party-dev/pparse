#!/usr/bin/env python3
"""Two small physical volumes of LVM 2 that make one volume group, and one with volumes of other kinds.

    python3 fixtures/generators/lvm.py [DIR]

`Group` writes the labels, the headers and the text as LVM does, with extents of 4 KiB, which is less than anybody uses, but allowed. In the fixture, `root` lies on the first disk, `home` begins on the second one and ends on the first, and `fast` has its stripes on both.
LVM 2.03.31 itself has read these disks, in a virtual machine: `vgck` finds nothing wrong, and the logical volumes have the right bytes.

`lvm-kinds.img` has a mirror, a RAID 5, a thin pool with two volumes, and a snapshot of the old kind, all on one disk. LVM would make none of them that small. How they are laid out was compared with what LVM and Linux 7.0 make (docs/formats/FORMAT-lvm.md).
"""

import json
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SECTOR, EXTENT = 512, 4096
#: Where the metadata begins, how long it can be, and where the extents begin.
AREA, RING, START = 4096, 12288, 16384
TIME = 1714567830
TABLE = []
for n in range(256):
    for _ in range(8):
        n = n >> 1 ^ (0xEDB88320 if n & 1 else 0)
    TABLE.append(n)
TABLE_C = []
for n in range(256):
    for _ in range(8):
        n = n >> 1 ^ (0x82F63B78 if n & 1 else 0)
    TABLE_C.append(n)


def crc(data):
    c = 0xF597A6CF
    for b in data:
        c = c >> 8 ^ TABLE[(c ^ b) & 255]
    return c


def uid(word):
    """A UUID that begins with this word."""
    s = word.ljust(32, "0")
    return "-".join([s[:6]] + [s[i : i + 4] for i in range(6, 26, 4)] + [s[26:]])


def striped(first, count, areas, stripe=0):
    """The text of a segment: so many extents from the first one on, in `areas` of (volume, extent)."""
    lines = ["start_extent = %d" % first, "extent_count = %d" % count, "", 'type = "striped"', "stripe_count = %d%s" % (len(areas), "\t# linear" if len(areas) == 1 else "")]
    if len(areas) > 1:
        lines.append("stripe_size = %d" % (stripe // SECTOR))
    return lines + ["", "stripes = [", ",\n".join('"%s", %d' % a for a in areas), "]"]


def crc32c(data):
    """As the device mapper has it: not turned around at the end."""
    c = 0xFFFFFFFF
    for b in data:
        c = c >> 8 ^ TABLE_C[(c ^ b) & 255]
    return c


def place(kind, n, chunk):
    """The disk and the stripe of a chunk of RAID 4 to 6, as drivers/md/raid5.c works it out."""
    if kind.startswith("raid6") and kind.endswith("_6"):
        # RAID 5 with one more disk, which has only parity.
        kind, n = "raid5_" + kind.split("_")[1], n - 1
    data = n - (2 if kind.startswith("raid6") else 1)
    row, d = divmod(chunk, data)
    if kind in ("raid4", "raid5_0"):
        return d + 1, row
    if kind == "raid5_n":
        return d, row
    how = kind.split("_")[1]
    p = row % n if how in ("ra", "rs", "zr") else n - 1 - (row + 1) % n if how == "nr" else n - 1 - row % n
    if how in ("ls", "rs", "nc"):
        return (p + 1 + d) % n, row
    if how in ("la", "ra"):
        return d + (d >= p), row
    return (d + 1 if p == n - 1 else d + 2 * (d >= p)), row


class Group:
    """`sizes` are the extents of each physical volume."""

    def __init__(self, sizes, name="laptop", seqno=3, ring=RING, start=START):
        self.sizes, self.name, self.seqno, self.ring, self.start = list(sizes), name, seqno, ring, start
        self.ids = [uid("disk" + "ABCDEFGH"[i]) for i in range(len(self.sizes))]
        self.disks = [bytearray(start + n * EXTENT) for n in self.sizes]
        self.logical = []
        self.free = [0] * len(self.sizes)

    def hidden(self, name, data, disk):
        """A part of another volume, in one piece in the first extents of a disk that are free."""
        n = -(-len(data) // EXTENT)
        self.add(name, data, (n, [(disk, self.free[disk])]), status=("READ", "WRITE"))
        self.free[disk] += n

    def raid(self, name, data, kind, disks, stripe=4096, copies=2, events=None, until=None, metas=True):
        """RAID over these disks, where the same one can be there more than once. The parity is noise: nobody reads it. `events` and `until` (in bytes) are what the superblocks say of each disk."""
        n = len(disks)
        extents = len(data) // EXTENT
        parity = 2 if kind.startswith("raid6") else 1
        each = {"raid0": len(data) // n, "raid1": len(data), "raid10": len(data) * copies // n}.get(kind.split("_")[0], len(data) // max(n - parity, 1))
        each = -(-each // EXTENT) * EXTENT
        legs = [bytearray(b"\xa5" * each) for _ in disks]
        size = len(data) if kind == "raid1" else stripe
        for chunk in range(-(-len(data) // size)):
            piece = data[chunk * size :][:size]
            if kind == "raid1":
                to = [(i, 0) for i in range(n)]
            elif kind.startswith("raid0"):
                to = [(chunk % n, chunk // n)]
            elif kind == "raid10":
                to = [((chunk * copies + j) % n, (chunk * copies + j) // n) for j in range(copies)]
            else:
                to = [place(kind, n, chunk)]
            for disk, row in to:
                legs[disk][row * size : row * size + len(piece)] = piece
        names = []
        for i, disk in enumerate(disks):
            if metas:
                head = struct.pack("<4sIIIQQQQ", b"DmRd", 1, n, i, (events or [7] * n)[i], 0, (until or [-1] * n)[i] // SECTOR & (1 << 64) - 1, (1 << 64) - 1)
                self.hidden("%s_rmeta_%d" % (name, i), head.ljust(EXTENT, b"\0"), disk)
                names.append("%s_rmeta_%d" % (name, i))
            self.hidden("%s_rimage_%d" % (name, i), bytes(legs[i]), disk)
            names.append("%s_rimage_%d" % (name, i))
        text = ["start_extent = 0", "extent_count = %d" % extents, "", 'type = "%s"' % kind, "%s = %d" % ("stripe_count" if kind.startswith("raid0") else "device_count", n)]
        text += ["data_copies = %d" % copies] * (kind == "raid10") + ["stripe_size = %d" % (stripe // SECTOR)] * (kind != "raid1")
        text += ["", "%s = [" % ("raid0_lvs" if kind == "raid0" else "raids"), ",\n".join('"%s"' % x for x in names), "]"]
        self.add(name, b"", extra=[text])

    def pool(self, name, volumes, disk=0, chunk=4096, fanout=252, spare=1, change=None):
        """A thin pool. `volumes` has a name, the bytes and the name of the origin of each volume; a chunk with only zeros has no place, and equal chunks have the same. `change` gets the blocks of the tables before they have their checksums."""
        places, data, blocks = {}, bytearray(), [None]

        def node(leaf, pairs):
            most = 252
            b = struct.pack("<IIQIIII", 0, 2 if leaf else 1, len(blocks), len(pairs), most, 8, 0)
            b += b"".join(struct.pack("<Q", k) for k, _ in pairs).ljust(8 * most, b"\0") + b"".join(struct.pack("<Q", v) for _, v in pairs)
            blocks.append(bytearray(b.ljust(4096, b"\0")))
            return len(blocks) - 1

        def tree(pairs):
            leaf = True
            while True:
                pairs = [(some[0][0] if some else 0, node(leaf, some)) for some in [pairs[i : i + fanout] for i in range(0, max(len(pairs), 1), fanout)]]
                if len(pairs) == 1:
                    return pairs[0][1]
                leaf = False

        roots, texts = [], []
        for number, (volume, content, origin) in enumerate(volumes, 1):
            pairs = []
            for i in range(0, len(content), chunk):
                piece = bytes(content[i : i + chunk]).ljust(chunk, b"\0")
                if any(piece):
                    if piece not in places:
                        places[piece] = len(data) // chunk
                        data += piece
                    pairs.append((i // chunk, places[piece] << 24 | number))
            roots.append((number, tree(pairs)))
            text = ["start_extent = 0", "extent_count = %d" % (len(content) // EXTENT), "", 'type = "thin"', 'thin_pool = "%s"' % name, "transaction_id = %d" % number, "device_id = %d" % number]
            texts.append((volume, [text + (['origin = "%s"' % origin] if origin else [])]))
        top = tree(roots)
        details = tree([])
        head = bytearray(4096)
        struct.pack_into("<QIIQQ", head, 32, 27022010, 2, 1, 1, 0)
        struct.pack_into("<QQIIQ", head, 320, top, details, chunk // SECTOR, 8, len(blocks) + spare)
        blocks[0] = head
        if change:
            change(blocks)
        for i, b in enumerate(blocks):
            struct.pack_into("<I", b, 0, crc32c(b[4:]) ^ (121107 if i else 160774))
        self.hidden(name + "_tmeta", b"".join(blocks) + bytes(4096 * spare), disk)
        self.hidden(name + "_tdata", bytes(data).ljust(EXTENT, b"\0"), disk)
        size = -(-len(data) // EXTENT)
        self.add(name, b"", extra=[["start_extent = 0", "extent_count = %d" % size, "", 'type = "thin-pool"', 'metadata = "%s_tmeta"' % name, 'pool = "%s_tdata"' % name, "transaction_id = 1", "chunk_size = %d" % (chunk // SECTOR), 'discards = "passdown"', "zero_new_blocks = 1"]])
        for volume, segments in texts:
            self.add(volume, b"", extra=segments)

    def snapshot(self, name, origin, now, then, disk=0, chunk=1024, valid=1, spare=1):
        """A snapshot of the old kind of `origin`, which has the bytes `now` and had `then`."""
        per, changed = chunk // 16, [i for i in range(0, len(then), chunk) if now[i : i + chunk] != then[i : i + chunk]]
        out = bytearray(struct.pack("<4sIII", b"SnAp", valid, 1, chunk // SECTOR).ljust(chunk, b"\0"))
        for k in range(len(changed) // per + 1):
            some = changed[k * per : (k + 1) * per]
            at = len(out) // chunk
            out += b"".join(struct.pack("<QQ", c // chunk, at + 1 + i) for i, c in enumerate(some)).ljust(chunk, b"\0")
            for c in some:
                out += then[c : c + chunk].ljust(chunk, b"\0")
        self.hidden(name, bytes(out) + bytes(chunk * spare), disk)
        text = ["start_extent = 0", "extent_count = %d" % (len(now) // EXTENT), "", 'type = "snapshot"', "chunk_size = %d" % (chunk // SECTOR), 'origin = "%s"' % origin, 'cow_store = "%s"' % name]
        self.add("snapshot%d" % len(self.logical), b"", status=("READ", "WRITE", "VISIBLE"), extra=[text])

    def add(self, name, data, *segments, status=("READ", "WRITE", "VISIBLE"), extra=()):
        """A logical volume with these bytes. A segment is (extents, areas, bytes of a stripe), with (number of the disk, extent) for each area. `extra` are segments as text, whose bytes nobody writes."""
        first, texts = 0, []
        for count, areas, *stripe in segments:
            stripe = stripe[0] if stripe else count * EXTENT
            for i in range(count * EXTENT // stripe):
                disk, extent = areas[i % len(areas)]
                at = self.start + extent * EXTENT + i // len(areas) * stripe
                piece = data[first * EXTENT + i * stripe :][:stripe]
                self.disks[disk][at : at + len(piece)] = piece
            texts.append(striped(first, count, [("pv%d" % d, e) for d, e in areas], stripe))
            first += count
        texts += extra
        self.logical.append((name, status, texts))

    def text(self, seqno, logical):
        out = ["%s {" % self.name, 'id = "%s"' % uid("group"), "seqno = %d" % seqno, 'format = "lvm2"', 'status = ["RESIZEABLE", "READ", "WRITE"]', "flags = []", "extent_size = %d" % (EXTENT // SECTOR)]
        out += ["max_lv = 0", "max_pv = 0", "metadata_copies = 0", "", "physical_volumes {"]
        for i, n in enumerate(self.sizes):
            out += ["", "pv%d {" % i, 'id = "%s"' % self.ids[i], 'device = "/dev/vd%s"' % "abcdefgh"[i], "", 'status = ["ALLOCATABLE"]', "flags = []", "dev_size = %d" % (len(self.disks[i]) // SECTOR)]
            out += ["pe_start = %d" % (self.start // SECTOR), "pe_count = %d" % n, "}"]
        out += ["}", ""]
        if logical:
            out += ["logical_volumes {"]
            for name, status, segments in logical:
                out += ["", "%s {" % name, 'id = "%s"' % uid("volume" + "".join(c for c in name if c.isalnum())), "status = [%s]" % ", ".join('"%s"' % s for s in status), "flags = []"]
                out += ["creation_time = %d" % TIME, 'creation_host = "laptop"', "segment_count = %d" % len(segments)]
                for i, s in enumerate(segments):
                    out += ["", "segment%d {" % (i + 1)] + s + ["}"]
                out += ["}"]
            out += ["}", ""]
        out += ["}", "# Generated by fixtures/generators/lvm.py", "", 'contents = "Text Format Volume Group"', "version = 1", "", 'description = "Write from lvcreate -n %s."' % (logical[-1][0] if logical else ""), ""]
        out += ['creation_host = "laptop"', "creation_time = %d" % (TIME + seqno), "", ""]
        return "\n".join(out).encode()

    def label(self, i, texts, at=0):
        """The beginning of a disk, with these texts one behind the other in the ring, from `at` on."""
        disk = self.disks[i]
        head = self.ids[i].replace("-", "").encode() + struct.pack("<QQQQQ", len(disk), self.start, 0, 0, 0) + struct.pack("<QQQQ", AREA, self.ring, 0, 0) + struct.pack("<IIQQ", 2, 1, 0, 0)
        rest = (struct.pack("<I8s", 32, b"LVM2 001") + head).ljust(SECTOR - 20, b"\0")
        disk[SECTOR : 2 * SECTOR] = b"LABELONE" + struct.pack("<QI", 1, crc(rest)) + rest
        room, row = self.ring - SECTOR, b""
        for t in texts:
            for n, b in enumerate(t):
                disk[AREA + SECTOR + (at + n) % room] = b
            row = struct.pack("<QQII", SECTOR + at % room, len(t), crc(t), 0)
            at = (at + len(t) + SECTOR - 1) // SECTOR * SECTOR
        rest = (b" LVM2 x[5A%r0N*>" + struct.pack("<IQQ", 1, AREA, self.ring) + row).ljust(SECTOR - 4, b"\0")
        disk[AREA : AREA + SECTOR] = struct.pack("<I", crc(rest)) + rest

    def write(self, at=0):
        """All disks, with the older texts of the last two changes."""
        texts = [self.text(self.seqno - n, self.logical[: len(self.logical) - n]) for n in (2, 1, 0) if self.seqno > n and len(self.logical) >= n]
        for i in range(len(self.disks)):
            self.label(i, texts, at)
        return [bytes(d) for d in self.disks]


def image(name):
    with open(os.path.join(HERE, "..", "disks", name), "rb") as f:
        return f.read()


def full(data, extents):
    return data.ljust(extents * EXTENT, b"\0")


def contents():
    """What is in `root`, `home` and `fast`."""
    text = json.dumps({"stripes": list(range(2600))}).encode()
    # One more sector, so that the volume is as long as its 12 extents.
    root = bytearray(full(image("fat12.img"), 12))
    struct.pack_into("<H", root, 19, len(root) // SECTOR)
    return {"root": bytes(root), "home": full(image("fat32.img"), 16), "fast": text.ljust(4 * EXTENT)}


def group():
    g, c = Group((21, 14)), contents()
    g.add("root", c["root"], (12, [(0, 0)]))
    g.add("home", c["home"], (10, [(1, 0)]), (6, [(0, 12)]))
    g.add("fast", c["fast"], (4, [(0, 18), (1, 10)], 1024))
    return g


def kinds():
    """The bytes of each volume of `lvm-kinds.img`."""
    c = contents()
    notes = json.dumps({"mirrored": True}).encode().ljust(EXTENT)
    var = b"".join(b"%05d what is here now\n" % i for i in range(700)).ljust(4 * EXTENT, b"\0")
    old = bytearray(var)
    old[100:110] = b"BEFORE IT!"
    old[9000:9010] = b"BEFORE IT!"
    before = bytearray(c["home"])
    at = before.index(b"hello")
    before[at : at + 5] = b"HELLO"
    return {"notes": notes, "five": c["root"], "home": c["home"], "before": bytes(before), "var": var, "old": bytes(old)}


def many(disks=1, sizes=(44,)):
    """The group `box` with all of them, over this number of disks."""
    k = kinds()
    g = Group(sizes, "box", ring=40960, start=45056)
    on = [i % disks for i in range(4)]
    g.raid("notes", k["notes"], "raid1", on[:2])
    g.raid("five", k["five"], "raid5_ls", on, stripe=1024)
    g.pool("pool", [("home", k["home"], None), ("before", k["before"], "home")])
    g.hidden("var", k["var"], 0)
    name, _, segments = g.logical.pop()
    g.logical.append((name, ("READ", "WRITE", "VISIBLE"), segments))
    g.snapshot("old", "var", k["var"], k["old"])
    return g


def main():
    folder = os.path.join(sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, ".."), "disks")
    os.makedirs(folder, exist_ok=True)
    for name, data in zip(("lvm-a.img", "lvm-b.img"), group().write()):
        with open(os.path.join(folder, name), "wb") as f:
            f.write(data)
    with open(os.path.join(folder, "lvm-kinds.img"), "wb") as f:
        f.write(many().write()[0])


if __name__ == "__main__":
    main()
