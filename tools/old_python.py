#!/usr/bin/env python3
"""Does the Python code of a package need a newer Python than the package promises (3.9)?

    python3 tools/old_python.py [FOLDER of a repository...]        lists the places, and fails if there is one

It reads the files and doesn't run them, so that it works with every Python. It knows the syntax, and of the library what is listed here: what our code used, or is likely to
use. The tests with Python 3.9 itself (`./do init yannt-venv-py3.9`) are the proof; this is the check that costs nothing.
"""

import ast
import os
import subprocess
import sys

OLDEST = (3, 9)
#: Modules that came later. An import inside `try` with `except ImportError` is fine.
MODULES = {"tomllib": "3.11", "compression": "3.14", "annotationlib": "3.14"}
#: Arguments: {function: (arguments, since)}
ARGUMENTS = {"zip": ({"strict"}, "3.10"), "realpath": ({"strict"}, "3.10"), "dataclass": ({"slots", "kw_only", "weakref_slot"}, "3.10"),
             **{n: ({"key"}, "3.10") for n in ("bisect", "bisect_left", "bisect_right", "insort", "insort_left", "insort_right")},
             "TemporaryDirectory": ({"ignore_cleanup_errors", "delete"}, "3.10"), "NamedTemporaryFile": ({"delete_on_close"}, "3.12"), "rmtree": ({"onexc"}, "3.12")}  # fmt: skip
#: Names of the library that came later, as attributes or in `from ... import`.
NAMES = {"pairwise": "3.10", "batched": "3.12", "bit_count": "3.10", "file_digest": "3.11", "StrEnum": "3.11", "TaskGroup": "3.11", "KW_ONLY": "3.10",
         "is_junction": "3.12", "walk_up": "3.12", "add_note": "3.11", "EllipsisType": "3.10", "NoneType": "3.10", "UnionType": "3.10", "packages_distributions": "3.10"}  # fmt: skip
#: Names of the language that came later.
BUILTINS = {"aiter": "3.10", "anext": "3.10", "ExceptionGroup": "3.11", "BaseExceptionGroup": "3.11", "EncodingWarning": "3.10", "PythonFinalizationError": "3.13"}
TYPES = {"int", "str", "bytes", "float", "bool", "list", "dict", "tuple", "set", "type", "object", "bytearray"}


def guarded(tree):
    """The nodes in a `try` that catches an ImportError."""
    out = set()
    for n in ast.walk(tree):
        if isinstance(n, ast.Try) and any(h.type is None or "ImportError" in ast.dump(h.type) or "ModuleNotFoundError" in ast.dump(h.type) for h in n.handlers):
            out.update(id(x) for s in n.body for x in ast.walk(s))
    return out


def annotations(tree):
    """The nodes that are not evaluated, if the module says so."""
    if not any(isinstance(n, ast.ImportFrom) and n.module == "__future__" and any(a.name == "annotations" for a in n.names) for n in tree.body):
        return set()
    parts = [getattr(n, f, None) for n in ast.walk(tree) for f in ("annotation", "returns")]
    return {id(x) for p in parts if isinstance(p, ast.AST) for x in ast.walk(p)}


def newer(source, name="<code>"):
    """[(line, what, since)]"""
    try:
        tree = ast.parse(source, name, feature_version=OLDEST)
    except SyntaxError as e:
        return [(e.lineno or 0, "syntax: %s" % e.msg, "later than 3.9")]
    fine, unread, out = guarded(tree), annotations(tree), []
    for n in ast.walk(tree):
        found = []
        if isinstance(n, ast.Import):
            found = [(a.name, MODULES.get(a.name.split(".")[0])) for a in n.names]
        elif isinstance(n, ast.ImportFrom) and n.level == 0:
            found = [(n.module, MODULES.get((n.module or "").split(".")[0])), *((a.name, NAMES.get(a.name)) for a in n.names)]
        elif isinstance(n, ast.Call):
            called = n.func.attr if isinstance(n.func, ast.Attribute) else getattr(n.func, "id", None)
            names, since = ARGUMENTS.get(called, ((), None))
            found = [("%s(%s=)" % (called, k.arg), since) for k in n.keywords if k.arg in names]
        elif isinstance(n, ast.Attribute):
            found = [("." + n.attr, NAMES.get(n.attr))]
        elif isinstance(n, ast.Name) and isinstance(n.ctx, ast.Load):
            found = [(n.id, BUILTINS.get(n.id))]
        elif isinstance(n, ast.BinOp) and isinstance(n.op, ast.BitOr) and id(n) not in unread:
            sides = (n.left, n.right)
            if any(isinstance(s, ast.Name) and s.id in TYPES or isinstance(s, ast.Constant) and s.value is None for s in sides):
                found = [("a type written as A | B", "3.10")]
        elif type(n).__name__ == "Match":
            found = [("match", "3.10")]
        elif isinstance(n, ast.Constant) and n.value == "-" + "P":
            found = [("python -P", "3.11")]
        if id(n) not in fine:
            out += [(n.lineno, what, since) for what, since in found if since]
    return sorted(set(out))


def check(folder):
    """What the Python files that git has or would take need, as lines."""
    names = subprocess.run(["git", "-C", folder, "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.py"], capture_output=True, check=True).stdout.decode().split("\0")
    out = []
    for name in filter(None, names):
        path = os.path.join(folder, name)
        # What makes fixtures is run by hand, and a few of them are made with what only a new Python has.
        if os.path.isfile(path) and not name.startswith("fixtures/generators/"):
            with open(path, "rb") as f:
                out += ["%s:%d: %s needs Python %s" % (name, *x) for x in newer(f.read(), name)]
    return out


if __name__ == "__main__":
    bad = [x for folder in sys.argv[1:] or [os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")] for x in check(folder)]
    print("\n".join(bad) or "nothing newer than Python 3.9")
    sys.exit(bool(bad))
