"""tools/xor_fixtures.py: programs among the fixtures are committed encoded, and tests get them in memory. The Rust tests have the same cases, in
rust/pparse-testing/src/lib.rs."""

import os
import subprocess
import tempfile
import unittest

from tests import ROOT, fixture_path
from tests import xor_fixtures as x

#: (name, encoded, plain name, plain), or None for the last two where the name is refused.
CASES = [
    ("a.dll.01ab23cd.xor", "4cf1b3cd0003", "a.dll", "4d5a900001a8"),
    ("a.dll.fe.xor", "b3a46efeff56", "a.dll", "4d5a900001a8"),
    ("b.0102030405.xor", "010203040501", "b", "000000000000"),
    ("c.00ff.xor", "00ff00", "c", "000000"),
    ("d.xor.0a.xor", "", "d.xor", ""),
    ("a.dll.xor", "00", None, None),
    ("a.dll.00.xor", "00", None, None),
    ("a.dll.0000.xor", "00", None, None),
    ("a.dll.abc.xor", "00", None, None),
    ("a.dll.AB.xor", "00", None, None),
    ("ab.xor", "00", None, None),
]


class Encoded(unittest.TestCase):
    def test_names_and_bytes(self):
        for name, data, plain, want in CASES:
            with self.subTest(name):
                if plain is None:
                    self.assertRaises(ValueError, x.split, name)
                    continue
                got, key = x.split(name)
                self.assertEqual((got, x.xor(bytes.fromhex(data), key).hex()), (plain, want))
                self.assertEqual(x.xor(bytes.fromhex(want), key).hex(), data)
        self.assertIsNone(x.split("a.dll"))

    def test_keys_have_no_zeros(self):
        for n in range(2000):
            key = x.key_for("file%d" % n)
            self.assertEqual((len(key), 0 in key), (4, False))

    def test_a_folder(self):
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, "sub", "other"))
            for name, data in (("plain.txt", b"text"), ("sub/a.dll.fe.xor", b"\xb3\xa4"), ("sub/other/b", b"b")):
                with open(os.path.join(d, name), "wb") as f:
                    f.write(data)
            path = x.path(d, "sub/a.dll")
            self.assertEqual((os.path.basename(path), x.path(d, "sub/a.dll"), x.path(d, "plain.txt")), ("a.dll", path, os.path.join(d, "plain.txt")))
            for read in (x.read(d, "sub/a.dll"), subprocess.run(["cat", path], capture_output=True).stdout):
                self.assertEqual(read, b"MZ")
            self.assertEqual(x.read(d, "plain.txt"), b"text")
            self.assertRaises(OSError, subprocess.run, [path])
            self.assertRaises(OSError, x.path, d, "sub/no.dll")
            with open(os.path.join(d, "sub", "a.dll.01.xor"), "wb"):
                self.assertRaises(ValueError, x.encoded, d)

    def test_by_hand(self):
        with tempfile.TemporaryDirectory() as d:
            path, tool = os.path.join(d, "a.dll"), ["python3", os.path.join(ROOT, "tools", "xor_fixtures.py")]
            with open(path, "wb") as f:
                f.write(b"MZ\x90\0\1\xa8")
            subprocess.run([*tool, "encode", path, "--key", "0x01AB23CD", "--remove"], check=True, capture_output=True)
            self.assertEqual(os.listdir(d), ["a.dll.01ab23cd.xor"])
            subprocess.run([*tool, "decode", path + ".01ab23cd.xor", "--to", path + ".out"], check=True, capture_output=True)
            with open(path + ".out", "rb") as f:
                self.assertEqual(f.read(), b"MZ\x90\0\1\xa8")
            self.assertEqual(subprocess.run([*tool, "decode", path + ".out", "--to", path], capture_output=True).returncode, 1)

    def test_every_encoded_fixture(self):
        folder = os.path.join(ROOT, "fixtures")
        found = x.encoded(folder)
        self.assertGreater(len(found), 5)
        for plain, (path, key) in found.items():
            self.assertEqual(key, x.key_for(plain), "%s: xor_fixtures.py encode makes the key from the name" % path)
            with open(fixture_path(plain), "rb") as f:
                self.assertEqual(f.read(), x.read(folder, plain))


if __name__ == "__main__":
    unittest.main()
