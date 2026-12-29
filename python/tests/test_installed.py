"""Plugins of installed packages (spec/abi-v1.md, "Installed packages"), and those that lie with the program."""

import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

from thirdparty.pparse.discovery import Discovery
from thirdparty.pparse.installed import Installed, installed

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
RELEASE = os.path.join(ROOT, "rust", "target", "release")
JSON = os.path.join(RELEASE, "libpparse_plugin_json.so")
HOST = os.path.join(RELEASE, "pparse")
with open(os.path.join(ROOT, "rust", "plugins", "json", "src", "lib.rs")) as _f:
    ONE = "json %s native\n" % re.search(r'^ +version: "(.*)"', _f.read(), re.M)[1]


def package(site, name, entries, version="1.0"):
    """What pip leaves of an installed package."""
    info = os.path.join(site, "%s-%s.dist-info" % (name.replace("-", "_"), version))
    os.makedirs(info)
    with open(os.path.join(info, "METADATA"), "w") as f:
        f.write("Metadata-Version: 2.1\nName: %s\nVersion: %s\n" % (name, version))
    with open(os.path.join(info, "entry_points.txt"), "w") as f:
        f.write("[pparse.plugins]\n" + "".join("%s = %s\n" % e for e in entries))


@unittest.skipUnless(os.path.exists(JSON), "the plugins aren't built: ./do build")
class InstalledPackages(unittest.TestCase):
    def setUp(self):
        self.site = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.site)
        self.file = os.path.join(self.site, "x.json")
        with open(self.file, "w") as f:
            f.write('{"a": [1, 2]}')

    def compiled(self, name="some-formats", folder="formats_a"):
        os.makedirs(os.path.join(self.site, folder, "rust"))
        shutil.copy2(JSON, os.path.join(self.site, folder, "rust"))
        package(self.site, name, [("rust", folder + ".rust")])

    def run_host(self, *args, **env):
        path = os.pathsep.join([os.path.join(ROOT, "python"), self.site])
        environ = {k: v for k, v in os.environ.items() if k != "PPARSE_PLUGINS"}
        r = subprocess.run([sys.executable, "-m", "thirdparty.pparse", *args], capture_output=True, text=True, env={**environ, "PYTHONPATH": path, **env})
        return r.returncode, r.stdout, r.stderr

    def test_without_any(self):
        code, _, err = self.run_host("parse", self.file)
        self.assertEqual((code, err), (2, "pparse: no plugin directory: use --plugins DIR or set PPARSE_PLUGINS\n"))

    def test_compiled(self):
        self.compiled()
        code, out, err = self.run_host("plugins", "-v")
        self.assertEqual((code, out), (0, ONE))
        self.assertIn("installed some-formats 1.0: plugins in rust: formats_a.rust\n", err)
        self.assertEqual(self.run_host("parse", self.file)[0], 0)

    def test_a_folder_goes_first(self):
        self.compiled()
        with tempfile.TemporaryDirectory() as given:
            shutil.copy2(JSON, given)
            _, out, err = self.run_host("plugins", "-v", "--plugins", given)
            self.assertEqual(out, ONE)
            self.assertRegex(err, r"skipped \S*formats_a\S*: duplicate plugin id json \(already provided by %s" % given)

    def test_python(self):
        """The example runs in the process of the host. A compiled plugin with the same id would go first."""
        package(self.site, "echoes", [("python.echo", "thirdparty.pparse.examples.echo:Echo")])
        _, out, _ = self.run_host("plugins")
        self.assertRegex(out, r"^\S+ 0\.1\.0 python\n$")

    def test_what_cannot_be_used(self):
        with open(os.path.join(self.site, "broken.py"), "w") as f:
            f.write("raise RuntimeError('no')\n")
        package(self.site, "bad", [("python", "broken:Plugin"), ("python.none", "json:Plugin"), ("rust", "not_there.rust")])
        self.compiled()
        code, out, err = self.run_host("plugins", "-v")
        self.assertEqual((code, out), (0, ONE))
        self.assertIn("skipped bad:broken:Plugin: cannot be loaded: RuntimeError: no\n", err)
        self.assertIn("skipped bad:json:Plugin: cannot be loaded: AttributeError", err)
        self.assertIn("skipped bad:not_there.rust: the package has no not_there.rust: it was installed without its plugins\n", err)

    def test_signatures(self):
        self.compiled()
        package(self.site, "echoes", [("python.echo", "thirdparty.pparse.examples.echo:Echo")])
        code, _, err = self.run_host("plugins", "-v", "--require-signatures")
        self.assertEqual(code, 2)
        self.assertIn("skipped echoes:thirdparty.pparse.examples.echo:Echo: a plugin in Python has no signature", err)

    def test_the_first_package_of_a_name_hides_others(self):
        self.compiled()
        with tempfile.TemporaryDirectory() as other:
            package(other, "Some_Formats", [("rust", "elsewhere")], "2.0")
            sys.path[:0] = [self.site, other]
            try:
                found = [i for i in installed() if i.package.lower().startswith("some")]
            finally:
                del sys.path[:2]
        self.assertEqual(found, [Installed("some-formats", "1.0", "rust", "formats_a.rust")])

    def test_a_library_asks_for_them(self):
        """Without add_installed(), a program finds what it names and nothing else."""
        self.assertEqual(Discovery().scan().plugins(), [])


@unittest.skipUnless(os.path.exists(HOST) and os.path.exists(JSON), "pparse isn't built: ./do build")
class WithTheProgram(unittest.TestCase):
    def setUp(self):
        self.dir = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.dir)
        self.host = shutil.copy2(HOST, self.dir)

    def plugins(self, *args):
        environ = {k: v for k, v in os.environ.items() if k != "PPARSE_PLUGINS"}
        r = subprocess.run([self.host, "plugins", *args], capture_output=True, text=True, env=environ)
        return r.returncode, r.stdout

    def test_beside_it(self):
        self.assertEqual(self.plugins()[0], 2)
        shutil.copy2(JSON, self.dir)
        os.mkdir(os.path.join(self.dir, "deps"))
        shutil.copy2(JSON.replace("json", "zip"), os.path.join(self.dir, "deps"))  # what cargo keeps below isn't looked at
        shutil.copy2(JSON, os.path.join(self.dir, "libpparse_plugin_conformance.so"))
        self.assertEqual(self.plugins(), (0, ONE))

    def test_in_folders_there(self):
        os.mkdir(os.path.join(self.dir, "plugins"))
        shutil.copy2(JSON, os.path.join(self.dir, "plugins"))
        self.assertEqual(self.plugins(), (0, ONE))

    def test_a_given_folder_is_all_there_is(self):
        shutil.copy2(JSON, self.dir)
        with tempfile.TemporaryDirectory() as empty:
            self.assertEqual(self.plugins("--plugins", empty), (0, ""))


if __name__ == "__main__":
    unittest.main()
