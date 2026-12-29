"""Android bytecode, beside dexdump and baksmali; other versions, damage, and what a hunt finds in it. Both hosts have to say the same."""

import hashlib
import importlib.util
import json
import os
import random
import re
import shutil
import struct
import subprocess
import unittest
import zipfile
import zlib

from tests import FIXTURES
from tests.test_archives import Archives
from tests.test_hunt_buried import BURY, MISSING

ROOT = os.path.abspath(os.path.join(FIXTURES, ".."))
TOOLS = [t for t in ("dexdump", "smali", "baksmali") if not shutil.which(t)]
NAMES = {"declared-synchronized": "DECLARED_SYNCHRONIZED"}


def load(name, *path):
    spec = importlib.util.spec_from_file_location(name, os.path.join(ROOT, *path))
    made = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(made)
    return made


MADE = load("dex_fixtures", "fixtures", "generators", "dex.py")
TINY = load("xor_fixtures", "tools", "xor_fixtures.py").read(FIXTURES, "dex/tiny.dex")


def signed(data):
    """With the right sums."""
    data = data[:12] + hashlib.sha1(data[32:]).digest() + data[32:]
    return data[:8] + struct.pack("<I", zlib.adler32(data[12:])) + data[12:]


def dumped(text):
    """What dexdump says: [(class, access, super, interfaces, [member])]."""
    classes, member, part = [], None, None
    for line in text.splitlines():
        key, _, v = (x.strip() for x in line.partition(":"))
        if line.startswith("Class #"):
            classes.append([None, None, None, [], []])
            member = part = None
        elif line.startswith("  ") and line.rstrip().endswith("-") and line[2] != " ":
            part = key.rstrip(" -")
        elif re.match(r"    #\d", line):
            if part == "Interfaces":
                classes[-1][3].append(v[1:-1])
            else:
                member = {}
                classes[-1][4].append(member)
        elif key == "Class descriptor":
            classes[-1][0] = v[1:-1]
        elif key == "Access flags":
            classes[-1][1] = re.search(r"\((.*)\)", v)[1].split()
        elif key == "Superclass":
            classes[-1][2] = v[1:-1]
        elif member is not None and key in ("name", "type"):
            member[key] = v[1:-1]
        elif member is not None and key == "access":
            member[key] = re.search(r"\((.*)\)", v)[1].split()
        elif member is not None and key in ("registers", "ins", "outs", "insns size", "value"):
            member[key] = v if key == "value" else int(v.split()[0])
    return classes


def upper(names):
    return [n.upper().replace("-", "_") for n in names]


def said(v):
    """A value as dexdump writes it."""
    if isinstance(v, bool):
        return str(v).lower()
    if isinstance(v, dict):
        return v["type"]
    return "null" if v is None else '"%s"' % v if isinstance(v, str) else "%g" % v if isinstance(v, float) else str(v)


class Dex(Archives):
    def nodes(self, path, *options):
        """[(kind, value)], which both hosts give."""
        return [(r[1][4], r[1][8]) for r in json.loads(self.same("parse", path, "--dump", "json", *options).stdout) if r[0] == "node"]

    def write(self, data, name="a.dex"):
        path = os.path.join(self.dir, name)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def classes(self, nodes):
        """As from :func:`dumped`."""
        out = []
        for kind, v in nodes:
            if kind == "class":
                out.append([v["name"], upper(v["access"]), v.get("super"), v.get("interfaces", []), []])
            elif kind in ("field", "method"):
                m = {"name": v["name"], "type": v["type"], "access": upper(v["access"])}
                if "value" in v:
                    m["value"] = said(v["value"])
                out[-1][4].append(m)
            elif kind == "code":
                out[-1][4][-1].update({"registers": v["registers"], "ins": v["ins"], "outs": v["outs"], "insns size": v["units"]})
        return out

    @unittest.skipIf(TOOLS, "needs " + ", ".join(TOOLS))
    def test_beside_the_tools(self):
        many = {"C%d" % i: ".class Lc/C%d;\n.super Lc/C%d;\n" % (i, i - 1) + "".join(
            ".field f%d:I\n.method m%d(%s)V\n.registers 9\nreturn-void\n.end method\n" % (j, j, "J" * (j % 4)) for j in range(i % 7)) for i in range(300)}
        for name, smali, api in (("tiny", MADE.SMALI, None), ("many", many, None), ("newer", MADE.SMALI, 28)):
            with self.subTest(name):
                data = MADE.make(smali, api)
                path = self.write(data)
                nodes = self.nodes(path)
                self.assertEqual((nodes[0][1]["checksum"], nodes[0][1]["signature"]), (True, True))
                want = dumped(subprocess.run(["dexdump", path], capture_output=True, check=True).stdout.decode("utf-8", "replace"))
                have = self.classes(nodes)
                if name != "many":
                    # dexdump writes texts, letters and types in its own way: these are compared below.
                    for all_ in (want, have):
                        for m in (m for c in all_ for m in c[4]):
                            if m["name"] in ("A", "LETTER", "TYPE"):
                                m.pop("value")
                self.assertEqual(have, want)
                strings = subprocess.run(["baksmali", "list", "strings", path], capture_output=True, check=True).stdout.decode()
                self.assertEqual([json.dumps(v) for k, v in nodes if k == "string"], [json.dumps(json.loads(re.sub(r"\\'", "'", s))) for s in strings.splitlines()])
        self.assertEqual(MADE.make(), TINY)

    def test_what_is_in_it(self):
        nodes = self.nodes(self.write(TINY))
        fields = {v["name"]: v.get("value", "none") for k, v in nodes if k == "field"}
        self.assertEqual(fields, {
            "NAME": "assets/model.tflite", "SIZE": -0x123456789, "SCALE": 0.5, "RATE": -1.25, "LETTER": 0xE9, "SMALL": -2, "READY": True, "TYPE": {"type": "Lorg/tensorflow/lite/Interpreter;"},
            "NOTHING": None, "LAST": 7, "count": "none", "text": "none", "A": "grüß \U0001f600 \0 end",
        })
        self.assertIn(("block", {"name": "weights()[B", "width": 1, "count": len(MADE.MODEL)}), nodes)

    def test_wrong_sums(self):
        path = self.write(TINY[:-1] + bytes([TINY[-1] ^ 1]))
        root = self.nodes(path)[0][1]
        self.assertEqual((root["checksum"], root["signature"]), (False, False))
        self.assertIn(b"the SHA-1 of the header is not that of the file", self.same("parse", path).stdout)

    def test_what_is_not_read(self):
        for data, what in (
            (TINY[:4] + b"041" + TINY[7:36] + struct.pack("<I", 120) + TINY[40:], b"files of version 041"),
            (TINY[:40] + bytes(reversed(TINY[40:44])) + TINY[44:], b"files with big-endian numbers"),
        ):
            self.assertIn(b"! unsupported: " + what, self.same("parse", self.write(data)).stdout)

    def test_the_same_code_again_and_again(self):
        """Classes that all have the members of the first, whose code is long."""
        count, at = struct.unpack_from("<II", TINY, 96)
        rows = b"".join(TINY[at + 32 * i : at + 32 * i + 32] for i in range(count) if struct.unpack_from("<I", TINY, at + 32 * i + 24)[0]) * 40000
        data = bytearray(TINY + rows)
        struct.pack_into("<I", data, 32, len(data))
        struct.pack_into("<II", data, 96, len(rows) // 32, len(TINY))
        r = self.run_host("rust", "parse", self.write(signed(bytes(data))))
        self.assertIn(b"! limit: ", r.stdout)

    def test_damage(self):
        rng, seen = random.Random(8), set()
        for turn in range(150):
            bad = bytearray(TINY)
            for _ in range(rng.choice((1, 1, 3))):
                at = rng.randrange(32, len(bad)) if turn % 3 else rng.randrange(8, 28) * 4
                new = rng.choice((bytes(4), b"\xff" * 4, rng.randbytes(1), struct.pack("<I", rng.randrange(len(TINY)))))[: len(bad) - at]
                bad[at : at + len(new)] = new
            path = self.write(signed(bytes(bad)) if turn % 2 else bad)
            r = self.run_host("rust", "parse", path, "--parser", "dex")
            self.assertIn(r.returncode, (0, 1), r.stderr)
            seen.update(re.findall(rb"  ! (\w+): (.*)", r.stdout))
            if turn % 15 == 0:
                self.same("parse", path, "--parser", "dex")
        self.assertNotIn(b"internal", {k for k, _ in seen}, seen)
        self.assertIn(b"it refers to something that is not in the file", {m for _, m in seen})

    @unittest.skipUnless(os.path.exists(BURY.PPARSE), MISSING)
    def test_hunt(self):
        found = BURY.hunt(self.write(b"\x55" * 301 + TINY + b"\x55" * 500 + TINY[:-200], "b.bin"))
        self.assertEqual([(f.format, f.start, f.length, f.end) for f in found], [("dex", 301, len(TINY), "exact"), ("dex", 801 + len(TINY), len(TINY) - 200, "open")])
        # A model in an array of the code of an app.
        path = os.path.join(self.dir, "a.apk")
        with zipfile.ZipFile(path, "w") as z:
            z.writestr("AndroidManifest.xml", b"")
            z.writestr("classes.dex", TINY)
        out = subprocess.run([BURY.PPARSE, "hunt", path, *sum((["--plugins", p] for p in BURY.PLUGINS[0]), []), "--as", "json"], capture_output=True, text=True).stdout
        self.assertIn("weights()", out)
        self.assertRegex(out, r'"format": ?"json"')


del Archives

if __name__ == "__main__":
    unittest.main()
