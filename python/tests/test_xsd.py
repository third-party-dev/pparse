"""The generator of spec/pparse-2.xsd (tools/xsd): the schema in spec/ is what it writes, a change of the CDDL reaches the schema
or is refused, and the schema refuses what the CDDL does not allow. That it accepts the XML of every fixture is in test_xml.py.
"""

import os
import re
import shutil
import subprocess
import sys
import unittest

from tests import ROOT

sys.path.insert(0, os.path.join(ROOT, "tools", "xsd"))

import cddl  # noqa: E402
import make_xsd  # noqa: E402
from tests.test_xml import crafted_dump  # noqa: E402
from thirdparty.pparse import xmlproj  # noqa: E402

CDDL = os.path.join(ROOT, "spec", "cddl")
XMLLINT = shutil.which("xmllint")
MOST = (1 << 64) - 1


def rules(old="", new=""):
    """The rules of the specification, with one text of them replaced."""
    text = ""
    for unit in make_xsd.UNITS:
        with open(os.path.join(CDDL, unit), encoding="utf-8") as f:
            text += f.read() + "\n"
    if old:
        assert text.count(old) == 1, "%r is there %d times" % (old, text.count(old))
        text = text.replace(old, new)
    return cddl.parse(text)


class Cddl(unittest.TestCase):
    def test_every_specification_is_read(self):
        units = [os.path.join(CDDL, u) for u in os.listdir(CDDL)]
        self.assertIn("schema-bundle", cddl.load(*units))

    def test_forms(self):
        self.assertEqual(
            cddl.parse('a = [* x: uint, 2*3 "b" => a, ? "c": 0..5, (1 / -2.5)] ; note\nb = #6.7(bstr .size 32) / {+ tstr => a} / "null" / null'),
            {
                "a": cddl.Array((
                    cddl.Member("x", cddl.Ref("uint"), 0, None),
                    cddl.Member(cddl.Literal("b"), cddl.Ref("a"), 2, 3),
                    cddl.Member("c", cddl.Range(cddl.Literal(0), cddl.Literal(5)), 0, 1),
                    cddl.Member(None, cddl.Choice((cddl.Literal(1), cddl.Literal(-2.5))), 1, 1),
                )),
                "b": cddl.Choice((
                    cddl.Tag(7, cddl.Control(cddl.Ref("bstr"), "size", cddl.Literal(32))),
                    cddl.Map((cddl.Member(cddl.Ref("tstr"), cddl.Ref("a"), 1, None),)),
                    cddl.Literal("null"),
                    cddl.Ref("null"),
                )),
            },
        )
        self.assertNotEqual(cddl.Literal("null"), cddl.Ref("null"))

    def test_what_is_not_known_is_refused(self):
        for text in ["a = b<c>", "a = [b // c]", "a /= b", "a = [b", "a = ", "= a", "a = b\na = c", "a = 'x'", "uint = int", "a = ~b", "a = b c"]:
            with self.subTest(text=text), self.assertRaises(cddl.CddlError):
                cddl.parse(text)

    def test_errors_name_the_line(self):
        with self.assertRaisesRegex(cddl.CddlError, "^f:3: "):
            cddl.parse("a = b\n; note\nc = [", "f")


class Generator(unittest.TestCase):
    def test_the_schema_is_up_to_date(self):
        with open(make_xsd.OUT, encoding="utf-8", newline="") as f:
            self.assertEqual(f.read(), make_xsd.generate(), "run python3 tools/xsd/make_xsd.py")

    def test_a_new_field_reaches_the_schema(self):
        fixed = "fixed-row = [digest: digest256, contents: value"
        for field, line in [
            ("extent: u64", '<xs:attribute name="extent" type="u64" use="required"/>'),
            ("extent: u64 / null", '<xs:attribute name="extent" type="u64"/>'),
            ("at: span", '<xs:element name="at" type="span-child"/>'),
            ('mood: "good" / "bad"', '<xs:enumeration value="good"/>'),
        ]:
            with self.subTest(field=field):
                self.assertNotIn(line, make_xsd.generate())
                self.assertIn(line, make_xsd.generate(rules(fixed, fixed + ", " + field)))
        self.assertIn('<xs:enumeration value="late"/>', make_xsd.generate(rules('"scope" / "internal"', '"scope" / "internal" / "late"')))

    def test_a_change_without_a_mapping_is_refused(self):
        for old, new in [
            ("contents: value]", "contents: value, more: {* tstr => uint}]"),
            ("contents: value]", "contents: value, more: uint / tstr]"),
            ("contents: value]", 'contents: value, kind: "a" / "b"]'),  # another list of words named kind
            ("contents: value]", "inside: value]"),  # what the mapping says about contents has no use
            ('["request", request-row]', '["request", request-row] / ["note", fixed-row]'),
            ('/ ["final", u64]', '/ ["final", u64, u64]'),
            ("/ pair-map / noderef", "/ pair-map / noderef / #6.40005(uint)"),
        ]:
            with self.subTest(new=new), self.assertRaises(make_xsd.Unmapped):
                make_xsd.generate(rules(old, new))

    def test_limits_of_numbers(self):
        for n in (1, 9, 10, 11, 99, 100, 305, 1000):
            p = re.compile(make_xsd.up_to(n))
            self.assertEqual([i for i in range(2 * n + 12) if p.fullmatch(str(i))], list(range(1, n + 1)))
        p = re.compile(make_xsd.up_to(MOST))
        for n in [MOST - i for i in range(300)] + [MOST - 10**i for i in range(20)] + [10**i for i in range(20)]:
            self.assertTrue(p.fullmatch(str(n)), n)
        for n in [MOST + 1 + i for i in range(300)] + [MOST + 10**i for i in range(25)]:
            self.assertFalse(p.fullmatch(str(n)), n)

    @unittest.skipUnless(XMLLINT, "xmllint is not here")
    def test_what_the_cddl_does_not_allow_is_refused(self):
        good = xmlproj.write_dump(crafted_dump()).decode()

        def valid(document):
            return subprocess.run([XMLLINT, "--noout", "--schema", make_xsd.OUT, "-"], input=document.encode(), capture_output=True).returncode == 0

        self.assertTrue(valid(good))
        for old, new in [
            ('<source id="1"', '<source id="%d"' % (MOST + 1)),
            ("<int>-7</int>", "<int>%d</int>" % (MOST + 1)),
            ("<int>-7</int>", "<int>-%d</int>" % (MOST + 2)),
            ('code="malformed"', 'code="odd"'),
            ('algorithm="crc32"', 'algorithm="md5"'),
            ('<parent><noderef id="1" generation="0"/></parent>', "<parent><int>1</int></parent>"),
            ('<parent><noderef id="1" generation="0"/></parent>', "<parent/>"),
            ('<by><noderef id="2" generation="0"/></by>', "<by><null/></by>"),
            ('<inputs><span source="1" offset="10" length="20"/></inputs>', "<inputs><null/></inputs>"),
            ("<request><list>", "<request><null/><list>"),
            ('source-order="2"', 'source-order=""'),
            ('fidelity="resume"', 'fidelity="all"'),
            ("<holes/>", ""),
        ]:
            with self.subTest(new=new):
                self.assertIn(old, good)
                self.assertFalse(valid(good.replace(old, new, 1)))


if __name__ == "__main__":
    unittest.main()
