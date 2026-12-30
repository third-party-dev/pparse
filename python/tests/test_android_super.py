"""The super partition of Android: partitions in pieces, two slots, two devices, inside a sparse image, and damage. Both hosts have to say the same."""

import os
import random
import struct
import unittest

from tests import FIXTURES
from tests.test_disks import Disks, generator
from tests.test_formats import errors, opened, read

MADE = generator("android_super")
PLACE = os.path.join(FIXTURES, "disks")
AB, ONE, OTHER = (os.path.join(PLACE, n) for n in ("super.img", "super-two.img", "super-two.1.img"))
DRIVER = "dev+android-super:/"
FIRST = "the first copy of the geometry is damaged, so the second one was read"
BOTH = "the checksums of both copies of the geometry are wrong"
SLOT = "the metadata of a slot is damaged, so its copy was read"
GONE = "the metadata of a slot is damaged, and its copy, too"
LOST = "a part of it is on the device vendor_a, which is not here (--volumes gives it)"


class Super(Disks):
    def got(self, path, name, *volumes):
        part = "%s?id.name=%s" % (DRIVER, name)
        out = self.same("get", path + "#" + part, "--bytes", *(a for v in volumes for a in ("--volumes", v)))
        r, _ = opened(path, part, load=False, volumes=volumes)
        self.assertTrue(read(r, path, part) == out.stdout)
        return out.stdout

    def table(self, path, *volumes):
        """The value of the root, its errors, {name: (value, errors)}, and the areas."""
        r, _ = opened(path, DRIVER, load=False, volumes=volumes)
        self.same("parse", path, *(a for v in volumes for a in ("--volumes", v)))
        node = r.node(path, DRIVER)
        wrong = lambda n: [e[-1] if isinstance(e, (tuple, list)) else e for e in errors(r, n)]  # noqa: E731
        parts, areas = {}, []
        for c in r.store.children(node):
            n = r.store.node(c)
            v = dict(n.value.pairs)
            if n.kind == "entry":
                parts.setdefault(v["name"], []).append((v, wrong(c)))
            else:
                areas.append((v["area"], n.span.offset, n.span.length))
        return dict(r.store.node(node).value.pairs), wrong(node), parts, areas

    def test_the_fixtures(self):
        for name, data in MADE.files().items():
            with open(os.path.join(PLACE, name), "rb") as f:
                self.assertEqual(f.read(), data)
        for path in (AB, ONE):
            self.steps_that_save("android_super", path)
        root, wrong, parts, areas = self.table(AB)
        self.assertEqual((root["version"], root["slots"], root["size"], root["virtual_ab"], wrong), ("10.2", [0, 1], MADE.SIZE, True, []))
        self.assertEqual({n: (v["index"], v["slots"], v["group"], v["attributes"], e) for n, [(v, e)] in parts.items()}, {
            "system_a": (1, [0, 1], "main_a", ["readonly"], []),
            "vendor_a": (2, [0, 1], "main_a", ["readonly"], []),
            "product_a": (3, [0], "main_a", ["readonly"], []),
            "odm_a": (4, [0], "main_a", ["readonly"], []),
            "system_b": (5, [1], "main_b", ["readonly", "updated"], []),
        })
        self.assertEqual(areas, [("table", 0, 16384), ("gap", 16384, 8192), ("gap", 36864, 4096), ("gap", 57344, 8192)])
        for name, data in MADE.content().items():
            if data:
                self.assertEqual(self.got(AB, name), data)
        self.assertEqual(self.same("get", AB + "#" + DRIVER + "?id.name=system_a#ns+tar:/model.json#ns+json:/one/2", "--bytes").stdout, b"3")

    def test_two_devices(self):
        root, wrong, parts, _ = self.table(ONE)
        self.assertEqual((wrong, [e for _, e in parts["system_a"]], [e for _, e in parts["vendor_a"]]), ([], [[LOST]], [[]]))
        self.assertEqual([[dict(d.pairs).get(k) for k in ("name", "size", "missing")] for d in root["devices"]], [["system_a", 40960, None], ["vendor_a", 20480, True]])
        out = self.same("get", ONE + "#" + DRIVER + "?id.name=system_a", "--bytes")
        self.assertIn(b"these bytes are on the device vendor_a", out.stderr)
        root, wrong, parts, _ = self.table(ONE, OTHER)
        self.assertEqual((wrong, [e for _, e in parts["system_a"]]), ([], [[]]))
        self.assertEqual(self.got(ONE, "system_a", OTHER), MADE.content()["system_a"])

    def test_three_devices(self):
        """Which file is which device is known from their sizes, and else from their order."""
        c = bytes(range(256)) * 16
        devices = [("one", 40, 32768, 0), ("two", 8, 12288, 0), ("three", 8, 16384, 0)]
        t = MADE.metadata([("a", 0, 0, [(8, 8, 2), (8, 8, 1), (8, 48, 0)])], [("g", 0, 0)], devices)
        path = self.file(MADE.image([t], 32768, {48: c}))
        for sizes in ((12288, 16384), (20480, 20480)):
            names = []
            for n, fill in zip(sizes, (b"2", b"3")):
                names.append(os.path.join(self.dir, fill.decode()))
                with open(names[-1], "wb") as f:
                    f.write((fill * 8192).ljust(n, b"\0"))
            want = b"3" * 4096 + b"2" * 4096 + c
            self.assertEqual(self.got(path, "a", *names), want)
            if sizes[0] != sizes[1]:
                self.assertEqual(self.got(path, "a", *names[::-1]), want)

    def test_an_empty_one(self):
        path = self.file(MADE.empty())
        root, wrong, parts, _ = self.table(path)
        self.assertEqual((root["variant"], root["size"], wrong, set(parts)), ("empty", 4 << 30, [], {"system_a", "vendor_a"}))

    def test_in_a_sparse_image(self):
        sparse = MADE.android_sparse
        path = self.file(sparse.image(sparse.pack(MADE.ab())))
        chain = path + "#dev+android-sparse:/#" + DRIVER + "?id.name=product_a"
        self.assertEqual(self.same("get", chain, "--bytes").stdout, MADE.content()["product_a"])
        self.assertRegex(self.reports(path), r"(?s)android_sparse, sure.*android_super, sure.*system_a +tar, sure.*vendor_a +json, sure")

    def test_an_update(self):
        t = MADE.metadata([("system_b-cow", 0, 0, [(8, 48, 0)])], [("cow", 0, 0)], [("super", 40, 32768, 0)], 2, 1)
        _, _, parts, _ = self.table(self.file(MADE.image([t], 32768, {})))
        self.assertEqual(parts["system_b-cow"][0][1], ["a snapshot of an update that was never finished: what it changes is not applied"])

    def test_damaged(self):
        whole = MADE.ab()

        def hit(*places):
            b = bytearray(whole)
            for p in places:
                b[p] ^= 1
            return self.file(bytes(b))

        geometry, copy, slot, slot_copy = 4096 + 42, 8192 + 42, 12288 + 300, 12288 + 2048 + 300
        self.assertEqual(self.table(hit(geometry))[1], [FIRST])
        self.assertEqual(self.table(hit(slot))[1], [SLOT])
        self.assertEqual(self.got(hit(geometry, slot), "system_a"), MADE.content()["system_a"])
        # Slot A is lost, and what the other one says is left.
        _, wrong, parts, _ = self.table(hit(slot, slot_copy))
        self.assertEqual((wrong, set(parts)), ([GONE], {"system_a", "vendor_a", "system_b"}))
        self.assertIn(BOTH, self.table(hit(geometry + 7, copy + 7))[1])

    def test_strange_tables(self):
        """With right checksums."""
        devices = [("super", 40, 32768, 0)]
        for name, rows, want in (
            ("over one another", [("a", 0, 0, [(16, 40, 0)]), ("b", 0, 0, [(8, 48, 0)])], {"a": [], "b": ["it overlaps another part"]}),
            ("behind the end", [("a", 0, 0, [(1 << 50, 40, 0)])], {"a": ["the disk ends before this part does"]}),
            ("a device that is none", [("a", 0, 0, [(8, 40, 7)])], {"a": ["a part of it is on the device , which is not here (--volumes gives it)"]}),
            ("too large", [("a", 0, 0, [(1 << 63, None, 0), (1 << 63, None, 0)])], {"a": []}),
        ):
            with self.subTest(name):
                path = self.file(MADE.image([MADE.metadata(rows, [("g", 0, 0)], devices)], 32768, {}))
                self.assertEqual({n: e for n, [(_, e)] in self.table(path)[2].items()}, want)
        t = bytearray(MADE.metadata([("a", 0, 0, [(8, 40, 0)])], [("g", 0, 0)], devices))
        t[128 + 44 : 128 + 48] = struct.pack("<I", 1 << 31)
        t[48:80] = MADE.hashlib.sha256(bytes(t[128:])).digest()
        path = self.file(MADE.image([MADE.with_sum(bytes(t[:128]), 12) + bytes(t[128:])], 32768, {}))
        self.assertTrue(self.table(path)[1])

    def test_cut_and_random_damage(self):
        whole = MADE.ab()
        r = random.Random(3)
        for n in (0, 4095, 4100, 4148, 12288, 12400, 13000, 20000, 50000):
            self.same("parse", self.file(whole[:n]), "--parser", "android_super")
        for _ in range(12):
            b = bytearray(whole)
            for _ in range(3):
                b[4096 + r.randrange(12288)] = r.randrange(256)
            self.same("parse", self.file(bytes(b)), "--parser", "android_super")

    def test_a_hunt(self):
        noise = random.Random(6).randbytes(3001)
        said = self.reports(self.file(noise + MADE.ab() + noise))
        self.assertRegex(said, r"@3001 +android_super, sure, %d bytes" % MADE.SIZE)
        self.assertRegex(said, r"model.json +json, sure")
        whole = MADE.empty()
        self.assertRegex(self.reports(self.file(noise + whole + noise)), r"@3001 +android_super.*, %d bytes" % len(whole))


if __name__ == "__main__":
    unittest.main()
