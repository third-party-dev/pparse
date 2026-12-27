"""Signed plugins (yannt-6wr3) on both hosts: a good signature is accepted, also from the cache of a store that cannot be asked; a changed
file, another key and another namespace are refused before the plugin is loaded; a missing signature only if they are required."""

import importlib.util
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import ThreadingHTTPServer

from tests import PYPATH, TARGET
from tests.test_remote import RUST, Store
from thirdparty.pparse.remote import INDEX, make_index

NATIVE = os.path.join(TARGET, "release", "libpparse_plugin_json.so")
#: The build with sources, which tools/test.sh makes for the tests of hunting.
HUNTS = os.path.join(TARGET, "hunt", "release", "pparse")
NOT_FITTING = "its signature does not fit"
NOT_TRUSTED = "its signature is not by a key that is trusted for its source"


@unittest.skipUnless(shutil.which("ssh-keygen") and all(map(os.path.exists, (RUST, NATIVE))), "needs ssh-keygen and the release host")
class Signatures(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.dir)
        self.plugins = self.path("plugins")
        os.mkdir(self.plugins)
        self.plugin = shutil.copy(NATIVE, os.path.join(self.plugins, "json.so"))
        for name in ("ours", "other"):
            subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "", "-f", self.path(name)], check=True)
            os.chmod(self.path(name), 0o600)  # not every container gives it that
        self.trust("trusted", "ours")
        os.mkdir(self.path("empty"))
        os.mkdir(self.path("block"))
        with open(self.path("block", "cryptography.py"), "w") as f:
            f.write("raise ImportError\n")

    def path(self, *names):
        return os.path.join(self.dir, *names)

    def trust(self, file, *keys, options=""):
        with open(self.path(file), "w") as f:
            for k in keys:
                with open(self.path(k + ".pub")) as pub:
                    f.write("# %s\n%s@example.org %s%s" % (k, k, options, pub.read()))

    def sign(self, file, key="ours", namespace="pparse-plugin"):
        if os.path.exists(file + ".sig"):
            os.remove(file + ".sig")
        subprocess.run(["ssh-keygen", "-q", "-Y", "sign", "-n", namespace, "-f", self.path(key), file], check=True, capture_output=True)

    def hosts(self):
        """The Rust host, and the Python host with ssh-keygen and with the library."""
        yield "rust", [RUST], {}
        yield "python", [sys.executable, "-m", "thirdparty.pparse"], {"PYTHONPATH": self.path("block") + os.pathsep + PYPATH}
        if importlib.util.find_spec("cryptography"):
            # It does not need the program.
            yield "library", [sys.executable, "-m", "thirdparty.pparse"], {"PYTHONPATH": PYPATH, "PATH": self.path("empty")}

    def run_all(self, *args, want=None, reason=None, only=("rust", "python", "library"), env=None, cache=False):
        for host, cmd, extra in self.hosts():
            if host not in only:
                continue
            with self.subTest(host=host):
                e = dict({k: v for k, v in os.environ.items() if k != "PPARSE_PLUGINS"}, **extra, **(env or {}))
                more = ["--remote-cache", self.path("cache-" + host)] if cache else []
                r = subprocess.run([*cmd, "plugins", "-v", *args, *more], capture_output=True, text=True, env=e, timeout=120)
                self.assertEqual(r.returncode, 0, r.stderr)
                (self.assertRegex if want else self.assertNotRegex)(r.stdout, r"(?m)^json \S+ native", r.stderr)
                if reason:
                    self.assertIn(reason, r.stderr)
                else:
                    self.assertNotIn("skipped", r.stderr)

    def test_a_folder(self):
        given = ["--plugins", self.plugins, "--signers", self.path("trusted")]
        self.run_all(*given, want=True)
        self.run_all(*given, "--require-signatures", want=False, reason="json.so: it has no signature, which is required")
        self.run_all("--plugins", self.plugins, "--require-signatures", want=False, reason="no keys are given for its source")
        self.sign(self.plugin)
        self.run_all(*given, "--require-signatures", want=True)
        # Keys given before any source are for all.
        self.run_all("--signers", self.path("trusted"), "--plugins", self.plugins, "--require-signatures", want=True)
        # The keys of another folder are not for this one.
        os.mkdir(self.path("more"))
        self.run_all("--plugins", self.path("more"), "--signers", self.path("trusted"), "--plugins", self.plugins, "--require-signatures", want=False, reason="no keys are given")
        self.sign(self.plugin, "other")
        self.run_all(*given, want=False, reason=NOT_TRUSTED, only=("rust", "python"))
        self.sign(self.plugin, namespace="file")
        self.run_all(*given, want=False, reason=NOT_FITTING)
        self.run_all("--plugins", self.plugins, "--signers", self.path("gone"), want=False, reason="cannot be read")

    def test_a_changed_plugin_is_not_loaded(self):
        self.sign(self.plugin)
        with open(self.plugin, "ab") as f:
            f.write(b"\0")
        given = ["--plugins", self.plugins, "--signers", self.path("trusted")]
        self.run_all(*given, want=False, reason="json.so: " + NOT_FITTING)
        # Without the keys nobody looks at the signature.
        self.run_all("--plugins", self.plugins, want=True)
        with open(self.plugin + ".sig", "w") as f:
            f.write("no signature\n")
        self.run_all(*given, want=False, reason="json.so: its signature", only=("rust", "python"))

    def test_other_keys(self):
        subprocess.run(["ssh-keygen", "-q", "-t", "ecdsa", "-N", "", "-C", "", "-f", self.path("curve")], check=True)
        os.chmod(self.path("curve"), 0o600)
        self.sign(self.plugin, "curve")
        self.trust("both", "ours", "curve")
        given = ["--plugins", self.plugins, "--require-signatures", "--signers"]
        self.run_all(*given, self.path("both"), want=True, only=("rust", "python"))
        self.sign(self.plugin)
        self.trust("dated", "ours", options='valid-before="20200101" ')
        self.run_all(*given, self.path("dated"), want=False, reason="json.so: its signature", only=("rust", "python"))
        # What the library is not used for needs the program, and is not let through without it.
        self.run_all(*given, self.path("dated"), want=False, reason="ssh-keygen cannot be run", only=("library",))
        self.run_all(*given, self.path("trusted"), want=False, reason="ssh-keygen cannot be run", only=("rust", "python"), env={"PATH": self.path("empty")})

    def test_rpc_programs(self):
        program, descriptor = os.path.join(self.plugins, "tool"), os.path.join(self.plugins, "tool.pparse-rpc")
        with open(program, "w") as f:
            f.write("#!/bin/sh\ntouch %s\n" % self.path("ran"))
        os.chmod(program, 0o755)
        with open(descriptor, "w") as f:
            f.write("exec ./tool\n")
        self.sign(self.plugin)
        self.sign(descriptor)
        given = ["--plugins", self.plugins, "--signers", self.path("trusted"), "--require-signatures"]
        self.run_all(*given, want=True, reason="tool.pparse-rpc: its program: it has no signature")
        self.assertFalse(os.path.exists(self.path("ran")))
        self.sign(program)
        self.run_all(*given, want=True, reason="tool.pparse-rpc: ")
        self.assertTrue(os.path.exists(self.path("ran")))

    def test_programs_that_are_sources(self):
        """They are started by a name that begins with their scheme, and only with a good signature if one is required."""
        program, started = os.path.join(self.plugins, "pparse-source-test"), self.path("started")
        with open(program, "w") as f:
            f.write("#!/bin/sh\ntouch '%s'\n" % started)
        os.chmod(program, 0o700)
        hosts = [("python", [sys.executable, "-m", "thirdparty.pparse"])] + [("rust", [HUNTS])] * os.path.exists(HUNTS)

        def begins(*args):
            out = set()
            for host, cmd in hosts:
                r = subprocess.run([*cmd, "get", "test:x", "-v", *args], capture_output=True, text=True, env=dict(os.environ, PYTHONPATH=PYPATH), timeout=120)
                self.assertEqual(r.returncode, 2, r.stderr)
                out.add(os.path.exists(started))
                if out == {True}:
                    os.remove(started)
            self.assertEqual(len(out), 1)
            return out.pop()

        required = ["--plugins", self.plugins, "--signers", self.path("trusted"), "--require-signatures"]
        self.assertTrue(begins("--plugins", self.plugins))
        self.assertFalse(begins(*required))
        self.sign(program, "other")
        self.assertFalse(begins(*required))
        self.sign(program)
        self.assertTrue(begins(*required))
        with open(program, "a") as f:
            f.write("# changed\n")
        self.assertFalse(begins(*required))
        with open(os.path.join(self.plugins, INDEX), "w") as f:
            f.write(make_index(self.plugins))
        server = ThreadingHTTPServer(("127.0.0.1", 0), Store)
        server.root, server.asked = os.path.realpath(self.plugins), []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        url = "http://127.0.0.1:%d/" % server.server_port
        self.run_all("--remote", url, want=False, reason="pparse-source-test: a source (a program) from", cache=True)
        self.assertFalse(begins("--remote", url, "--remote-cache", self.path("cache")))

    def test_a_store_that_is_gone(self):
        self.sign(self.plugin)
        shutil.copy(self.plugin, os.path.join(self.plugins, "unsigned.so"))
        with open(os.path.join(self.plugins, INDEX), "w") as f:
            f.write(make_index(self.plugins))
        server = ThreadingHTTPServer(("127.0.0.1", 0), Store)
        server.root, server.asked = os.path.realpath(self.plugins), []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        url = "http://127.0.0.1:%d/" % server.server_address[1]
        signers = ["--signers", self.path("trusted")]
        try:
            self.run_all("--remote", url, *signers, want=False, reason="json.so: a native plugin from", cache=True)
            self.run_all("--remote-trusted", url, *signers, want=True, reason="unsigned.so: duplicate", cache=True)
        finally:
            server.shutdown()
            server.server_close()
        self.run_all("--remote-trusted", url, *signers, want=True, reason="unsigned.so: it has no signature, which is required", cache=True)
        self.run_all("--remote-trusted", url, want=False, reason=url, cache=True)
        for host in ("rust", "python", "library"):
            for folder, _, names in os.walk(self.path("cache-" + host)):
                for n in names:
                    if n == "json.so":
                        with open(os.path.join(folder, n), "ab") as f:
                            f.write(b"\0")
        self.run_all("--remote-trusted", url, *signers, want=False, reason="json.so: " + NOT_FITTING, cache=True)


if __name__ == "__main__":
    unittest.main()
