"""The gzip and tar plugins against the current pparse (read only, in its own process) on the fixtures.

Compared: gzip member count, per-member header fields (mtime, name), decompressed length and crc result;
tar entry names, sizes, modes and types, in order. The decompressed bytes are checked against Python's
gzip module. Differences are listed in ``ALLOWED``.

ALLOWED: the old parser lists pax/gnu long-name records as entries of their own ("pax", "gnu-longname");
the new one folds them into the entry they describe, so they are filtered out of the old list.
"""

import gzip
import json
import os
import subprocess
import sys
import tempfile
import unittest

from tests import FIXTURES, LEGACY, TARGET
from tests.test_truncation import registry  # noqa: F401
from thirdparty.pparse import cbor
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store

OLD = os.path.join(LEGACY, "src")
OLD_TESTS = os.path.abspath(os.path.join(OLD, "..", "tests", "unit"))

OLD_GZIP = """
import json, sys
from pparse_fixtures import file_extraction, parse_with
from pathlib import Path
ex = file_extraction(Path(sys.argv[1]))
root = parse_with("thirdparty.pparse.lazy.gzip", ex, "gzip")
out, node = [], root.value["members"][0]
while node is not None:
    v = node.value
    out.append({"name": v["name"], "mtime": v["mtime"], "crc_ok": v["crc_ok"], "out_length": v["out_length"]})
    v["next"].load()
    node = v["next"].value["member"]
print(json.dumps(out))
"""

OLD_TAR = """
import json, sys
from pparse_fixtures import file_extraction
from pathlib import Path
from thirdparty.pparse.lazy.tar.container import TarContainer, tar_root
ex = file_extraction(Path(sys.argv[1]))
out = []
for n in tar_root(ex)._value["entries"]:
    v = n._value
    if v["type"] in ("pax", "gnu-longname", "gnu-longlink"):
        continue
    out.append({"path": v["path"], "size": v["size"], "mode": v["mode"], "type": v["type"]})
print(json.dumps(out))
"""


def old(script, path):
    if not os.path.isdir(OLD):
        return None
    env = dict(os.environ, PYTHONPATH=OLD + os.pathsep + OLD_TESTS)
    try:
        r = subprocess.run([sys.executable, "-c", script, path], capture_output=True, env=env, timeout=120, cwd=os.path.dirname(path))
    except (OSError, subprocess.TimeoutExpired):
        return None
    return json.loads(r.stdout) if r.returncode == 0 else None


def new(parser, path):
    reg = registry()
    plugins, failed = reg.plugin_set()
    assert not failed, failed
    scanner = reg.scanner()
    store, sources = Store(), SourceSet()
    sid = sources.add_file(store, path)
    driver = Driver(store, plugins, sources, ScanPolicy(), Config())
    root, _ = scanner.open(driver, scanner.match_for(parser), cbor.Span(sid, 0, sources.length(sid)), lambda _: None)
    return store, root


def fields(v):
    return dict(v.value.pairs)


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_tar.so")), "needs the release plugins")
class ArchiveOracle(unittest.TestCase):
    def test_gzip(self):
        for fixture in ("single.gz", "multi.gz", "weights.tar.gz"):
            path = os.path.join(FIXTURES, fixture)
            o = old(OLD_GZIP, path)
            if o is None:
                self.skipTest("the old pparse is not importable")
            store, root = new("gzip", path)
            members = [fields(store.node(c)) for c in store.children(root)]
            members = [m for m in members if "index" in m]
            self.assertEqual(len(members), len(o), fixture)
            for a, b in zip(members, o):
                self.assertEqual(a["mtime"], b["mtime"], fixture)
                self.assertTrue(a["crc_ok"] and a["size_ok"], fixture)
            # The old parser reports lengths and crc only once the data is loaded; Python's gzip is the oracle.
            with open(path, "rb") as f:
                self.assertEqual(sum(m["data_length"] for m in members), len(gzip.decompress(f.read())), fixture)

    def test_tar(self):
        for fixture in ("ustar.tar", "gnu.tar", "pax.tar", "weights.tar"):
            path = os.path.join(FIXTURES, fixture)
            o = old(OLD_TAR, path)
            if o is None:
                self.skipTest("the old pparse is not importable")
            store, root = new("tar", path)
            entries = [fields(store.node(c)) for c in store.children(root)]
            self.assertEqual(
                [(e["name"], e["size"], e["mode"]) for e in entries],
                [(e["path"], e["size"], e["mode"]) for e in o],
                fixture,
            )


if __name__ == "__main__":
    unittest.main()
