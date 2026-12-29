"""The pictures of classes in the manual (docs/manual-next/diagrams/pparse-classes-*.svg): each class in them is where they say, and implements what they say."""

import ast
import glob
import os
import re
import unittest
import xml.etree.ElementTree as ET

PACKAGE = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
PICTURES = sorted(glob.glob(os.path.join(PACKAGE, "docs/manual-next/diagrams/pparse-classes-*.svg")))


def read(*path):
    with open(os.path.join(PACKAGE, *path), encoding="utf-8") as f:
        return f.read()


def rust(where, implements):
    """What is wrong with FILE:NAME, or None."""
    file, name = where.split(":")
    text = read("rust", file)
    if not re.search(r"^\s*(?:pub(?:\([a-z]+\))? )?(?:struct|enum|trait) %s\b" % name, text, re.M):
        return "%s isn't in %s" % (name, file)
    # The implementation may be in another file of the crate.
    crate = [read(p) for p in glob.glob(os.path.join(PACKAGE, "rust", file.split("/")[0], "src/**/*.rs"), recursive=True)]
    if implements and not any(re.search(r"^impl(?:<.*>)? %s for %s\b" % (implements, name), t, re.M) for t in crate):
        return "%s doesn't implement %s in the crate of %s" % (name, implements, file)


def python(where, implements):
    file, name = where.split(":")
    found = [c for c in ast.walk(ast.parse(read("python/thirdparty/pparse", file))) if isinstance(c, ast.ClassDef) and c.name == name]
    if not found:
        return "%s isn't in %s" % (name, file)
    # An interface that only Rust has a name for is nobody's base class.
    if implements in ("Plugins", "Sources", "Policy") and implements not in [b.id for b in found[0].bases if isinstance(b, ast.Name)]:
        return "%s isn't a %s in %s" % (name, implements, file)


class ClassPictures(unittest.TestCase):
    def test_classes(self):
        self.assertEqual(len(PICTURES), 6)
        for path in PICTURES:
            boxes = [g for g in ET.parse(path).iter() if g.get("data-rust") or g.get("data-python")]
            self.assertGreater(len(boxes), 5, path)
            for g in boxes:
                with self.subTest(os.path.basename(path)):
                    for check, where in ((rust, g.get("data-rust")), (python, g.get("data-python"))):
                        self.assertIsNone(where and check(where, g.get("data-is")))

    def test_it_finds_what_is_wrong(self):
        self.assertIn("isn't in", rust("pparse-core/src/driver.rs:Chauffeur", None))
        self.assertIn("doesn't implement", rust("pparse-core/src/store.rs:Store", "Policy"))
        self.assertIn("isn't in", python("driver.py:Chauffeur", None))
        self.assertIn("isn't a", python("store.py:Store", "Policy"))


if __name__ == "__main__":
    unittest.main()
