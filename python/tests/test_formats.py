"""Helpers for the tests of formats (no tests here): open a path, list nodes, compare the two hosts."""

import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

from tests import PYPATH
from tests.test_truncation import _REG, registry
from tests.test_two_host import rust_binary
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store
from thirdparty.pparse.unipath import Resolver


def opened(path, part, config=Config(), load=True, **given):
    """A resolver over the file, and the node of the path, with all under it loaded. ``given``: what a parser takes beside it."""
    reg = registry()
    plugins, failed = reg.plugin_set()
    assert not failed, failed
    store, sources = Store(), SourceSet()
    driver = Driver(store, plugins, sources, ScanPolicy(), config)

    def open_file(p):
        sid = sources.add_file(store, p)
        return sid, sources.length(sid)

    r = Resolver(driver, open_file)
    for name, paths in given.items():
        r.give(name, *paths)
    node = r.node(path, part)
    if load:
        driver.load_all(node)
    return r, node


def errors(r, n):
    return [(e.code, e.message) for _, e in r.store.errors(n)]


def nodes(r, root, kind):
    """(value, errors) of the children with that kind, or of all below the node for ``None``."""
    out, todo = [], list(r.store.children(root))
    while todo:
        n = todo.pop(0)
        if kind is None or r.store.kind_of(n) == kind:
            v = r.store.node(n).value
            out.append((dict(v.pairs) if hasattr(v, "pairs") else v, errors(r, n)))
        if kind is None:
            todo += r.store.children(n)
    return out


def read(r, path, part):
    """The bytes a path stands for."""
    return b"".join(r.pieces(r.data(r.resolve(path, part))))


def both(test, parts, files, whole=False, more=()):
    """``pparse get`` with these parts gives the same on both hosts, as text, bytes and dump. ``whole``: so does
    ``pparse parse`` of the files, also in the smallest steps. ``more``: options for all of them."""
    registry()
    rust = rust_binary()
    if rust is None:
        test.skipTest("the Rust host cannot be built here")
    env = dict(os.environ, PYTHONPATH=PYPATH)
    jobs = [["get", f, *parts] + mode for f in files for mode in ([], ["--bytes"], ["--dump", "bin"])]
    if whole:
        jobs += [["parse", f] + mode for f in files for mode in (["-v"], ["--dump", "bin"], ["--dump", "bin", "--budget", "1", "--fresh-contexts"])]

    def run(job):
        hosts = ([rust], [sys.executable, "-m", "thirdparty.pparse"])
        return [subprocess.run(h + job + [*more, "--plugins", _REG["d"]], capture_output=True, env=env) for h in hosts]

    with ThreadPoolExecutor(4) as pool:
        for job, (a, b) in zip(jobs, pool.map(run, jobs)):
            with test.subTest(job=job):
                test.assertEqual((a.returncode, a.stdout, a.stderr), (b.returncode, b.stdout, b.stderr))
                test.assertNotIn(b"Traceback", b.stderr)
