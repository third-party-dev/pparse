"""Native plugins of Windows and macOS (yannt-k66y): what a DLL or dylib exports is read without loading it, one for another processor or a
damaged one is refused, and on this system those of the others are reported and not loaded."""

import os
import struct
import subprocess
import sys
import tempfile
import unittest

from tests import PYPATH, TARGET
from thirdparty.pparse.objects import NATIVE, OWN, Refusal, macho_symbols, pe_symbols

RUST = os.path.join(TARGET, "release", "pparse")
X86, ARM = 0x01000007, 0x0100000C


def put(b, at, data):
    b.extend(bytes(max(0, at + len(data) - len(b))))
    b[at : at + len(data)] = data


def words(b, at, *values):
    put(b, at, struct.pack("<%dI" % len(values), *values))


def dll():
    """One section at 0x1000, in the file at 0x200."""
    b = bytearray()
    put(b, 0, b"MZ")
    words(b, 0x3C, 0x40)
    put(b, 0x40, b"PE\0\0\x64\x86\x01\0")
    put(b, 0x40 + 20, bytes([240, 0, 0, 0x20, 0x0B, 2]))
    words(b, 0x40 + 24 + 108, 16, 0x1000, 40)
    words(b, 0x40 + 24 + 240 + 8, 0x1000, 0x1000, 0x200, 0x200)
    words(b, 0x200 + 24, 2, 0, 0x1030)
    words(b, 0x230, 0x1040, 0x1050)
    put(b, 0x240, b"other\0")
    put(b, 0x250, b"pparse_plugin_v1_json\0")
    put(b, 0x3FF, b"\0")
    return bytes(b)


def dylib(cpu):
    b = bytearray()
    words(b, 0, 0xFEEDFACF, cpu, 0, 6, 2, 40, 0, 0)
    words(b, 32, 0x1B, 16, 0, 0)
    words(b, 48, 2, 24, 80, 3, 128, 64)
    for i, (name, kind) in enumerate([(1, 0x0F), (30, 0x01), (30, 0x1F)]):
        words(b, 80 + 16 * i, name)
        put(b, 84 + 16 * i, bytes([kind]))
    put(b, 129, b"_pparse_plugin_v1_json\0")
    put(b, 158, b"_pparse_plugin_v1_imported\0")
    put(b, 191, b"\0")
    return bytes(b)


class Objects(unittest.TestCase):
    def test_a_dll(self):
        self.assertEqual(pe_symbols(dll(), 0x8664), ["pparse_plugin_v1_json"])
        with self.assertRaisesRegex(Refusal, "another CPU"):
            pe_symbols(dll(), 0xAA64)
        for n in range(0x400):
            try:
                pe_symbols(dll()[:n], 0x8664)
            except Refusal:
                pass

    def test_a_dylib(self):
        self.assertEqual(macho_symbols(dylib(ARM), ARM), ["pparse_plugin_v1_json"])
        with self.assertRaisesRegex(Refusal, "another CPU"):
            macho_symbols(dylib(ARM), X86)
        fat = bytearray(struct.pack(">12I", 0xCAFEBABE, 2, X86, 3, 4096, 192, 12, ARM, 0, 8192, 192, 14))
        put(fat, 4096, dylib(X86))
        put(fat, 8192, dylib(ARM))
        for cpu in (X86, ARM):
            self.assertEqual(macho_symbols(bytes(fat), cpu), ["pparse_plugin_v1_json"])
        with self.assertRaisesRegex(Refusal, "another CPU"):
            macho_symbols(bytes(fat), 1)
        for n in range(192):
            try:
                macho_symbols(dylib(ARM)[:n], ARM)
            except Refusal:
                pass

    @unittest.skipUnless(os.environ.get("PPARSE_LIBRARIES"), "needs PPARSE_LIBRARIES, a folder of linked plugins")
    def test_linked_ones(self):
        folder = os.environ["PPARSE_LIBRARIES"]
        for n in sorted(os.listdir(folder)):
            with self.subTest(n), open(os.path.join(folder, n), "rb") as f:
                want = ["pparse_plugin_v1_" + n.rpartition(".")[0].rpartition("plugin_")[2]]
                self.assertEqual(pe_symbols(f.read(), 0x8664) if n.endswith(".dll") else macho_symbols(f.read(), ARM), want)

    @unittest.skipUnless(os.path.exists(RUST), "needs the release host")
    def test_those_of_other_systems_are_reported(self):
        others = [e for e in NATIVE if e != OWN]
        with tempfile.TemporaryDirectory() as d:
            for e in others:
                with open(os.path.join(d, "json" + e), "wb") as f:
                    f.write(dll())
            for cmd in ([RUST], [sys.executable, "-m", "thirdparty.pparse"]):
                r = subprocess.run([*cmd, "plugins", "-v", "--plugins", d], capture_output=True, text=True, env=dict(os.environ, PYTHONPATH=PYPATH))
                self.assertEqual(r.stderr.count("a native plugin for another system"), len(others), r.stderr)


if __name__ == "__main__":
    unittest.main()
