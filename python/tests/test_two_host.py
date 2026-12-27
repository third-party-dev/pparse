"""Two-host conformance and differential harness: every (plugin, fixture) pair is parsed by the Rust host
(the ``pparse`` binary) and the Python host (``python -m thirdparty.pparse``) for every plugin kind that is
available, in every mode, and all the binary store dumps must be equal byte for byte.

Modes: a budget of one substep against the default, fresh contexts against reused, and both together.
The dump is deterministic (spec/store-dump.md), so any difference is a bug in one host or a plugin.

Adding a plugin/fixture pair is one line in ``PAIRS``: the plugin's crate name (its built library is found
under rust/target), its Python plugin module, and a fixture path.
"""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor

from tests import BUNDLES, FIXTURES, PYPATH, RUST_DIR, TARGET, fixture_path
from tests.cases import PAIRS
from tests.test_loaders import HAVE_WASMTIME


MODES = {
    "default": [],
    "budget-1": ["--budget", "1"],
    "fresh": ["--fresh-contexts"],
    "budget-1-fresh": ["--budget", "1", "--fresh-contexts"],
    # The load order changes node ids, so each order is compared against its own first run (rule 42).
    "depth": ["--order", "depth"],
    "depth-budget-1": ["--order", "depth", "--budget", "1"],
}


def rust_binary():
    """The Rust host, built if needed; ``None`` when cargo cannot build it here."""
    exe = os.path.join(TARGET, "debug", "pparse")
    try:
        subprocess.run(["cargo", "build", "--offline", "-p", "pparse-host"], cwd=RUST_DIR, check=True, capture_output=True)
    except (OSError, subprocess.CalledProcessError):
        return exe if os.path.exists(exe) else None
    return exe


def plugin_dirs(root, plugin, lib, module, extra=()):
    """{kind: directory} holding the plugin in each kind that is available."""
    out = {}
    if module is not None:
        d = os.path.join(root, plugin, "rpc")
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, plugin + ".pparse-rpc"), "w") as f:
            f.write("exec %s\narg -m\narg %s\nenv PYTHONPATH=%s\n" % (sys.executable, module, PYPATH))
        out["rpc"] = d
        # The RPC plugin's helpers (a json child, ...) are native plugins beside it.
        for pid, library in extra:
            for sub in ("release", "debug"):
                so = os.path.join(TARGET, sub, "lib%s.so" % library)
                if os.path.exists(so):
                    shutil.copy(so, os.path.join(d, pid + ".so"))
                    break
    for pid, library in [(plugin, lib)] + list(extra):
        for sub in ("release", "debug"):
            so = os.path.join(TARGET, sub, "lib%s.so" % library)
            if os.path.exists(so):
                d = os.path.join(root, plugin, "native")
                os.makedirs(d, exist_ok=True)
                shutil.copy(so, os.path.join(d, pid + ".so"))
                out["native"] = d
                break
        wasm = os.path.join(TARGET, "wasm32v1-none", "release", library + ".wasm")
        if os.path.exists(wasm):
            d = os.path.join(root, plugin, "wasm")
            os.makedirs(d, exist_ok=True)
            shutil.copy(wasm, os.path.join(d, pid + ".wasm"))
            out["wasm"] = d
    if plugin in ("flatbuffers", "protobuf"):
        # The plugin's profiles come from the schema bundles next to it.
        for d in out.values():
            for name in os.listdir(BUNDLES):
                shutil.copy(os.path.join(BUNDLES, name), os.path.join(d, name))
    return out


def run_host(host, rust, fixture, plugins, extra):
    cmd = [rust] if host == "rust" else [sys.executable, "-m", "thirdparty.pparse"]
    env = dict(os.environ, PYTHONPATH=PYPATH)
    env.pop("PPARSE_PLUGINS", None)
    return subprocess.run(cmd + ["parse", fixture, "--plugins", plugins, "--dump", "bin"] + extra, capture_output=True, env=env)


class TwoHosts(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.rust = rust_binary()
        cls.tmp = tempfile.mkdtemp(prefix="pparse-two-host-")

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def check_pair(self, plugin, lib, module, fixture, extra=()):
        if self.rust is None:
            self.skipTest("the Rust host cannot be built here")
        dirs = plugin_dirs(self.tmp, plugin, lib, module, extra)
        fixture = fixture_path(fixture)
        runs = [
            (kind, host, mode, d, list(extra))
            for kind, d in dirs.items()
            for host in ("rust", "python")
            if not (host == "python" and kind == "wasm" and not HAVE_WASMTIME)  # needs wasmtime-py
            for mode, extra in MODES.items()
        ]
        reference = {}
        with ThreadPoolExecutor(4) as pool:
            results = pool.map(lambda r: run_host(r[1], self.rust, fixture, r[3], r[4]), runs)
            for (kind, host, mode, _, extra), r in zip(runs, results):
                with self.subTest(plugin=plugin, kind=kind, host=host, mode=mode):
                    self.assertEqual(r.returncode, 0, r.stderr.decode(errors="replace"))
                    self.assertGreater(len(r.stdout), 0)
                    group = "depth" if "depth" in extra else "breadth"
                    reference.setdefault(group, r.stdout)
                    self.assertEqual(r.stdout, reference[group], "the dump differs from the first run's")
        self.assertTrue(len(dirs) >= 2, "need at least two plugin kinds to compare")


def _add(plugin, lib, module, fixture, extra=()):
    def test(self):
        self.check_pair(plugin, lib, module, fixture, extra)

    setattr(TwoHosts, "test_%s_%s" % (plugin, os.path.basename(fixture).replace(".", "_").replace("-", "_")), test)


for _pair in PAIRS:
    _add(*_pair)


class ReaderStops(unittest.TestCase):
    """A reader that stops early (pparse ... | head) ends either host quietly and successfully (yannt-4len)."""

    def test_every_output(self):
        rust = rust_binary()
        if rust is None:
            self.skipTest("the Rust host cannot be built here")
        with tempfile.TemporaryDirectory() as tmp:
            d = plugin_dirs(tmp, "hdf5", "pparse_plugin_hdf5", None).get("native")
            if d is None:
                self.skipTest("needs the hdf5 plugin")
            fixture = os.path.join(FIXTURES, "dense-v110.h5")  # its dump is more than a pipe holds
            env = dict(os.environ, PYTHONPATH=PYPATH)
            env.pop("PPARSE_PLUGINS", None)
            for host in ([rust], [sys.executable, "-m", "thirdparty.pparse"]):
                for extra in (["--dump", "diag"], ["--dump", "xml"], ["--dump", "bin"]):
                    with self.subTest(host=host[-1], extra=extra):
                        p = subprocess.Popen(host + ["parse", fixture, "--plugins", d] + extra, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
                        p.stdout.read(100)
                        p.stdout.close()
                        err = p.stderr.read()
                        p.stderr.close()
                        self.assertEqual((p.wait(), err), (0, b""))

if __name__ == "__main__":
    unittest.main()
