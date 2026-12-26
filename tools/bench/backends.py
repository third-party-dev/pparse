"""Step throughput of the plugin backends (yannt-ewzu): the same parses with the plugins as native libraries and as WASM modules.

    python3 backends.py PPARSE INPUTS_DIR name=PLUGIN_DIR... [--runs 5]

INPUTS_DIR holds big.json, many.safetensors and data.bin.gz (``--make`` writes them: 19 MB of JSON, a safetensors header of 20,000
tensors, 48 MiB of data gzipped). Each PLUGIN_DIR has the json, safetensors, gzip and deflate plugins built one way. The output of every
backend must be byte for byte that of the first; the table gives the median wall time of RUNS runs and MB/s of input."""

import argparse
import gzip
import hashlib
import json
import os
import random
import statistics
import struct
import subprocess
import time

CASES = [
    ("json", "big.json", ["parse", "{in}", "--dump", "bin"]),
    ("safetensors", "many.safetensors", ["parse", "{in}", "--dump", "bin"]),
    ("deflate", "data.bin.gz", ["get", "{in}#dat+gzip:/", "--bytes"]),
]


def make(d):
    os.makedirs(d, exist_ok=True)
    rng = random.Random(7)
    doc = {"items": [{"id": i, "name": "item%d" % i, "tags": ["a", "b", "c"][: i % 4], "score": i * 0.25, "ok": i % 2 == 0, "nested": {"x": i, "y": [i, i + 1]}} for i in range(150000)]}
    with open(os.path.join(d, "big.json"), "w") as f:
        json.dump(doc, f)
    table, at = {}, 0
    for i in range(20000):
        table["model.layers.%d.weight" % i] = {"dtype": "F32", "shape": [16], "data_offsets": [at, at + 64]}
        at += 64
    h = json.dumps(table, separators=(",", ":")).encode()
    h += b" " * (-len(h) % 8)
    with open(os.path.join(d, "many.safetensors"), "wb") as f:
        f.write(struct.pack("<Q", len(h)) + h + bytes(at))
    data = bytes(rng.getrandbits(8) if i % 3 == 0 else 65 for i in range(48 << 20))
    with gzip.open(os.path.join(d, "data.bin.gz"), "wb", compresslevel=6) as f:
        f.write(data)


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("pparse")
    p.add_argument("inputs")
    p.add_argument("backends", nargs="+", metavar="name=PLUGIN_DIR")
    p.add_argument("--runs", type=int, default=5)
    p.add_argument("--make", action="store_true")
    o = p.parse_args(argv)
    if o.make:
        make(o.inputs)
    backends = [b.split("=", 1) for b in o.backends]
    print("| case | input | " + " | ".join("%s s | %s MB/s" % (n, n) for n, _ in backends) + " |")
    print("|---|---:|" + "---:|---:|" * len(backends))
    for case, file, args in CASES:
        path = os.path.join(o.inputs, file)
        size = os.path.getsize(path)
        row, first = [], None
        for name, plugins in backends:
            cmd = [o.pparse] + [a.format(**{"in": path}) for a in args] + ["--plugins", plugins]
            times = []
            for _ in range(o.runs):
                t = time.perf_counter()
                r = subprocess.run(cmd, capture_output=True, check=True)
                times.append(time.perf_counter() - t)
            digest = hashlib.sha256(r.stdout).hexdigest()
            if first is None:
                first = digest
            elif digest != first:
                raise SystemExit("%s: the output with %s is not that of %s" % (case, name, backends[0][0]))
            m = statistics.median(times)
            row.append("%.3f | %.1f" % (m, size / m / 1e6))
        print("| %s | %.1f MB | %s |" % (case, size / 1e6, " | ".join(row)))


if __name__ == "__main__":
    main()
