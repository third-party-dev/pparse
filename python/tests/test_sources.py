"""Reads of files on the Python host. The Rust twin: rust/pparse-platform/tests/sources.rs."""

import os
import tempfile
import unittest

from tests import FIXTURES
from thirdparty.pparse.driver import Extent
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store


class Reads(unittest.TestCase):
    def test_reads_that_no_file_can_have_give_what_is_there(self):
        """Offsets and lengths come from files, so any of them can be asked for."""
        data = bytes(range(100))
        top = 1 << 63
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "far.bin")
            with open(path, "wb") as f:
                f.write(data)
            store, sources = Store(), SourceSet()
            self.addCleanup(sources.close)
            for sid in (sources.add_file(store, path), sources.add_file(store, path, growing=True)):
                for offset in (100, 101, top - 1, top, top + 1, 2 * top - 1):
                    for length in (1, 8, 1 << 20, top, 2 * top - 1):
                        with self.subTest(offset=offset, length=length):
                            self.assertEqual(sources.read_up_to(Extent(sid, offset, length)), b"")
                            self.assertIsNone(sources.read(Extent(sid, offset, length)))
                for length in (90, 1 << 20, 1 << 40, top, 2 * top - 1):
                    with self.subTest(length=length):
                        self.assertEqual(sources.read_up_to(Extent(sid, 10, length)), data[10:])
                        self.assertEqual(sources.read(Extent(sid, 10, length)), data[10:] if length == 90 else None)

    def test_a_file_that_grew(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "growing.bin")
            with open(path, "wb") as f:
                f.write(b"abc")
                f.flush()
                sources = SourceSet()
                self.addCleanup(sources.close)
                sid = sources.add_file(Store(), path, growing=True)
                self.assertEqual(sources.read_up_to(Extent(sid, 1, 10)), b"bc")
                f.write(b"def")
                f.flush()
                self.assertEqual(sources.read_up_to(Extent(sid, 1, 10)), b"bcdef")



class Growing(unittest.TestCase):
    """A file that grows while it is parsed ends with the same store as the whole file (yannt-dpuk), for formats of every kind: tables,
    a header and offsets, nested objects and other files beside it. The source shows a few more bytes at a time, and the driver
    resumes each time."""

    from tests.cases import GROWING as FILES

    def parse(self, plugin, data, steps):
        from thirdparty.pparse import cbor
        from thirdparty.pparse.driver import Driver, Sources
        from thirdparty.pparse.scanner import ScanPolicy
        from thirdparty.pparse.store import final, pending
        from tests.test_truncation import registry

        class Shown(Sources):
            have = 0

            def read_up_to(self, r):
                return data[: self.have][r.offset : r.offset + r.length]

            def read(self, r):
                got = self.read_up_to(r)
                return got if len(got) == r.length else None

        plugins, failed = registry().plugin_set()
        store, sources = Store(), Shown()
        sid = store.source_add("file:///grows", "file", pending(0))
        d = Driver(store, plugins, sources, ScanPolicy())
        root = d.add_root(plugin, None, None, cbor.Span(sid, 0, len(data)))
        d.load(root)
        for k in range(1, steps + 1):
            sources.have = len(data) * k // steps
            store.source_set_end(sid, final(len(data)) if k == steps else pending(sources.have))
            d.source_changed(sid)
            d.resume()
        return store.dump()

    def test_the_same_store_as_the_whole_file(self):
        from tests.test_truncation import FIXTURES

        for plugin, name in self.FILES:
            with open(os.path.join(FIXTURES, name), "rb") as f:
                data = f.read()
            whole = self.parse(plugin, data, 1)
            for steps in (3, 17):
                with self.subTest(name=name, steps=steps):
                    self.assertEqual(self.parse(plugin, data, steps), whole)


if __name__ == "__main__":
    unittest.main()
