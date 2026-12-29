#!/usr/bin/env python3
"""Builds the wheel of a package with its plugins in it (spec/abi-v1.md, "Installed packages").

    python3 tools/wheel.py DIST [PACKAGE]      PACKAGE is the folder of the package, this one without it

What goes in, besides the Python in python/:

    thirdparty/NAME/plugins/rust       the plugins of rust/plugins, built without libc (tools/bare.sh), and not those for tests and examples
    thirdparty/NAME/plugins/schema     bundles/, if the package has them

They need nothing of the system but Linux on x86-64, so the wheel is tagged for every glibc and musl that Python has. It is put together in
outputs/wheel; the package's own folder stays as it is. tools/bare.sh has to have run: `./do package` does it.
"""

import glob
import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
TAGS = "manylinux_2_17_x86_64.manylinux2014_x86_64.musllinux_1_1_x86_64"

#: The wheel has compiled files, but none for a version of Python.
SETUP = '''
from setuptools import Distribution, setup

try:
    from setuptools.command.bdist_wheel import bdist_wheel
except ImportError:
    from wheel.bdist_wheel import bdist_wheel


class Compiled(Distribution):
    def has_ext_modules(self):
        return True


class Wheel(bdist_wheel):
    def get_tag(self):
        return "py3", "none", "%s"


setup(distclass=Compiled, cmdclass={"bdist_wheel": Wheel})
''' % TAGS


def main(argv):
    if len(argv) not in (1, 2):
        raise SystemExit(__doc__)
    dist, package = os.path.abspath(argv[0]), os.path.abspath(argv[1] if len(argv) > 1 else os.path.join(HERE, ".."))
    work = os.path.join(package, "outputs", "wheel")
    shutil.rmtree(work, ignore_errors=True)
    shutil.copytree(os.path.join(package, "python"), work, ignore=shutil.ignore_patterns("tests", "__pycache__", "*.egg-info", "build", "embedded"))
    [name] = os.listdir(os.path.join(work, "thirdparty"))
    plugins = os.path.join(work, "thirdparty", name, "plugins")
    crates = {n for n in os.listdir(os.path.join(package, "rust", "plugins")) if os.path.exists(os.path.join(package, "rust", "plugins", n, "Cargo.toml"))}
    os.makedirs(os.path.join(plugins, "rust"))
    for id in sorted(crates - {"conformance", "example"}):
        file = os.path.join(package, "rust", "target", "bare", "release", "libpparse_plugin_%s.so" % id)
        if not os.path.exists(file):
            raise SystemExit("%s isn't built: tools/bare.sh %s" % (file, package))
        shutil.copy2(file, os.path.join(plugins, "rust"))
    bundles = [f for f in sorted(glob.glob(os.path.join(package, "bundles", "*"))) if os.path.isfile(f)]
    if bundles:
        os.makedirs(os.path.join(plugins, "schema"))
        for f in bundles:
            shutil.copy2(f, os.path.join(plugins, "schema"))
    # setuptools takes a file of this name along.
    licenses = os.path.join(work, "LICENSES-THIRD-PARTY.txt")
    subprocess.run([sys.executable, os.path.join(HERE, "licenses.py"), licenses, "--package", package], check=True)
    with open(os.path.join(work, "setup.py"), "w") as f:
        f.write(SETUP)
    os.makedirs(dist, exist_ok=True)
    subprocess.run([sys.executable, "-m", "pip", "wheel", "--quiet", "--no-deps", "--no-build-isolation", "--wheel-dir", dist, work], check=True)
    shutil.rmtree(work)


if __name__ == "__main__":
    main(sys.argv[1:])
