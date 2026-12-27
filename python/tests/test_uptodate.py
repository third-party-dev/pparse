"""tools/uptodate.py: is a program older than what it is made from?"""

import importlib.util
import os
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location("uptodate", os.path.join(HERE, "..", "..", "tools", "uptodate.py"))
uptodate = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(uptodate)


class UpToDate(unittest.TestCase):
    def test_only_sources_count(self):
        with tempfile.TemporaryDirectory() as d:

            def put(name, time):
                p = os.path.join(d, name)
                os.makedirs(os.path.dirname(p), exist_ok=True)
                open(p, "w").close()
                os.utime(p, (time, time))
                return p

            program = put("out/program", 100)
            rust = os.path.join(d, "rust")
            put("rust/src/lib.rs", 99)
            for other in ("rust/target/x.rs", "rust/tests/x.rs", "rust/src/notes.txt", "rust/test_x.py"):
                put(other, 200)
            self.assertIsNone(uptodate.younger(program, rust))
            self.assertIsNone(uptodate.out_of_date(program, "just full", rust))
            changed = put("rust/src/lib.rs", 101)
            self.assertEqual(uptodate.younger(program, rust), changed)
            self.assertEqual(uptodate.younger(program, rust, os.path.join(d, "out")), changed)
            self.assertRegex(uptodate.out_of_date(program, "just full", rust), "^program is out of date: .*lib.rs was changed after it was built; just full$")


if __name__ == "__main__":
    unittest.main()
