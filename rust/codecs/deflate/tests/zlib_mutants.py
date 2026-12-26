"""Writes mutated deflate streams with zlib's verdict for the Rust differential test:
python3 zlib_mutants.py OUTDIR [count].  Files: NNNNN.z (the stream, raw deflate), NNNNN.verdict
(first byte 'o' for accepted then the whole output, or 'e' for rejected).  zlib is used only here."""
import os, random, sys, zlib

out = sys.argv[1]
count = int(sys.argv[2]) if len(sys.argv) > 2 else 3000
os.makedirs(out, exist_ok=True)
rnd = random.Random(99)

def text(n):
    words = [b"the", b"model", b"tensor", b"weights", b"layer", b"deflate", b"stream", b"\n", b"0123456789"]
    return b" ".join(rnd.choice(words) for _ in range(n // 6))[:n]

seeds = []
for data in (b"", b"a", text(500), text(5000), rnd.randbytes(300), bytes(2000), b"abc" * 500, text(2000) + rnd.randbytes(500)):
    for level in (0, 1, 6, 9):
        for strategy in (zlib.Z_DEFAULT_STRATEGY, zlib.Z_FIXED, zlib.Z_HUFFMAN_ONLY, zlib.Z_RLE):
            c = zlib.compressobj(level, zlib.DEFLATED, -15, 8, strategy)
            seeds.append(c.compress(data) + c.flush())

def mutate(z):
    z = bytearray(z)
    for _ in range(rnd.choice((1, 1, 2, 4))):
        k = rnd.random()
        if k < 0.5 and z:
            z[rnd.randrange(len(z))] ^= 1 << rnd.randrange(8)
        elif k < 0.7 and z:
            z[rnd.randrange(len(z))] = rnd.randrange(256)
        elif k < 0.85 and z:
            del z[rnd.randrange(len(z)):]
        else:
            z[rnd.randrange(len(z) + 1):0] = rnd.randbytes(rnd.randrange(1, 4))
    return bytes(z)

for i in range(count):
    z = mutate(rnd.choice(seeds))
    d = zlib.decompressobj(-15)
    try:
        res = d.decompress(z) + d.flush()
        verdict = b"o" + res if d.eof else b"e"  # a stream that just ends early is not accepted
    except zlib.error:
        verdict = b"e"
    open(os.path.join(out, "%05d.z" % i), "wb").write(z)
    open(os.path.join(out, "%05d.verdict" % i), "wb").write(verdict)
print(count)
