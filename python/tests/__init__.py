"""Where everything is that the tests use. ``cases.py`` has what the shared suites run on.

``pparse-models`` runs some of these modules too, with its own ``__init__`` and ``cases`` in place of these: nothing here may
name a folder in another way than with these constants.
"""

import importlib.util
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
#: The package pparse, its Python host, and the Cargo workspace that has the host in Rust.
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
PYDIR = os.path.join(ROOT, "python")
RUST_DIR = os.path.join(ROOT, "rust")

#: What a program that a test starts needs as PYTHONPATH.
PYPATH = PYDIR
#: wasmtime can come from a folder of its own (tools/quick.py takes it from the cache), which a host that a test starts needs, too.
_wasmtime = importlib.util.find_spec("wasmtime")
if _wasmtime and _wasmtime.origin:
    PYPATH += os.pathsep + os.path.dirname(os.path.dirname(_wasmtime.origin))
#: Builds (release/, debug/, wasm32v1-none/release/), files to parse, and the schema bundles beside the plugins.
TARGET = os.path.join(RUST_DIR, "target")


def tool(name):
    """A module of pparse's tools."""
    spec = importlib.util.spec_from_file_location(name, os.path.join(ROOT, "tools", name + ".py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


harmless, old_python, xor_fixtures = tool("harmless"), tool("old_python"), tool("xor_fixtures")
FIXTURES = os.path.join(ROOT, "fixtures")
BUNDLES = os.path.join(FIXTURES, "bundles")

#: The first pparse, which tests compare with. They are skipped where it is not (scripts/legacy.sh of yannt gets it).
LEGACY = os.environ.get("PPARSE_LEGACY") or os.path.abspath(os.path.join(ROOT, "..", "..", "legacy", "pparse"))
#: Python doesn't look for modules in the current folder with this. It can be told so from 3.11 on; before, that folder has to have none.
ALONE = ["-" + "P"] if sys.version_info >= (3, 11) else []

# Dumps are compared here, so the command lines that the tests run leave out the random UUID of the parse.
os.environ.setdefault("PPARSE_PARSE_ID", "none")


def fixture_path(name):
    """The path of a fixture by its plain name. Programs are committed encoded, and are here only in memory (tools/xor_fixtures.py)."""
    return xor_fixtures.path(FIXTURES, name)


def has_plugins(*names):
    """Are the release builds of the plugins here? Those for models are only where pparse-models runs the tests."""
    return all(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_%s.so" % n)) for n in names)


def needs(*names):
    """For a test of the hosts that uses a format of models."""
    return unittest.skipUnless(has_plugins(*names), "uses the plugins %s: pparse-models runs it" % ", ".join(names))
