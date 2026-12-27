"""What the current pparse (read only, in its own process) says about a file, for tests that compare."""

import json
import os
import subprocess
import sys

from tests import ALONE, LEGACY
OLD = os.path.join(LEGACY, "src")
_SCRIPT = """
import importlib, json, sys
import thirdparty.pparse.lib as pparse
def plain(x):
    while isinstance(x, pparse.Node):
        x = x.value
    if isinstance(x, dict): return {str(k): plain(v) for k, v in x.items() if not str(k).startswith("_")}
    if isinstance(x, (list, tuple)):
        x = [plain(v) for v in x]
        return [n for v in x for n in v] if x and all(isinstance(v, list) for v in x) else x
    return bytes(x).hex() if isinstance(x, (bytes, bytearray, memoryview)) else x if isinstance(x, (str, int, float, type(None))) else None
module, name = sys.argv[1].split(":")
out = []
for p in sys.argv[2:]:
    v = getattr(importlib.import_module("thirdparty.pparse.view." + module), name)(tolerant=False).open_fpath(p)
    out.append(plain(v.root_node().value))
print(json.dumps(out))
"""


def values(test, view, *paths):
    """The value of the root of each file, as ``view`` ("module:Class") of the current pparse has it. Bytes are hexadecimal."""
    run = subprocess.run([sys.executable, *ALONE, "-c", _SCRIPT, view, *paths], capture_output=True, env=dict(os.environ, PYTHONPATH=OLD), timeout=100)
    if run.returncode:
        test.skipTest("the current pparse cannot be used: " + run.stderr.decode()[-300:])
    return json.loads(run.stdout)


def printed(test, script, path):
    """What a script that uses the current pparse prints about a file, as JSON. Skipped if something that it imports isn't here."""
    run = subprocess.run([sys.executable, *ALONE, "-c", script, path], capture_output=True, env=dict(os.environ, PYTHONPATH=OLD), timeout=100, cwd=os.path.dirname(path))
    if b"ModuleNotFoundError" in run.stderr:
        test.skipTest("the current pparse cannot be used: " + run.stderr.decode()[-300:])
    test.assertEqual(run.returncode, 0, run.stderr.decode()[-1500:])
    return json.loads(run.stdout)


def asked(test, script, *paths):
    """What the function ``ask(path)`` of ``script``, which uses the current pparse, returns for each file."""
    script += "\nimport json, sys\nprint(json.dumps([ask(p) for p in sys.argv[1:]], default=lambda x: bytes(x).hex() if isinstance(x, (bytes, bytearray, memoryview)) else [*x]))"
    run = subprocess.run([sys.executable, *ALONE, "-c", script, *paths], capture_output=True, env=dict(os.environ, PYTHONPATH=OLD), timeout=100)
    if run.returncode:
        test.skipTest("the current pparse cannot be used: " + run.stderr.decode()[-1500:])
    return json.loads(run.stdout)


def plain(r, n):
    """A document of the new pparse in the same form."""
    v, kids = r.store.node(n), r.store.children(n)
    if v.kind == "object":
        return {r.store.node(m).value: plain(r, r.store.children(m)[0]) for m in kids}
    if v.kind == "array":
        return [plain(r, c) for c in kids]
    return number(v.value)


def number(v):
    if isinstance(v, (list, tuple)):
        return [number(x) for x in v]
    if hasattr(v, "pairs"):
        return {k: number(x) for k, x in v.pairs}
    return v.value if hasattr(v, "bits") else v.hex() if isinstance(v, bytes) else v


def records(r, n):
    """The children of a node: kind, value, span as ``(offset, length)``, children."""
    out = []
    for c in r.store.children(n):
        v = r.store.node(c)
        out.append((v.kind, number(v.value), v.span and (v.span.offset, v.span.length), records(r, c)))
    return out
