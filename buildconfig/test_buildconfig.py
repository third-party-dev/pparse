"""The build options: what the menu offers, and what each preset means. Builds nothing.

    python3 buildconfig/test_buildconfig.py

With PPARSE_WITH=DIR, for the plugins of that package, too (pparse-models, which has tests of its own beside this).
"""

import os
import platform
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
FEATURES = ["wasm-wasmi", "plugin-signatures", "hunt", "catalog"]
#: The catalogs of other packages: that of pparse is in the host.
CATALOGS = [n for p in WITH for n in sorted(os.listdir(os.path.join(p, "bundles"))) if n.endswith(".pparse-catalog")]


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

    def test_the_link_script_builds_the_crate_of_the_manifest(self):
        script = os.path.join(b.RUST, "tools", "static", "link.sh")
        for id in [n for n in PLUGINS if "_" in n]:
            with self.subTest(id), tempfile.TemporaryDirectory() as d:
                # With echo as cargo nothing is built, so it stops after that.
                r = subprocess.run(["sh", script, d, id], cwd=PLUGINS[id].rust, env={**os.environ, "PPARSE_CARGO": "echo", "CARGO_TARGET_DIR": d}, capture_output=True, text=True)
                self.assertIn(" -p %s " % b.crate(id), r.stdout)
                self.assertNotEqual(r.returncode, 0)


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
        self.assertEqual(got["features"], FEATURES)
        self.assertEqual(got["plugins beside, native"], [str(len(PLUGINS)), *sorted(PLUGINS)])
        self.assertEqual(got.get("catalogs beside", ["0"])[1:], CATALOGS)
        with open(os.path.join(b.RUST, "pparse-host", "Cargo.toml"), encoding="utf-8") as f:
            self.assertIn("default = [%s]" % ", ".join('"%s"' % x for x in FEATURES), f.read())
        self.assertNotIn("bundles inside", got)

    def test_hunting_can_be_left_out(self):
        got = self.lines("# CONFIG_HUNT is not set\n")
        self.assertEqual(got["features"], FEATURES[:2])
        usual = sorted(p for p in PLUGINS if p != "hunt")
        self.assertEqual((got["plugins beside, native"], "catalogs beside" in got), ([str(len(usual)), *usual], False))
        got = self.lines("# CONFIG_HUNT_CATALOG is not set\n")
        self.assertEqual((got["features"], "catalogs beside" in got), (FEATURES[:3], False))
        for name in b.presets():
            self.assertEqual("hunt" in self.preset(name)["features"], name != "small", name)

    def test_sources_are_chosen(self):
        for name in b.presets():
            self.assertEqual("source" in " ".join(self.preset(name)["features"]), name == "full", name)
        beside, inside = self.lines("CONFIG_SOURCE_DUMP=m\n"), self.lines("CONFIG_SOURCE_DUMP=y\n")
        self.assertEqual((beside["features"][-1], beside["sources beside"]), ("sources", ["1", "dump"]))
        self.assertEqual((inside["features"][-1], inside["sources inside"]), ("source-dump", ["1", "dump"]))

    def test_a_source_for_another_system_is_not_offered(self):
        here = b.Source("a", "a", "A", ["a"], [])
        there = here._replace(id="b", platforms=["windows"])
        self.assertEqual(list(b.offered({"a": here, "b": there}, "linux")), ["a"])
        self.assertEqual(list(b.offered({"a": here, "b": there}, "windows")), ["a", "b"])

    def test_every_source_has_a_feature_of_the_host(self):
        with open(os.path.join(b.RUST, "pparse-host", "Cargo.toml"), encoding="utf-8") as f:
            text = f.read()
        for s in b.read_sources().values():
            self.assertIn('source-%s = ["sources", "dep:%s"]' % (s.id, s.crate), text)

    def test_view(self):
        """pparse-view is built beside pparse unless it is turned off, and what needs more tools only if it is asked for."""
        self.assertEqual(self.lines("")["pparse-view"], ["1", "program"])
        self.assertEqual(self.lines("CONFIG_VIEW_VSIX=y\n")["pparse-view"], ["2", "program", "vsix"])
        self.assertNotIn("pparse-view", self.lines("# CONFIG_VIEW is not set\n"))
        for name in ("full", "small"):
            self.assertNotIn("pparse-view", self.preset(name))

    def test_small(self):
        got = self.preset("small")
        self.assertEqual(got["features"], ["static-plugins"])
        self.assertEqual(got["plugins inside, native"], self.SMALL)

    def test_everything_inside(self):
        for name, where in (("standalone", "plugins inside, native"), ("sandboxed", "plugins inside, WASM")):
            got = self.preset(name)
            self.assertEqual((got[where][0], got.get("bundles inside", ["0"])[0]), (str(len(PLUGINS)), str(len(BUNDLES))))

    @unittest.skipUnless(sys.platform == "linux" and platform.machine() == "x86_64", "only for Linux on x86-64")
    def test_full(self):
        got = self.preset("full")
        self.assertEqual((got["plugins inside, native"][0], got.get("bundles inside", ["0"])[0]), (str(len(PLUGINS)), str(len(BUNDLES))))
        self.assertEqual(got["features"], [*FEATURES, "static-plugins", "source-dump", "source-process"])
        self.assertEqual((got["sources inside"], got.get("catalogs inside", ["0"])[1:]), (["2", "dump", "process"], CATALOGS))
        self.assertEqual(" ".join(got["libc"]), "the binary has its own, native plugins need none")
        self.assertEqual(got["profile"][:2], ["opt-level", "2,"])

    def test_a_preset_can_be_shown_without_taking_it(self):
        with tempfile.TemporaryDirectory() as d:
            command = [sys.executable, os.path.join(HERE, "buildconfig.py"), "show", "small", "--config", os.path.join(d, "none"), "--out", d]
            r = subprocess.run(command, capture_output=True, text=True)
            self.assertEqual((r.returncode, r.stderr), (0, ""))
            self.assertIn("static-plugins", r.stdout)
            self.assertFalse(os.path.exists(os.path.join(d, "none")))
            self.assertIn("no preset nope", subprocess.run([*command[:3], "nope", *command[4:]], capture_output=True, text=True).stderr)

    def test_the_name_is_that_of_a_file(self):
        code, _, err = self.show('CONFIG_NAME="../pparse"\n')
        self.assertEqual((code, "is the name of a file" in err), (1, True), err)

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
