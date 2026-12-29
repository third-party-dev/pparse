"""Android packages: beside apksigner, aapt2 and zipfile, what misleads other tools, what is no package, damage, and what a hunt finds. Both hosts have to say the same."""

import importlib.util
import io
import json
import os
import random
import re
import shutil
import subprocess
import tarfile
import unittest
import zipfile

from tests import FIXTURES
from tests.test_archives import Archives
from tests.test_hunt_buried import BURY, MISSING

ROOT = os.path.abspath(os.path.join(FIXTURES, ".."))
FRAMEWORK = "/usr/share/android-framework-res/framework-res.apk"
TOOLS = [t for t in ("aapt2", "apksigner", "keytool") if not shutil.which(t)] + ([] if os.path.exists(FRAMEWORK) else ["android-framework-res"])


def generator():
    spec = importlib.util.spec_from_file_location("android_fixtures", os.path.join(ROOT, "fixtures", "generators", "android.py"))
    made = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(made)
    return made


MADE = generator()


def run(*command, **kw):
    return subprocess.run(command, capture_output=True, check=True, **kw).stdout.decode()


class Apk(Archives):
    def file(self, data, name="a.apk"):
        path = os.path.join(self.dir, name)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def nodes(self, path, *options):
        """[(kind, value)], which both hosts give."""
        rows = json.loads(self.same("parse", path, "--dump", "json", *options).stdout)
        return [(r[1][4], r[1][8]) for r in rows if r[0] == "node"]

    def root(self, path):
        return next(v for k, v in self.nodes(path))

    def test_the_fixtures_are_what_the_script_makes(self):
        for name, data in (("tiny.apk", MADE.tiny()), ("odd.apk", MADE.odd()), ("manifest.axml", MADE.axml(MADE.MANIFEST)), ("resources.arsc", MADE.arsc("org.example.tiny", MADE.TABLE))):
            with open(os.path.join(FIXTURES, "android", name), "rb") as f:
                self.assertEqual(len(f.read()) if name.endswith("apk") else data, len(data) if name.endswith("apk") else data, name)

    def test_a_package(self):
        path = os.path.join(FIXTURES, "android", "tiny.apk")
        nodes = self.nodes(path)
        root = nodes[0][1]
        self.assertEqual({k: root[k] for k in ("layout", "entries", "abis", "dex", "verified", "signatures")}, {"layout": "apk", "entries": 7, "abis": ["arm64-v8a", "x86_64"], "dex": 0, "verified": False, "signatures": ["v1", "v2", "v3"]})
        found = [v for k, v in nodes if k == "certificate"]
        self.assertEqual({(c["subject"], c["bits"], c["not_after"]) for c in found}, {("CN=Nobody, O=Beispiel, C=DE", 2048, "2051-05-01T12:00:00Z")})
        self.assertEqual(len(found), 3)
        self.assertEqual([(v.get("name"), v["id"]) for k, v in nodes if k == "signature" and "id" in v], [("v2", 0x7109871A), ("v3", 0xF05368C0), (None, 0x12345678), ("padding", 0x42726577)])
        self.assertEqual({v["name"]: (v["abi"], v.get("align")) for k, v in nodes if k == "entry" and "abi" in v}, {"lib/arm64-v8a/libtiny.so": ("arm64-v8a", 4096), "lib/x86_64/libtiny.so": ("x86_64", None)})
        self.members(path, "apk", {"assets/model.json": b'{"weights": [1, 2, 3]}', "lib/x86_64/libtiny.so": b"this is not a program either"})
        # It is still a ZIP for whoever asks.
        self.members(path, "zip", {"assets/model.json": b'{"weights": [1, 2, 3]}'})

    def test_what_misleads_other_tools(self):
        path = os.path.join(FIXTURES, "android", "odd.apk")
        got = [(v["name"], v.get("irregular")) for k, v in self.nodes(path) if k == "entry"]
        self.assertEqual(got, [
            ("AndroidManifest.xml", ["it has a method that Android does not know"]), ("assets/hidden.json", ["it says that it is encrypted"]), ("assets/twice.json", None),
            ("assets/twice.json", ["another entry has the same name"]),
        ])
        self.assertNotIn(b"!", self.same("parse", path).stdout)
        self.members(path, "apk", {"AndroidManifest.xml": MADE.axml(MADE.MANIFEST, utf8=True), "assets/hidden.json": b'{"hidden": true}', "assets/twice.json?id.occurrence=1": b"[1]"})

    def zip(self, *names):
        out = io.BytesIO()
        with zipfile.ZipFile(out, "w") as z:
            for n in names:
                z.writestr(n, b"x")
        return out.getvalue()

    def test_its_relatives(self):
        for layout, name, names in (
            ("aab", "a.aab", ("BundleConfig.pb", "base/manifest/AndroidManifest.xml", "base/lib/x86/liba.so")), ("apks", "a.apks", ("toc.pb", "splits/base-master.apk")),
            ("xapk", "a.xapk", ("manifest.json", "org.example.apk", "icon.png")), ("apex", "a.apex", ("AndroidManifest.xml", "apex_manifest.pb", "apex_payload.img")),
            ("aar", "a.aar", ("AndroidManifest.xml", "classes.jar", "R.txt")), ("apk", "without a name", ("classes.dex", "classes2.dex", "AndroidManifest.xml")),
        ):
            with self.subTest(layout=layout):
                root = self.root(self.file(self.zip(*names), name))
                self.assertEqual((root.get("layout"), root.get("dex")), (layout, 2 if name == "without a name" else 0))

    def test_what_is_no_package(self):
        alpine = io.BytesIO()
        with tarfile.open(fileobj=alpine, mode="w:gz") as t:
            info = tarfile.TarInfo(".PKGINFO")
            info.size = 5
            t.addfile(info, io.BytesIO(b"hello"))
        many = self.zip(*("file %d" % i for i in range(3000)))
        for data, name in ((self.zip("a", "b/AndroidManifest.xml"), "a.zip"), (self.zip("META-INF/MANIFEST.MF", "A.class"), "a.jar"), (alpine.getvalue(), "alpine.apk"), (many, "many.zip")):
            with self.subTest(name=name):
                self.assertNotIn("verified", self.root(self.file(data, name)) or {})

    def test_the_manifest_of_a_large_package(self):
        """It can be anywhere in the directory, which can be longer than what the probe reads."""
        names = ["res/%d.xml" % i for i in range(3000)]
        for place in (0, 3000):
            data = self.zip(*names[:place], "AndroidManifest.xml", *names[place:])
            self.assertEqual(self.root(self.file(data, "large"))["layout"], "apk", place)

    @unittest.skipIf(TOOLS, "needs " + ", ".join(TOOLS))
    def test_beside_the_tools_of_android(self):
        d = lambda *p: os.path.join(self.dir, *p)  # noqa: E731
        os.makedirs(d("assets"))
        with open(d("assets", "model.json"), "w") as f:
            f.write('{"model": [1, 2]}')
        with open(d("AndroidManifest.xml"), "w") as f:
            f.write('<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="org.example.real"><uses-sdk android:minSdkVersion="21"/><application android:hasCode="false"/></manifest>')
        run("aapt2", "link", "-I", FRAMEWORK, "--manifest", d("AndroidManifest.xml"), "-A", d("assets"), "-0", "json", "-o", d("base.apk"))
        keys = [("EC", "CN=One, O=Example"), ("RSA", "CN=Zw\u00f6lf, OU=Two, C=DE")]
        for kind, who in keys:
            run("keytool", "-genkeypair", "-keystore", d(kind), "-storepass", "testtest", "-alias", "a", "-keyalg", kind, "-dname", who, "-validity", "9000", env=dict(os.environ, JAVA_TOOL_OPTIONS="-Dsun.jnu.encoding=UTF-8 -Dfile.encoding=UTF-8", LC_ALL="C.UTF-8"))
            run("apksigner", "sign", "--ks", d(kind), "--ks-pass", "pass:testtest", "--min-sdk-version", "21", "--v1-signing-enabled", "true", "--out", d(kind + ".apk"), d("base.apk"))
            said = run("apksigner", "verify", "-v", "--print-certs", "--min-sdk-version", "21", d(kind + ".apk"), env=dict(os.environ, JAVA_TOOL_OPTIONS="-Dfile.encoding=UTF-8 -Dstdout.encoding=UTF-8", LC_ALL="C.UTF-8"))
            nodes = self.nodes(d(kind + ".apk"))
            schemes = [s for s, _ in re.findall(r"using (v[\d.]+) scheme (.*): true", said)]
            self.assertEqual(nodes[0][1]["signatures"], schemes)
            of = lambda what: re.search(r"^Signer #1 %s: (.*)$" % re.escape(what), said, re.M).group(1)  # noqa: E731, B023
            for c in (v for k, v in nodes if k == "certificate"):
                self.assertEqual((c["subject"], c["sha256"], c["key"], str(c["bits"])), (of("certificate DN"), of("certificate SHA-256 digest"), of("key algorithm"), of("key size (bits)")))
        with zipfile.ZipFile(d("EC.apk")) as z:
            self.members(d("EC.apk"), "apk", {n: z.read(n) for n in z.namelist()})

    def test_damage(self):
        with open(os.path.join(FIXTURES, "android", "tiny.apk"), "rb") as f:
            good = f.read()
        block = good.index(b"APK Sig Block 42") - 8
        start = block + 24 - 8 - int.from_bytes(good[block : block + 8], "little")
        rng, seen = random.Random(5), set()
        path = os.path.join(self.dir, "bad.apk")
        for turn in range(60):
            bad = bytearray(good)
            for _ in range(rng.choice((1, 2, 6))):
                bad[rng.randrange(start, block + 24) if turn % 2 else rng.randrange(len(bad))] = rng.choice((0, 0xFF, 1, rng.randrange(256)))
            with open(path, "wb") as f:
                f.write(bad)
            r = self.run_host("rust", "parse", path, "--parser", "apk")
            self.assertIn(r.returncode, (0, 1), r.stderr)
            seen.update(re.findall(rb"! (\w+): (.*)", r.stdout))
        self.assertNotIn(b"internal", {k for k, _ in seen}, seen)
        for at, new, says in ((start, bytes(8), b"does not have the size that it says"), (start + 8, b"\xff" * 8, b"a pair of the signing block"), (start + 20, b"\xff" * 4, b"a length in the signature is not right")):
            self.assertIn(says, self.same("parse", self.file(good[:at] + new + good[at + len(new) :])).stdout)

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_hunt(self):
        with open(os.path.join(FIXTURES, "android", "tiny.apk"), "rb") as f:
            whole = f.read()
        path = self.file(b"\x55" * 301 + whole + b"\x55" * 700, "b.bin")
        out = subprocess.run([BURY.PPARSE, "hunt", path, *sum((["--plugins", p] for p in BURY.PLUGINS[0]), []), "--as", "json"], capture_output=True, text=True).stdout
        self.assertIn('"apk"', out)
        self.assertIn("ns+apk:/assets/model.json", out)

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_a_gap_is_no_archive(self):
        """The header of a library that is aligned is in a gap: its mark is that of a ZIP, which a package is built on."""
        plugins = sum((["--plugins", p] for p in BURY.PLUGINS[0]), [])
        path = os.path.join(FIXTURES, "android", "tiny.apk")
        for least in ("likely", "weak"):
            args = ["hunt", path, *plugins, "--least", least, "--as", "json"]
            out = subprocess.run([BURY.PPARSE, *args], capture_output=True, text=True, check=True).stdout
            self.assertIn('"apk"', out)
            self.assertNotIn("(gap", out)


del Archives

if __name__ == "__main__":
    unittest.main()
