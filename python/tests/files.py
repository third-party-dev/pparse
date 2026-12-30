"""Helpers for the tests of formats (no tests here): files to write, find and damage."""

import importlib.util
import os
import tempfile
import unittest

from tests import fixture_path, harmless, xor_fixtures
from tests.test_formats import errors, opened


def generator(name):
    """A script of fixtures/generators of pparse, as a module."""
    spec = importlib.util.spec_from_file_location(name + "_fixtures", os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "fixtures", "generators", name + ".py"))
    made = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(made)
    return made


class Files(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.dir = d.name

    def file(self, data, name):
        path = os.path.join(self.dir, name)
        data = data.encode() if isinstance(data, str) else data
        if os.path.islink(path):
            xor_fixtures.forget(path)
        if harmless.program(data):  # also a damaged one: only in memory
            return xor_fixtures.link(data, path)
        with open(path, "wb") as f:
            f.write(data)
        return path


def there(folder, *names):
    return [fixture_path(os.path.join(folder, n)) for n in names]


def all_errors(r, n):
    return errors(r, n) + [e for c in r.store.children(n) for e in all_errors(r, c)]


def damage(test, path, ns, step):
    with open(path, "rb") as f:
        data = f.read()
    for i in range(0, len(data), step):
        opened(test.file(data[:i] + bytes([data[i] ^ 0xFF]) + data[i + 1 :], "a.x"), ns)
