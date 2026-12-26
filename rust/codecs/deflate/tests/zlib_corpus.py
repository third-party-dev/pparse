"""Writes a corpus of (original, compressed) pairs for the Rust tests: python3 zlib_corpus.py OUTDIR.
zlib is used only here, in tests."""
import os, random, sys, zlib

out = sys.argv[1]
os.makedirs(out, exist_ok=True)
rnd = random.Random(1234)

def text(n):
    words = [b"the", b"model", b"tensor", b"weights", b"layer", b"deflate", b"stream", b"\n", b"0123456789", b"zzzzzzzzzz"]
    return b" ".join(rnd.choice(words) for _ in range(n // 6))[:n]

inputs = {
    "empty": b"",
    "one": b"a",
    "zeros": bytes(100000),
    "ramp": bytes(i % 251 for i in range(70000)),
    "random": rnd.randbytes(50000),
    "text": text(300000),
    "mixed": text(20000) + rnd.randbytes(20000) + bytes(30000) + text(20000),
    "longmatch": b"abc" * 40000,
}
try:
    inputs["real"] = open(os.path.join(os.path.dirname(zlib.__file__ if hasattr(zlib, "__file__") else "/usr/lib"), "..", "..", "..", "etc", "services"), "rb").read()[:200000] or b"x"
except OSError:
    pass
n = 0
for name, data in inputs.items():
    for level in (0, 1, 6, 9):
        for strategy in (zlib.Z_DEFAULT_STRATEGY, zlib.Z_FIXED, zlib.Z_HUFFMAN_ONLY, zlib.Z_RLE):
            for wbits, kind in ((-15, "raw"), (15, "zlib")):
                c = zlib.compressobj(level, zlib.DEFLATED, wbits, 8, strategy)
                z = c.compress(data) + c.flush()
                base = f"{name}-{level}-{strategy}-{kind}"
                open(os.path.join(out, base + ".orig"), "wb").write(data)
                open(os.path.join(out, base + ".z"), "wb").write(z)
                n += 1
print(n)
