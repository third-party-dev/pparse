"""The zip plugin on archives built here with Python's zipfile (the oracle): several members of both
methods, empty members, directories, long names, a comment, bytes in front of the archive, data
descriptors (an unseekable writer), a zip inside a zip, and the same archives cut short (the entries read
from the local headers are the first entries of the whole)."""

import io
import os
import sys
import tempfile
import unittest
import zipfile
import zlib

from tests import FIXTURES, TARGET
from tests.test_truncation import registry
from thirdparty.pparse import cbor
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.msg import Budget
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store

sys.path.insert(0, os.path.join(FIXTURES, "generators"))
import zip_methods  # noqa: E402


class Unseekable(io.RawIOBase):
    def __init__(self):
        self.buf = io.BytesIO()

    def writable(self):
        return True

    def write(self, b):
        return self.buf.write(b)


def make(files, comment=b"", unseekable=False, prefix=b""):
    out = Unseekable() if unseekable else io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        z.comment = comment
        for name, data, method in files:
            zi = zipfile.ZipInfo(name, (2024, 1, 2, 3, 4, 6))
            zi.compress_type = method
            z.writestr(zi, data)
    raw = out.buf.getvalue() if unseekable else out.getvalue()
    return prefix + raw


def parse(data, before=0, config=Config()):
    reg = registry()
    plugins, failed = reg.plugin_set()
    assert not failed, failed
    scanner = reg.scanner()
    store, sources = Store(), SourceSet()
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "t.zip")
        with open(path, "wb") as f:
            f.write(bytes(before) + data + bytes(before))
        sid = sources.add_file(store, path)
        driver = Driver(store, plugins, sources, ScanPolicy(), config)
        root, _ = scanner.open(driver, scanner.match_for("zip"), cbor.Span(sid, before, len(data)), lambda _: None)
        entries = []
        for c in store.children(root):
            v = store.node(c)
            f = dict(v.value.pairs)
            kids = store.children(c)
            data_span = store.node(kids[0]).span if kids else None
            entries.append((f, data_span, bool(store.errors(c))))
        return store, root, entries


STORED, DEFLATED = zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED
FILES = [
    ("a.txt", b"hello zip\n" * 50, DEFLATED),
    ("dir/", b"", STORED),
    ("dir/b.bin", bytes(range(256)) * 20, STORED),
    ("empty", b"", DEFLATED),
    ("long/" + "n" * 200 + ".txt", b"x" * 3000, DEFLATED),
    ("big.bin", (b"0123456789abcdef" * 20000), DEFLATED),
]


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_zip.so")), "needs the release plugins")
class Zip(unittest.TestCase):
    def check(self, data, files):
        _, _, entries = parse(data)
        zi = zipfile.ZipFile(io.BytesIO(data)).infolist()
        self.assertEqual(len(entries), len(zi))
        for (f, span, err), info, (name, content, method) in zip(entries, zi, files):
            self.assertEqual(f["name"], info.filename)
            self.assertEqual((f["method"], f["crc32"], f["compressed_size"], f["uncompressed_size"]), (info.compress_type, info.CRC, info.compress_size, info.file_size), info.filename)
            self.assertFalse(err, info.filename)
            self.assertEqual(span.length, info.file_size, info.filename)

    def test_mixed_members(self):
        self.check(make(FILES), FILES)

    def test_comment_and_prefix(self):
        data = make(FILES, comment=b"a comment", prefix=b"junk" * 100)
        # Python's zipfile reads archives with a prefix; the offsets in it are relative to the archive start.
        _, _, entries = parse(data)
        self.assertEqual([e[0]["name"] for e in entries], [f[0] for f in FILES])

    def test_descriptors(self):
        files = [("one", b"abc" * 1000, DEFLATED), ("two", b"def" * 10, DEFLATED)]
        self.check(make(files, unseekable=True), files)

    def test_cut_archives_keep_the_leading_entries(self):
        data = make(FILES[:3] + FILES[4:5])
        names = [f[0] for f in FILES[:3] + FILES[4:5]]
        last = 0
        for cut in range(0, len(data), 97):
            _, root, entries = parse(data[:cut])
            got = [e[0]["name"] for e in entries]
            self.assertEqual(got, names[: len(got)], cut)
            self.assertGreaterEqual(len(got), last, cut)
            last = len(got)

    def test_methods(self):
        """bzip2, LZMA with and without a mark at the end, zstd and xz."""
        for data in (b"", b"x", os.urandom(3000), b"the same words again " * 5000, zip_methods.TEXT):
            files = zip_methods.files(data)
            for how in ({}, {"descriptors": True}, {"descriptors": True, "directory": False}, {"directory": False}):
                store, root, entries = parse(zip_methods.archive(files, **how))
                with self.subTest(size=len(data), **how):
                    self.assertEqual([f["name"] for f, _, _ in entries], [f[0] for f in files])
                    for f, span, err in entries:
                        self.assertEqual((f.get("crc_ok", True), span.length, err), (True, len(data), False), f["name"])

    def test_methods_with_damage(self):
        whole = zip_methods.archive(zip_methods.files(zip_methods.TEXT))
        for name, method, flags, data in zip_methods.files(zip_methods.TEXT):
            packed = zip_methods.pack(method, data, flags)
            at = whole.index(name.encode() + packed) + len(name)
            for i in range(0, len(packed), 3):
                bad = bytearray(whole)
                bad[at + i] ^= 0x55
                _, _, entries = parse(bytes(bad))
                self.assertEqual(len(entries), len(zip_methods.METHODS))
                for f, _, err in entries:
                    if f["name"] != name:
                        self.assertEqual((f.get("crc_ok", True), err), (True, False))

    def test_small_steps_find_the_directory(self):
        """The end of the archive is read in several windows if a step takes only few bytes."""
        data = make(FILES, comment=b"c" * 5000)
        whole = parse(data)
        self.assertFalse(whole[0].errors(whole[1]))
        for size in (1000, 4096, 65000):
            store, root, entries = parse(data, config=Config(budget=Budget(256, size, 4096)))
            self.assertFalse(store.errors(root), size)
            self.assertEqual(entries, whole[2], size)

    def test_an_archive_that_is_a_part_of_a_file(self):
        data = make(FILES)
        for archive in (data, data[: data.index(b"PK\x01\x02")]):
            _, _, whole = parse(archive)
            _, _, part = parse(archive, 700)
            self.assertEqual([e[0] for e in part], [e[0] for e in whole])
            for (f, span, err), (_, at_start, _) in zip(part, whole):
                self.assertFalse(err, f["name"])
                move = 700 if f["method"] == STORED else 0
                self.assertEqual((span.offset, span.length), (at_start.offset + move, at_start.length), f["name"])

    def test_a_stored_member_that_is_cut_has_no_data(self):
        data = make([("a", b"x" * 100, STORED), ("b", b"y" * 100, STORED)])
        _, _, entries = parse(data[:200])
        self.assertEqual([(f["name"], span is None, err) for f, span, err in entries], [("a", False, False), ("b", True, True)])

    def test_zip_inside_a_zip(self):
        inner = make([("in.txt", b"inner" * 10, DEFLATED)])
        files = [("inner.zip", inner, STORED)]
        store, root, entries = parse(make(files))
        self.assertEqual(entries[0][0]["name"], "inner.zip")
        data_node = store.children(store.children(root)[0])[0]
        (nested,) = store.children(data_node)
        self.assertEqual(store.node(nested).parser.id, "zip")
        (inner_entry,) = store.children(nested)
        self.assertEqual(dict(store.node(inner_entry).value.pairs)["name"], "in.txt")


if __name__ == "__main__":
    unittest.main()
