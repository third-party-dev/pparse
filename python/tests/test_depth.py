"""``pparse parse --depth N`` on both hosts."""

import os
import subprocess
import sys
import unittest

from tests import FIXTURES, PYPATH
from tests.test_truncation import _REG, registry
from tests.test_two_host import rust_binary


class Depth(unittest.TestCase):
    def test_depth_limits_what_is_loaded(self):
        """What the command line says goes before "load everything", which is what most formats say about themselves."""
        registry()
        rust, env = rust_binary(), dict(os.environ, PYTHONPATH=PYPATH)
        hosts = ([[rust]] if rust else []) + [[sys.executable, "-m", "thirdparty.pparse"]]
        for name in ("weights.tar.gz",):
            sizes = []
            for depth in (["--depth", "0"], ["--depth", "1"], ["--depth", "3"], []):
                out = [subprocess.run([*h, "parse", os.path.join(FIXTURES, name), "--plugins", _REG["d"], *depth], capture_output=True, env=env) for h in hosts]
                self.assertEqual(out[0].stdout, out[-1].stdout)
                sizes.append(out[0].stdout.count(b"\n"))
            self.assertEqual(sizes, sorted(sizes), name)
            self.assertLess(0, sizes[0], name)
            self.assertLess(sizes[0], sizes[-1], name)


if __name__ == "__main__":
    unittest.main()
