#!/usr/bin/env python3
"""What a boot loader of Android reads: boot images of all versions, a table of device tree overlays, and the data of verified boot. The first two are the same bytes as those of mkbootimg and mkdtboimg of Android.

    python3 fixtures/generators/android_boot.py [DIR]

No kernel here is one, and the keys and signatures are made-up numbers: nothing can start this, and nothing can verify it.
"""

import gzip
import hashlib
import importlib.util
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


def generator(name):
    spec = importlib.util.spec_from_file_location(name + "_fixtures", os.path.join(HERE, name + ".py"))
    made = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(made)
    return made


def pad(b, n):
    return b + bytes(-len(b) % n)


def released(version, year, month):
    a, b, c = version
    return a << 25 | b << 18 | c << 11 | year - 2000 << 4 | month


SYSTEM = released((11, 0, 2), 2021, 2)


def boot(kernel, ramdisk, second=b"", overlays=b"", dtb=b"", version=2, page=2048, line=b"console=null", board=b"toy", system=SYSTEM, base=0x10000000, old=b"", signature=b""):
    """``old``: device trees of a time without versions, with their size in the place of the version."""
    if version >= 3:
        head = struct.pack("<8s4I16xI1536s", b"ANDROID!", len(kernel), len(ramdisk), system, 1580 + 4 * (version > 3), version, line)
        head += struct.pack("<I", len(signature)) if version > 3 else b""
        return b"".join(pad(b, 4096) for b in (head, kernel, ramdisk, signature))
    parts = [kernel, ramdisk, second] + [overlays] * (version > 0) + [dtb] * (version > 1)
    digest = hashlib.sha1(b"".join(p + struct.pack("<I", len(p)) for p in parts)).digest()
    first, more = line[:511], line[511:]
    head = struct.pack("<8s10I16s512s32s1024s", b"ANDROID!", len(kernel), base + 0x8000, len(ramdisk), base + 0x1000000, len(second), base + 0xF00000, base + 0x100, page, len(old) or version, system, board, first, digest, more)
    if version > 0:
        at = page + sum(len(pad(p, page)) for p in parts[:3])
        head += struct.pack("<IQI", len(overlays), at if overlays else 0, 1648 if version == 1 else 1660)
    if version > 1:
        head += struct.pack("<IQ", len(dtb), base + 0x1F00000)
    return b"".join(pad(b, page) for b in [head] + parts + [old])


def vendor(ramdisks, dtb, config=b"", version=4, page=2048, line=b"androidboot.toy=1", board=b"toy", base=0x10000000):
    """``ramdisks``: (kind, name, numbers of the board, bytes)."""
    rows, at = b"", 0
    for kind, name, ids, data in ramdisks:
        rows += struct.pack("<3I32s16I", len(data), at, kind, name, *ids, *[0] * (16 - len(ids)))
        at += len(data)
    head = struct.pack("<8s5I2048sI16sIIQ", b"VNDRBOOT", version, page, base + 0x8000, base + 0x1000000, at, line, base + 0x100, board, 2112 + 16 * (version > 3), len(dtb), base + 0x1F00000)
    parts = [b"".join(r[3] for r in ramdisks), dtb]
    if version > 3:
        head += struct.pack("<4I", len(rows), len(ramdisks), 108, len(config))
        parts += [rows, config]
    return b"".join(pad(b, page) for b in [head] + parts)


def overlays(trees, version=0, page=2048):
    """``trees``: (bytes, id, revision, other numbers). The same bytes are there once."""
    at, places, data, rows = 32 + 32 * len(trees), {}, b"", b""
    for tree, number, revision, others in trees:
        if tree not in places:
            places[tree] = at + len(data)
            data += tree
        rows += struct.pack(">8I", len(tree), places[tree], number, revision, *others, *[0] * (4 - len(others)))
    return struct.pack(">8I", 0xD7B7AB1E, at + len(data), 32, 32, len(trees), 32, page, version) + rows + data


# Verified boot

KEY = struct.pack(">II", 2048, 0x12345679) + b"".join(hashlib.sha256(b"no key %d" % i).digest() for i in range(16))


def descriptor(tag, body):
    return struct.pack(">QQ", tag, len(pad(body, 8))) + pad(body, 8)


def about(key, value):
    return descriptor(0, struct.pack(">QQ", len(key), len(value)) + key + b"\0" + value + b"\0")


def hashed(name, size, digest, salt=b"salt" * 8, algorithm=b"sha256", flags=0):
    return descriptor(2, struct.pack(">Q32sIIII60x", size, algorithm, len(name), len(salt), len(digest), flags) + name + salt + digest)


def tree(name, size, tree_size, fec_size, digest, salt=b"salt" * 8, algorithm=b"sha256", flags=0):
    return descriptor(1, struct.pack(">IQQQIIIQQ32sIIII60x", 1, size, size, tree_size, 4096, 4096, 2 if fec_size else 0, size + tree_size if fec_size else 0, fec_size, algorithm, len(name), len(salt), len(digest), flags) + name + salt + digest)


def line(text, flags=0):
    return descriptor(3, struct.pack(">II", flags, len(text)) + text)


def chain(name, location, key=KEY):
    return descriptor(4, struct.pack(">III64x", location, len(name), len(key)) + name + key)


def vbmeta(descriptors, algorithm=1, rollback=0, flags=0, location=0, release=b"avbtool 1.2.0", key=KEY):
    data = b"".join(descriptors)
    key = key if algorithm else b""
    behind = pad(data + key, 64)
    where = (0, 32, 32, 256) if algorithm else (0, 0, 0, 0)
    head = struct.pack(">4sIIQQI" + "10Q" + "QII48s80x", b"AVB0", 1, 0, 320 if algorithm else 0, len(behind), algorithm, *where, len(data), len(key), len(data) + len(key), 0, 0, len(data), rollback, flags, location, release)
    if not algorithm:
        return head + behind
    return head + pad(hashlib.sha256(head + behind).digest() + b"no signature at all, but 256 bytes " * 7 + bytes(11), 64) + behind


def partition(image, meta, size=0, behind=b""):
    """``behind`` the image are the tree of hashes and what repairs it. Without a size, the footer follows at once."""
    data = pad(image, 4096) + behind
    foot = struct.pack(">4sIIQQQ28x", b"AVBf", 1, 0, len(image), len(data), len(meta))
    whole = data + pad(meta, 4096)
    return whole.ljust((size or len(whole) + 4096) - 64, b"\0") + foot


KERNEL = (bytes(56) + b"ARM\x64" + b"This is no kernel. ").ljust(3000, b".")
CONFIG = b'androidboot.hardware=toy\nandroidboot.boot_devices="soc/1d84000.ufshc"\n'


def ramdisk(name, data):
    cpio = generator("cpio")
    files = [("init", 0o100755, 1, 1, b"no program\n", (0, 0)), (name, 0o100644, 2, 1, data, (0, 0))]
    return gzip.compress(cpio.fill(cpio.archive("newc", files), 512), 9, mtime=0)


def overlay(name):
    fdt = generator("fdt")
    return fdt.tree(("", {"compatible": fdt.text("test," + name)}, [("fragment@0", {"target-path": fdt.text("/")}, [("__overlay__", {"name": fdt.text(name)}, [])])]))


def fixtures():
    first = ramdisk("pieces.json", b'{"pieces": [1, 2, 3]}')
    trees = overlays([(overlay("one"), 1, 0, ()), (overlay("two"), 2, 5, (7, 8, 9, 10)), (overlay("one"), 3, 0, ())])
    recovery = boot(KERNEL, first, overlays=trees, version=1)
    digest = hashlib.sha256(b"salt" * 8 + recovery).digest()
    everything = [
        about(b"com.android.build.boot.os_version", b"11.0.2"),
        chain(b"vbmeta_system", 2),
        hashed(b"dtbo", len(trees), hashlib.sha256(b"salt" * 8 + trees).digest()),
        tree(b"vendor", 1 << 20, 12288, 8192, bytes(range(32)), flags=2),
        line(b'dm="1 vroot none ro 1,0 2048 verity"', 1),
    ]
    return {
        "boot.img": boot(KERNEL, first, dtb=generator("fdt").board()),
        "recovery.img": partition(recovery, vbmeta([hashed(b"recovery", len(recovery), digest), about(b"empty", b"")], algorithm=0), 20480),
        "vendor_boot.img": vendor([(1, b"", (), ramdisk("first.json", b"[1]")), (2, b"recovery", (1, 0xFF), ramdisk("second.json", b"[2]"))], generator("fdt").board(), CONFIG),
        "dtbo.img": trees,
        "vbmeta.img": vbmeta(everything, rollback=1612137600, flags=1),
    }


def main():
    top = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "boot")
    os.makedirs(top, exist_ok=True)
    for name, data in fixtures().items():
        with open(os.path.join(top, name), "wb") as f:
            f.write(data)


if __name__ == "__main__":
    main()
