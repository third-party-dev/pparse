"""The ``python -m thirdparty.pparse`` CLI and the Python discovery: the same options, output and exit
codes as the Rust CLI, and the same tree for every plugin kind (port of pparse-host/tests/cli.rs)."""

import io
import os
import re
import shutil
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout

from tests import FIXTURES, PYPATH, ROOT
from tests.test_loaders import HAVE_WASMTIME, SO, WASM
from thirdparty.pparse import cbor, cli, help, hunt_search
from thirdparty.pparse.cli import main
from thirdparty.pparse.discovery import Discovery
from thirdparty.pparse.store import Store

LREC = os.path.join(FIXTURES, "conformance", "all.lrec")


def run(*args, env=None):
    """(exit code, stdout, stderr); PPARSE_PLUGINS is unset unless ``env`` gives it."""
    out, err = io.StringIO(), io.StringIO()
    old = os.environ.pop("PPARSE_PLUGINS", None)
    if env:
        os.environ["PPARSE_PLUGINS"] = env
    try:
        with redirect_stdout(out), redirect_stderr(err):
            code = main(list(args))
    finally:
        os.environ.pop("PPARSE_PLUGINS", None)
        if old is not None:
            os.environ["PPARSE_PLUGINS"] = old
    return code, out.getvalue(), err.getvalue()


def rpc_dir(root):
    d = os.path.join(root, "rpc")
    os.makedirs(d)
    with open(os.path.join(d, "conformance.pparse-rpc"), "w") as f:
        f.write("exec %s\narg -m\narg thirdparty.pparse.examples.conformance\nenv PYTHONPATH=%s\n" % (sys.executable, PYPATH))
    return d


def native_dir(root):
    d = os.path.join(root, "native")
    os.makedirs(d)
    shutil.copy(SO, os.path.join(d, "conformance.so"))
    return d


def wasm_dir(root):
    d = os.path.join(root, "wasm")
    os.makedirs(d)
    shutil.copy(WASM, os.path.join(d, "conformance.wasm"))
    return d


class Cli(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="pparse-cli-")
        cls.dirs = [("rpc", rpc_dir(cls.tmp))]
        if SO:
            cls.dirs.append(("native", native_dir(cls.tmp)))
        if HAVE_WASMTIME and os.path.exists(WASM):
            cls.dirs.append(("wasm", wasm_dir(cls.tmp)))

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def parse(self, d, *extra):
        code, out, err = run("parse", LREC, "--plugins", d, *extra)
        self.assertEqual(code, 0, err)
        return out

    def test_the_tree_is_the_same_for_every_plugin_kind(self):
        trees = [(k, self.parse(d)) for k, d in self.dirs]
        self.assertIn("text", trees[0][1])
        for k, t in trees[1:]:
            self.assertEqual(t, trees[0][1], k)

    def test_budget_and_fresh_contexts_do_not_change_the_tree(self):
        d = self.dirs[0][1]
        base = self.parse(d)
        for extra in (["--budget", "1"], ["--fresh-contexts"], ["--budget", "3", "--fresh-contexts"]):
            self.assertEqual(self.parse(d, *extra), base, extra)

    def test_dump_formats(self):
        d = self.dirs[0][1]
        diag = self.parse(d, "--dump", "diag")
        self.assertGreater(len(diag.splitlines()), 3)
        self.assertIn('"text"', diag)
        js = self.parse(d, "--dump", "json")
        self.assertTrue(js.lstrip().startswith("[") and '"text"' in js, js)
        # bin: the dump imports back into a store with the same number of items as the diag lines.
        binary = io.BytesIO()
        out = io.TextIOWrapper(binary, write_through=True)
        with redirect_stdout(out):
            code = main(["parse", LREC, "--plugins", d, "--dump", "bin"])
        self.assertEqual(code, 0)
        raw = binary.getvalue()
        self.assertGreater(Store.import_dump(raw).node_count(), 5)
        r, items = cbor.Reader(raw), 0
        while r.pos < len(raw):
            r.value()
            items += 1
        self.assertEqual(items, len(diag.splitlines()))

    def test_a_recording_replays_against_every_kind(self):
        rec = os.path.join(self.tmp, "record")
        code, _, err = run("parse", LREC, "--plugins", self.dirs[0][1], "--record", rec)
        self.assertEqual(code, 0, err)
        file = os.path.join(rec, "conformance.steps")
        self.assertTrue(os.path.exists(file))
        for kind, d in self.dirs:
            code, out, err = run("replay", file, "--plugins", d)
            self.assertEqual(code, 0, "%s: %s%s" % (kind, out, err))
            self.assertIn("replayed against conformance", out)

    def test_a_changed_recording_is_reported(self):
        rec = os.path.join(self.tmp, "tamper")
        run("parse", LREC, "--plugins", self.dirs[0][1], "--record", rec)
        file = os.path.join(rec, "conformance.steps")
        with open(file, "rb") as f:
            b = bytearray(f.read())
        b[-2] ^= 0xFF
        with open(file, "wb") as f:
            f.write(b)
        code, out, _ = run("replay", file, "--plugins", self.dirs[0][1])
        self.assertEqual(code, 1)
        self.assertIn("output differs", out)

    def test_the_version_is_that_of_the_package(self):
        with open(os.path.join(os.path.dirname(__file__), "..", "pyproject.toml")) as f:
            version = re.search(r'^version = "(.*)"', f.read(), re.M)[1]
        self.assertEqual(run("--version"), (0, "pparse %s\n" % version, ""))

    def test_errors_are_clear(self):
        d = self.dirs[0][1]
        code, _, err = run("parse", LREC)
        self.assertEqual(code, 2)
        self.assertIn("no plugin directory", err)
        # PPARSE_PLUGINS stands in for --plugins.
        self.assertEqual(run("parse", LREC, env=d)[0], 0)
        other = os.path.join(self.tmp, "data.xyz")
        with open(other, "wb") as f:
            f.write(b"hello")
        code, _, err = run("parse", other, "--plugins", d)
        self.assertEqual(code, 2)
        self.assertIn("no plugin identifies data.xyz", err)
        self.assertIn("no parser or profile named nope", run("parse", LREC, "--plugins", d, "--parser", "nope")[2])
        self.assertEqual(run("parse", other, "--plugins", d, "--parser", "conformance")[0], 1)
        self.assertIn("--dump takes", run("parse", LREC, "--dump", "yaml")[2])
        self.assertIn("unknown command", run("frobnicate")[2])
        self.assertIn("--budget takes a number", run("parse", LREC, "--budget", "x")[2])
        self.assertIn("--plugins needs a value", run("parse", LREC, "--plugins")[2])
        code, out, _ = run("plugins", "--plugins", d)
        self.assertIn("conformance 0.1.0", out)

    def test_help(self):
        """The pages of spec/help.txt, in every way to ask for them, with every option that this host takes."""
        with open(os.path.join(ROOT, "spec", "help.txt"), encoding="ascii") as f, open(help.__file__.replace("help.py", "help.txt"), encoding="ascii") as g:
            text = f.read()
            self.assertEqual(g.read(), text, "copy it: cp -f spec/help.txt python/thirdparty/pparse/")
        first = run("help")
        self.assertEqual((first[0], first[1].startswith("pparse reads"), run(), run("--help")), (0, True, first, first))
        for name in list(help.pages())[1:]:
            code, out, _ = run("help", name)
            self.assertEqual((code, run(name, "--help")[1]), (0, out))
            self.assertLess(max(map(len, out.splitlines())), 80, name)
        self.assertIn("no help about nope", run("help", "nope")[2])
        self.assertEqual(run("get", "--nope"), (2, "", "pparse: unknown option --nope; see: pparse help get\n"))
        self.assertEqual(run("hunt"), (2, "", "pparse: hunt takes one or more PATHs; see: pparse help hunt\n"))
        for module in (cli, hunt_search):
            with open(module.__file__, encoding="utf-8") as f:
                for option in re.findall(r'"(--[a-z-]+)"', f.read()):
                    self.assertRegex(text, option + r"\b")


class DiscoveryTests(unittest.TestCase):
    def test_added_files_are_found_and_changed_files_rehashed(self):
        with tempfile.TemporaryDirectory() as root:
            cache = os.path.join(root, "cache")
            d = Discovery(cache_dir=cache).add_directory(os.path.join(root, "plugins"))
            os.makedirs(os.path.join(root, "plugins"))
            self.assertEqual(d.scan().plugins(), [])
            rpc = rpc_dir(root)
            d = Discovery(cache_dir=cache).add_directory(rpc)
            reg = d.scan()
            self.assertEqual([p.id for p in reg.plugins()], ["conformance"])
            self.assertEqual(d.stats.loads, 1)
            reg = d.scan()  # same bytes: answered from the cache
            self.assertEqual((d.stats.loads, d.stats.cache_hits), (0, 1))
            fresh = Discovery(cache_dir=cache).add_directory(rpc)  # a new process reads the cache dir
            fresh.scan()
            self.assertEqual((fresh.stats.loads, fresh.stats.cache_hits), (0, 1))
            # A changed descriptor has a new hash and is loaded again.
            path = os.path.join(rpc, "conformance.pparse-rpc")
            with open(path, "a") as f:
                f.write("# changed\n")
            d.scan()
            self.assertEqual(d.stats.loads, 1)

    def test_unusable_files_are_reported(self):
        with tempfile.TemporaryDirectory() as root:
            for name, data in (("bad.so", b"not elf"), ("bad.wasm", b"\0asm"), ("bad.pparse-rpc", b"nonsense\n"), ("bad.pparse-bundle", b"x")):
                with open(os.path.join(root, name), "wb") as f:
                    f.write(data)
            reg = Discovery().add_directory(root).scan()
            self.assertEqual(reg.plugins(), [])
            self.assertEqual(sorted(os.path.basename(s.path) for s in reg.skipped), ["bad.pparse-bundle", "bad.pparse-rpc", "bad.so", "bad.wasm"])
            self.assertTrue(all(s.reason for s in reg.skipped))


if __name__ == "__main__":
    unittest.main()
