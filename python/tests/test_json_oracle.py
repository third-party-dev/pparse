"""Oracle comparison: the json plugin against the current pparse json parser (read only, never modified)
and Python's own ``json`` module, on valid documents.

Documented differences:

* Duplicate keys. The old parser and Python keep the last value in a dict; the plugin keeps both
  members in the tree and the deref view resolves to the last, so the comparison agrees, but the old
  parser cannot show the earlier one.
* Numbers over 64 bits are exact integers in the plugin (a bigint value), and floats are the nearest
  f64 with the original text in the span; the old parser returns Python's ``int`` and ``float``.
  They agree for every finite value in the corpus.
* Strings with escapes. The old parser returns garbage for some of them (see OLD_DIFFERS); the
  plugin agrees with Python's json on every document.
* Malformed and truncated input. The old parser records an error and returns what it has; the plugin
  fails the node with a code (``malformed``, ``truncated``) and keeps the committed part. These are
  compared in test_json.py and the Rust tests, not here.
"""

import json
import pathlib
import os
import struct
import subprocess
import sys
import tempfile
import unittest
import warnings

from tests import ALONE, FIXTURES, LEGACY
from tests.test_json import SO, make
from thirdparty.pparse import cbor
from thirdparty.pparse.driver import DONE
from thirdparty.pparse.handle import NodeHandle

OLD = os.path.join(LEGACY, "src")


OLD_SCRIPT = """
import json, sys
from thirdparty.pparse.view.json import Json
v = Json().open_fpath(sys.argv[1])
ch = v.root_node().child_nodes()
print(json.dumps([bool(v.complete), ch[0].value if ch else None]))
"""


def old_parse(path):
    """The old parser's ("ok", value) for a file, ("error", None) if it did not complete, or None when
    it cannot run here. It shares the `thirdparty.pparse` package name with the new code, so it runs in
    its own process."""
    if not os.path.isdir(OLD):
        return None
    env = dict(os.environ, PYTHONPATH=OLD)
    try:
        r = subprocess.run([sys.executable, *ALONE, "-c", OLD_SCRIPT, path], capture_output=True, env=env, timeout=120, cwd=os.path.dirname(path))
    except (OSError, subprocess.TimeoutExpired):
        return None
    if r.returncode != 0:
        return None
    complete, value = json.loads(r.stdout)
    return ("ok", value) if complete else ("error", None)


def to_py(h, shape, path=()):
    """The tree as Python values, read by path (which loads what shallow mode left unloaded); `shape`
    (the expected value) says object or array."""
    v = h.value(*path)
    if isinstance(v, cbor.Float):
        return struct.unpack("<d", struct.pack("<Q", v.bits))[0]
    if not isinstance(v, NodeHandle):
        return v
    if isinstance(shape, dict):
        return {k: to_py(h, shape.get(k), path + (k,)) for k in h.keys(*path)}
    return [to_py(h, shape[i] if i < len(shape) else None, path + (i,)) for i in range(h.len(*path))]


# Documents where the old parser is wrong (the plugin and Python's json agree with each other).
OLD_DIFFERS = {
    # A string with escapes: the old parser's output repeats part of the string before the decoded text.
    "corpus-3": "escaped strings",
}

CORPUS = [
    b"{}",
    b"[]",
    b'{"a": 1, "b": [true, false, null], "c": {"d": "e"}}',
    b'{"s": "caf\\u00e9 \\ud83d\\ude00 \\n\\t\\"\\\\ \\/", "u": "caf\xc3\xa9 \xf0\x9f\x98\x80"}',
    b'{"n": [0, -0, 1, -1, 12, 1.5, -2.5e3, 1E2, 0.1, 123456789012345678901234567890, 1e-7]}',
    b'{"x": 1, "x": {"y": 2}, "x": [3]}',
    b'  {  "sp" :  [ 1 ,\n 2 ]  }  ',
    b'{"deep": ' + b"[" * 40 + b"1" + b"]" * 40 + b"}",
    b'{"empty": "", "e2": {}, "e3": [], "e4": [[]], "k\\u00e9": 1}',
    b'{"long": "' + b"y" * 10000 + b'"}',
]


class Oracle(unittest.TestCase):
    def test_against_python_json_and_the_old_parser(self):
        paths = [os.path.join(FIXTURES, n) for n in ("mixed.json", "nested.json", "duplicates.json")]
        docs = [(f"corpus-{i}", c) for i, c in enumerate(CORPUS)] + [(os.path.basename(p), pathlib.Path(p).read_bytes()) for p in paths]
        compared = 0
        for name, data in docs:
            if not data.lstrip().startswith((b"{", b"[")):
                continue
            expected = json.loads(data.decode())
            mode = "object" if data.lstrip().startswith(b"{") else "array"
            for shallow in (False, True):
                with self.subTest(doc=name, shallow=shallow):
                    d, root = make(data, mode=mode, shallow=shallow, kind=mode)
                    self.assertEqual(d.load_all(root), DONE)
                    self.assertEqual(to_py(d.handle(root), expected), expected)
            with tempfile.TemporaryDirectory() as tmp:
                path = os.path.join(tmp, "doc.json")
                pathlib.Path(path).write_bytes(data)
                old = old_parse(path)
            if old is None:
                continue  # the old package is not available here
            if name in OLD_DIFFERS:
                self.assertNotEqual(old, ("ok", expected), "the old parser now agrees: drop %s from OLD_DIFFERS" % name)
                continue
            with self.subTest(doc=name, oracle="old pparse"):
                self.assertEqual(old, ("ok", expected))
            compared += 1
        if compared == 0:
            warnings.warn("the old pparse could not run here (missing dependencies?): only Python's json was compared")


if __name__ == "__main__":
    unittest.main()
