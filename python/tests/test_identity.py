"""The UUIDs of data, nodes and paths (spec/identity.md)."""

import os
import subprocess
import sys
import tempfile
import unittest
import uuid

from thirdparty.pparse import identity, xmlproj
from thirdparty.pparse.cbor import NodeRef
from thirdparty.pparse.store import Store, StoreError
from tests import FIXTURES, PYPATH, ROOT, TARGET, needs
from tests.test_two_host import rust_binary

VECTORS = os.path.join(ROOT, "spec", "vectors", "identity.txt")
FILE = os.path.join(FIXTURES, "model.safetensors")
PARSE = "6fa459ea-ee8a-4ca4-894e-db77e160355e"


class Vectors(unittest.TestCase):
    def test_vectors(self):
        n = 0
        for line in open(VECTORS, encoding="utf-8"):
            if line.startswith("#"):
                continue
            kind, *f = line.rstrip("\n").split("\t")
            n += 1
            if kind == "locator":
                self.assertEqual(identity.canonical(f[0], "/work"), f[1])
                self.assertEqual(str(identity.locator(f[1])), f[2])
                self.assertEqual(identity.canonical(f[1], "/elsewhere"), f[1])
            elif kind == "data":
                import hashlib

                self.assertEqual(str(identity.data_id(hashlib.sha256(bytes.fromhex(f[0])).digest())), f[1])
            else:
                self.assertEqual(str(identity.node_id(uuid.UUID(f[0]), NodeRef(int(f[1]), int(f[2])))), f[3])
        self.assertGreater(n, 15)
        self.assertEqual(identity.NAMESPACE, uuid.uuid5(uuid.NAMESPACE_URL, "unipath:"))


class Dumps(unittest.TestCase):
    def test_the_dump_keeps_the_id(self):
        s = Store()
        plain = s.dump()
        s.parse_id = uuid.UUID(PARSE)
        self.assertNotEqual(s.dump(), plain)
        self.assertEqual(Store.import_dump(s.dump()).parse_id, s.parse_id)
        self.assertEqual(Store.import_dump(s.dump()).dump(), s.dump())
        self.assertIsNone(Store.import_dump(plain).parse_id)
        xml = xmlproj.write_dump(s.dump())
        self.assertIn(b'parse-id="%s"' % PARSE.encode(), xml)
        self.assertEqual(xmlproj.read_dump(xml), s.dump())
        with self.assertRaises(xmlproj.XmlError):
            xmlproj.read_dump(xml.replace(PARSE.encode(), PARSE.upper().encode()))
        with self.assertRaises(StoreError):
            Store.import_dump(plain.replace(b"\x82\x66header\x01", b"\x83\x66header\x01\x41\x00"))


@needs("safetensors")
class Commands(unittest.TestCase):
    def run_one(self, cmd, *args, **env):
        e = dict(os.environ, PYTHONPATH=PYPATH, **env)
        return subprocess.run([*cmd, *args, "--plugins", os.path.join(TARGET, "release")], env=e, capture_output=True, timeout=120)

    def test_both_hosts(self):
        py, rust = [sys.executable, "-m", "thirdparty.pparse"], [rust_binary()]
        path = FILE + "#ns+safetensors:/"
        outs = [self.run_one(c, "get", path + "a", "--id", "--parse-id", PARSE) for c in (py, rust)]
        self.assertEqual(outs[0].returncode, 0, outs[0].stderr)
        self.assertEqual(outs[0].stdout, outs[1].stdout, outs[1].stderr)
        self.assertEqual([x.split()[0] for x in outs[0].stdout.decode().splitlines()], ["locator", "data", "node"])
        whole = [self.run_one(c, "get", FILE, "--id").stdout.decode() for c in (py, rust)]
        self.assertEqual(whole[0], whole[1])
        self.assertEqual([x.split()[0] for x in whole[0].splitlines()], ["locator", "data"])
        with tempfile.TemporaryDirectory() as d:
            for c in (py, rust):
                fixed = [self.run_one(k, "parse", FILE, "--dump", "xml", "--parse-id", PARSE).stdout for k in (py, rust)]
                self.assertEqual(fixed[0], fixed[1])
                minted = [self.run_one(c, "parse", FILE, "--dump", "bin", PPARSE_PARSE_ID="").stdout for _ in range(2)]
                self.assertNotEqual(*minted)
                ids = [Store.import_dump(m).parse_id for m in minted]
                self.assertEqual([i.version for i in ids], [4, 4])
                file = os.path.join(d, "x.pparse")
                with open(file, "wb") as f:
                    f.write(minted[0])
                xml = self.run_one(c, "xml", file).stdout
                self.assertIn(str(ids[0]).encode(), xml)
                with open(file, "wb") as f:
                    f.write(xml)
                self.assertEqual(self.run_one(c, "xml", file).stdout, minted[0])
                self.assertEqual(self.run_one(c, "parse", FILE, "--parse-id", "x").returncode, 2)
                self.assertEqual(self.run_one(c, "get", FILE, "--id", "--bytes").returncode, 2)


if __name__ == "__main__":
    unittest.main()
