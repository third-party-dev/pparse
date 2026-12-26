"""The build options: what the menu offers, and what each preset means. Builds nothing.

    python3 buildconfig/test_buildconfig.py

With PPARSE_WITH=DIR, for the plugins of that package, too (pparse-models, which has tests of its own beside this).
"""

import os
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import buildconfig as b  # noqa: E402

WITH = [os.path.abspath(d) for d in os.environ.get("PPARSE_WITH", "").split(os.pathsep) if d]
b.PACKAGES.extend(WITH)

PLUGINS, BUNDLES = b.inventory()


class Inventory(unittest.TestCase):
    def test_every_plugin_and_bundle_is_offered(self):
        self.assertEqual(set(PLUGINS), {n for p in b.PACKAGES for n in os.listdir(os.path.join(p, "rust", "plugins")) if not n.startswith(".")} - b.NOT_OFFERED)
        self.assertEqual(len(BUNDLES), sum(n.endswith(".pparse-bundle") for p in b.PACKAGES if os.path.isdir(os.path.join(p, "bundles")) for n in os.listdir(os.path.join(p, "bundles"))))
        text = b.generate(PLUGINS, BUNDLES)
        self.assertEqual(text.count("\nconfig PLUGIN_") + text.count("\nconfig BUNDLE_"), len(PLUGINS) + len(BUNDLES))

    def test_needs_come_from_the_source(self):
        self.assertIn("deflate", PLUGINS["gzip"].needs)
        self.assertIn("deflate", PLUGINS["zip"].needs)
        self.assertEqual(PLUGINS["bson"].needs, [])  # it says "bytes", which is a type there

    def test_no_circles(self):
        def visit(id, above):
            self.assertNotIn(id, above)
            for other in PLUGINS[id].needs:
                visit(other, above + [id])

        for id in PLUGINS:
            visit(id, [])

    def test_crates_are_named_as_in_their_manifests(self):
        self.assertEqual(b.crate("cuda_fatbin").replace("-", "_"), "pparse_plugin_cuda_fatbin")
        for id in PLUGINS:
            self.assertEqual(b.crate(id).replace("-", "_"), "pparse_plugin_" + id)


class Config(unittest.TestCase):
    SMALL = ["3", "deflate", "json", "zip"]

    def show(self, text):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "config")
            with open(path, "w") as f:
                f.write(text)
            r = subprocess.run([sys.executable, os.path.join(HERE, "buildconfig.py"), "show", *(a for w in WITH for a in ("--with", w)), "--config", path, "--out", d], capture_output=True, text=True)
            return r.returncode, r.stdout, r.stderr

    def lines(self, text):
        code, out, err = self.show(text)
        self.assertEqual((code, err), (0, ""))
        return {l[2:28].strip(): l[28:].split() for l in out.splitlines()}

    def preset(self, name):
        with open(b.presets()[name]) as f:
            return self.lines(f.read())

    def test_default_is_the_plain_build(self):
        got = self.preset("default")
        self.assertEqual(got["features"], ["wasm-wasmi", "plugin-signatures"])
        self.assertEqual(got["plugins beside, native"], [str(len(PLUGINS)), *sorted(PLUGINS)])
        self.assertNotIn("bundles inside", got)

    def test_small(self):
        got = self.preset("small")
        self.assertEqual(got["features"], ["static-plugins"])
        self.assertEqual(got["plugins inside, native"], self.SMALL)

    def test_everything_inside(self):
        for name, where in (("standalone", "plugins inside, native"), ("sandboxed", "plugins inside, WASM")):
            got = self.preset(name)
            self.assertEqual((got[where][0], got.get("bundles inside", ["0"])[0]), (str(len(PLUGINS)), str(len(BUNDLES))))

    def test_every_preset_loads(self):
        for name in b.presets():
            self.preset(name)

    def test_a_plugin_without_what_it_needs_is_told(self):
        code, out, _ = self.show("CONFIG_DEFAULT_NONE=y\n# CONFIG_PLUGIN_DEPS is not set\nCONFIG_PLUGIN_GZIP=y\n")
        self.assertEqual(code, 0)
        self.assertIn("gzip can hand data to deflate, which this build does not have", out)

    def test_an_option_that_does_not_exist_is_an_error(self):
        code, _, err = self.show("CONFIG_PLUGIN_NOPE=y\n")
        self.assertEqual(code, 1)
        self.assertIn("no such option: CONFIG_PLUGIN_NOPE", err)


if __name__ == "__main__":
    unittest.main()
