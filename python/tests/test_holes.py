"""Every format on a disk of which a part isn't here. A parser has to end there and say so, and not ask for the same bytes again and again."""

import gzip
import json
import os
import random
import shutil
import tempfile
import unittest

from tests import cases, fixture_path
from tests.test_disks import generator
from tests.test_formats import errors, nodes, opened
from tests.test_truncation import registry

LVM = generator("lvm")
PIECE = 512
STUCK = "gets nowhere"


def larger():
    """Files of formats whose fixtures are shorter than two pieces."""
    r = random.Random(1)
    yield "json", json.dumps({"n": list(range(900)), "s": "x" * 900}).encode()
    yield "json", b'"%s"' % (b"y" * 4000)
    yield "xml", b"<a>" + b'<b c="d">text &amp; more</b>\n' * 90 + b"</a>"
    yield "xml", b"<a><!-- %s --></a>" % (b"z" * 3000)
    yield "msgpack", b"\xdc\x04\x00" + b"\xa3abc" * 1024
    yield "msgpack", b"\xc5\x10\x00" + bytes(4096)
    yield "numpy", b"\x93NUMPY\x01\x00\x76\x05" + b"{'descr': '<f4', 'fortran_order': False, 'shape': (100,), }".ljust(1397) + b"\n" + bytes(400)
    yield "gzip", gzip.compress(r.randbytes(3000), mtime=0)
    yield "java", b"\xac\xed\x00\x05t\x0b\xb8" + b"w" * 3000


class Holes(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        plugins, _ = registry().plugin_set()
        cls.versions = {p: plugins.version(p) for p in cases.PLUGINS}

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="pparse-holes-")
        self.addCleanup(shutil.rmtree, self.dir)
        self.addCleanup(setattr, LVM, "EXTENT", LVM.EXTENT)
        LVM.EXTENT = PIECE

    def check(self, parser, data):
        n = -(-len(data) // PIECE)
        for first in sorted({max(1, n * i // 4) for i in (1, 2, 3)}):
            g = LVM.Group((n + 1, n + 1))
            g.add("x", data, (first, [(0, 0)]), (1, [(1, 0)]), *([(n - first - 1, [(0, first + 1)])] if n > first + 1 else []))
            path = os.path.join(self.dir, "a.img")
            with open(path, "wb") as f:
                f.write(g.write()[0])
            r, root = opened(path, "dev+lvm:/?id.index=1#ns+pparse:/?id.parser=%s&id.pversion=%s" % (parser, self.versions[parser]))
            wrong = [m for _, e in [(None, errors(r, root))] + nodes(r, root, None) for _, m in e]
            self.assertEqual([m for m in wrong if STUCK in m], [], first)

    def test_larger(self):
        for parser, data in larger():
            with self.subTest(parser=parser, size=len(data)):
                self.check(parser, data)

    def test_fixtures(self):
        done = set()
        for parser, name in sorted({c[:2] for c in cases.CASES}):
            if self.versions.get(parser) is None:
                continue
            with open(fixture_path(name), "rb") as f:
                data = f.read()
            if len(data) > PIECE:
                done.add(parser)
                with self.subTest(parser=parser, name=name):
                    self.check(parser, data)
        self.assertGreater(len(done), 20)


if __name__ == "__main__":
    unittest.main()
