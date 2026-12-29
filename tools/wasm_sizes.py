"""The table in README.md with how large each plugin is as WASM.

    python3 tools/wasm_sizes.py [--check] [--package DIR] [--target DIR]

Writes it from the release build. ``--check`` fails instead if a plugin is not in it, or is more than a quarter larger than it says.
``--package`` is the folder of another package that has rust/plugins and a README.md.
"""

import argparse
import gzip
import os
import re
import sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
BEGIN, END = "<!-- wasm sizes: tools/wasm_sizes.py -->\n", "<!-- end -->\n"


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--check", action="store_true")
    p.add_argument("--package", default=ROOT)
    p.add_argument("--target")
    args = p.parse_args()
    root = args.package
    target, readme = args.target or os.path.join(root, "rust", "target"), os.path.join(root, "README.md")
    sizes = {}
    for name in sorted(os.listdir(os.path.join(root, "rust", "plugins"))):
        if name in ("example", "conformance") or name.startswith("."):
            continue
        with open(os.path.join(target, "wasm32v1-none", "release", "pparse_plugin_%s.wasm" % name), "rb") as f:
            data = f.read()
        with open(os.path.join(root, "rust", "plugins", name, "src", "lib.rs")) as f:
            source = f.read()
        codec = "Role::Parser" not in source and "pparse_zip::" not in source  # the parser of zip is in a library
        sizes[name] = ("codec" if codec else "parser", len(data), len(gzip.compress(data, 9, mtime=0)))
    with open(readme) as f:
        text = f.read()
    before, rest = text.split(BEGIN)
    table, after = rest.split(END)
    if args.check:
        there = {m[1]: int(m[2]) for m in re.finditer(r"^\| (\w+) \| \w+ \| (\d+) \|", table, re.M)}
        bad = ["%s: %d KB, the table has %s" % (n, s[1] // 1024, there.get(n)) for n, s in sizes.items() if n not in there or s[1] / 1024 > there[n] * 1.25 + 1]
        print("\n".join(bad) or "%d plugins are as large as the table says" % len(sizes))
        return 1 if bad else 0
    lines = ["| Plugin | Kind | KB | KB with gzip |", "| --- | --- | --- | --- |"]
    lines += ["| %s | %s | %d | %d |" % (n, k, round(a / 1024), round(b / 1024)) for n, (k, a, b) in sorted(sizes.items(), key=lambda s: (s[1][0], s[0]))]
    with open(readme, "w") as f:
        f.write(before + BEGIN + "\n".join(lines) + "\n" + END + after)
    return 0


if __name__ == "__main__":
    sys.exit(main())
