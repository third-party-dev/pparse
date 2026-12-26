"""A plugin in another process that keeps its state there between steps (rules 45 to 50 over RPC): the
Python example ``paragraphs`` on both hosts, reusing contexts and not, and with a crash half way."""

import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

from tests import PYPATH
from tests.test_two_host import rust_binary

TEXT = "\n\n".join("\n".join("paragraph %d line %d é" % (p, n) for n in range(1 + p % 7)) for p in range(20)) + "\n\n\nthe end"

# The example, except that its process dies once, at the 12th step.
CRASHING = """
import os, sys
from thirdparty.pparse import sdk
from thirdparty.pparse.examples.paragraphs import Paragraphs
class Crashing(Paragraphs):
    steps = 0
    def step(self, input, fixed):
        self.steps += 1
        if self.steps == 12 and not os.path.exists(sys.argv[1]):
            open(sys.argv[1], "w").close()
            os._exit(3)
        return super().step(input, fixed)
raise SystemExit(sdk.serve(Crashing()))
"""


class LiveRpc(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="live-rpc-")
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)
        self.file = self.write("text.para", TEXT)
        self.env = dict(os.environ, PYTHONPATH=PYPATH)
        self.hosts = {"python": [sys.executable, "-m", "thirdparty.pparse"]}
        if rust_binary() is not None:
            self.hosts["rust"] = [rust_binary()]

    def write(self, name, data):
        path = os.path.join(self.tmp, name)
        with open(path, "w", encoding="utf-8") as f:
            f.write(data)
        return path

    def plugins(self, name, *args):
        d = os.path.join(self.tmp, name)
        os.makedirs(d)
        self.write(os.path.join(name, "paragraphs.pparse-rpc"),
                   "exec %s\n%senv PYTHONPATH=%s\n" % (sys.executable, "".join("arg %s\n" % a for a in args), self.env["PYTHONPATH"]))
        return d

    def parse(self, host, plugins, *args, file=None):
        r = subprocess.run(self.hosts[host] + ["parse", file or self.file, "--plugins", plugins, *args], capture_output=True, env=self.env)
        self.assertEqual(r.returncode, 0, r.stderr.decode())
        return r.stdout

    def test_both_hosts_and_fresh_contexts_give_one_store(self):
        d = self.plugins("plain", "-m", "thirdparty.pparse.examples.paragraphs")
        dumps = {(h, a): self.parse(h, d, "--dump", "bin", *a) for h in self.hosts for a in ((), ("--fresh-contexts",))}
        self.assertEqual(len(set(dumps.values())), 1, "the same store, byte for byte")
        tree = self.parse("python", d).decode()
        self.assertEqual(tree.count("paragraph @"), 21, tree[:500])
        self.assertIn("paragraph 19 line 5 é", tree)
        self.assertIn("the end", tree)

    def test_short_and_odd_texts(self):
        d = self.plugins("plain", "-m", "thirdparty.pparse.examples.paragraphs")
        for i, (text, spans) in enumerate([
            ("a b\nc\n\n\nd\ne", [(0, 6), (8, 3)]),
            ("one line longer than a window, one line longer than a window", [(0, 60)]),
            ("\n\n\n", []),
            ("a\n", [(0, 2)]),
            ("x" * 31 + "\n" + "\n" + "y", [(0, 32), (33, 1)]),
        ]):
            f = self.write("t%d.para" % i, text)
            out = {h: self.parse(h, d, file=f).decode() for h in self.hosts}
            self.assertEqual(len(set(out.values())), 1, text)
            got = [tuple(map(int, m)) for m in re.findall(r"paragraph @1:(\d+)\+(\d+)", out["python"])]
            self.assertEqual(got, spans, out["python"])

    def test_a_crash_with_live_state_does_not_change_the_result(self):
        plain = self.plugins("plain", "-m", "thirdparty.pparse.examples.paragraphs")
        script = self.write("crashing.py", CRASHING)
        for host in self.hosts:
            marker = os.path.join(self.tmp, "crashed-" + host)
            d = self.plugins("crash-" + host, script, marker)
            self.assertEqual(self.parse(host, d), self.parse(host, plain), host)
            self.assertTrue(os.path.exists(marker), "the plugin crashed")


if __name__ == "__main__":
    unittest.main()
