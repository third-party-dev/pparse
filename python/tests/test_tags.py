"""The tags that plugins and bundles declare for hunting (spec/hunting.md), in the fixtures: every file of a format with tags has one
that says where the format starts, or one that can be anywhere. The search here is a plain one, by the words of the specification; the hosts' own is tested with
vectors/hunt.json."""

import os
import re
import unittest

from tests import TARGET
from tests.cases import FIXTURE_PARSERS, TAG_HITS, UNTAGGED, fixture
from tests.test_truncation import registry
from thirdparty.pparse import msg

WIDTH = {"8": 1, "16": 2, "32": 4, "64": 8}


def entries(reg):
    """{name: identification} of the plugins, their profiles and the bundles."""
    out = {}
    for p in reg.plugins():
        m = p.manifest()
        out.update({m.id: m.identification}, **{q.name: q.identification for q in m.profiles})
    for b in reg.bundles:
        out.update({q.name: q.identification for q in b.bundle().profiles})
    return out


def tags_of(i):
    if i.tags is not None:
        return i.tags
    if i.supersedes:
        return []
    return [msg.Tag("magic-%d" % n, at, b) for n, (at, b) in enumerate(i.magic) if len(b) >= 4 and sum(c != 0 for c in b) >= 3]


def number(data, at, kind):
    n = WIDTH[re.sub("[a-z]", "", kind)]
    return int.from_bytes(data[at:at + n], "big" if kind.endswith("be") else "little") if 0 <= at <= len(data) - n else None


def passes(data, at, c):
    v = number(data, at + c.at, c.type)
    if v is None:
        return None
    t = c.test
    if isinstance(t, msg.RangeTest):
        return t.low <= v <= t.high
    if isinstance(t, msg.InTest):
        return v in t.numbers
    if isinstance(t, msg.MaskTest):
        return v & t.mask == t.value
    if isinstance(t, msg.MultipleTest):
        return v % t.of == 0
    if isinstance(t, msg.FitsTest):
        return at + c.at + v + t.extra <= len(data)
    raise AssertionError("no tag uses %r yet" % t)


def hits(data, tag):
    """[(offset, results of the checks)]"""
    mask = tag.mask or b"\xff" * len(tag.bytes)
    pattern = b"".join(b"." if m == 0 else re.escape(bytes([b])) if m == 255 else b"[" + b"".join(b"\\x%02x" % c for c in range(256) if c & m == b & m) + b"]" for b, m in zip(tag.bytes, mask))
    out = []
    for m in re.finditer(b"(?s)(?=" + pattern + b")", data):
        results = [passes(data, m.start(), c) for c in tag.checks or ()]
        if m.start() >= (tag.at or 0) and not any(r is False and c.need == "required" for r, c in zip(results, tag.checks or ())):
            out.append((m.start(), results))
    return out


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_zip.so")), "needs the release plugins")
class Tags(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tags = {name: [t for t in tags_of(i) if t.bytes] for name, i in entries(registry()).items()}

    def test_every_file_has_a_tag_where_it_starts(self):
        seen = 0
        for name, format in FIXTURE_PARSERS.items():
            tags = self.tags.get(format)
            if not tags:
                continue
            data = fixture(name)
            starts = [t.name for t in tags if any(t.at in (at, None) for at, _ in hits(data, t))]
            with self.subTest(file=name, format=format):
                self.assertEqual(bool(starts), name not in UNTAGGED)
            seen += 1
        self.assertGreater(seen, 30)

    def test_every_name_is_there_once(self):
        # A host leaves out what comes later with a name that is taken.
        self.assertEqual([(s.path, s.reason) for s in registry().skipped], [])

    def test_where_they_are(self):
        for (name, format), expected in TAG_HITS.items():
            data = fixture(name)
            with self.subTest(file=name, format=format):
                self.assertEqual({t.name: [at for at, _ in found] for t in self.tags[format] if (found := hits(data, t))}, expected)
                # What speaks for a hit does so in a whole file.
                self.assertFalse([t.name for t in self.tags[format] for at, results in hits(data, t) if at == t.at and False in results])
