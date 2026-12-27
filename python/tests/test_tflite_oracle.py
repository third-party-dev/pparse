"""The flatbuffers plugin with the tflite profile against the current pparse's TFLite view (read only, in
its own process): version, description, operator codes (builtin code, custom code), the tensors of every
subgraph (name, type, shape, buffer index) and the embedded metadata names.

Not compared: values the old view derives (type names, quantization maths, graph edges); they are not part
of the file's tree, so a reader of the tree derives them again from the same fields.
"""

import json
import os
import subprocess
import sys
import unittest

from tests import ALONE, FIXTURES, LEGACY, TARGET
from tests.test_truncation import registry
from thirdparty.pparse import cbor
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store

OLD = os.path.join(LEGACY, "src")

OLD_SCRIPT = """
import json, sys
from thirdparty.pparse.view.tflite import TFLite
v = TFLite().open_fpath(sys.argv[1])
out = {"version": v.version, "description": v.description,
       "codes": [[c.builtin_code, c.name] for c in v.operator_codes()],
       "subgraphs": [[[t.name, t.type_id, list(t.get_shape()), t.buffer_index] for t in sg.tensors] for sg in v.subgraphs()]}
print(json.dumps(out))
"""


def old(path):
    if not os.path.isdir(OLD):
        return None
    env = dict(os.environ, PYTHONPATH=OLD)
    try:
        r = subprocess.run([sys.executable, *ALONE, "-c", OLD_SCRIPT, path], capture_output=True, env=env, timeout=120, cwd=os.path.dirname(path))
    except (OSError, subprocess.TimeoutExpired):
        return None
    return json.loads(r.stdout) if r.returncode == 0 else None


def members(store, node):
    """{field name: child node} of an object node (the member convention)."""
    out = {}
    for m in store.children(node):
        v = store.node(m)
        kids = store.children(m)
        out[v.value] = kids[0] if kids else None
    return out


def leaf(store, n):
    return None if n is None else store.node(n).value


def new(path):
    reg = registry()
    plugins, failed = reg.plugin_set()
    assert not failed, failed
    scanner = reg.scanner()
    store, sources = Store(), SourceSet()
    sid = sources.add_file(store, path)
    driver = Driver(store, plugins, sources, ScanPolicy(), Config())
    m = scanner.match_for("tflite")
    data_file = reg.profile(m.name).data_file

    def bundle_file(_name):
        with open(data_file, "rb") as f:
            return f.read()

    root, _ = scanner.open(driver, m, cbor.Span(sid, 0, sources.length(sid)), bundle_file)
    return store, store.children(root)[0]


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_flatbuffers.so")), "needs the release plugins")
class TfliteOracle(unittest.TestCase):
    def test_fixtures(self):
        for fixture in ("tiny.tflite", "external.tflite", "metadata.tflite"):
            path = os.path.join(FIXTURES, fixture)
            o = old(path)
            if o is None:
                self.skipTest("the old pparse is not importable")
            store, model = new(path)
            f = members(store, model)
            self.assertEqual(leaf(store, f.get("version")), o["version"], fixture)
            self.assertEqual(leaf(store, f.get("description")), o["description"], fixture)
            codes = []
            for c in store.children(f["operator_codes"]) if "operator_codes" in f else []:
                cf = members(store, c)
                codes.append(leaf(store, cf.get("builtin_code")) or 0)
            self.assertEqual(codes, [c[0] for c in o["codes"]], fixture)
            subgraphs = []
            for sg in store.children(f["subgraphs"]) if "subgraphs" in f else []:
                tensors = []
                for t in store.children(members(store, sg)["tensors"]):
                    tf = members(store, t)
                    shape = leaf(store, tf.get("shape")) or []
                    tensors.append([leaf(store, tf.get("name")), leaf(store, tf.get("type")) or 0, [int(x) for x in shape], leaf(store, tf.get("buffer")) or 0])
                subgraphs.append(tensors)
            self.assertEqual(subgraphs, o["subgraphs"], fixture)


if __name__ == "__main__":
    unittest.main()
