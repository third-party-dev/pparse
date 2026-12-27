"""XML files against the parser of the current pparse (read only, in its own process) and Python's own; what is damaged; and what is told
from other XML."""

import json
import os
import random
import subprocess
import sys
import tempfile
import unittest
from xml.etree import ElementTree

from tests import ALONE, FIXTURES
from tests.test_formats import both, errors, opened
from tests.test_tflite import OLD
from thirdparty.pparse.cbor import Span

OLD_SCRIPT = """
import io, json, sys
import thirdparty.pparse.lib as pparse
from thirdparty.pparse.view.base import View
class V(View):
    PARSER_MODULE, RESULT_KEY, DEFAULT_NAME = "thirdparty.pparse.lazy.xml", "xml", "a.xml"
def plain(x):
    x = x.value if isinstance(x, pparse.Node) else x
    return {k: plain(v) for k, v in x.items()} if isinstance(x, dict) else [plain(v) for v in x] if isinstance(x, list) else x
print(json.dumps([plain(V(tolerant=False).open_fpath(p).root_node()) for p in sys.argv[1:]]))
"""
FILES = ("openvino/mlp.xml", "openvino/branch.xml")
#: What the current parser reads: no single quotes, and references as they are.
BASIC = b'<?xml version="1.0"?><!-- a --><?p d?><r a="1" b="x y"><s/>t &gt; u<!-- c --><![CDATA[<d>]]><e f="" >\n</e ></r><!-- z -->'


def value(r, n):
    v = r.store.node(n).value
    return plain(v)


def plain(v):
    return {k: plain(x) for k, x in v.pairs} if hasattr(v, "pairs") else v


def element(r, n):
    """As the current parser has it: without white space between elements, which it keeps."""
    v = value(r, n)
    return {"tag": v["name"], "attrib": v["attributes"], "content": [child(r, c) for c in r.store.children(n)]}


def child(r, n):
    kind = r.store.kind_of(n)
    v = value(r, n)
    return element(r, n) if kind == "element" else v


def tidy(e):
    if isinstance(e, dict) and "tag" in e:
        inside = e.get("content", [])
        full = [tidy(c) for i, c in enumerate(inside) if not (isinstance(c, str) and not c.strip() and len(inside) > 1)]
        return dict(e, content=full)
    return e


def etree(e):
    """ElementTree has text beside elements, and no comments."""
    out = [e.text] if e.text and (e.text.strip() or not len(e)) else []
    for c in e:
        out += [etree(c)] + ([c.tail] if c.tail and c.tail.strip() else [])
    return {"tag": e.tag, "attrib": dict(e.attrib), "content": out}


def random_document(rng):
    word = lambda: rng.choice(["a", "b:c", "_x", "\u00e9t\u00e9", "z-1.2"]).replace(":", "_")  # noqa: E731
    text = lambda: "".join(rng.choice(["x", " ", "\n", "\r\n", "\t", "&amp;", "&#x2615;", "\u00e9", ">", "'", '"']) for _ in range(rng.randrange(6)))  # noqa: E731

    def make(depth):
        names = {word() for _ in range(rng.randrange(3))}
        tag = word() + "".join("%s%s = %s" % (rng.choice([" ", "\n "]), n, '"%s"' % text().replace('"', "&quot;")) for n in names)
        if rng.random() < 0.3 or depth > 5:
            return "<%s/>" % tag
        inside = "".join(rng.choice([text, lambda: make(depth + 1), lambda: make(depth + 1)])() for _ in range(rng.randrange(5)))
        return "<%s>%s</%s >" % (tag, inside, tag.split()[0])

    return make(0)


class XmlFiles(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.dir = d.name

    def file(self, data, name="a.xml"):
        path = os.path.join(self.dir, name)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def of(self, data, part="ns+xml:"):
        r, root = opened(self.file(data), part)
        return r, root, errors(r, root)

    def test_against_the_current_parser(self):
        paths = [os.path.join(FIXTURES, f) for f in FILES if os.path.exists(os.path.join(FIXTURES, f))] + [self.file(BASIC)]
        old = subprocess.run([sys.executable, *ALONE, "-c", OLD_SCRIPT, *paths], capture_output=True, text=True, env=dict(os.environ, PYTHONPATH=OLD))
        if old.returncode:
            self.skipTest("the current pparse cannot run here: " + old.stderr.strip().split("\n")[-1])
        for path, want in zip(paths, json.loads(old.stdout.replace("&gt;", ">"))):
            with self.subTest(os.path.basename(path)):
                r, root = opened(path, "ns+xml:")
                self.assertEqual(errors(r, root), [])
                top = [(r.store.kind_of(n), child(r, n)) for n in r.store.children(root)]
                self.assertEqual([v for k, v in top if k == "declaration"], [want["xml_decl"]] if "xml_decl" in want else [])
                (at,) = [i for i, (k, _) in enumerate(top) if k == "element"]
                self.assertEqual(top[at][1], tidy(want["document"]))
                self.assertEqual([v for k, v in top[:at] if k != "declaration"], want["prolog"])
                self.assertEqual([v for _, v in top[at + 1 :]], want["epilog"])
        both(self, ["ns+xml:"], [*paths, os.path.join(FIXTURES, "every.xml")], whole=True)

    def test_against_python(self):
        rng = random.Random(5)
        for i in range(300):
            text = random_document(rng)
            r, root, e = self.of(text.encode())
            self.assertEqual(e, [], text)
            self.assertEqual(element(r, r.store.children(root)[0]), etree(ElementTree.fromstring(text.encode())), text)

    def test_references_and_doctype(self):
        r, root, e = self.of(b"<!DOCTYPE a SYSTEM 'http://example.com/x.dtd' [<!ENTITY x \"y>\"><!-- don't ]> --><?p '?>]><a b='&x;'>1&x;&#0;&nbsp &lt;</a>")
        self.assertEqual(e, [])
        doctype, a = r.store.children(root)
        self.assertEqual(value(r, doctype), {"name": "a"})
        self.assertEqual(element(r, a), {"tag": "a", "attrib": {"b": "&x;"}, "content": ["1&x;&#0;&nbsp <"]})
        self.assertEqual([c for n in (a, r.store.children(a)[0]) for c, _ in errors(r, n)], ["unsupported"] * 2)

    def test_damaged(self):
        for data, code in {
            b"": "truncated", b" ": "truncated", b"<": "truncated", b"<a": "truncated", b"<a>": "truncated", b"<a>x": "truncated", b"<a b='": "truncated", b"<!-- x": "truncated", b"<a><![CDATA[x]]": "truncated",
            b"<a></b>": "malformed", b"x": "malformed", b"<a/>x": "malformed", b"<a/><b/>": "malformed", b"</a>": "malformed", b"<a b/>": "malformed", b"<a b=c/>": "malformed", b"<a b='' b=''/>": "malformed",
            b"<1a/>": "malformed", b"<a/><!DOCTYPE a>": "malformed", b"<!x>": "malformed", b"<![CDATA[x]]><a/>": "malformed", b"<a/ >": "malformed", b"<a>b\0</a>": "malformed", b"<a b='\x01'/>": "malformed", b"<a><!-- \x1f --></a>": "malformed", b"<a></a b>": "malformed", b"<!-- --><?xml version='1.0'?><a/>": "malformed",
            b"\xff\xfe<\0a\0": "unsupported", b"<\0a\0": "unsupported", b"<?xml version='1.0' encoding='latin-1'?><a/>": "unsupported",
        }.items():
            with self.subTest(data):
                r, root, e = self.of(data)
                self.assertEqual([c for c, _ in e], [code])

    def test_long_and_deep(self):
        long = b"z" * ((1 << 20) + 5)
        r, root, e = self.of(b"<a>" + b"x" * 200000 + b"<!--" + long + b"--><![CDATA[" + long + b"]]>" + long + b"<b c='" + b"y" * 200000 + b"'/></a>")
        self.assertEqual(e, [])
        got = [(r.store.kind_of(n), r.store.node(n)) for n in r.store.children(r.store.children(root)[0])]
        self.assertEqual([(k, v.value) for k, v in got[1:4]], [("comment", None), ("cdata", None), ("text", None)])
        self.assertEqual(got[2][1].span, Span(1, 3 + 200000 + 7 + len(long), len(long) + 12))
        self.assertEqual((len(got[0][1].value), len(plain(got[4][1].value)["attributes"]["c"])), (200000, 200000))
        self.assertEqual([c for c, _ in self.of(b"<a b='" + long + b"'/>")[2]], ["limit"])
        self.assertEqual(self.of(b"<a>" * 3000 + b"</a>" * 3000)[2], [])
        self.assertEqual([c for c, _ in self.of(b"<a>" * 10001)[2]], ["limit"])


if __name__ == "__main__":
    unittest.main()
