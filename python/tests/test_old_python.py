"""tools/old_python.py: the code of this package runs with Python 3.9, as far as reading can tell."""

import os
import unittest

from tests import ROOT, old_python


class OldPython(unittest.TestCase):
    @unittest.skipUnless(os.path.exists(os.path.join(ROOT, ".git")), "not a git repository")
    def test_nothing_newer_is_used(self):
        self.assertEqual(old_python.check(ROOT), [])

    def test_what_is_found(self):
        for code in ("import tomllib", "from itertools import pairwise", "zip(a, b, strict=True)", "bisect_left(a, 1, key=f)", "os.path.realpath(p, strict=True)", "isinstance(x, int | str)", "x: int | None = 1",
                     "match x:\n    case 1: pass", "n.bit_count()", "@dataclass(slots=True)\nclass A: pass"):  # fmt: skip
            self.assertEqual(len(old_python.newer(code)), 1, code)

    def test_what_is_fine(self):
        for code in ("try:\n    import tomllib\nexcept ImportError:\n    import tomli as tomllib", "from __future__ import annotations\ndef f(x: int | None) -> str | None: pass", "zip(a, b)", "a | b", "flags = 1 | 2",
                     "s.removeprefix('a')"):  # fmt: skip
            self.assertEqual(old_python.newer(code), [], code)


if __name__ == "__main__":
    unittest.main()
