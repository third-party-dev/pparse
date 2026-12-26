import json
import os
import random
import unittest

from thirdparty.pparse import cbor

CASES = os.path.join(os.path.dirname(__file__), "..", "..", "spec", "vectors", "cases.json")


class SharedVectors(unittest.TestCase):
    def test_every_case(self):
        with open(CASES, encoding="utf-8") as f:
            cases = json.load(f)
        self.assertGreater(len(cases), 100)
        for c in cases:
            with self.subTest(c["name"]):
                data = bytes.fromhex(c["hex"])
                limits = cbor.DEFAULT_LIMITS._replace(**(c["limits"] or {}))
                if not c["valid"]:
                    with self.assertRaises(cbor.CborError):
                        cbor.decode(data, limits)
                    continue
                v = cbor.decode(data, limits)
                self.assertEqual(cbor.encode(v), data)
                self.assertEqual(cbor.diagnostic(v), c["diagnostic"])
                self.assertEqual(cbor.decode(cbor.encode(v)), v)

    def test_no_crash_on_random_input(self):
        rng = random.Random(7)
        seeds = [0x82, 0x83, 0xD9, 0x9C, 0x41, 0x42, 0x43, 0x44, 0xC2, 0xC3, 0x61, 0x62, 0x40, 0x80, 0xF9, 0xFA, 0xFB]
        limits = cbor.Limits(16, 1000, 1 << 16, 1 << 20)
        for _ in range(100_000):
            n = rng.randrange(24)
            buf = bytes(rng.choice(seeds) if rng.random() < 0.75 else rng.randrange(64) for _ in range(n))
            try:
                v = cbor.decode(buf, limits)
            except cbor.CborError:
                continue
            self.assertEqual(cbor.encode(v), buf)

    def test_float_helpers(self):
        self.assertEqual(cbor.Float.from_float(1.5, 16).bits, 0x3E00)
        self.assertEqual(cbor.encode(cbor.Float.from_float(float("nan"), 32)).hex(), "fa7fc00000")
        self.assertEqual(cbor.encode(cbor.Float.from_float(-0.0)).hex(), "fb8000000000000000")

    def test_big_ints(self):
        for n in (1 << 64, -(1 << 64) - 1, 1 << 200, -(1 << 200)):
            self.assertEqual(cbor.decode(cbor.encode(n)), n)


if __name__ == "__main__":
    unittest.main()
