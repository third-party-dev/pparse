"""Android's binary XML and tables of resources, beside aapt2; damage, limits, and what a hunt finds. Both hosts have to say the same."""

import json
import os
import random
import re
import shutil
import struct
import subprocess
import unittest
import zipfile

from tests import FIXTURES
from tests.test_apk import FRAMEWORK, MADE
from tests.test_archives import Archives
from tests.test_hunt_buried import BURY, MISSING

TOOLS = ([] if shutil.which("aapt2") else ["aapt2"]) + ([] if os.path.exists(FRAMEWORK) else ["android-framework-res"])
ANDROID = "http://schemas.android.com/apk/res/android:"
#: Folders of resources, with the qualifiers in the order that Android wants. A version that they imply is added.
FOLDERS = [
    "values-mcc310-mnc4-de-rAT-ldrtl-sw600dp-w720dp-h480dp-large-long-round-widecg-highdr-land-car-night-xhdpi-finger-keysexposed-qwerty-navhidden-dpad-1024x768-v31",
    "values-b+sr+Latn-small-notlong-notround-nowidecg-lowdr-port-desk-notnight-nodpi-notouch-keyshidden-nokeys-navexposed-nonav-v30", "values-fil-square-vrheadset-anydpi-stylus-keyssoft-12key-trackball",
    "values-b+es+419-normal-appliance-420dpi-wheel", "values-ldltr-xlarge-watch-tvdpi", "values-mnc12-television-ldpi", "values-b+de+1901",
]
VALUES = """<resources><string name="s%d">it &amp; &#x1F600; %d</string><dimen name="d">12.5sp</dimen><item type="fraction" name="f" format="fraction">50%%p</item><item type="fraction" name="g" format="fraction">25%%</item>
<bool name="b">true</bool><integer name="i">-7</integer><color name="c">#123</color><array name="a"><item>x</item><item>@string/s%d</item><item>3</item></array>
<plurals name="p"><item quantity="one">a day</item><item quantity="other">days</item></plurals>
<style name="t" parent="android:Theme"><item name="android:textColor">@color/c</item><item name="e">y</item></style></resources>"""
#: Attributes are for every device.
ATTRIBUTES = """<resources><attr name="e"><enum name="x" value="1"/><enum name="y" value="2"/></attr> <attr name="n" format="integer" min="2" max="9"/></resources>"""


def aapt2(*args):
    r = subprocess.run(["aapt2", *args], capture_output=True)
    if r.returncode:
        raise AssertionError(r.stderr.decode())
    return r.stdout.decode()


def said(v):
    """A value as aapt2 writes it, with numbers for names."""
    if v is None:
        return "@null"
    if isinstance(v, bool):
        return str(v).lower()
    if isinstance(v, float):
        return "%g" % v
    if isinstance(v, dict):
        if "reference" in v or "attribute" in v:
            return "@" + hex(v["reference"]) if "reference" in v else "?" + hex(v["attribute"])
        if "color" in v:
            return v["color"]
        n = v.get("dimension", v.get("fraction"))
        return "%.6f" % n + {"own": "%", "parent": "%p"}.get(v["unit"], v["unit"])  # aapt2 leaves out that a percentage is a hundredth
    return '"%s"' % v if isinstance(v, str) else str(v)


def dumped(text):
    """({(number, configuration): (name, public, text)}, {name: number}) of `aapt2 dump resources`."""
    out, names = {}, {}
    for m in re.finditer(r"^    resource (0x[0-9a-f]{8}) (\S+)( PUBLIC)?(?: STAGED_ID=\S+)?\n(.*?)(?=^    resource |^  type |\Z)", text, re.M | re.S):
        names[m[2]] = int(m[1], 16)
        for c in re.finditer(r"^      \(([^)\n]*)\) (.*?)(?=\n      \([^)\n]*\) |\n?\Z)", m[4], re.M | re.S):
            out[int(m[1], 16), c[1]] = (m[2], bool(m[3]), c[2])
    return out, names


class Resources(Archives):
    def nodes(self, path, *options, hosts=True):
        """[(kind, value)]; ``hosts``: both have to say the same."""
        run = self.same if hosts else lambda *a: self.run_host("rust", *a)
        out = []
        for r in json.loads(run("parse", path, "--dump", "json", *options).stdout):
            if r[0] == "node":
                out.append((r[1][4], r[1][8]))
        return out

    def table(self, path, **kw):
        out, config, name = {}, None, None
        for kind, v in self.nodes(path, **kw):
            if kind == "type":
                config, name = v["config"], v["name"]
            elif kind == "resource":
                out[v["id"], config] = ("%s/%s" % (name, v["name"]), v.get("public", False), v)
        return out

    def beside(self, ours, text):
        """Each value that is not as in the output of aapt2."""
        theirs, names = dumped(text)
        lines = lambda t: re.sub(r"\n +", "\n", t)  # noqa: E731  aapt2 indents the lines of a text

        def number(t):
            m = re.match(r"([@?])[+*]*(?:android:)?(?:([\w.]+)|([\w.^-]+/[\w.]+))(?: \(.*\))?$", t)
            if re.match(r"0x[0-9a-f]{8}$", t):
                return str(int(t, 16))
            if t == "@empty":
                return "@null"
            if not m or t == "@null" or t[1:3] == "0x":
                return t
            return m[1] + hex(names[m[3] or "attr/" + m[2]])

        bad = []
        for key, (name, public, t) in theirs.items():
            if key not in ours:
                bad.append((key, name, "missing"))
                continue
            what, open_, v = ours[key]
            kind = (re.match(r"\((attr|array|plurals|style|file|id|styled string)\)", t) or ["", "value"])[1]
            if kind == "array":
                have = lines("[" + ", ".join(said(x) for x in v["array"]) + "]")
                want = re.sub(r"@\*?(?:android:)?([a-z]+/[\w.]+)", lambda m: "@" + hex(names[m[1]]), lines(t.split("\n", 1)[1].strip()))
                have, want = have.replace("\n", ""), want.replace(", \n", ", ").replace("\n", "")
            elif kind in ("attr", "plurals", "style"):
                have, want = [], []
                for k, x in v["items"]:
                    if kind != "attr" or k not in ("type", "min", "max", "l10n"):
                        have.append((k if isinstance(k, str) else hex(k), "0x%08x" % (x & 0xFFFFFFFF) if kind == "attr" else lines(said(x))))
                for line in re.findall(r"^        (.*(?:\n(?!        ).*)*)", t, re.M):
                    k, x = line.split("=", 1)
                    m = re.match(r"(.*)\((0x[0-9a-f]+)\)$", k)
                    if m:
                        k = "android:" + m[1] if m[2].startswith("0x0101") and ("android:" + m[1]) in dict(have) else hex(int(m[2], 16))
                    k = {"0x01010098": "android:textColor"}.get(k, k)  # aapt2 has no names of Android's for the table of an app
                    want.append((k, x if kind == "attr" else number(lines(x))))
                have.sort(), want.sort()
                parent = re.search(r"parent=.*?(0x[0-9a-f]+)", t.split("\n")[0])
                if parent:
                    have, want = (have, v.get("parent")), (want, int(parent[1], 16))
            else:
                have = lines(said(v["value"]))
                if kind == "file":
                    have, want = v["value"], t.split(" ")[1]
                elif kind == "styled string":
                    want = lines(re.match(r'\(styled string\) (.*") ', t, re.S)[1])
                else:
                    want = "false" if kind == "id" else number(lines(t))
            if (what, open_, have) != (name, public, want):
                bad.append((key, name, have, want))
        return len(theirs), bad

    @unittest.skipIf(TOOLS, "needs " + ", ".join(TOOLS))
    def test_the_table_of_an_app_beside_aapt2(self):
        path = lambda *p: os.path.join(self.dir, *p)  # noqa: E731
        for i, folder in enumerate(["values", *FOLDERS]):
            os.makedirs(path("res", folder))
            with open(path("res", folder, "all.xml"), "w") as f:
                f.write(VALUES % (0, i, 0))
        with open(path("res", "values", "attributes.xml"), "w") as f:
            f.write(ATTRIBUTES)
        with open(path("AndroidManifest.xml"), "w") as f:
            f.write('<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="org.example.real" android:versionCode="3" android:versionName="@string/s0"><application android:label="@string/s0"/></manifest>')
        aapt2("compile", "--dir", path("res"), "-o", path("res.zip"))
        for name, more in (("a.apk", []), ("sparse.apk", ["--enable-sparse-encoding", "--min-sdk-version", "26"])):
            with self.subTest(name):
                aapt2("link", "-I", FRAMEWORK, "--manifest", path("AndroidManifest.xml"), "--no-version-vectors", *more, "-o", path(name), path("res.zip"))
                with zipfile.ZipFile(path(name)) as z:
                    z.extract("resources.arsc", self.dir)
                text = aapt2("dump", "resources", path(name))
                count, bad = self.beside(self.table(path("resources.arsc")), text)
                self.assertEqual(bad, [])
                self.assertGreater(count, 70)
                root = self.nodes(path(name))[0][1]
                self.assertEqual((root["package"], root["version_code"], root["version_name"], root["label"]), ("org.example.real", 3, "it & \U0001f600 0", "it & \U0001f600 0"))

    @unittest.skipIf(TOOLS, "needs " + ", ".join(TOOLS))
    def test_the_table_of_android_beside_aapt2(self):
        """200,000 values, so only in the Rust host."""
        with zipfile.ZipFile(FRAMEWORK) as z:
            z.extract("resources.arsc", self.dir)
        count, bad = self.beside(self.table(os.path.join(self.dir, "resources.arsc"), hosts=False), aapt2("dump", "resources", FRAMEWORK))
        self.assertGreater(count, 100_000)
        # aapt2 writes a dimension below zero as one near 2^24, and the network 0 as 65535.
        rest = [b for b in bad if "mnc65535" not in b[0][1] and not re.search(r"1677\d{4}\.", str(b[3]))]
        self.assertEqual(rest[:5], [])
        self.assertLess(len(bad), 100)

    @unittest.skipIf(TOOLS, "needs " + ", ".join(TOOLS))
    def test_the_manifest_of_android_beside_aapt2(self):
        with zipfile.ZipFile(FRAMEWORK) as z:
            path = z.extract("AndroidManifest.xml", self.dir)
        want = []
        for line in aapt2("dump", "xmltree", "--file", "AndroidManifest.xml", FRAMEWORK).splitlines():
            kind, _, rest = line.strip().partition(": ")
            if kind == "E":
                want.append((rest.split(" ")[0], {}))
            elif kind == "A":
                name, x = re.match(r"(.*?)=(.*)", rest.replace(ANDROID, "android:")).groups()
                x = re.sub(r' \(Raw: ".*"\)$', "", x)
                x = str(int(x, 16)) if x.startswith("0x") else x[0] + hex(int(x[1:], 16)) if x[1:3] == "0x" else x
                want[-1][1][re.sub(r"\(0x[0-9a-f]+\)$", "", name)] = x
        have = [(v["name"], {k: said(x) for k, x in v["attributes"].items()}) for kind, v in self.nodes(path) if kind == "element"]
        self.assertGreater(len(have), 1000)
        self.assertEqual(have, want)

    def write(self, data, name="file"):
        path = os.path.join(self.dir, name)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def test_forms_of_the_index(self):
        table = self.table(os.path.join(FIXTURES, "android", "resources.arsc"))
        self.assertEqual({k[1]: v[2]["value"] for k, v in table.items() if k[0] == 0x7F010001}, {"": "Hello", "fr": "Bonjour", "it": "Ciao"})
        self.assertEqual(table[0x7F010000, "de"][2]["value"], "Winzig")
        self.assertEqual(table[0x7F040000, ""][2]["array"], ["one", "Tiny"])
        self.assertEqual(table[0x7F030000, "xhdpi"][2]["items"], [["android:label", "a label"], ["android:textColor", {"reference": 0x7F020000}]])

    def test_names_come_from_numbers(self):
        """Some packages empty the names of attributes, or write others there."""
        good = MADE.axml(MADE.MANIFEST)
        name = "versionCode".encode("utf-16-le")
        for other in (bytes(len(name)), "somethingXY".encode("utf-16-le")):
            self.assertEqual(good.count(name), 1)
            root = self.nodes(self.write(good.replace(name, other)))[1][1]
            self.assertEqual(root["attributes"]["android:versionCode"], 7)

    def test_references_in_a_circle(self):
        """A label that leads to itself, and one through a chain."""
        ref = lambda n: (1, 0x7F010000 + n)  # noqa: E731
        for values, label in (({"app_name": ref(0)}, {"reference": 0x7F010000}), ({"app_name": ref(1), "b": ref(0)}, {"reference": 0x7F010000}), ({"app_name": ref(1), "b": "found"}, "found"), ({"app_name": ref(77)}, {"reference": 0x7F010000})):
            entries = [("AndroidManifest.xml", MADE.axml(MADE.MANIFEST)), ("resources.arsc", MADE.arsc("a.b", [("string", list(values), [(MADE.config(), values, "")])]))]
            path = os.path.join(self.dir, "a.apk")
            with zipfile.ZipFile(path, "w") as z:
                for e in entries:
                    z.writestr(*e)
            self.assertEqual(self.nodes(path)[0][1]["label"], label)

    def test_the_same_long_text_again_and_again(self):
        """A small file that would show gigabytes."""
        names = ["n%d" % i for i in range(3000)]
        path = self.write(MADE.arsc("a.b", [("string", names, [(MADE.config(), dict.fromkeys(names, "x" * 32000), "")])]))
        r = self.run_host("rust", "parse", path)
        self.assertIn(b"! limit: the file shows the same values again and again", r.stdout)
        self.assertLess(len(r.stdout), 80 << 20)

    def test_depth(self):
        tree = ("a", {}, [])
        for _ in range(1100):
            tree = ("a", {}, [tree])
        import sys

        limit = sys.getrecursionlimit()
        sys.setrecursionlimit(5000)
        try:
            data = MADE.axml(tree)
        finally:
            sys.setrecursionlimit(limit)
        self.assertIn(b"! limit: elements are nested more than 1000 deep", self.run_host("rust", "parse", self.write(data)).stdout)

    def damage(self, name, seed):
        with open(os.path.join(FIXTURES, "android", name), "rb") as f:
            good = f.read()
        rng, seen = random.Random(seed), set()
        for turn in range(90):
            bad = bytearray(good)
            for _ in range(rng.choice((1, 1, 3))):
                at = rng.randrange(len(bad) // 4) * 4
                bad[at : at + 4] = rng.choice((bytes(4), b"\xff" * 4, struct.pack("<I", rng.randrange(1 << 32)), struct.pack("<I", rng.randrange(2000)), b"\xff\xff\xff\x7f"))
            path = self.write(bad)
            r = self.run_host("rust", "parse", path, "--parser", name[-4:])
            self.assertIn(r.returncode, (0, 1), r.stderr)
            seen.update(re.findall(rb"  ! (\w+): (.*)", r.stdout))
            if turn % 15 == 0:
                self.same("parse", path, "--parser", name[-4:])
        self.assertNotIn(b"internal", {k for k, _ in seen}, seen)
        return {m for _, m in seen}

    def test_damaged_xml(self):
        self.assertIn(b"a text or an attribute is not in the file", self.damage("manifest.axml", 3))

    def test_damaged_tables(self):
        self.assertIn(b"a resource is not in its type", self.damage("resources.arsc", 4))

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_hunt(self):
        parts = [MADE.axml(MADE.MANIFEST), MADE.arsc("org.example.tiny", MADE.TABLE), MADE.axml(MADE.MANIFEST, utf8=True)]
        data, want = bytes(range(1, 100)), []
        for p, name in zip(parts, ("axml", "arsc", "axml")):
            want.append((name, len(data), len(p), "exact"))
            data += p + b"\x55" * 333
        found = BURY.hunt(self.write(data), "--least", "weak")
        self.assertEqual([(f.format, f.start, f.length, f.end) for f in found], want)
        # A part of a pool is none.
        self.assertEqual(BURY.hunt(self.write(b"\x01" * 50 + parts[1][12:])), [])


del Archives

if __name__ == "__main__":
    unittest.main()
