#!/usr/bin/env python3
"""Collects the licenses of others whose work is in a build, in one text file that goes with it.

    python3 tools/licenses.py OUT [--package FOLDER] [--rust FOLDER[:CRATE,...]] [--file NAME=PATH] [--static]

--package  what a package has of others: the crates of its rust/, tools/licenses/NAME.txt, and tools/bundles/schemas/NAME/LICENSE
--rust     the crates that a workspace uses, or only those of these crates, with the texts that they bring. Without --rust, none.
--file     a license that is kept as a file
--static   the build has the C library of the system in it

Crates for tests, and those that only run while building, are left out. A crate that brings no text is said, with the name of its license.
Nothing is downloaded: it reads what cargo has. The licenses of pparse, pparse-models and yannt themselves are not in it.
"""

import argparse
import glob
import json
import os
import subprocess

RUST = """The standard library of Rust is under the MIT license or the Apache License 2.0, as you like.

Copyright (c) The Rust Project Contributors

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""
LIBC = """The GNU C Library is in this program: it is linked statically. It is under the GNU Lesser General Public License, version 2.1 or later
(https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html); its source is at https://sourceware.org/git/glibc.git."""


def crates(folder, only):
    """{(name, version): package} of cargo metadata, for what is in the builds."""
    command = ["cargo", "metadata", "--offline", "--locked", "--format-version", "1", "--filter-platform", "x86_64-unknown-linux-gnu"]
    meta = json.loads(subprocess.run(command, cwd=folder, check=True, stdout=subprocess.PIPE).stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo = [i for i in meta["workspace_members"] if not only or packages[i]["name"] in only]
    if only and len(todo) != len(only):
        raise SystemExit("not all of these crates are in %s: %s" % (folder, ", ".join(only)))
    seen = set()
    while todo:
        i = todo.pop()
        if i in seen or any("proc-macro" in t["kind"] for t in packages[i]["targets"]):
            continue
        seen.add(i)
        todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    return {(packages[i]["name"], packages[i]["version"]): packages[i] for i in seen if packages[i]["source"]}


def texts(folder):
    names = [n for n in sorted(os.listdir(folder)) if n.upper().split(".")[0].split("-")[0] in ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE")]
    for n in names:
        path = os.path.join(folder, n)
        if os.path.isfile(path):
            with open(path, encoding="utf-8", errors="replace") as f:
                yield n, f.read().strip()


def main():
    p = argparse.ArgumentParser(usage=__doc__)
    p.add_argument("out")
    p.add_argument("--package", action="append", default=[])
    p.add_argument("--rust", action="append", default=[])
    p.add_argument("--file", action="append", default=[])
    p.add_argument("--static", action="store_true")
    a = p.parse_args()
    for d in a.package:
        a.rust.append(os.path.join(d, "rust"))
        a.file += ["%s=%s" % (os.path.basename(f)[:-4], f) for f in sorted(glob.glob(os.path.join(d, "tools", "licenses", "*.txt")))]
        a.file += ["The schema of %s=%s" % (f.split(os.sep)[-2], f) for f in sorted(glob.glob(os.path.join(d, "tools", "bundles", "schemas", "*", "LICENSE")))]
    found, parts = {}, []
    for r in a.rust:
        folder, _, only = r.partition(":")
        found.update(crates(folder, only.split(",") if only else []))
    files = []
    for f in a.file:
        name, path = f.split("=", 1)
        files.append((name, path))
    if a.rust:
        parts.append(("Rust", RUST))
    if a.static:
        parts.append(("glibc", LIBC))
    same = {}  # a text is often that of many crates
    for (name, version), c in sorted(found.items()):
        own = list(texts(os.path.dirname(c["manifest_path"])))
        title = "%s %s (%s) %s" % (name, version, c["license"] or "see its text", c["repository"] or "")
        if not own:
            own = [("", "It brings no text of its license, which it names: %s. By %s." % (c["license"], ", ".join(c["authors"]) or "its authors"))]
        same.setdefault("\n\n".join(t for _, t in own), []).append(title.strip())
    parts += [("\n".join(titles), text) for text, titles in same.items()]
    for name, path in files:
        with open(path, encoding="utf-8", errors="replace") as f:
            parts.append((name, f.read().strip()))
    line = "=" * 100
    with open(a.out, "w", encoding="utf-8") as f:
        f.write("This has work of others in it. These are its parts, and their licenses.\n")
        for title, text in parts:
            f.write("\n%s\n%s\n%s\n\n%s\n" % (line, title, line, text))
    print("%s: %d parts of others" % (os.path.basename(a.out), len(parts) + sum(len(t) - 1 for t in same.values())))


if __name__ == "__main__":
    main()
