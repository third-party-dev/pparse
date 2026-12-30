"""What U-Boot leaves on a chip: legacy images beside mkimage and dumpimage, environments beside mkenvimage and fw_printenv, and partitions of flash chips by mtdparts and device trees. Both hosts have to say the same."""

import gzip
import os
import random
import re
import shutil
import struct
import subprocess
import unittest
import zipfile
import zlib

from tests import FIXTURES
from tests.test_disks import Disks, generator
from tests.test_hunt_buried import BURY, MISSING

MADE, FDT = generator("uboot"), generator("fdt")
MKIMAGE, DUMPIMAGE, MKENV, PRINTENV = map(shutil.which, ("mkimage", "dumpimage", "mkenvimage", "fw_printenv"))


class Uboot(Disks):
    def run_tool(self, *args, **more):
        r = subprocess.run(args, capture_output=True, cwd=self.dir, **more)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Images(Uboot):
    def test_the_fixtures(self):
        for name, data in (("multi.uimage", MADE.multi()), ("env.bin", MADE.env(MADE.NEW, 1024)), ("nor.bin", MADE.chip()), ("esp32.bin", MADE.esp32())):
            with open(os.path.join(FIXTURES, "flash", name), "rb") as f:
                self.assertEqual(f.read(), data)
        self.steps_that_save("uimage", os.path.join(FIXTURES, "flash", "multi.uimage"))
        self.steps_that_save("uboot_env", os.path.join(FIXTURES, "flash", "env.bin"))
        self.steps_that_save("mtd", os.path.join(FIXTURES, "flash", "nor.bin"))
        self.steps_that_save("mtd", os.path.join(FIXTURES, "flash", "esp32.bin"))
        root, rows = self.nodes(os.path.join(FIXTURES, "flash", "multi.uimage"))
        self.assertEqual(root, {"name": "Three parts", "type": "multi", "arch": "arm", "os": "linux", "compression": "gzip", "load": 0x80008000, "entry": 0x80008000, "crtime": MADE.TIME, "size": 740})
        self.assertEqual([(k, v.get("area", v.get("name")), n, e) for k, _, (_, n), v, e in ((k, 0, (o, n), v, e) for k, (_, o, n), v, e in rows)],
                         [("area", "header", 64, []), ("area", "table", 16, []), ("entry", "0", 63, []), ("entry", "1", 21, []), ("entry", "2", 636, []), ("area", "data", 740, [])])  # fmt: skip

    @unittest.skipUnless(MKIMAGE and DUMPIMAGE, "no mkimage or dumpimage")
    def test_as_mkimage_writes_it(self):
        r = random.Random(1)
        data = {"a": gzip.compress(r.randbytes(5000)), "b": b"echo hello\n", "c": r.randbytes(4097)}
        for n, b in data.items():
            self.file(b, n)
        for kind, names in (("kernel", "a"), ("multi", "abc"), ("multi", "b"), ("script", "b"), ("ramdisk", "c"), ("firmware", "c")):
            with self.subTest(kind=kind, names=names):
                self.run_tool(MKIMAGE, "-A", "mips", "-O", "linux", "-T", kind, "-C", "gzip", "-a", "0x80000000", "-e", "0x80000400", "-n", "Test 1", "-d", ":".join(names), "out.img")
                path = os.path.join(self.dir, "out.img")
                root, rows = self.nodes(path, "entry")
                self.assertEqual([root[k] for k in ("name", "type", "arch", "os", "compression", "load", "entry", "size")], ["Test 1", kind, "mips", "linux", "gzip", 0x80000000, 0x80000400, os.path.getsize(path) - 64])
                self.assertEqual([(v["name"], v["size"], e) for *_, v, e in rows], [(str(i), len(data[n]), []) for i, n in enumerate(names)])
                for i, n in enumerate(names):
                    self.assertEqual(self.same("get", "%s#ns+uimage:/%d" % (path, i), "--bytes").stdout, data[n])
                    self.run_tool(DUMPIMAGE, "-T", kind, "-p", str(i), "-o", "part", "out.img")
                    with open(os.path.join(self.dir, "part"), "rb") as f:
                        # Of a script, dumpimage gives the table, too.
                        self.assertEqual(f.read()[8 if kind == "script" else 0 :], data[n])

    @unittest.skipUnless(MKIMAGE, "no mkimage")
    def test_all_names(self):
        self.file(b"x" * 100, "a")
        # The number of each name is that of mkimage.
        for option, key in (("-A", "arch"), ("-O", "os"), ("-C", "compression"), ("-T", "type")):
            said = subprocess.run([MKIMAGE, option, "list"], capture_output=True, text=True).stderr
            names = re.findall(r"^\t(\S+) ", said, re.M)
            self.assertGreater(len(names), 5, said)
            # fdt_legacy is written as flat_dt.
            for name in set(names) - {"invalid", "Invalid", "fdt_legacy"}:
                options = {"-A": "arm", "-O": "linux", "-T": "kernel", "-C": "none", option: name}
                r = subprocess.run([MKIMAGE, *(x for o in options.items() for x in o), "-n", "x", "-d", "a", "out.img"], capture_output=True, cwd=self.dir)
                path = os.path.join(self.dir, "out.img")
                if r.returncode or not os.path.exists(path):
                    continue  # a type with a format of its own
                with open(path, "rb") as f:
                    if f.read(4) != b"\x27\x05\x19\x56":
                        continue
                with self.subTest(option=option, name=name):
                    self.assertEqual(self.nodes(path)[0][key], name)
                os.remove(path)

    def test_damaged(self):
        good = MADE.image([b"abc" * 100])
        cases = {
            "the checksum of the header is wrong": good[:40] + b"!" + good[41:],
            "its checksum is wrong": good[:80] + b"!" + good[81:],
            "the file ends before the image does": good[:-1],
            "its parts are longer than the image": self.multi(struct.pack(">3I", 1000, 1 << 31, 0)),
        }
        cases["it has more parts than are read"] = self.multi(struct.pack(">I", 1) * 1000 + bytes(4000))
        for message, data in cases.items():
            self.assertIn(message, self.same("parse", self.file(data)).stdout.decode(), message)
        self.assertIn(b"longer than the image", self.same("parse", self.file(self.multi(struct.pack(">I", 1) * 9))).stdout)
        r = random.Random(2)
        whole = MADE.multi()
        for _ in range(20):
            b = bytearray(whole)
            b[r.randrange(64, 80)] = r.randrange(256)
            b[r.randrange(4, 64)] = r.randrange(256)
            self.same("parse", self.file(b), "--parser", "uimage")

    def multi(self, data):
        head = lambda crc: struct.pack(">7I4B32s", 0x27051956, crc, 0, len(data), 0, 0, zlib.crc32(data), 5, 2, 4, 0, b"x")
        return head(zlib.crc32(head(0))) + data

    def test_hunted(self):
        noise = random.Random(3).randbytes(3001)
        whole = MADE.multi()
        said = self.reports(self.file(noise + whole + noise), "--as", "list")
        self.assertIn("3001\t%d\tuimage\tsure\texact\theader,checksum" % len(whole), said)
        self.assertRegex(self.reports(self.file(noise + whole[:500])), r"@3001 +uimage, likely, 500 bytes, end claimed, cut")


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Environments(Uboot):
    def variables(self, path, *more):
        root, rows = self.nodes(path, "property", *more)
        return root, {v["name"]: v["text"] for *_, v, _ in rows}

    @unittest.skipUnless(MKENV, "no mkenvimage")
    def test_as_mkenvimage_writes_it(self):
        self.file("".join("%s=%s\n" % kv for kv in MADE.NEW.items()).encode(), "a.txt")
        for size in (0x400, 0x1000, 0x3000, 0x20000, 0x40000):
            for more in ([], ["-r"], ["-b"], ["-p", "0"], ["-r", "-p", "0x55"]):
                with self.subTest(size=size, more=more):
                    self.run_tool(MKENV, "-s", str(size), *more, "-o", "out.env", "a.txt")
                    path = os.path.join(self.dir, "out.env")
                    root, have = self.variables(path)
                    self.assertEqual((root["size"], root["variant"], have), (size, "redundant" if "-r" in more else "single", MADE.NEW))
                    if size in (0x3000, 0x40000):
                        with open(path, "rb") as f:
                            data = f.read()
                        said = self.reports(self.file(b"\xff" * 777 + data + b"\xa5\x5a" * 300), "--as", "list")
                        self.assertRegex(said, r"(?m)^777\t%d\tuboot_env\tsure\texact\tchecksum,texts" % size)

    @unittest.skipUnless(PRINTENV, "no fw_printenv")
    def test_the_current_one_of_two(self):
        old, new = {**MADE.OLD, "only": "here"}, MADE.NEW
        size = 4096
        for flags in ((1, 0), (0, 1), (5, 6), (255, 0), (0, 255), (3, 3)):
            for block in (4096, 65536):
                with self.subTest(flags=flags, block=block):
                    a, b = (MADE.env(v, size, flag=f) for v, f in zip((old, new), flags))
                    path = self.file(a.ljust(block, b"\xff") + b.ljust(block, b"\xff"), "a.env")
                    self.file(b"%s 0x0 0x%x\n%s 0x%x 0x%x\n" % (path.encode(), size, path.encode(), block, size), "env.config")
                    said = dict(line.split("=", 1) for line in self.run_tool(PRINTENV, "-c", "env.config").decode().splitlines())
                    root, have = self.variables(path)
                    self.assertEqual({k: v for k, v in have.items() if not k.startswith("[old]/")}, said)
                    self.assertEqual((root["copies"], root["current"]), (2, 0 if said["bootdelay"] == "3" else 1))
                    self.assertEqual("[old]/bootdelay" in have and "[old]/bootcmd" not in have, True)
                    found = self.reports(self.file(b"\0" * 65536 + a.ljust(block, b"\xff") + b, "b.img"), "--as", "list")
                    self.assertIn("65536\t%d\tuboot_env\tsure\texact\tchecksum,copies" % (block + size), found)

    def test_other_forms(self):
        r = random.Random(4)
        for what, data in {
            "older texts behind the end": MADE.env(MADE.NEW, 8192, behind=b"bootcmd=old\0" + r.randbytes(3000)),
            "a flag too": MADE.env(MADE.NEW, 65536, flag=7, behind=r.randbytes(300)),
            "big endian": MADE.env(MADE.NEW, 4096, big=True),
            "an odd size": MADE.env(MADE.NEW, 5003),
        }.items():
            with self.subTest(what):
                self.assertEqual(self.variables(self.file(data))[1], MADE.NEW)
                if what != "an odd size":
                    said = self.reports(self.file(b"\xff" * 1536 + data + b"\xff" * 4096, "b.img"), "--as", "list")
                    self.assertRegex(said, r"(?m)^1536\t%d\tuboot_env\tsure" % len(data))
        # A checksum that looks like a text.
        for i in range(3000):
            data = MADE.env({**MADE.NEW, "z": str(i)}, 4096)
            if all(32 < c < 127 for c in data[:3]):
                break
        for before in (b"\xff" * 1000, b"abc " * 768, b"\0" * 512 * 5):
            said = self.reports(self.file(before + data + b"\xff" * 1000), "--as", "list")
            self.assertRegex(said, r"(?m)^%d\t4096\tuboot_env\tsure" % len(before))

    def test_what_is_none(self):
        good = MADE.env(MADE.NEW)
        for data in (good[:100] + b"!" + good[101:], good[4:], good[:300], b"bootcmd=" * 4000, b"\0\0\0\0boot" + bytes(5000), b"\xffbootcmd=a\0" * 3000):
            self.assertNotIn("uboot_env", self.reports(self.file(data)))
            self.assertIn(b"no environment whose checksum is right", self.same("parse", self.file(data), "--parser", "uboot_env").stdout)
        self.same("parse", self.file(b""), "--parser", "uboot_env")


@unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
class Chips(Uboot):
    def parts(self, data):
        root, rows = self.nodes(self.file(data, "chip.bin"), None, "--parser", "mtd")
        return root, [(v["name"], at[1], at[2]) for k, at, v, _ in rows if k == "entry"], [v for _, _, v, _ in rows if v.get("area") == "table"]

    def test_mtdparts(self):
        root, parts, tables = self.parts(MADE.chip())
        self.assertEqual(root, {"source": "mtdparts", "device": "spi0.0", "size": 40960, "parts": 5, "loaders": ["U-Boot 2024.01 (May 01 2024 - 12:50:30 +0000)"]})
        self.assertEqual(parts, [("u-boot", 0, 4096), ("env", 4096, 8192), ("kernel", 12288, 8192), ("dtb", 20480, 4096), ("data", 24576, 16384)])
        self.assertEqual([(t["fits"], t["used"]) for t in tables], [(True, True)])
        path = os.path.join(self.dir, "chip.bin")
        self.assertEqual(self.same("get", path + "#dev+mtd:/?id.name=kernel#ns+uimage:/0#dat+gzip:/", "--bytes").stdout, b"This is where a kernel would be.\n" * 40)
        self.assertEqual(self.same("get", path + "#dev+mtd:/?id.index=1#ns+uboot-env:/bootdelay", "--bytes").stdout, b"1")
        said = self.reports(path)
        self.assertRegex(said, r"mtd, sure\n +env +uboot_env, sure\n +kernel +uimage, sure\n +0 +gzip, sure\n +dtb +fdt, sure\n +data +json, sure")

    def test_what_the_text_can_say(self):
        four = [("a", 0, 4096), ("b", 4096, 36864)]
        for text, want in {
            "4k(a),36k(b)": four,
            "4096(a),0x9000(b)": four,
            "4K(a)ro,-(b)": four,
            "36k@4k(b),4k@0(a)lk": four[::-1],
            "4k(a),36k": [("a", 0, 4096), ("Partition_1", 4096, 36864)],
            "8k(a)": [("a", 0, 8192)],
            "0x1000(a),4k@0x8000(z)": [("a", 0, 4096), ("z", 32768, 4096)],
        }.items():
            with self.subTest(text):
                root, parts, _ = self.parts(MADE.chip(text))
                self.assertEqual(parts, want)
        root, parts, tables = self.parts(MADE.chip("1m(big);other:x:4k(a),-(b)"))
        self.assertEqual((root["device"], parts, [t["fits"] for t in tables]), ("other:x", four, [False, True]))

    def test_what_does_not_fit(self):
        for text in ("1m(big),-(rest)", "40k(all),-(rest)", "3k(a),-(b)", "4k(a),0(b)", "99999999999999999999k(a)", "0xffffffffffffffff(a),4k(b)", "4k@0xfffffffffffff000(a),-(b)"):
            with self.subTest(text):
                path = self.file(MADE.chip(text))
                self.assertRegex(self.same("parse", path, "--parser", "mtd").stdout.decode(), "doesn't fit these bytes|nothing says how it is divided")
                said = self.reports(path)
                self.assertNotIn("mtd,", said)
                self.assertIn("uboot_env, sure", said)
        for data in (b"", b"mtdparts=", b"mtdparts=a:", b"mtdparts=a:4k(" * 100, bytes(5000), b"fixed-partitions\0" * 300):
            self.same("parse", self.file(data), "--parser", "mtd")

    def test_a_device_tree(self):
        cells = MADE.generator("fdt").cells
        for wide in (1, 2):
            reg = lambda *n: cells(*n) if wide == 1 else struct.pack(">%dQ" % len(n), *n)
            nodes = [
                ("partition@0", {"label": FDT.text("loader"), "reg": reg(0, 0x4000), "read-only": b""}, []),
                ("partition@4000", {"reg": reg(0x4000, 0x4000)}, [("nvmem-layout", {"reg": reg(1, 2)}, [])]),
                ("partition@8000", {"reg": reg(0x8000, 0x8000), "label": FDT.text("data")}, []),
            ]
            node = ("partitions", {"compatible": FDT.text("fixed-partitions"), "#address-cells": cells(wide), "#size-cells": cells(wide)}, nodes)
            tree = FDT.tree(("", {"model": FDT.text("x")}, [("flash@0", {"compatible": FDT.text("jedec,spi-nor")}, [node])]))
            chip = bytes(0x4000) + tree.ljust(0x4000, b"\xff") + MADE.multi().ljust(0x8000, b"\xff")
            root, parts, tables = self.parts(chip)
            self.assertEqual((root["source"], parts), ("fixed-partitions", [("loader", 0, 0x4000), ("partition@4000", 0x4000, 0x4000), ("data", 0x8000, 0x8000)]))
            self.assertRegex(self.reports(os.path.join(self.dir, "chip.bin")), r"mtd, sure\n +partition@4000 +fdt, sure\n +data +uimage, sure")
            for n in range(0x4000, 0x4000 + len(tree), 23):
                b = bytearray(chip)
                b[n] ^= 3
                self.same("parse", self.file(b), "--parser", "mtd")

    def test_rockchip(self):
        """Its texts count in sectors."""
        text = "0x8@0x0(a),0x8@0x8(b),-@0x10(c)"
        data = MADE.chip().replace(b"mtdparts=spi0.0:" + MADE.PARTS.encode(), b"mtdparts=rk29xxnand:" + text.encode().ljust(len(MADE.PARTS) - 4))
        self.assertEqual(self.parts(data)[1], [("a", 0, 4096), ("b", 4096, 4096), ("c", 8192, 32768)])

    def test_tables(self):
        noise = random.Random(6).randbytes(3001)
        for source, data, want in (
            ("esp32", MADE.esp32(), [("nvs", 0x9000, 0x1000), ("phy_init", 0xA000, 0x1000), ("factory", 0xB000, 0x1000), ("model", 0xC000, 0x2000)]),
            ("qualcomm", MADE.qualcomm(), [("0:SBL1", 0, 0x10000), ("0:MIBIB", 0x10000, 0x20000), ("0:HLOS", 0x30000, 0x10000), ("rootfs", 0x40000, 0x10000)]),
            ("qualcomm", MADE.qualcomm(0x20000, page=0x1000), [("0:SBL1", 0, 0x20000), ("0:MIBIB", 0x20000, 0x40000), ("0:HLOS", 0x60000, 0x20000), ("rootfs", 0x80000, 0x20000)]),
            ("qualcomm", MADE.qualcomm(rest=True), [("0:SBL1", 0, 0x10000), ("0:MIBIB", 0x10000, 0x20000), ("0:HLOS", 0x30000, 0x10000), ("rootfs", 0x40000, 0x10000)]),
            *(("redboot", MADE.redboot(big, base), [("RedBoot", 0, 0x4000), ("linux", 0x4000, 0x4000), ("data", 0x8000, 0x4000), ("FIS directory", 0xC000, 0x4000)]) for big in (True, False) for base in (0, 0x50000000, 0xBFC00000)),
        ):
            with self.subTest(source, size=len(data)):
                root, parts, tables = self.parts(data)
                self.assertEqual((root["source"], parts, tables[0]["fits"]), (source, want, True))
                path = os.path.join(self.dir, "chip.bin")
                said = self.reports(path)
                self.assertRegex(said, r"chip.bin +mtd \(%s\), sure" % source)
                self.assertRegex(said, r"\n +(model|data|rootfs) +json, sure")
                for behind in (b"", noise):
                    said = self.reports(self.file(noise + data + behind), "--as", "list")
                    self.assertRegex(said, r"(?m)^3001\t%d\tmtd\tsure\t" % (len(data) + (len(behind) if data == MADE.qualcomm(rest=True) else 0)))
                cut = self.file(data[: len(data) - 0x1000 if source == "esp32" else len(data) * 3 // 4 + 100])
                if source != "redboot":
                    self.assertIn(b"the disk ends before this part does", self.same("parse", cut, "--parser", "mtd").stdout)
                    self.assertRegex(self.reports(cut), r"mtd \(%s\), likely, end claimed, cut" % source)

    def test_a_chip_that_begins_with_its_environment(self):
        """The environment says how all of the chip is divided, and is only its first part, also in an archive."""
        parts = "4k(env),8k(old),-(data)"
        chip = MADE.env({"bootcmd": "bootm", "mtdparts": "mtdparts=spi0.0:" + parts}) + b"\xff" * 8192 + b'{"model": [1, 2, 3]}\n'.ljust(16384, b"\xff")
        path = self.file(chip, "chip.bin")
        self.assertRegex(self.reports(path), r"chip.bin +mtd, sure\n +env +uboot_env, sure\n +data +json, sure")
        with zipfile.ZipFile(os.path.join(self.dir, "chip.zip"), "w", zipfile.ZIP_DEFLATED) as z:
            z.write(path, "chip.bin")
        self.assertRegex(self.reports(os.path.join(self.dir, "chip.zip")), r"mtd, sure[^\n]*\n +env +uboot_env, sure\n +data +json, sure")
        self.assertNotIn(b"uboot_env", self.same("parse", path, "--dump", "json").stdout)
        self.assertIn(b"redundant", self.same("parse", self.file(MADE.env(MADE.NEW, flag=1).ljust(65536, b"\xff") + MADE.env(MADE.OLD, flag=0).ljust(65536, b"\xff")), "--dump", "json").stdout)

    def test_the_fields_of_a_table(self):
        path = os.path.join(FIXTURES, "flash", "esp32.bin")
        _, rows = self.nodes(path, "entry", "--parser", "mtd")
        self.assertEqual([v for *_, v, _ in rows], [{"index": 0, "name": "nvs", "type": "nvs"}, {"index": 1, "name": "phy_init", "type": "phy"}, {"index": 2, "name": "factory", "type": "factory"},
                                                     {"index": 3, "name": "model", "read_only": True, "encrypted": True, "type": [1, 64]}])  # fmt: skip
        # The boot loader says that the chip has 2 MiB: what is behind the last part is a gap.
        data = MADE.esp32(1)
        said = self.reports(self.file(b"\0" * 5000 + data + b"\xff" * (2 << 20)), "--as", "list")
        self.assertIn("5000\t%d\tmtd\tsure" % (2 << 20), said)
        # With the table at another place, and without a boot loader.
        moved = data[:0x1000] + b"\xff" * 0x1000 + data[0x2000:]
        self.assertEqual(self.parts(moved)[0]["source"], "esp32")
        self.assertIn("5000\t%d\tmtd\tsure" % 0xE000, self.reports(self.file(b"\0" * 5000 + moved + b"\0" * 999), "--as", "list"))

    def test_damaged_tables(self):
        r = random.Random(7)
        for data, (low, high) in ((MADE.esp32(), (0x8000, 0x80A0)), (MADE.qualcomm(), (0x10800, 0x10880)), (MADE.redboot(), (0xC000, 0xC500))):
            for _ in range(5):
                b = bytearray(data)
                for _ in range(3):
                    b[r.randrange(low, high)] = r.randrange(256)
                self.same("parse", self.file(b), "--parser", "mtd")
                self.reports(self.file(b))

    def test_a_part_that_is_all(self):
        """Its table is in it, so it would be found in itself without an end."""
        data = bytearray(MADE.qualcomm())
        data[0x10800 + 16 + 20 : 0x10800 + 16 + 24] = b"\xff" * 3 + b"\0"
        self.assertRegex(self.reports(self.file(data)), r"mtd \(qualcomm\)")

    def test_the_program(self):
        """Its version is only a hint."""
        said = self.reports(self.file(random.Random(5).randbytes(5000) + b"U-Boot 2023.07-rc1 (Jul 04 2023)\0" + bytes(300)))
        self.assertRegex(said, r"@5000 +u-boot")


if __name__ == "__main__":
    unittest.main()
