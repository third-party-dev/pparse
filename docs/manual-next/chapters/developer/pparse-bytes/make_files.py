"""Makes letters.gz: 64 MiB of text that no compressor finds very interesting."""
import gzip
import random
import sys
from pathlib import Path

rng = random.Random(7)
words = ["".join(rng.choices("abcdefghijklmnopqrstuvwxyz", k=rng.randrange(2, 9))) for _ in range(20000)]
text = bytearray()
while len(text) < 1 << 20:
    text += (rng.choice(words) + " ").encode()
with gzip.GzipFile(Path(sys.argv[1]) / "letters.gz", "wb", compresslevel=1, mtime=0) as f:
    for n in range(64):
        at = n * 9973  # every mebibyte is another one
        f.write(text[at:1 << 20] + text[:at])
