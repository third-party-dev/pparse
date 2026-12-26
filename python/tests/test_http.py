"""Sources on a web server, read in byte ranges (yannt-dpuk): the same store and bytes as from the file, on both hosts; companions beside
the resource; a server without ranges, a missing resource and https (which the Rust host cannot read) are errors."""

import os
import subprocess
import sys
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from tests import FIXTURES, PYPATH, TARGET
from tests.cases import HTTP
from tests.files import there
from tests.test_truncation import registry

RUST = os.path.join(TARGET, "release", "pparse")


class Ranges(BaseHTTPRequestHandler):
    """The files of FIXTURES; with ranges unless the server says no. Every request is counted, with its range."""

    def log_message(self, *args):
        pass

    def do_GET(self):
        root = os.path.realpath(FIXTURES)
        path = os.path.normpath(os.path.join(root, self.path.lstrip("/").split("?")[0]))
        if not path.startswith(root + os.sep) or not os.path.isfile(path):
            self.send_error(404)
            return
        with open(path, "rb") as f:
            data = f.read()
        want = self.headers.get("Range")
        self.server.asked.append(want)
        if want is None or not self.server.ranges:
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


def serve(ranges=True):
    server = ThreadingHTTPServer(("127.0.0.1", 0), Ranges)
    server.ranges, server.asked = ranges, []
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, "http://127.0.0.1:%d/" % server.server_address[1]


def run(host, *args):
    cmd = [RUST] if host == "rust" else [sys.executable, "-m", "thirdparty.pparse"]
    return subprocess.run([*cmd, *args, "--plugins", registry_dir()], capture_output=True, env=dict(os.environ, PYTHONPATH=PYPATH), timeout=600)


def registry_dir():
    registry()
    from tests.test_truncation import _REG

    return _REG["d"]


@unittest.skipUnless(os.path.exists(RUST), "needs the release host")
class Http(unittest.TestCase):
    FILES = HTTP

    def setUp(self):
        self.server, self.url = serve()

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()

    def files(self):
        return [f for f in self.FILES if os.path.isfile(os.path.join(FIXTURES, f))]

    def test_the_same_store_as_the_file(self):
        self.assertGreaterEqual(len(self.files()), 2)
        for name in self.files():
            local = os.path.realpath(os.path.join(FIXTURES, name))
            for host in ("rust", "python"):
                with self.subTest(name=name, host=host):
                    there = run(host, "parse", self.url + name, "--dump", "json")
                    here = run(host, "parse", local, "--dump", "json")
                    self.assertEqual((there.returncode, there.stderr), (0, b""))
                    self.assertEqual(there.stdout.replace((self.url + name).encode(), b"FILE"), here.stdout.replace(("file://" + local).encode(), b"FILE"))
            self.assertEqual(run("rust", "parse", self.url + name, "--dump", "json").stdout, run("python", "parse", self.url + name, "--dump", "json").stdout)

    def test_only_ranges_are_asked_for(self):
        run("rust", "parse", self.url + HTTP[0], "--dump", "json")
        self.assertTrue(self.server.asked and all(a and a.startswith("bytes=") for a in self.server.asked), self.server.asked)

    def test_companions_beside_it(self):
        """The pieces of an HDF5 dataset in other files come from the same server."""
        for part in ("many", "one", "inside"):
            path = self.url + "hdf5/external.h5#ns+hdf5:/" + part
            local = run("python", "get", os.path.join(FIXTURES, "hdf5/external.h5") + "#ns+hdf5:/" + part, "--bytes")
            for host in ("rust", "python"):
                with self.subTest(part=part, host=host):
                    r = run(host, "get", path, "--bytes")
                    self.assertEqual((r.returncode, r.stderr), (0, b""))
                    self.assertEqual(r.stdout, local.stdout)

    def test_what_cannot_be_read(self):
        server, url = serve(ranges=False)
        try:
            for host in ("rust", "python"):
                with self.subTest(host=host):
                    r = run(host, "parse", url + HTTP[0])
                    self.assertNotEqual(r.returncode, 0)
                    self.assertIn(b"the server does not serve byte ranges", r.stderr)
                    r = run(host, "parse", self.url + "no-such-file")
                    self.assertNotEqual(r.returncode, 0)
                    self.assertIn(b"404", r.stderr)
        finally:
            server.shutdown()
            server.server_close()
        r = run("rust", "parse", "https://127.0.0.1:1/x.bin")
        self.assertIn(b"https: needs TLS", r.stderr)


if __name__ == "__main__":
    unittest.main()
