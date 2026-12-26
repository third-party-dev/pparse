"""The committed schema bundles (fixtures/bundles/) decode, match their digests and record the compiler's
version. ``pparse-models`` makes them, and checks that these are the same as its own."""

import hashlib
import os
import subprocess
import sys
import tempfile
import unittest

from tests import BUNDLES, PYPATH
from tests.test_http import registry_dir
from tests.test_two_host import rust_binary
from thirdparty.pparse import cbor, msg


class Bundles(unittest.TestCase):
    def test_tflite_bundle(self):
        with open(os.path.join(BUNDLES, "tflite.pparse-bundle"), "rb") as f:
            b = msg.decode_bundle(f.read())
        self.assertEqual((b.id, b.plugin), ("tflite", "flatbuffers"))
        self.assertRegex(b.version, r"^\d+\.flatc-\d+\.\d+\.\d+$")
        self.assertEqual([p.name for p in b.profiles], ["tflite", "tflite-metadata"])
        for fl in b.files:
            with open(os.path.join(BUNDLES, fl.path), "rb") as f:
                self.assertEqual(hashlib.sha256(f.read()).digest(), fl.digest, fl.path)
        self.assertEqual([m for m in b.profiles[0].identification.magic], [(4, b"TFL3")])

    def test_onnx_bundle(self):
        with open(os.path.join(BUNDLES, "onnx.pparse-bundle"), "rb") as f:
            b = msg.decode_bundle(f.read())
        self.assertEqual((b.id, b.plugin, [p.name for p in b.profiles], b.files[0].format), ("onnx", "protobuf", ["onnx"], "FileDescriptorSet"))
        self.assertRegex(b.version, r"^\d+\.protoc-\d+\.\d+(\.\d+)?$")
        with open(os.path.join(BUNDLES, b.files[0].path), "rb") as f:
            data = f.read()
        self.assertEqual(hashlib.sha256(data).digest(), b.files[0].digest)
        self.assertTrue(data.endswith(b".onnx.ModelProto"))


class Values(unittest.TestCase):
    """Formats that are JSON or XML, which a bundle describes with a value."""

    JSON, XML = cbor.PairMap([("keys", [["layers", "units"], ["blocks"]])]), cbor.PairMap([("root", "graph"), ("attribute", "version")])

    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.dir = t.name
        self.manifests = {}

    def bundle(self, plugin, value, version):
        data = cbor.encode(value)
        ident = msg.Identification(extensions=["." + plugin], magic=[], rank="structure", supersedes=[plugin], load_policy=msg.Full(), claims=[], container=None)
        made = msg.SchemaBundle("test-" + plugin, "1", plugin, version, [msg.BundleProfile("test-" + plugin, plugin + ".cbor", ident)], [msg.BundleFile(plugin + ".cbor", "value", hashlib.sha256(data).digest())])
        for name, b in ((plugin + ".cbor", data), (plugin + ".pparse-bundle", msg.encode_bundle(made))):
            with open(os.path.join(self.dir, name), "wb") as f:
                f.write(b)

    def picked(self, name, text):
        """What both hosts take a file for, and how they end."""
        path = os.path.join(self.dir, name)
        with open(path, "w") as f:
            f.write(text)
        out = []
        for command in ([sys.executable, "-m", "thirdparty.pparse"], [rust_binary()]):
            if command[0] is None:
                self.skipTest("the Rust host cannot be built here")
            r = subprocess.run([*command, "parse", path, "--plugins", registry_dir(), "--plugins", self.dir, "-v"], capture_output=True, text=True, env=dict(os.environ, PYTHONPATH=PYPATH))
            out.append((next((l.split()[1] for l in r.stderr.splitlines() if l.startswith("parser ")), None), r.returncode))
        self.assertEqual(out[0], out[1], name)
        return out[0]

    def test_formats(self):
        self.bundle("json", self.JSON, "0.3.0")
        self.bundle("xml", self.XML, "0.2.0")
        for name, text, parser in (
            ("a.json", '{"layers": [], "units": 1}', "test-json"),
            ("b.json", ' {"blocks": [{"layers": 1}]}', "test-json"),
            ("c.json", '{"layers": []}', "json"),
            ("d.json", '[{"blocks": []}]', "json"),
            ("a.xml", '<graph version="1"/>', "test-xml"),
            ("b.xml", "<graph/>", "xml"),
            ("c.xml", '<other version="1"/>', "xml"),
        ):
            with self.subTest(name):
                self.assertEqual(self.picked(name, text), (parser, 0))

    def test_a_value_that_the_plugin_does_not_know(self):
        """It is not chosen, and the file is still read as what it is."""
        for i, value in enumerate((None, [], cbor.PairMap([("keys", [])]), cbor.PairMap([("keys", [[]])]), cbor.PairMap([("keys", [[1]])]), cbor.PairMap([("format", "x")]))):
            with self.subTest(i):
                self.bundle("json", value, "0.3.0")
                self.assertEqual(self.picked("a.json", '{"blocks": 1}'), ("json", 0))


if __name__ == "__main__":
    unittest.main()
