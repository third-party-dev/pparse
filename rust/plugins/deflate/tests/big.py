"""python3 big.py OUT_RAW OUT_Z MB: MB megabytes of text-like data and its raw deflate (level 1)."""
import random, sys, zlib
raw_path, z_path, mb = sys.argv[1], sys.argv[2], int(sys.argv[3])
rnd = random.Random(7)
words = [bytes(rnd.choice(b"abcdefghijklmnopqrstuvwxyz ") for _ in range(rnd.randint(2, 9))) for _ in range(3000)]
block = b" ".join(rnd.choice(words) for _ in range(180000))[: 1 << 20]
c = zlib.compressobj(1, zlib.DEFLATED, -15)
with open(raw_path, "wb") as r, open(z_path, "wb") as z:
    for i in range(mb):
        table = bytes((b + i) % 256 if 97 <= b <= 122 else b for b in range(256))
        chunk = block.translate(table)
        r.write(chunk)
        z.write(c.compress(chunk))
    z.write(c.flush())
