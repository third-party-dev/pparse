"""The pparse-2 XML projection (spec/xml-pparse-2.md) on both hosts, for every prototype fixture's store:
- the Rust writer, the Python writer and both hosts' ``--dump xml`` give the same bytes at every fidelity;
- CBOR dump -> XML -> CBOR dump is byte-identical at resume through the Rust reader and the Python reader;
- every document validates against spec/pparse-2.xsd (xmllint) and broken documents do not;
- a hand-built dump with every Value form agrees between the writers and validates.
"""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest

from tests import FIXTURES, PYPATH, ROOT
from tests.cases import PAIRS
from tests.test_two_host import plugin_dirs, rust_binary
from thirdparty.pparse import cbor, xmlproj
from thirdparty.pparse.cbor import EncodedText, Float, NodeRef, PairMap, Span

XSD = os.path.join(ROOT, "spec", "pparse-2.xsd")
XMLLINT = shutil.which("xmllint")
ENV = dict(os.environ, PYTHONPATH=PYPATH)
PY = [sys.executable, "-m", "thirdparty.pparse"]


def run(cmd, *args):
    r = subprocess.run(cmd + list(args), capture_output=True, env=ENV)
    return r


def valid(path):
    r = subprocess.run([XMLLINT, "--noout", "--schema", XSD, path], capture_output=True)
    return r.returncode == 0, r.stderr.decode(errors="replace")


def crafted_dump():
    big = 1 << 70
    allv = [None, True, False, 0, -7, (1 << 64) - 1, -(1 << 64), big, -big - 5, Float(16, 0x7E00), Float(32, 0x3FC00000), Float(64, 0x7FF8000000000000),
            "", "hello <&> \"q\" \r\n\t", "nul\x00ctl\x1f￿", EncodedText("latin-1", b"\xe9\x00"), EncodedText("utf-16", b""), b"", b"\x00\xff",
            Span(1, 4, 8), [], PairMap(), PairMap([("k", 1), ("k", 2), (3, [None])]), NodeRef(12, 1)]
    parser = ["p", "1.0", bytes(32)]
    recs = [
        ["header", 1],
        ["source", [1, 0, "file:///a b/\"x\"&<.bin", "file", ["final", 100], [100, "crc32", [[[0, 4], b"\x01\x02\x03\x04"]]], None, [], []]],
        ["source", [2, 0, "file:///a#dat+gzip:/", "derived", ["pending", 7], None, ["deflate", PairMap([("name", "gzip")]), [Span(1, 10, 20)]],
                    [[3, 4, ["malformed", "bad <block> & \"co\""]]], [[5, 9, b"\x00\xff\x07"], [6, 10, b""]]]],
        ["source", [3, 0, "file:///u", "file", ["unknown"], None, None, [], []]],
        ["node", [1, 0, None, 0, "root", Span(1, 0, 100), parser, ["s", 1, "x" * 100], allv, True, False, False, True]],
        ["node", [2, 0, NodeRef(1, 0), 0, "member", None, parser, None, "long text " * 20, True, True, False, False]],
        ["fixed", [bytes(range(32)), PairMap([("opt", 3)])]],
        ["thunk", [NodeRef(2, 0), parser, ["init", b"\x07" * 100], Span(1, 50, 10), True]],
        ["overlay", ["supersedes", NodeRef(1, 0), NodeRef(2, 0), 5, 1, 2, 0]],
        ["overlay", ["masks", NodeRef(1, 0), NodeRef(2, 0), None, 1, None, 1]],
        ["error", [NodeRef(2, 0), 0, ["malformed", "multi\nline <message>"]]],
        ["error", [NodeRef(2, 0), 1, ["truncated", ""]]],
        ["request", [NodeRef(2, 0), ["bytes", 1]]],
        ["end"],
    ]
    return b"".join(cbor.encode(r) for r in recs)


class Xml(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.rust = rust_binary()
        cls.tmp = tempfile.mkdtemp(prefix="pparse-xml-")

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def need_rust(self):
        if self.rust is None:
            self.skipTest("the Rust host cannot be built here")

    def check_dump(self, name, dump):
        """Writers, readers and the schema on one dump."""
        path = os.path.join(self.tmp, name + ".bin")
        with open(path, "wb") as f:
            f.write(dump)
        for fid in xmlproj.FIDELITIES:
            rs = run([self.rust], "xml", path, "--fidelity", fid)
            self.assertEqual(rs.returncode, 0, rs.stderr.decode())
            self.assertEqual(rs.stdout, xmlproj.write_dump(dump, fid), "%s %s: the writers differ" % (name, fid))
            self.assertEqual(run(PY, "xml", path, "--fidelity", fid).stdout, rs.stdout, "%s %s: the Python CLI differs" % (name, fid))
            xml_path = os.path.join(self.tmp, "%s.%s.xml" % (name, fid))
            with open(xml_path, "wb") as f:
                f.write(rs.stdout)
            if XMLLINT:
                ok, err = valid(xml_path)
                self.assertTrue(ok, "%s %s does not validate: %s" % (name, fid, err[:600]))
            if fid == "resume":
                self.assertEqual(run([self.rust], "xml", xml_path).stdout, dump, "%s: the Rust reader" % name)
                self.assertEqual(xmlproj.read_dump(rs.stdout), dump, "%s: the Python reader" % name)
            else:
                self.assertNotEqual(run([self.rust], "xml", xml_path).returncode, 0)
                with self.assertRaises(xmlproj.NotResumable):
                    xmlproj.read_dump(rs.stdout)

    def test_every_value_form(self):
        self.need_rust()
        self.check_dump("crafted", crafted_dump())

    def test_broken_documents(self):
        self.need_rust()
        dump = crafted_dump()
        good = xmlproj.write_dump(dump).decode()
        cases = [
            good.replace('version="2"', 'version="3"'),
            good.replace("</sources>", "</nodes>"),
            good.replace("<int>-7</int>", "<int>-07</int>"),
            good.replace('loaded="true"', 'loaded="yes"', 1),
            good + "<extra/>",
            good[: len(good) // 2],
            "<!DOCTYPE pparse []>" + good,
        ]
        for i, bad in enumerate(cases):
            with self.subTest(case=i):
                with self.assertRaises((xmlproj.XmlError, cbor.CborError)):
                    xmlproj.read_dump(bad.encode())
                path = os.path.join(self.tmp, "bad%d.xml" % i)
                with open(path, "w") as f:
                    f.write(bad)
                self.assertNotEqual(run([self.rust], "xml", path).returncode, 0)
        if XMLLINT:
            # the schema catches structure and lexical errors
            for i, bad in enumerate([good.replace("<holes/>", "", 1), good.replace('id="1" generation="0" unipath', 'id="01" generation="0" unipath', 1), good.replace("<sources>", "<nodes>", 1)]):
                path = os.path.join(self.tmp, "xsd%d.xml" % i)
                with open(path, "w") as f:
                    f.write(bad)
                self.assertFalse(valid(path)[0], "case %d validated" % i)

    def test_fixtures_on_both_hosts(self):
        self.need_rust()
        seen = set()
        for plugin, lib, module, fixture, *rest in PAIRS:
            if plugin == "conformance" or (plugin, fixture) in seen:
                continue
            seen.add((plugin, fixture))
            extra = rest[0] if rest else ()
            native = plugin_dirs(self.tmp, plugin, lib, None, extra).get("native")
            if native is None:
                continue
            fx = os.path.join(FIXTURES, fixture)
            args = ["parse", fx, "--plugins", native, "--dump", "bin"]
            r = run([self.rust], *args)
            if not r.stdout:
                continue
            with self.subTest(plugin=plugin, fixture=fixture):
                self.check_dump("%s-%s" % (plugin, os.path.basename(fixture)), r.stdout)
                # --dump xml of both hosts is the converted dump
                xr = run([self.rust], *(args[:-1] + ["xml"]))
                xp = run(PY, *(args[:-1] + ["xml"]))
                self.assertEqual(xr.stdout, xp.stdout)
                self.assertEqual(xr.stdout, xmlproj.write_dump(r.stdout))


if __name__ == "__main__":
    unittest.main()
