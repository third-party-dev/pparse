"""spec/vectors/source.json: it is what its generator makes, and the messages are in the CBOR profile. That a host does what the sessions say is tested with the hosts."""

import json
import os
import subprocess
import sys
import unittest

from thirdparty.pparse import cbor

VECTORS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "spec", "vectors")


class Vectors(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(os.path.join(VECTORS, "source.json")) as f:
            cls.all = json.load(f)

    def test_they_are_as_generated(self):
        """The generator compares each outcome with its own checker, too."""
        r = subprocess.run([sys.executable, os.path.join(VECTORS, "generate_source.py"), "--check"], capture_output=True, text=True)
        self.assertEqual((r.returncode, r.stderr), (0, ""))

    def test_each_message_is_in_the_profile(self):
        steps = [s for v in self.all["sessions"] for s in v["steps"]]
        texts = [m["hex"] for m in self.all["messages"]] + [s["ask_hex"] for s in steps] + [s["say_hex"] for s in steps if s["say"] is not None]
        self.assertGreater(len(texts), 200)
        for text in texts:
            data = bytes.fromhex(text)
            self.assertEqual(cbor.encode(cbor.decode(data)), data)

    def test_the_four_cases_are_there_and_go_well(self):
        whole = {v["name"]: {str(s["outcome"]) for s in v["steps"]} for v in self.all["sessions"]}
        for name in ("file", "bucket", "halted", "physical"):
            self.assertLessEqual(whole[name], {"ok", "error"})

    def test_write_is_refused(self):
        """As a request, as an answer and as a capability."""
        writes = [m for m in self.all["messages"] if '"write"' in m["diagnostic"]]
        self.assertEqual([(m["valid"], m["cddl"]) for m in writes], [(False, "reject")] * 3)
        for v in self.all["sessions"]:
            for s in v["steps"]:
                if s["ask"].startswith('["write"'):
                    self.assertEqual(s["outcome"], "error")
                if s["say"] and s["say"].startswith('["hello"') and '"write"' in s["say"]:
                    self.assertEqual(s["outcome"], {"refused": 1})


if __name__ == "__main__":
    unittest.main()
