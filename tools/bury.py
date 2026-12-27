#!/usr/bin/env python3
"""Bury fixtures in foreign bytes, and check what `pparse hunt` finds there.

    python3 tools/bury.py [--seed N] [--rounds N] [--wasm] [--keep DIR] [FORMAT...]

Each round makes one file from the seed: fixtures at odd offsets between random bytes, zeros and pieces of ordinary files; some touch, some are cut
short, some are in a stored ZIP. What is in it is known, so that what is missing, wrong or false can be listed. The same seed gives the same file.
Exit code 1 if something is not as expected. It needs tools/build.sh and the command with hunting:

    cd rust && CARGO_TARGET_DIR=target/hunt cargo build --offline --release -p pparse-host --features catalog
"""

import argparse
import collections
import io
import json
import os
import random
import subprocess
import sys
import tempfile
import zipfile

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
#: The command with hunting; tools/pparse_python is the host in Python.
PPARSE = os.environ.get("PPARSE_HUNT") or os.path.join(ROOT, "rust", "target", "hunt", "release", "pparse")
IN_PYTHON = os.path.basename(PPARSE) == "pparse_python"
FIXTURES = os.path.join(ROOT, "fixtures")
#: The folders of plugins: native, WASM. pparse-models has values of its own for what is here in capitals.
PLUGINS = tuple([os.path.join(ROOT, "rust", "target", *kind, "release"), os.path.join(FIXTURES, "bundles")] for kind in ([], ["wasm32v1-none"]))
#: {format: its fixtures}, for some with a judge and an end of their own; the tests bury each of the others by itself (test_each_fixture).
#: Not gzip: two that touch are one file with two members.
FORMATS = {
    "zip": ["stored.zip", "deflated.zip", "descriptor.zip", "methods.zip", "zip64.zip"], "tar": ["ustar.tar", "pax.tar", "gnu.tar"], "sevenzip": ["files.7z", "ppmd.7z"], "rar": ["rar4.rar", "rar5.rar"],
    "pickle": ["sample-p2.pkl", "sample-p4.pkl", "sample-p5.pkl"], "numpy": ["matrix.npy", "records.npy"], "stream": ["text.xz", "text.bz2", "text.lz4"],
}
#: How much of a cut file is left at least, if 64 bytes don't show what it is: tar has one header of 512, and a pickle is only one with 24 opcodes.
HEAD = {"tar": 512, "pickle": 200}
#: Formats whose end nothing marks: a finding may end later, but must not end before it.
OPEN = set()

#: how: whole, cut (its last bytes are missing), inside (in a member of a ZIP, which is a plant of its own)
Plant = collections.namedtuple("Plant", "format start length how name")
Finding = collections.namedtuple("Finding", "format start length end value")


def ordinary(rng, size):
    """A piece of a file of this package: text, which has none of the formats in it."""
    folder = os.path.join(ROOT, "spec")
    names = sorted(n for n in os.listdir(folder) if n.endswith((".md", ".xsd")))
    with open(os.path.join(folder, rng.choice(names)), "rb") as f:
        data = f.read()
    at = rng.randrange(max(1, len(data) - size))
    return data[at : at + size]


def foreign(rng, size):
    make = rng.choice([rng.randbytes, bytes, lambda n: ordinary(rng, n)])
    return make(size)


def bury(seed, formats=None):
    """(bytes, [Plant]): the same for the same seed and the same fixtures."""
    rng = random.Random(seed)
    formats = formats or FORMATS
    out, plants = bytearray(foreign(rng, rng.randrange(1, 3000))), []
    names = [(f, n) for f in sorted(formats) for n in formats[f]]
    rng.shuffle(names)
    for format, name in names:
        with open(os.path.join(FIXTURES, name), "rb") as f:
            data = f.read()
        how = rng.choice(["whole", "whole", "cut", "inside"])
        if how == "cut":
            # At least the head has to be there, or nothing can be found.
            data = data[: rng.randrange(min(len(data) - 1, HEAD.get(format, 64)), len(data))]
        if how == "inside":
            packed = io.BytesIO()
            with zipfile.ZipFile(packed, "w") as z:
                z.writestr(zipfile.ZipInfo("a.txt"), "first")
                z.writestr(zipfile.ZipInfo("member.bin"), data)
            whole = packed.getvalue()
            plants.append(Plant("zip", len(out), len(whole), "whole", "a zip with " + name))
            plants.append(Plant(format, len(out) + whole.index(data), len(data), how, name))
            data = whole
        else:
            plants.append(Plant(format, len(out), len(data), how, name))
        out += data
        # What is cut has something else behind it, or the next one would be a part of it.
        if how == "cut" or rng.random() < 0.7:
            # Not a zero first: an archive without its last zeros is whole again with others behind it.
            # And as much that what a cut one claims doesn't reach into the next: a pickle would go on there.
            out += b"\x55" + foreign(rng, rng.randrange(1500 if how == "cut" else 40, 3000))
    return bytes(out), plants


def hunt(path, *options, plugins=None, pparse=None):
    """[Finding] of a file; not those in containers, which are the nodes of the kind `content` below a finding."""
    where = [a for d in plugins or PLUGINS[0] for a in ("--plugins", d)]
    r = subprocess.run([pparse or PPARSE, "hunt", path, "--dump", "json", *options, *where], capture_output=True, text=True)
    if r.returncode:
        raise SystemExit("pparse hunt %s: exit %d\n%s" % (path, r.returncode, r.stderr))
    out = []
    for record in json.loads(r.stdout):
        row = record[1] if record[0] == "node" else None
        if row and row[4] == "finding" and row[2] == [1, 0]:
            _, start, length = row[5]
            out.append(Finding(row[8]["format"], start, length, row[8]["end"], row[8]))
    return out


def compare(plants, findings):
    """What is not as expected, a line for each: nothing if all is found, with the right end, and nothing else."""
    bad = []
    for p in plants:
        there = [f for f in findings if (f.format, f.start) == (p.format, p.start)]
        end = p.start + p.length
        if not there:
            bad.append("missing: %s" % (p,))
        elif p.how == "cut" and any(f.end == "exact" for f in there):
            bad.append("the end of a cut one is exact: %s %s" % (p, there))
        elif p.how != "cut" and not any(f.start + f.length == end or p.format in OPEN and f.start + f.length > end for f in there):
            bad.append("wrong end: %s %s" % (p, there))
        elif len(there) > 1:
            bad.append("found twice: %s %s" % (p, there))
    # Findings inside of a plant are its own affair.
    for f in findings:
        if not any(p.start <= f.start < p.start + p.length for p in plants):
            bad.append("false: %s" % (f,))
    return bad


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--rounds", type=int, default=20)
    p.add_argument("--wasm", action="store_true", help="with the WASM plugins")
    p.add_argument("--keep", metavar="DIR", help="write the files there, as SEED.bin")
    p.add_argument("formats", nargs="*", metavar="FORMAT")
    args = p.parse_args()
    formats = {f: FORMATS[f] for f in args.formats} if args.formats else FORMATS
    total, bad = 0, 0
    with tempfile.TemporaryDirectory() as folder:
        for seed in range(args.seed, args.seed + args.rounds):
            data, plants = bury(seed, formats)
            path = os.path.join(args.keep or folder, "%d.bin" % seed)
            with open(path, "wb") as f:
                f.write(data)
            wrong = compare(plants, hunt(path, plugins=PLUGINS[args.wasm]))
            total, bad = total + len(plants), bad + len(wrong)
            for line in wrong:
                print("seed %d: %s" % (seed, line))
    print("%d buried in %d files, %d not as expected" % (total, args.rounds, bad))
    return bad > 0


if __name__ == "__main__":
    sys.exit(main())
