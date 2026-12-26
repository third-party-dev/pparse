"""Helpers for the tests of formats (no tests here): files to write, find and damage."""

import os
import tempfile
import unittest

from tests import FIXTURES
from tests.test_formats import errors, opened


class Files(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.dir = d.name

    def file(self, data, name):
        path = os.path.join(self.dir, name)
        with open(path, "wb") as f:
            f.write(data.encode() if isinstance(data, str) else data)
        return path


def there(folder, *names):
    return [os.path.join(FIXTURES, folder, n) for n in names]


def all_errors(r, n):
    return errors(r, n) + [e for c in r.store.children(n) for e in all_errors(r, c)]


def damage(test, path, ns, step):
    with open(path, "rb") as f:
        data = f.read()
    for i in range(0, len(data), step):
        opened(test.file(data[:i] + bytes([data[i] ^ 0xFF]) + data[i + 1 :], "a.x"), ns)
