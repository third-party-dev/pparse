"""YAFFS2 as a chip looks after a while, for each size of a page, with and without the spare bytes; and dumps with spare bytes of anything else. Both hosts have to say the same."""

import os
import random
import subprocess
import unittest

from tests import FIXTURES
from tests.test_disks import generator
from tests.test_jffs2 import Jffs2 as Base
from tests.test_truncation import registry
from thirdparty.pparse import cbor
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store

MADE = generator("yaffs2")
FLASH = os.path.join(FIXTURES, "flash")
PATH = os.path.join(FLASH, "used.yaffs2")
CHIP = os.path.join(FLASH, "chip.nand")
OTHERS = {"docs", "link", "docs/second", "docs/null"}
SIZES = ((2048, 64), (2048, 128), (4096, 128), (4096, 218), (4096, 224), (4096, 256), (8192, 256), (8192, 436), (8192, 448), (8192, 640), (8192, 744), (16384, 1280))
DAMAGED = "some pages have damaged tags, and what is in them is missing, or older"
NO_SPARE = "the spare bytes of the pages are missing, so nobody knows which bytes belong to which file"
NO_PAGE = "no size of a page fits, so nobody knows where the spare bytes are"


def bare(data, page, spare):
    return b"".join(data[i : i + page] for i in range(0, len(data), page + spare))


class Flash(Base):
    PARSER = "yaffs2"

    def data(self, path, parser="yaffs2"):
        reg = registry()
        plugins, _ = reg.plugin_set()
        store, sources = Store(), SourceSet()
        driver = Driver(store, plugins, sources, ScanPolicy(), Config())
        span = cbor.Span(sources.add_file(store, path), 0, os.path.getsize(path))
        root, _ = reg.scanner().open(driver, reg.scanner().match_for(parser), span, None)
        out = {}
        for c in store.children(root):
            n = store.node(c)
            v = dict(n.value.pairs) if n.kind == "entry" else {}
            if v.get("typeflag") == "regular" or "index" in v:
                s = n.span or next((store.node(d).span for d in store.children(c)), None)
                out[v.get("name", v.get("index"))] = s and driver.read_range(s)
        return out


# Only what helps the tests is taken from there.
for name in [n for n in dir(Base) if n.startswith("test_")]:
    setattr(Flash, name, None)
del Base


class Yaffs2(Flash):
    def test_the_fixture(self):
        with open(PATH, "rb") as f:
            self.assertEqual(f.read(), MADE.used())
        self.steps_that_save("yaffs2", PATH)
        root, files = self.clean(PATH)
        self.assertEqual(root, {"variant": "yaffs2", "byte_order": "little", "page_size": 2048, "spare_size": 64, "tags": 2, "pages": 34, "damaged": 0})
        self.assertEqual(set(files), {*MADE.FILES, *OTHERS})
        self.assertEqual(self.data(PATH), MADE.FILES)
        v = files["hello.txt"][0]
        self.assertEqual([v[k] for k in ("mode", "uid", "gid", "mtime")], [0o640, 1000, 100, MADE.NOW])
        self.assertEqual((files["docs/null"][0]["rdev"], files["link"][0]["linkname"]), ([1, 3], "docs/model.json"))
        self.assertEqual([files["docs/second"][0][k] for k in ("typeflag", "linkname", "link", "target")], ["hardlink", "hello.txt", "hard", "hello.txt"])
        for n in ("docs/changed.txt", "docs/shorter.txt", "docs/holes", "docs/deleted.txt"):
            self.assertEqual(self.same("get", "%s#ns+yaffs2:/%s" % (PATH, n), "--bytes").stdout, MADE.FILES.get(n, b"gone\n"))
        self.assertEqual(self.same("get", PATH + "#ns+yaffs2:/docs/model.json#ns+json:/one/2", "--bytes").stdout, b"3")

    def test_sizes(self):
        for i, (page, spare) in enumerate(SIZES):
            for big in (False, True):
                tags = (0, 2, spare - 16, 30)[(i + big) % 4]
                with self.subTest(page=page, spare=spare, tags=tags, big=big):
                    path = self.file(MADE.used(page=page, spare=spare, tags=tags, big=big, extra=bool(i % 2)))
                    root, _ = self.clean(path)
                    self.assertEqual([root[k] for k in ("page_size", "spare_size", "tags", "byte_order")], [page, spare, tags, "big" if big else "little"])
                    self.assertEqual(self.data(path), MADE.FILES)

    def test_the_first_version(self):
        path = self.file(MADE.used(page=512, spare=16, block=32))
        root, _ = self.clean(path)
        self.assertEqual([root.get(k) for k in ("variant", "page_size", "spare_size", "tags")], ["yaffs1", 512, 16, None])
        self.assertEqual(self.data(path), MADE.FILES)
        # The power failed before the older page was marked: the numbers of the copies say which one counts.
        for first, second in ((3, 0), (0, 1)):
            c = MADE.Chip(page=512, spare=16)
            c.header(1, MADE.FOLDER, 1, "", 0o755)
            c.header(257, MADE.FILE, 1, "a", size=3)
            for copy, text in ((second, b"new"), (first, b"old")):
                c.copies[257, 1] = copy - 1 if copy else 3
                c.newest.pop((257, 1), None)
                c.data(257, text)
            self.assertEqual(self.data(self.file(c.image())), {"a": b"new"})

    def test_without_spare_bytes(self):
        for page, spare in ((2048, 64), (4096, 224)):
            with self.subTest(page=page):
                root, files, _, _, wrong = self.read(self.file(bare(MADE.used(page=page, spare=spare), page, spare)))
                self.assertEqual((root["spare_size"], wrong), (0, [NO_SPARE]))
                self.assertLessEqual({"docs", "hello.txt", "model.json", "deleted.txt", "link"}, set(files))
                self.assertEqual((files["hello.txt"][0]["size"], files["hello.txt"][0]["parent"]), (6, 1))

    def test_order_of_the_blocks(self):
        """A block that was written later can lie before an older one."""
        c = MADE.Chip()
        c.header(1, MADE.FOLDER, 1, "", 0o755, sequence=0x1000)
        c.header(257, MADE.FILE, 1, "a", size=5000, sequence=0x1005)
        c.data(257, b"n" * 5000, sequence=0x1005)
        c.empty(-len(c.pages) % c.block)
        c.header(257, MADE.FILE, 1, "old", size=9000, sequence=0x1002)
        c.data(257, b"o" * 9000, sequence=0x1002)
        self.assertEqual(self.data(self.file(c.image())), {"a": b"n" * 5000})

    def test_damaged(self):
        whole = MADE.used()
        step = 2048 + 64
        # The tags of the page that was written again: the older one is there.
        b = bytearray(whole)
        at = next(i for i in range(0, len(b), step) if b[i : i + 100] == b"X" * 100)
        b[at + 2048 + 2 : at + 2048 + 18] = bytes(16)
        b = bytes(b)
        root, _, _, _, wrong = self.read(self.file(b))
        self.assertEqual((root["damaged"], wrong), (1, [DAMAGED]))
        self.assertEqual(self.data(self.file(b))["docs/changed.txt"], MADE.LINES[:5000])

    def test_folders_in_each_other(self):
        c = MADE.Chip()
        c.header(1, MADE.FOLDER, 1, "", 0o755)
        c.header(257, MADE.FOLDER, 258, "a", 0o755)
        c.header(258, MADE.FOLDER, 257, "b", 0o755)
        c.header(259, MADE.HARD, 1, "c", target=259)
        c.header(260, MADE.FILE, 1, "..", size=0xF0000000)
        _, files, _, _, _ = self.read(self.file(c.image()))
        self.assertEqual(set(files), {"c", ".."})
        self.assertTrue(files[".."][1])

    def test_cut_and_random_damage(self):
        whole = MADE.used()
        r = random.Random(8)
        for n in (3, 600, 2112, 30000, 60001):
            self.same("parse", self.file(whole[:n]), "--parser", "yaffs2", "--dump", "json")
        for _ in range(8):
            b = bytearray(whole)
            for _ in range(4):
                page = r.randrange(len(b) // 2112) * 2112
                b[page + r.choice((r.randrange(512), 2050 + r.randrange(16)))] = r.randrange(256)
            self.same("parse", self.file(bytes(b)), "--parser", "yaffs2", "--dump", "json")

    def test_a_hunt(self):
        noise = random.Random(6).randbytes(3001)
        whole = MADE.used()
        said = self.reports(self.file(noise + whole + noise * 200))
        self.assertRegex(said, r"@3001 +yaffs2, likely, %d bytes" % len(whole))
        self.assertRegex(said, r"model.json +json, sure")
        self.assertEqual(said.count(" yaffs2"), 1)


class Nand(Flash):
    PARSER = "nand"

    def test_the_fixture(self):
        with open(CHIP, "rb") as f:
            self.assertEqual(f.read(), MADE.nand(MADE.ubi.chip()))
        self.steps_that_save("nand", CHIP)
        self.assertEqual(self.data(CHIP, "nand"), {0: MADE.ubi.chip()})
        flat = os.path.join(FLASH, "chip.ubi")
        for path in ("/?id.index=2", "/?id.index=0"):
            want = self.same("get", "%s#dev+ubi:%s" % (flat, path), "--bytes").stdout
            self.assertGreater(len(want), 10000)
            self.assertEqual(self.same("get", "%s#dev+nand:/?id.index=0#dev+ubi:%s" % (CHIP, path), "--bytes").stdout, want)

    def test_sizes(self):
        data = MADE.ubi.chip() + random.Random(3).randbytes(300000)
        for page, spare in ((512, 16), *SIZES):
            with self.subTest(page=page, spare=spare):
                path = self.file(MADE.nand(data, page, spare))
                self.assertEqual(self.data(path, "nand")[0].rstrip(b"\xff"), data.rstrip(b"\xff"))
                self.assertIn(b'"page_size", %d' % page, self.same("parse", path, "--depth", "0").stdout)

    def test_the_user_says_it(self):
        # Every byte behind the pages is used, so nothing shows the size of a page.
        data = random.Random(4).randbytes(20480)
        b = b"".join(data[i : i + 4096] + bytes(224) for i in range(0, len(data), 4096))
        path = self.file(b + b"rest")
        self.assertIn(NO_PAGE.encode(), self.same("parse", path, "--parser", "nand").stdout)
        self.assertEqual(self.data(path, "nand-4096-224"), {0: data})

    def test_a_chip_without_spare_bytes(self):
        """No size of a page fits an image that has none, so it's still what it was."""
        for name in ("chip.ubi", "used.jffs2"):
            said = self.same("parse", os.path.join(FLASH, name), "--depth", "0").stdout
            self.assertNotIn(b"page_size", said)

    def test_a_hunt(self):
        noise = random.Random(6).randbytes(3001)
        with open(CHIP, "rb") as f:
            whole = f.read()
        said = self.reports(self.file(noise + whole))
        self.assertRegex(said, r"@3001 +nand")
        self.assertRegex(said, r"model.json +json, sure")

    def test_the_program(self):
        out = subprocess.run(["python3", os.path.join(FIXTURES, "generators", "yaffs2.py"), self.dir], capture_output=True, check=True).stdout
        self.assertIn(b"chip.nand", out)


if __name__ == "__main__":
    unittest.main()
