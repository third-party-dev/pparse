"""Static linking (yannt-24fe, plan 8.8): a host built with the static-plugins feature and the json and numpy objects of
rust/tools/static/link.sh finds them with no --plugins, and parses as the host with the same plugins as shared libraries. Skipped
unless that host is built:

    tools/static/link.sh OUT json numpy
    PPARSE_STATIC=OUT/json.o:OUT/numpy.o CARGO_TARGET_DIR=target/static cargo build --release -p pparse-host --features static-plugins
"""

import os
import subprocess
import unittest

from tests import FIXTURES, TARGET

STATIC = os.path.join(TARGET, "static", "release", "pparse")
RUST = os.path.join(TARGET, "release", "pparse")
LIBS = [os.path.join(TARGET, "release", "libpparse_plugin_%s.so" % p) for p in ("json", "numpy")]


@unittest.skipUnless(os.path.exists(STATIC) and all(map(os.path.exists, [RUST] + LIBS)), "needs a host built with static-plugins")
class Static(unittest.TestCase):
    def run_host(self, *args, host=STATIC):
        env = {k: v for k, v in os.environ.items() if k != "PPARSE_PLUGINS"}
        return subprocess.run([host, *args], capture_output=True, env=env, timeout=300)

    def test_linked_plugins_are_found(self):
        r = self.run_host("plugins", "-v")
        self.assertEqual(r.returncode, 0, r.stderr)
        listed = r.stdout.decode().splitlines()
        self.assertIn("json 0.3.0 native", listed)
        self.assertIn("numpy 0.1.0 native", listed)
        self.assertNotIn(b"static:", r.stderr)

    def test_same_dump_as_shared_libraries(self):
        import shutil
        import tempfile

        d = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, d)
        for lib in LIBS:
            shutil.copy(lib, d)
        for name in ("matrix.npy", "mixed.json"):
            path = os.path.join(FIXTURES, name)
            linked = self.run_host("parse", path, "--dump", "json")
            shared = self.run_host("parse", path, "--dump", "json", "--plugins", d, host=RUST)
            self.assertEqual(linked.returncode, shared.returncode, linked.stderr)
            self.assertEqual(linked.stdout, shared.stdout, name)


if __name__ == "__main__":
    unittest.main()
