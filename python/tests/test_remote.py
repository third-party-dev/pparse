"""Remote discovery (yannt-xjyk) on both hosts: a store on a local web server with pparse-index.txt, mirrored by hash; an untrusted
source gives WASM plugins only, a trusted one native plugins too; a second scan fetches only the index; a file that does not match its
hash, or an index path that leaves the store, is refused."""

import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from tests import FIXTURES, PYDIR, PYPATH, TARGET

RUST = os.path.join(TARGET, "release", "pparse")
WASM = os.path.join(TARGET, "wasm32v1-none", "release", "pparse_plugin_numpy.wasm")
JSON_WASM = os.path.join(TARGET, "wasm32v1-none", "release", "pparse_plugin_json.wasm")
NATIVE = os.path.join(TARGET, "release", "libpparse_plugin_json.so")


class Store(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        root = self.server.root
        path = os.path.normpath(os.path.join(root, self.path.lstrip("/")))
        self.server.asked.append(self.path)
        if not path.startswith(root + os.sep) or not os.path.isfile(path):
            self.send_error(404)
            return
        with open(path, "rb") as f:
            data = f.read()
        want = self.headers.get("Range")
        if want is None:
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        first, _, last = want.removeprefix("bytes=").partition("-")
        first, last = int(first), min(int(last), len(data) - 1)
        if first >= len(data):
            self.send_response(416)
            self.send_header("Content-Range", "bytes */%d" % len(data))
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        self.send_response(206)
        self.send_header("Content-Range", "bytes %d-%d/%d" % (first, last, len(data)))
        self.send_header("Content-Length", str(last - first + 1))
        self.end_headers()
        self.wfile.write(data[first : last + 1])


@unittest.skipUnless(all(map(os.path.exists, (RUST, WASM, JSON_WASM, NATIVE))), "needs the release host and the plugins")
class Remote(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.dir)
        self.root = os.path.join(self.dir, "store")
        os.makedirs(os.path.join(self.root, "wasm"))
        shutil.copy(WASM, os.path.join(self.root, "wasm", "numpy.wasm"))
        shutil.copy(JSON_WASM, os.path.join(self.root, "wasm", "json.wasm"))
        shutil.copy(NATIVE, os.path.join(self.root, "json.so"))
        self.index()
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Store)
        self.server.root, self.server.asked = os.path.realpath(self.root), []
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        self.url = "http://127.0.0.1:%d/" % self.server.server_address[1]

    def index(self, extra=""):
        sys.path.insert(0, PYDIR)
        from thirdparty.pparse.remote import INDEX, make_index

        with open(os.path.join(self.root, INDEX), "w") as f:
            f.write(make_index(self.root) + extra)

    def run_host(self, host, *args, trusted=False, cache="cache"):
        cmd = [RUST] if host == "rust" else [sys.executable, "-m", "thirdparty.pparse"]
        remote = ["--verbose", "--remote-trusted" if trusted else "--remote", self.url, "--remote-cache", os.path.join(self.dir, host + cache)]
        env = {k: v for k, v in os.environ.items() if k != "PPARSE_PLUGINS"}
        return subprocess.run([*cmd, *args, *remote], capture_output=True, text=True, env=dict(env, PYTHONPATH=PYPATH), timeout=300)

    def assertWasm(self, r):
        """The WASM plugin was used, or (Python host without the wasmtime package) found and skipped for that reason only."""
        if not ("numpy.wasm: wasmtime is not installed" in r.stderr and r.args[0] == sys.executable):
            self.assertRegex(r.stdout, r"(?m)^numpy \S+ wasm", r.stderr)

    def test_untrusted_gives_wasm_only(self):
        for host in ("rust", "python"):
            with self.subTest(host=host):
                r = self.run_host(host, "plugins")
                self.assertEqual(r.returncode, 0, r.stderr)
                self.assertWasm(r)
                self.assertNotRegex(r.stdout, r"(?m)^json \S+ native")
                self.assertIn("json.so: a native plugin from %s, which is not trusted" % self.url, r.stderr)
                if "wasmtime is not installed" not in r.stderr:
                    model = os.path.join(FIXTURES, "matrix.npy")
                    parsed = self.run_host(host, "parse", model, "--dump", "json")
                    self.assertEqual(parsed.returncode, 0, parsed.stderr)
                    self.assertIn("numpy", parsed.stdout)

    def test_trusted_gives_native_too(self):
        for host in ("rust", "python"):
            with self.subTest(host=host):
                r = self.run_host(host, "plugins", trusted=True)
                self.assertEqual(r.returncode, 0, r.stderr)
                self.assertRegex(r.stdout, r"(?m)^json \S+ native")
                self.assertWasm(r)

    def test_cached_by_hash(self):
        for host in ("rust", "python"):
            with self.subTest(host=host):
                self.server.asked.clear()
                self.run_host(host, "plugins", cache="again")
                self.assertEqual(sorted(set(self.server.asked)), ["/json.so", "/pparse-index.txt", "/wasm/json.wasm", "/wasm/numpy.wasm"])
                self.server.asked.clear()
                r = self.run_host(host, "plugins", cache="again")
                self.assertWasm(r)
                self.assertEqual(set(self.server.asked), {"/pparse-index.txt"})

    def test_a_wrong_hash_or_path_is_refused(self):
        self.index("%s 4 ../../etc/passwd\n" % ("0" * 64))
        with open(os.path.join(self.root, "wasm", "numpy.wasm"), "ab") as f:
            f.write(b"\0")
        for host in ("rust", "python"):
            with self.subTest(host=host):
                r = self.run_host(host, "plugins", trusted=True)
                self.assertNotRegex(r.stdout, r"(?m)^numpy ")
                self.assertIn("wasm/numpy.wasm does not match the hash of the index", r.stderr)
                self.assertIn("index path ../../etc/passwd leaves the store", r.stderr)
                self.assertFalse(os.path.exists(os.path.join(self.dir, "etc")))

    def test_no_index(self):
        os.remove(os.path.join(self.root, "pparse-index.txt"))
        for host in ("rust", "python"):
            with self.subTest(host=host):
                r = self.run_host(host, "plugins")
                self.assertIn(self.url, r.stderr)
                self.assertNotRegex(r.stdout, r"(?m)^numpy ")


if __name__ == "__main__":
    unittest.main()
