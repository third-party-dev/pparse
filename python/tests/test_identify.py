"""Entries of zip, tar and gzip are identified by the host with the rules for files (spec/identification.md,
"Inside containers"): every file of the identification test, packed into one archive, opens with the parser it
opens with on its own, on both hosts. And what a missing plugin leaves behind."""

import io
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile
import gzip

from tests import FIXTURES, PYPATH, TARGET, fixture_path, has_plugins, needs
from tests.cases import FIXTURE_PARSERS, MESSAGES, PLUGIN_OF, TABLES, made
from tests.test_truncation import registry
from tests.test_two_host import rust_binary
from thirdparty.pparse import cbor
from thirdparty.pparse.discovery import Discovery
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store


def open_file(plugins, path, config=Config(), then=None):
    reg = Discovery().add_directory(plugins).scan()
    loaded, failed = reg.plugin_set()
    assert not failed, failed
    store, sources = Store(), SourceSet()
    sid = sources.add_file(store, path)
    span = cbor.Span(sid, 0, sources.length(sid))
    driver = Driver(store, loaded, sources, ScanPolicy(), config)
    ((plugin, profile),) = driver.identify(path, span)
    assert profile is None
    root = driver.add_root(plugin, None, None, span)
    driver.load_all(root)
    if then is not None:
        then(driver, root)
    sources.close()
    return store, root


def nodes(store):
    todo = list(store.roots())
    for n in todo:
        todo.extend(store.children(n))
    return todo


def opened(store, n, out=None):
    """Every entry's name (or a gzip stream's) with the parsers its data was opened with."""
    out = {} if out is None else out
    v = store.node(n)
    if v.kind == "entry" or v.kind == "stream":
        name = next((x for k, x in v.value.pairs if k == "name"), "")
        found = []
        todo = list(store.children(n))
        for c in todo:
            w = store.node(c)
            if w.kind == "data" and w.parser.id == v.parser.id:
                todo.extend(store.children(c))
            else:
                found.append((w.parser.id, c))
        out[name] = found
        return out
    for c in store.children(n):
        opened(store, c, out)
    return out



@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_zip.so")), "needs the release plugins")
class InContainers(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="pparse-identify-")
        registry()
        from tests.test_truncation import _REG

        cls.plugins = os.path.join(cls.tmp, "plugins")
        shutil.copytree(_REG["d"], cls.plugins)
        if has_plugins("safetensors_index"):
            shutil.copy(os.path.join(TARGET, "release", "libpparse_plugin_safetensors_index.so"), os.path.join(cls.plugins, "safetensors_index.so"))
        files = os.path.join(cls.tmp, "files")
        os.mkdir(files)
        want = {os.path.join(files, n): p for n, p in made(files).items() if not n.startswith("many")}
        want.update({fixture_path(n): p for n, p in FIXTURE_PARSERS.items()})
        # Bytes that only start like a pickle.
        noise = os.path.join(files, "noise.bin")
        with open(noise, "wb") as f:
            f.write(b"\x80\x02" + bytes(range(128, 256)) * 9)
        want[noise] = None
        # An empty entry is not opened: there is nothing to see.
        cls.want = {"some/dir/" + os.path.basename(p): (None if os.path.getsize(p) == 0 else w) for p, w in want.items()}
        cls.archives = {k: os.path.join(cls.tmp, k) for k in ("all.tar", "all.zip", "all.tar.gz")}
        with tarfile.open(cls.archives["all.tar"], "w", dereference=True) as t, zipfile.ZipFile(cls.archives["all.zip"], "w") as z:
            for i, p in enumerate(want):
                name = "some/dir/" + os.path.basename(p)
                t.add(p, name)
                z.write(p, name, zipfile.ZIP_DEFLATED if i % 2 else zipfile.ZIP_STORED)
        with open(cls.archives["all.tar"], "rb") as f, open(cls.archives["all.tar.gz"], "wb") as g:
            g.write(gzip.compress(f.read()))

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def check(self, store, root):
        got = opened(store, root)
        for name, parser in self.want.items():
            with self.subTest(name):
                plugin = "flatbuffers" if parser in TABLES else "protobuf" if parser in MESSAGES else PLUGIN_OF.get(parser, parser)
                self.assertEqual([p for p, _ in got[name]], [plugin] if plugin else [])

    def test_a_tar(self):
        self.check(*open_file(self.plugins, self.archives["all.tar"]))

    def test_a_zip(self):
        self.check(*open_file(self.plugins, self.archives["all.zip"]))

    def test_a_tar_in_a_gzip(self):
        store, root = open_file(self.plugins, self.archives["all.tar.gz"])
        ((parser, tar),) = opened(store, root)[""]
        self.assertEqual(parser, "tar")
        self.check(store, tar)

    def test_the_rust_host_makes_the_same_store(self):
        rust = rust_binary()
        if rust is None:
            self.skipTest("the Rust host cannot be built here")
        for name, path in self.archives.items():
            with self.subTest(name):
                r = subprocess.run([rust, "parse", path, "--plugins", self.plugins, "--dump", "bin"], capture_output=True)
                self.assertEqual(r.returncode, 0, r.stderr)
                store, _ = open_file(self.plugins, path)
                self.assertTrue(store.dump() == r.stdout, "the dumps differ")

    def test_probes_are_not_recorded(self):
        rust = rust_binary()
        if rust is None:
            self.skipTest("the Rust host cannot be built here")
        rec = os.path.join(self.tmp, "rec")
        subprocess.run([rust, "parse", self.archives["all.tar"], "--plugins", self.plugins, "--record", rec], check=True, capture_output=True)
        for f in ("tar", "json", "pickle") + (("pytorch",) if has_plugins("pytorch") else ()):
            r = subprocess.run([rust, "replay", os.path.join(rec, f + ".steps"), "--plugins", self.plugins], capture_output=True)
            self.assertEqual(r.returncode, 0, (f, r.stdout, r.stderr))
            with open(os.path.join(rec, f + ".steps"), "rb") as g:
                self.assertNotIn(cbor.encode("probe"), g.read(), f)

    @needs("pytorch")
    def test_a_recording_goes_back_to_an_earlier_context(self):
        rust = rust_binary()
        if rust is None:
            self.skipTest("the Rust host cannot be built here")
        path, rec = os.path.join(self.tmp, "back.tar"), os.path.join(self.tmp, "back")
        with tarfile.open(path, "w", dereference=True) as t:
            for n in ("torch.pt", "sample-p4.pkl", "torch-sd.pt"):  # the pickles have fixed states A, B, A
                t.add(fixture_path(n), n)
        subprocess.run([rust, "parse", path, "--plugins", self.plugins, "--record", rec], check=True, capture_output=True)
        r = subprocess.run([rust, "replay", os.path.join(rec, "pickle.steps"), "--plugins", self.plugins], capture_output=True)
        self.assertEqual((r.returncode, b"2 context(s)" in r.stdout), (0, True), r.stdout)

    def test_archives_that_nest_without_end_stop_at_the_limit(self):
        """Rule 53. An archive can be made to contain itself; to the host that is a chain like this one."""
        data = {"gz": b"x", "zip": b"x"}
        for _ in range(40):
            data["gz"] = gzip.compress(data["gz"], mtime=0)
            f = io.BytesIO()
            with zipfile.ZipFile(f, "w", zipfile.ZIP_DEFLATED) as z:
                z.writestr("a.zip", data["zip"])
            data["zip"] = f.getvalue()
        rust = rust_binary()
        for kind, plugin in (("gz", "gzip"), ("zip", "zip")):
            path = os.path.join(self.tmp, "deep." + kind)
            with open(path, "wb") as f:
                f.write(data[kind])
            with self.subTest(kind):
                store, _ = open_file(self.plugins, path)
                self.assertEqual(len([s for s in store.sources.values() if s.kind == "derived"]), 16)
                errors = [(store.node(n).parser.id, e.code) for n in nodes(store) for _, e in store.errors(n)]
                self.assertEqual(set(errors), {(plugin, "limit")})
                store, _ = open_file(self.plugins, path, Config(derived_depth=3))
                self.assertEqual(len([s for s in store.sources.values() if s.kind == "derived"]), 3)
                if rust:
                    r = subprocess.run([rust, "parse", path, "--plugins", self.plugins, "--dump", "bin"], capture_output=True)
                    self.assertTrue(open_file(self.plugins, path)[0].dump() == r.stdout, "the dumps differ")

    def test_contents_that_nest_without_end_stop_at_the_limit(self):
        """Rule 54. No source is derived here: each tar is a plain range of the file, as a damaged file system can name itself."""
        data = b"x"
        for _ in range(40):
            f = io.BytesIO()
            with tarfile.open(fileobj=f, mode="w", format=tarfile.USTAR_FORMAT) as t:
                m = tarfile.TarInfo("a.tar")
                m.size = len(data)
                t.addfile(m, io.BytesIO(data))
            data = f.getvalue()
        path = os.path.join(self.tmp, "deep.tar")
        with open(path, "wb") as f:
            f.write(data)
        for config, levels in ((Config(), 16), (Config(parser_depth=3), 3), (Config(parser_depth=100), 40)):
            with self.subTest(levels):
                store, root = open_file(self.plugins, path, config)
                self.assertEqual(len([n for n in nodes(store) if store.begins(n)]), levels + 1)
                errors = [(e.code, e.message, store.node(n).failed) for n in nodes(store) for _, e in store.errors(n)]
                self.assertEqual([e for e in errors if e[0] == "limit"], [("limit", "parsers nest too deep", True)] if levels < 40 else [])
        rust = rust_binary()
        if rust:
            r = subprocess.run([rust, "parse", path, "--plugins", self.plugins, "--dump", "bin"], capture_output=True)
            self.assertTrue(open_file(self.plugins, path)[0].dump() == r.stdout, "the dumps differ")

    @needs("pytorch")
    def test_a_file_unloaded_and_loaded_again(self):
        """After ``unload`` the parse starts afresh in the same store: the same tree, with new ids, and nothing is left of the first."""
        def shape(store, n):
            v = store.node(n)
            return v.kind, repr(v.value), v.loaded, [shape(store, c) for c in store.children(n)]

        path = os.path.join(FIXTURES, "torch.pt")

        def again(driver, root):
            store = driver.store
            first, count = shape(store, root), store.node_count()
            old = store.children(root)
            for _ in range(2):
                driver.unload(root)
                self.assertEqual((store.node_count(), store.children(root)), (1, []))
                self.assertFalse(any(store.is_current(r) for r in old))
                driver.load_all(root)
                self.assertEqual(store.node_count(), count)
            # What a value says of nodes has their ids: compare without them.
            plain = lambda x: re.sub(r"NodeRef\([^)]*\)", "NodeRef", repr(x))  # noqa: E731
            self.assertEqual(plain(shape(store, root)), plain(first))

        open_file(os.path.join(TARGET, "release"), path, then=again)

    @needs("safetensors")
    def test_a_missing_plugin_of_a_requested_child_is_named(self):
        """The parser asked for a child and waits for its answer: it is told, and does not wait for more of the file (yannt-r2n4)."""
        few = os.path.join(self.tmp, "only")
        os.mkdir(few)
        shutil.copy(os.path.join(TARGET, "release", "libpparse_plugin_safetensors.so"), few)
        path = os.path.join(FIXTURES, "model-00001-of-00002.safetensors")
        store, root = open_file(few, path)
        self.assertTrue(store.node(root).failed)
        self.assertIn("no plugin for the parser json", str(store.errors(root)))
        rust = rust_binary()
        env = dict(os.environ, PYTHONPATH=PYPATH)
        for command in ([rust] if rust is not None else None, [sys.executable, "-m", "thirdparty.pparse"]):
            if command is not None:
                r = subprocess.run([*command, "parse", path, "--plugins", few], capture_output=True, env=env)
                self.assertEqual(r.returncode, 1, r.stderr)
                self.assertIn(b"no plugin for the parser json", r.stdout)
                self.assertNotIn(b"waiting", r.stderr)

    @needs("pytorch")
    def test_a_missing_plugin_fails_only_its_own_node(self):
        few = os.path.join(self.tmp, "few")
        os.mkdir(few)
        for p in ("tar", "zip", "pytorch", "deflate"):
            shutil.copy(os.path.join(TARGET, "release", "libpparse_plugin_%s.so" % p), os.path.join(few, p + ".so"))
        path = os.path.join(self.tmp, "one.tar")
        with tarfile.open(path, "w", dereference=True) as t:
            t.add(os.path.join(FIXTURES, "torch.pt"), "a/torch.pt")
            t.add(os.path.join(FIXTURES, "torch.pt"), "b/other.pt")
        store, root = open_file(few, path)
        self.assertFalse(store.node(root).failed)
        got = opened(store, root)
        self.assertEqual([[p for p, _ in v] for v in got.values()], [["pytorch"], ["pytorch"]])
        for ((_, pt),) in got.values():
            messages = []

            def walk(n):
                messages.extend(e[1] if isinstance(e, tuple) else e.message for e in store.errors(n))
                for c in store.children(n):
                    walk(c)

            walk(pt)
            self.assertIn("no plugin for the parser pickle", str(messages))
        rust = rust_binary()
        if rust is not None:
            r = subprocess.run([rust, "parse", path, "--plugins", few, "--dump", "bin"], capture_output=True)
            self.assertTrue(store.dump() == r.stdout, r.stderr)


if __name__ == "__main__":
    unittest.main()
