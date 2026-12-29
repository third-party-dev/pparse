"""tools/harmless.py: no file of this package makes a virus scanner stop, or runs by accident. The samples are only in memory."""

import gzip
import io
import pickle
import struct
import zipfile
import os
import unittest

from tests import ROOT, fixture_path, harmless, xor_fixtures


class Calls:
    def __init__(self, what, *given):
        self.how = what, given

    def __reduce__(self):
        return self.how


def zipped(name, data):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr(name, data)
    return out.getvalue()


class Harmless(unittest.TestCase):
    @unittest.skipUnless(os.path.exists(os.path.join(ROOT, ".git")), "not a git repository")
    def test_nothing_harmful_is_committed(self):
        self.assertEqual(harmless.check(ROOT), [])

    def test_programs(self):
        names = xor_fixtures.encoded(os.path.join(ROOT, "fixtures"))
        self.assertGreater(len(names), 5)
        for name in names:
            with open(fixture_path(name), "rb") as f:
                data = f.read()
            self.assertRegex("".join(harmless.problems(data)), "^(ELF|PE|Mach-O|universal Mach-O|DEX): encode it")
            self.assertRegex("".join(harmless.problems(zipped("a", data))), "^a: (ELF|PE|Mach-O|universal Mach-O|DEX): encode it")
        self.assertEqual(harmless.problems(b"dex\n035\0" + bytes(100)), ["DEX: encode it with tools/xor_fixtures.py"])
        for other in (b"", b"MZ", b"MZ but this is a text", struct.pack(">HHI", 0xACED, 5, 0), bytes(1000)):
            self.assertEqual(harmless.problems(other), [])

    def test_pickles(self):
        for p in range(6):
            for what, name in ((Calls(eval, "1"), "eval"), (Calls(os.system, "true"), "system"), (Calls(getattr, 1, "real"), "getattr")):
                data = pickle.dumps(["builtins", {"a": what, "b": what}], p)
                self.assertRegex("|".join(harmless.problems(data)), r"^a pickle that calls \w+\.%s$" % name)
                self.assertRegex("|".join(harmless.problems(zipped("m/data.pkl", data))), r"^m/data.pkl: a pickle that calls \w+\.%s$" % name)
            self.assertEqual(harmless.problems(pickle.dumps(["os", "system", {"eval": 1}, ValueError("x"), {1, 2}], p)), [])

    def test_bombs(self):
        for data in (gzip.compress(bytes(32 << 20)), zipped("a", bytes(32 << 20))):
            self.assertEqual(harmless.problems(data), ["unpacks to more than 500 times its size"])
        self.assertEqual(harmless.problems(gzip.compress(bytes(1 << 20))), [])


if __name__ == "__main__":
    unittest.main()
