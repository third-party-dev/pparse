"""OCDBT: a store written here, one that Orbax wrote (the current pparse's fixture, read only), and names in a tree of files."""

import os
import shutil
import struct
import sys
import tempfile
import unittest

from tests import FIXTURES, LEGACY
from tests.test_formats import both, errors, nodes, opened, read
from thirdparty.pparse.unipath import UnipathError

sys.path.insert(0, os.path.join(FIXTURES, "generators"))
import ocdbt as gen  # noqa: E402

STORE = os.path.join(FIXTURES, "ocdbt", "manifest.ocdbt")
ORBAX = os.path.join(LEGACY, "tests", "data", "flax", "orbax", "manifest.ocdbt")


def part(key, more=""):
    return "ns+ocdbt:/" + "".join(chr(b) if chr(b).isalnum() and b < 128 else "%%%02X" % b for b in key) + more


def everything(path):
    """All keys of the newest version, by walking the trees as a program would."""
    out, folder = {}, os.path.dirname(path)

    def walk(r, node, before, base):
        self_kids = r.store.children(node)
        assert not errors(r, node), errors(r, node)
        trees = [n for n in self_kids if r.store.kind_of(n) == "tree"]
        for n in trees[-1:] if before is None else self_kids:
            v = dict(r.store.node(n).value.pairs)
            name = bytes(getattr(v["name"], "raw", None) or v["name"].encode())
            if r.store.kind_of(n) == "tree":
                if "file" in v:
                    r2, child = opened(os.path.join(folder, base, v["file"]), "dat+slice:/?offset=%d&length=%d#ns+ocdbt:/" % (v["offset"], v["length"]))
                    walk(r2, child, (before or b"") + name[: v["prefix"]], os.path.join(base, v["file"][: v["base"]]))
            else:
                out[before + name] = v.get("length")

    r, root = opened(path, "ns+ocdbt:/")
    walk(r, root, None, "")
    return out


def cut(path):
    os.truncate(path, 500)


def zeros(path):
    with open(path, "wb") as f:
        f.write(bytes(4000))


class Ocdbt(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.dir = d.name

    def write(self, name, data):
        path = os.path.join(self.dir, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def test_every_value(self):
        r, root = opened(STORE, "ns+ocdbt:/")
        for version, generation in ((2, 7), (1, 4)):
            for k, v in gen.values(version).items():
                self.assertEqual(read(r, STORE, part(k, "?id.generation=%d" % generation)), v, k)
        for k, v in gen.values().items():
            self.assertEqual(read(r, STORE, part(k)), v, k)
        self.assertEqual(sorted(everything(STORE)), sorted(gen.values()))
        self.assertEqual([v["generation"] for v, _ in nodes(r, root, "tree")], [1, 4, 7])

    def test_positions(self):
        r, _ = opened(STORE, "ns+ocdbt:/")
        first = r.node(STORE, "ns+ocdbt:/?id.tree=2/0/0")
        r.driver.load_all(first)
        self.assertEqual([dict(r.store.node(n).value.pairs)["name"] for n in r.store.children(first)], ["empty", "layer.00/.zarray", "layer.00/0.0", "layer.00/0.1"])
        wrong = ["0", "3", "2/9", "2/0/0/0", "x", "", "2/"]
        for w in wrong:
            with self.assertRaisesRegex(UnipathError, "there is no tree at id.tree$"):
                r.node(STORE, "ns+ocdbt:/?id.tree=" + w)
        for w in ["2/0/0", "1", *wrong[:3]]:
            both(self, ["ns+ocdbt:/?id.tree=" + w], [STORE])
        both(self, ["ns+ocdbt:/?id.x=1"], [STORE])

    def test_names_that_are_not_there(self):
        r, _ = opened(STORE, "ns+ocdbt:/")
        for key in (b"a", b"layer", b"layer.03", b"layer.03/0.00", b"layer.03/zz", b"layer.99/0.0", b"zz", b"\xff"):
            with self.assertRaisesRegex(UnipathError, ": nothing is named [^(]*$"):
                r.resolve(STORE, part(key))
        with self.assertRaisesRegex(UnipathError, "nothing is named"):
            r.resolve(STORE, part(b"empty", "?id.generation=1"))
        with self.assertRaisesRegex(UnipathError, "nothing in it fits"):
            r.resolve(STORE, part(b"empty", "?id.generation=5"))

    def test_missing_and_damaged_files(self):
        for change, message in ((os.remove, "No such file"), (cut, "reaches past the end"), (zeros, "nothing is named .* .reading it failed: this is no object of OCDBT")):
            shutil.rmtree(os.path.join(self.dir, "s"), ignore_errors=True)
            shutil.copytree(os.path.dirname(STORE), os.path.join(self.dir, "s"))
            path = os.path.join(self.dir, "s", "manifest.ocdbt")
            change(os.path.join(self.dir, "s", "d", "second"))
            r, _ = opened(path, "ns+ocdbt:/")
            with self.assertRaisesRegex(UnipathError, message):
                r.resolve(path, part(b"empty"))
            self.assertEqual(read(r, path, part(b"empty", "?id.generation=4")), b"")
            both(self, [part(b"empty")], [path])

    def test_references_that_lead_out(self):
        for i, file in enumerate((b"../x", b"/etc/passwd", b"a/../../x")):
            path = self.write("%d/manifest.ocdbt" % i, gen.manifest([(1, 0, (b"", file, 0, 10), (1, 1, 1))]))
            r, _ = opened(path, "ns+ocdbt:/")
            with self.assertRaisesRegex(UnipathError, "not a file beside this one"):
                r.resolve(path, part(b"x"))

    def test_a_tree_that_goes_in_circles(self):
        """Its key is always the same: the walk ends, at a limit."""
        length = 0
        for _ in range(3):  # the node has its own length in it
            node = gen.envelope(gen.KEYS, gen.interior(5, [(b"", 0, (b"", b"d", 0, length), (1, 1, 1))]))
            length = len(node)
        self.write("d", node)
        path = self.write("manifest.ocdbt", gen.manifest([(1, 5, (b"", b"d", 0, length), (1, 1, 1))]))
        r, _ = opened(path, "ns+ocdbt:/")
        with self.assertRaisesRegex(UnipathError, "deeper than 64 files"):
            r.resolve(path, part(b"x"))
        both(self, [part(b"x")], [path])

    def test_other_objects(self):
        place = (b"", b"d", 0, 10)
        history = self.write("h.ocdbt", gen.manifest([(9, 1, place, (5, 6, 7))], history=[(8, 2, place, 8)]))
        r, root = opened(history, "ns+ocdbt:/")
        ((v, _),) = nodes(r, root, "history")
        self.assertEqual((v["generation"], v["generations"], v["height"], v["file"]), (8, 8, 2, "d"))
        numbered = self.write("n.ocdbt", gen.manifest([], numbered=True))
        r, root = opened(numbered, "ns+ocdbt:/")
        self.assertEqual((dict(r.store.node(root).value.pairs)["numbered"], r.store.child_count(root)), (True, 0))
        table = gen.files([(b"", b"d")])
        body = b"\4\1" + table + gen.cols(1, 3, 0, 0, 10, 3) + struct.pack("<Q", 5)
        above = self.write("v.ocdbt", gen.envelope(gen.VERSIONS, body))
        body = b"\4\0" + table + gen.cols(1, 3) + b"\2" + gen.cols(0, 0, 10, 1, 2, 3) + struct.pack("<Q", 5)
        below = self.write("w.ocdbt", gen.envelope(gen.VERSIONS, body))
        for path, kind in ((above, "history"), (below, "tree")):
            r, root = opened(path, "ns+ocdbt:/")
            ((v, _),) = nodes(r, root, kind)
            self.assertEqual((v["generation"], v["commit_time"], v["file"]), (3, 5, "d"))
        both(self, ["ns+ocdbt:/"], [history, numbered, above, below], whole=True)

    def test_refused(self):
        good = gen.manifest([])
        keys = gen.leaf([(b"a", b"1"), (b"b", b"2")])
        for data, message in (
            (good[:-1] + b"x", "checksum"), (good[:20], "cut"), (b"\x0c\xdb\x3a", "cut"), (b"nothing of it", "no object"),
            (gen.envelope(gen.MANIFEST, b"", version=1), "not known"), (gen.envelope(gen.MANIFEST, b"abc"), "past the end"),
            (gen.envelope(gen.KEYS, keys + b"x"), "goes on"), (gen.envelope(gen.KEYS, keys.replace(b"ab", b"ba")), "not in order"),
            (gen.envelope(gen.KEYS, b"\0\0" + gen.cols(1 << 40)), "more rows"), (gen.envelope(gen.KEYS, b"zz", compress=bytes), "damaged"),
        ):
            path = self.write("x.ocdbt", data)
            r, root = opened(path, "ns+ocdbt:/")
            self.assertRegex(" ".join(m for _, m in errors(r, root)), message)
            both(self, ["ns+ocdbt:/"], [path])

    def test_many_rows(self):
        rows = [(b"%06d" % i, b"%d" % i) for i in range(5000)]
        data = gen.envelope(gen.KEYS, gen.leaf(rows))
        self.write("d", data)
        path = self.write("manifest.ocdbt", gen.manifest([(1, 0, (b"", b"d", 0, len(data)), (5000, len(data), 0))]))
        r, _ = opened(path, "ns+ocdbt:/")
        for i in (0, 1, 2500, 4999):
            self.assertEqual(read(r, path, part(b"%06d" % i)), b"%d" % i)

    @unittest.skipUnless(os.path.isfile(ORBAX), "needs the current pparse's fixtures")
    def test_what_orbax_wrote(self):
        r, _ = opened(ORBAX, "ns+ocdbt:/")
        keys = everything(ORBAX)
        self.assertEqual(len(keys), 6)
        kernel = next(k for k in keys if k.endswith(b"kernel/.zarray"))[:-7]
        self.assertEqual(struct.unpack("<6f", read(r, ORBAX, part(kernel + b"0.0") + "#dat+zstd:/")), tuple(range(6)))
        both(self, [part(kernel + b"0.0") + "#dat+zstd:/"], [ORBAX])

    def test_both_hosts(self):
        both(self, ["ns+ocdbt:/"], [STORE], whole=True)
        for key in ("layer.03%2F0.0", "other%FF", "nothing", "empty", "layer.11%2F0.1?id.generation=4", "x?id.generation=5"):
            both(self, ["ns+ocdbt:/" + key], [STORE])


if __name__ == "__main__":
    unittest.main()
