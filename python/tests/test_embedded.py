"""Embedded discovery (yannt-heup): plugins and schema bundles held in memory are found after the directories, verified like
files, and the CLI uses the package folder ``embedded``. The Rust twin: rust/pparse-platform/tests/wasm.rs
(discovery_finds_embedded_files) and the host built with PPARSE_EMBED (tests/test_scan.py's neighbour test_embedded_host)."""

import io
import os
import shutil
import subprocess
import tempfile
import unittest
from unittest import mock

from tests import BUNDLES, FIXTURES, TARGET, needs
from tests.cases import PLUGINS
from tests.test_http import RUST
from thirdparty.pparse import cli
from thirdparty.pparse.discovery import Discovery



def bundle_files():
    out = []
    for n in sorted(os.listdir(BUNDLES)):
        with open(os.path.join(BUNDLES, n), "rb") as f:
            out.append(("bundles/" + n, f.read()))
    return out


class Embedded(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory(prefix="embedded-")
        cls.plugins = os.path.join(cls.tmp.name, "plugins")  # the native plugins, without the bundles
        os.makedirs(cls.plugins)
        for p in PLUGINS:
            shutil.copy(os.path.join(TARGET, "release", "libpparse_plugin_%s.so" % p), os.path.join(cls.plugins, p + ".so"))

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def test_bundles_from_memory(self):
        files = bundle_files()
        reg = Discovery().add_directory(self.plugins).add_embedded(files).scan()
        on_disk = Discovery().add_directory(self.plugins).add_directory(BUNDLES).scan()
        self.assertEqual(sorted(p.name for p in reg.profiles()), sorted(p.name for p in on_disk.profiles()))
        onnx = reg.profile("onnx")
        self.assertEqual((onnx.source, onnx.data_file), (("bundle", "onnx"), None))
        self.assertEqual(onnx.data(), on_disk.profile("onnx").data())
        ps, failed = reg.plugin_set()
        self.assertEqual(failed, [])
        self.assertEqual(ps.bundle_file("onnx"), on_disk.profile("onnx").data())

    def test_what_is_refused(self):
        files = dict(bundle_files())
        files["bundles/onnx.pb"] = files["bundles/onnx.pb"] + b"x"
        del files["bundles/tflite.bfbs"]
        files["plugins/bad.wasm"] = b"\0asm\x01\0\0\0 junk"
        reg = Discovery().add_directory(self.plugins).add_embedded(sorted(files.items())).scan()
        reasons = {s.path: s.reason for s in reg.skipped}
        self.assertEqual(reasons["embedded:bundles/onnx.pparse-bundle"], "bundle file onnx.pb does not match its digest")
        self.assertEqual(reasons["embedded:bundles/tflite.pparse-bundle"], "bundle file tflite.bfbs is not embedded")
        self.assertIn("embedded:plugins/bad.wasm", reasons)
        self.assertIsNone(reg.profile("onnx"))

    def test_a_directory_comes_first(self):
        reg = Discovery().add_directory(self.plugins).add_directory(BUNDLES).add_embedded(bundle_files()).scan()
        self.assertIsNotNone(reg.profile("onnx").data_file)
        bundles = [n for n in os.listdir(BUNDLES) if n.endswith(".pparse-bundle")]
        self.assertEqual(len(reg.skipped), len(bundles))
        for s in reg.skipped:
            self.assertTrue(s.path.startswith("embedded:bundles/") and s.reason.endswith(" is already defined"), (s.path, s.reason))

    def test_the_cli_uses_the_package_folder(self):
        folder = os.path.join(self.tmp.name, "embedded")
        shutil.copytree(BUNDLES, os.path.join(folder, "bundles"))
        model = os.path.join(FIXTURES, "onnx", "plain.onnx") if os.path.exists(os.path.join(FIXTURES, "onnx", "plain.onnx")) else os.path.join(FIXTURES, "plain.onnx")
        with mock.patch.object(cli, "EMBEDDED", folder):
            got = io.StringIO()
            self.assertEqual(cli.main(["parse", model, "--plugins", self.plugins, "--dump", "json"], out=got), 0)
        with mock.patch.object(cli, "EMBEDDED", os.path.join(self.tmp.name, "none")):
            want = io.StringIO()
            self.assertEqual(cli.main(["parse", model, "--plugins", self.plugins, "--plugins", BUNDLES, "--dump", "json"], out=want), 0)
            self.assertNotEqual(cli.main(["parse", model, "--plugins", self.plugins], out=io.StringIO()), 0)
        self.assertEqual(got.getvalue(), want.getvalue())


EMBED_HOST = os.path.join(TARGET, "embed", "release", "pparse")


@unittest.skipUnless(os.path.exists(EMBED_HOST), "build the host with PPARSE_EMBED (see test_embedded_host)")
@needs("safetensors")
class EmbeddedHost(unittest.TestCase):
    """The Rust host built with PPARSE_EMBED=<the bundles and the WASM plugins>: no --plugins needed, the same dump as with them."""

    def test_no_plugin_directory(self):
        model = os.path.join(FIXTURES, "model.safetensors")
        listed = subprocess.run([EMBED_HOST, "plugins"], capture_output=True, env={}, timeout=600)
        self.assertEqual(listed.returncode, 0, listed.stderr)
        self.assertIn(b"safetensors", listed.stdout)
        self.assertIn(b"onnx", listed.stdout)
        got = subprocess.run([EMBED_HOST, "parse", model, "--dump", "json"], capture_output=True, env={}, timeout=600)
        want = subprocess.run([RUST, "parse", model, "--dump", "json", "--plugins", os.path.join(TARGET, "release")], capture_output=True, timeout=600)
        self.assertEqual((got.returncode, got.stderr), (0, b""))
        self.assertEqual(got.stdout, want.stdout)


if __name__ == "__main__":
    unittest.main()
