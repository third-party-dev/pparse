"""What a boot loader of Android reads: boot images of all versions, tables of device trees, and the data of verified boot. The images are the same bytes as those of mkbootimg and mkdtboimg. Both hosts have to say the same."""

import base64
import gzip
import hashlib
import os
import random
import struct
import unittest
import zlib

from tests import FIXTURES
from tests.test_disks import Disks, generator
from tests.test_hunt_buried import BURY, MISSING

MADE = generator("android_boot")
NOISE = random.Random(8)


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Boot(Disks):
    def entries(self, path, *more):
        """The root, {name: (offset, value, errors)}, and [(area, offset, length)]."""
        root, rows = self.nodes(path, None, *more)
        self.assertEqual([k for k, *_ in rows if k not in ("entry", "area", "node", "property")], [])
        return root, {v["name"]: (s, v, e) for k, s, v, e in rows if k != "area"}, [(v["area"], s[1], s[2]) for k, s, v, _ in rows if k == "area"]

    def bytes_of(self, path, name, driver="android-boot"):
        return self.same("get", "%s#ns+%s:/%s" % (path, driver, name), "--bytes").stdout

    def test_the_fixtures(self):
        for name, data in MADE.fixtures().items():
            path = os.path.join(FIXTURES, "boot", name)
            with open(path, "rb") as f:
                self.assertEqual(f.read(), data, name)
            self.steps_that_save("avb" if name == "vbmeta.img" else "android_boot", path)

    def test_every_version(self):
        kernel, ramdisk, second, overlays, dtb = (NOISE.randbytes(n) for n in (5000, 4096, 100, 2049, 2048))
        line = "androidboot.x=1 " * 45
        for version in range(5):
            for page in (2048, 16384) if version < 3 else (4096,):
                with self.subTest(version=version, page=page):
                    parts = {"kernel": kernel, "ramdisk": ramdisk}
                    if version < 3:
                        parts["second"] = second
                        data = MADE.boot(kernel, ramdisk, second, overlays, dtb, version, page, line.encode())
                    else:
                        data = MADE.boot(kernel, ramdisk, version=version, line=line.encode(), signature=MADE.vbmeta([]) if version == 4 else b"")
                    parts.update({"recovery_dtbo": overlays} if version in (1, 2) else {}, **({"dtb": dtb} if version == 2 else {"boot_signature": MADE.vbmeta([])} if version == 4 else {}))
                    path = self.file(data)
                    root, entries, areas = self.entries(path)
                    self.assertEqual({k: root[k] for k in ("variant", "version", "page_size", "cmdline", "os_version", "os_patch_level")},
                                     {"variant": "boot", "version": version, "page_size": page, "cmdline": line, "os_version": "11.0.2", "os_patch_level": "2021-02"})  # fmt: skip
                    self.assertEqual({n: (v["size"], e) for n, (_, v, e) in entries.items()}, {n: (len(b), []) for n, b in parts.items()})
                    for n, b in parts.items():
                        self.assertEqual(self.bytes_of(path, n), b, n)
                    self.assertEqual(areas, [("header", 0, page)])
                    if version < 3:
                        self.assertEqual((root["board"], root["kernel_addr"], root["ramdisk_addr"], root["second_addr"], root["tags_addr"], root.get("dtb_addr")), ("toy", 0x10008000, 0x11000000, 0x10F00000, 0x10000100, 0x11F00000 if version == 2 else None))

    def test_only_a_ramdisk(self):
        """init_boot.img has no kernel."""
        root, entries, _ = self.entries(self.file(MADE.boot(b"", MADE.ramdisk("a.json", b"[1]"), version=4, system=0)))
        self.assertEqual((list(entries), root["version"], "os_version" in root), (["ramdisk"], 4, False))

    def test_a_vendors_image(self):
        one, two = NOISE.randbytes(3000), NOISE.randbytes(50)
        path = self.file(MADE.vendor([(1, b"", (), one), (3, b"dlkm", (0, 7), two), (9, b"what", (), b"")], b"tree" * 100, MADE.CONFIG))
        root, entries, areas = self.entries(path)
        self.assertEqual((root["variant"], root["version"], root["cmdline"], root["dtb_addr"]), ("vendor_boot", 4, "androidboot.toy=1", 0x11F00000))
        self.assertEqual([entries["vendor_ramdisk0%d" % i][1] for i in range(3)],
                         [{"name": "vendor_ramdisk00", "size": 3000, "type": "platform", "label": ""}, {"name": "vendor_ramdisk01", "size": 50, "type": "dlkm", "label": "dlkm", "board_id": [0, 7]}, {"name": "vendor_ramdisk02", "size": 0, "type": 9, "label": "what"}])  # fmt: skip
        self.assertEqual([self.bytes_of(path, n) for n in ("vendor_ramdisk00", "vendor_ramdisk01", "dtb", "bootconfig")], [one, two, b"tree" * 100, MADE.CONFIG])
        self.assertEqual(areas, [("header", 0, 4096), ("table", 10240, 324)])
        path = self.file(MADE.vendor([(1, b"", (), one)], b"tree" * 100, version=3, page=4096))
        self.assertEqual([self.bytes_of(path, n) for n in ("vendor_ramdisk", "dtb")], [one, b"tree" * 100])

    def test_device_trees(self):
        trees = [MADE.overlay(n) for n in ("one", "two")]
        path = self.file(MADE.overlays([(trees[0], 1, 2, (3, 4, 5, 6)), (trees[1], 7, 8, ()), (trees[0], 9, 0, ())]))
        root, entries, _ = self.entries(path)
        self.assertEqual(root, {"variant": "dtbo", "version": 0, "page_size": 2048})
        self.assertEqual([v for _, v, _ in entries.values()], [{"name": "0", "size": 196, "id": 1, "rev": 2, "custom": [3, 4, 5, 6]}, {"name": "1", "size": 196, "id": 7, "rev": 8}, {"name": "2", "size": 196, "id": 9, "rev": 0}])
        self.assertEqual([self.bytes_of(path, "%d" % i, "android-dtbo") for i in range(3)], [trees[0], trees[1], trees[0]])
        # Version 1 says how each is compressed.
        path = self.file(MADE.overlays([(gzip.compress(trees[0]), 1, 0, (2, 5)), (zlib.compress(trees[1]), 2, 0, (1,)), (b"x", 3, 0, (7,)), (trees[0], 4, 0, (0,))], version=1))
        _, entries, _ = self.entries(path)
        self.assertEqual([(v.get("compression"), v.get("custom"), e) for _, v, e in entries.values()], [("gzip", [5], []), ("zlib", None, []), (7, None, ["it is compressed in a way that is not known"]), (None, None, [])])

    def test_what_vendors_changed(self):
        # The size of device trees in the place of the version, and MediaTek's header in front of a part.
        wrapped = b"\x88\x16\x88\x58" + struct.pack("<I32s", 100, b"KERNEL").ljust(508, b"\xff") + b"k" * 100
        path = self.file(MADE.boot(wrapped, b"r" * 50, old=b"QCDT" + bytes(5000)))
        root, entries, _ = self.entries(path)
        self.assertEqual(("version" in root, entries["kernel"][1], entries["dt"][1]["size"]), (False, {"name": "kernel", "size": 612, "wrapper": "mediatek"}, 5004))
        self.assertIn(b"has a version that is not known", self.same("parse", path, "--dump", "json").stdout)
        # Samsung's word at the end.
        path = self.file(MADE.boot(b"k" * 10, b"r" * 10) + b"SEANDROIDENFORCE")
        self.assertEqual(sorted(self.entries(path)[1]), ["kernel", "ramdisk"])

    def test_verified_boot(self):
        path = os.path.join(FIXTURES, "boot", "vbmeta.img")
        root, nodes, areas = self.entries(path)
        shown = lambda b: base64.urlsafe_b64encode(b).rstrip(b"=").decode()
        key = shown(hashlib.sha1(MADE.KEY).digest())
        self.assertEqual(root["key_sha1"], key)
        self.assertEqual({k: v for k, v in root.items() if k != "key_sha1"}, {"variant": "vbmeta", "version": "1.0", "algorithm": "SHA256_RSA2048", "rollback_index": 1612137600, "rollback_index_location": 0, "release": "avbtool 1.2.0", "flags": ["hashtree_disabled"], "key_bits": 2048})
        self.assertEqual(areas, [("header", 0, 256), ("signature", 288, 256), ("key", 1808, 520)])
        self.assertEqual({n: v.get("type", v.get("text")) for n, (_, v, _) in nodes.items()}, {"com.android.build.boot.os_version": "11.0.2", "vbmeta_system": "chain", "dtbo": "hash", "vendor": "hashtree", "cmdline": "cmdline"})
        self.assertEqual(nodes["vbmeta_system"][1]["key_sha1"], key)
        self.assertEqual(nodes["dtbo"][1]["digest"], shown(hashlib.sha256(b"salt" * 8 + MADE.fixtures()["dtbo.img"]).digest()))
        tree = nodes["vendor"][1]
        self.assertEqual([tree[k] for k in ("size", "tree_offset", "tree_size", "fec_roots", "fec_offset", "fec_size", "flags", "verity_version", "data_block_size", "hash_block_size")], [1 << 20, 1 << 20, 12288, 2, (1 << 20) + 12288, 8192, ["check_at_most_once"], 1, 4096, 4096])

    def test_a_partition(self):
        """The file system in front, then what verifies and repairs it, then the description and the footer."""
        with open(os.path.join(FIXTURES, "disks", "erofs.img"), "rb") as f:
            image = f.read()
        hashes, repair = NOISE.randbytes(4096), NOISE.randbytes(8192)
        meta = MADE.vbmeta([MADE.tree(b"system", len(image), 4096, 8192, bytes(32)), MADE.about(b"a.b", b"\xff\0")])
        for size in (0, 1 << 18):
            path = self.file(MADE.partition(image, meta, size, hashes + repair))
            end = os.path.getsize(path)
            root, entries, areas = self.entries(path, "--parser", "avb")
            self.assertEqual(root, {"variant": "partition", "version": "1.0", "size": len(image), "vbmeta_offset": len(image) + 12288, "vbmeta_size": len(meta)})
            self.assertEqual(areas, [("hash_tree", len(image), 4096), ("fec", len(image) + 4096, 8192), ("footer", end - 64, 64)])
            self.assertEqual([self.bytes_of(path, n, "avb") for n in ("image", "vbmeta")], [image, meta])
            self.assertEqual(self.same("get", path + "#ns+avb:/image#ns+erofs:/pieces.json", "--bytes").stdout, self.same("get", path + "#ns+erofs:/pieces.json", "--bytes").stdout)
        # A footer whose places are wrong.
        data = MADE.partition(image, meta, 0, hashes + repair)
        for at, value, want in ((-52, 1 << 40, "the footer has places outside of the partition"), (-44, 4096, "the footer has places outside of the partition"), (-44, len(image) + 4096, "the description that the footer names isn't there")):
            b = bytearray(data)
            struct.pack_into(">Q", b, len(b) + at, value)
            self.assertIn(want.encode(), self.same("parse", self.file(bytes(b)), "--parser", "avb", "--dump", "json").stdout)
        self.assertIn(b"there is no footer of verified boot at the end", self.same("parse", self.file(image), "--parser", "avb", "--dump", "json").stdout)

    def test_damaged_descriptors(self):
        good = MADE.hashed(b"boot", 5, bytes(32))
        long = good[:56] + struct.pack(">I", 1 << 30) + good[60:]
        for bad, want in ((struct.pack(">QQ", 2, 1 << 60), []), (struct.pack(">QQ", 2, 12) + bytes(12), []), (long, ["0"]), (MADE.descriptor(77, b"new"), ["0"])):
            path = self.file(MADE.vbmeta([bad, good], algorithm=0))
            _, nodes, _ = self.entries(path)
            self.assertEqual(sorted(set(nodes) - {"boot"}), want)
            self.assertEqual(b"a descriptor is damaged" in self.same("parse", path, "--dump", "json").stdout, bad[:8] != struct.pack(">Q", 77))

    def test_what_is_none(self):
        boot, meta, trees = MADE.boot(b"k", b"r"), MADE.vbmeta([]), MADE.overlays([(b"x", 0, 0, ())])
        for data, at, form, value in (
            (boot, 36, "<I", 3000), (boot, 36, "<I", 0), (MADE.boot(b"k", b"r", version=3), 24, "<I", 1), (MADE.boot(b"", b"", version=3), 0, "B", 0x41), (MADE.vendor([], b""), 12, "<I", 5), (MADE.vendor([], b""), 8, "<I", 2),
            (trees, 12, ">I", 8), (trees, 16, ">I", 1 << 30), (meta, 12, ">Q", 33), (meta, 40, ">Q", 1 << 63), (meta, 200, "B", 1),
        ):  # fmt: skip
            b = bytearray(data)
            struct.pack_into(form, b, at, value)
            for word in (b'"variant"', b'"cmdline"'):
                self.assertNotIn(word, self.same("parse", self.file(bytes(b)), "--dump", "json").stdout, (at, value))

    def test_damaged_files(self):
        """Any bytes changed: an answer, the same from both hosts."""
        r = random.Random(9)
        for name, whole in MADE.fixtures().items():
            for _ in range(8):
                b = bytearray(whole)
                for _ in range(3):
                    at = r.choice((r.randrange(len(b)), r.randrange(64), r.randrange(min(len(b), 2500))))
                    b[at] = r.choice((0, 255, r.randrange(256)))
                self.same("parse", self.file(bytes(b)), "--dump", "json")
            b[-64:] = struct.pack(">4sIIQQQ28x", b"AVBf", 1, 0, *(r.choice((r.randrange(len(b)), r.randrange(1 << 64))) for _ in range(3)))
            self.same("parse", self.file(bytes(b)), "--parser", "avb", "--dump", "json")

    def test_a_hunt(self):
        noise = NOISE.randbytes(3001)
        for name, parser, length in (("boot.img", "android_boot", 10240), ("vendor_boot.img", "android_boot", 12288), ("dtbo.img", "android_boot", 520), ("vbmeta.img", "avb", 2368)):
            whole = MADE.fixtures()[name]
            said = self.reports(self.file(noise + whole + noise))
            self.assertRegex(said, r"@3001 +%s, sure, %d bytes" % (parser, length), name)
            if name == "boot.img":
                self.assertRegex(said, r"pieces.json +json, sure")
            if name != "dtbo.img":
                # In one of device trees, the first tree is found instead.
                self.assertRegex(self.reports(self.file(noise + whole[: length - 700])), r"@3001 +%s, .*cut" % parser, name)
        # The place of the footer says nothing about where the partition begins, so it is found by itself.
        said = self.reports(self.file(noise + MADE.fixtures()["recovery.img"] + noise))
        self.assertRegex(said, r"@3001 +android_boot, sure, 10240 bytes(?s:.*)@15289 +avb, sure, 512 bytes(?s:.*)@23417 +avb, sure, 64 bytes")
        # The mark is in the boot loader as well.
        self.assertNotIn("android_boot", self.reports(self.file(noise + b"ANDROID!\0VNDRBOOT\0not a boot image" + noise)))


if __name__ == "__main__":
    unittest.main()
