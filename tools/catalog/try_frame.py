#!/usr/bin/env python3
"""Tries the frame of a format (spec/hunting.md, "Frames") on real files: a tool for whoever writes a recipe, not a part of pparse.

    python3 tools/catalog/try_frame.py NAME FILE... [--recipe 'size = [...]'] [--end N]     the format's recipe in own.toml, or the one given
    python3 tools/catalog/try_frame.py --known [NAME...] [--fetch]                          the files of frame_files.toml, in the cache

Each file is looked at alone, with 5,000 random bytes behind it, and cut at some places. It fails if the end is not that of the file (or --end), or
if a cut file is said to be whole. frame_files.toml says where each file is from and how to get it again; --fetch downloads and makes what is missing.
"""

import argparse
import hashlib
import lzma
import os
import random
import shutil
import subprocess
import sys
import tempfile
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import make_catalog as catalog  # noqa: E402
from thirdparty.pparse import frames  # noqa: E402

TABLE = os.path.join(catalog.HERE, "frame_files.toml")
FILES = os.path.join(catalog.CACHE, "frames")
BEHIND = random.Random(5).getrandbits(8 * 5000).to_bytes(5000, "little")


def recipe(name):
    own = catalog.own_toml(os.path.join(catalog.HERE, "own.toml"))
    if name not in own["frames"]:
        raise SystemExit("[frames.%s] is not in own.toml: --recipe gives one" % name)
    return frames.read(catalog.frame(own["frames"][name]))


def says(frame, data):
    return frames.look(frame, lambda at, n: data[at : at + n], len(data), frames.Budget())


def shown(got):
    return "no frame" if got is None else "%s, %s, %s (%s)" % ("no end" if got.length is None else "%d bytes" % got.length, got.end, got.confidence, " ".join(got.evidence))


def cuts(n):
    """Places all over the file, and a few near its ends."""
    return sorted({n * i // 40 for i in range(40)} | {i for i in (1, 8, 64, 512, n - 1, n - 2, n - 16, n - 512) if 0 < i < n})


def attempt(frame, data, end):
    """What is wrong with it: a list of lines."""
    wrong = []
    alone, more = says(frame, data), says(frame, data + BEHIND)
    for what, got in (("alone", alone), ("with bytes behind it", more)):
        print("    %-21s %s" % (what, shown(got)))
        if (None if got is None else got.length) != end:
            wrong.append("%s: the end is at %s" % (what, end))
    open_ended = 0
    for n in cuts(end or len(data)):
        got = says(frame, data[:n])
        if got is not None and (got.confidence == "sure" or got.end == "exact" or got.length is not None and got.length > n):
            wrong.append("cut at %d: %s" % (n, shown(got)))
        open_ended += got is not None and got.length is not None
    print("    %-21s %s" % ("cut", "always no frame, or an open one" if not open_ended else "%d of %d look whole, as claimed" % (open_ended, len(cuts(end or len(data))))))
    return wrong


def get(url, sha256, to):
    """What is downloaded once, if it is what the table says."""
    if not os.path.exists(to):
        os.makedirs(os.path.dirname(to), exist_ok=True)
        with urllib.request.urlopen(url, timeout=60) as r, open(to + ".part", "wb") as f:
            shutil.copyfileobj(r, f)
        os.replace(to + ".part", to)
    with open(to, "rb") as f:
        data = f.read()
    if hashlib.sha256(data).hexdigest() != sha256:
        raise SystemExit("%s is not what frame_files.toml says: %s" % (to, hashlib.sha256(data).hexdigest()))
    return data


def programs(table, names):
    """The folder with the packages that a command needs, unpacked and not installed."""
    root = os.path.join(FILES, "programs")
    for name in names:
        p = table["package"][name]
        if not os.path.exists(os.path.join(root, ".done-" + name)):
            deb = os.path.join(FILES, "deb", p["file"])
            get(p["url"], p["sha256"], deb)
            subprocess.run(["dpkg-deb", "-x", deb, root], check=True)
            open(os.path.join(root, ".done-" + name), "w").close()
    return root


def made(table, f, to):
    """A file by its command, or by its place in what was downloaded."""
    os.makedirs(os.path.dirname(to), exist_ok=True)
    if "repository" in f:
        data = get("https://raw.githubusercontent.com/%s/%s/%s" % (f["repository"], f["revision"], urllib.request.quote(f["path"])), f["sha256"], to + ".download")
    if "make" in f:
        root = programs(table, f.get("packages", []))
        env = dict(os.environ, SOURCE_DATE_EPOCH="1000000000", PATH=os.pathsep.join([root + "/usr/bin", root + "/usr/sbin", root + "/sbin", os.environ["PATH"], "/usr/sbin"]), LD_LIBRARY_PATH=root + "/usr/lib/x86_64-linux-gnu", ROOT=root, IN=to + ".download")
        with tempfile.TemporaryDirectory() as folder:
            env["OUT"] = os.path.join(folder, "out." + f["file"].rpartition(".")[2])
            r = subprocess.run(["bash", "-ec", f["make"]], cwd=folder, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True)
            if r.returncode or not os.path.exists(env["OUT"]):
                raise SystemExit("%s: its command failed\n%s" % (f["file"], (r.stdout + r.stderr)[-2000:]))
            shutil.move(env["OUT"], to)
        return
    if f.get("packed") == "xz":
        data = lzma.decompress(data)
    with open(to, "wb") as out:
        out.write(data)
    os.remove(to + ".download")


def known(names, fetch):
    table = catalog.own_toml(TABLE)
    unknown = set(names) - {f["format"] for f in table["file"]}
    if unknown:
        raise SystemExit("no files of %s in frame_files.toml" % ", ".join(sorted(unknown)))
    bad = missing = 0
    for f in table["file"]:
        if names and f["format"] not in names:
            continue
        path = os.path.join(FILES, f["format"], f["file"])
        if not os.path.exists(path):
            if not fetch:
                print("%s: not here, --fetch gets it" % path)
                missing += 1
                continue
            made(table, f, path)
        bad += one(f["format"], recipe(f["format"]), path, f.get("end"), f.get("note"))
    if missing:
        print("%d files are not here" % missing)
    return 1 if bad else 0


def one(name, frame, path, end=None, note=None):
    """``end``: an int, or "none" if there has to be no frame, or no end."""
    with open(path, "rb") as f:
        data = f.read()
    print("%s: %s, %d bytes%s" % (name, os.path.basename(path), len(data), " (%s)" % note if note else ""))
    end = len(data) if end is None else None if end == "none" else len(data) + end if end < 0 else end
    wrong = attempt(frame, data, end)
    for w in wrong:
        print("    WRONG  " + w)
    return bool(wrong)


def main():
    p = argparse.ArgumentParser(description=__doc__.partition("\n")[0])
    p.add_argument("name", nargs="?")
    p.add_argument("files", nargs="*")
    p.add_argument("--recipe", help="a frame as in own.toml, without its heading")
    p.add_argument("--end", type=int, help="where the format ends, if that is not the end of the file")
    p.add_argument("--known", action="store_true")
    p.add_argument("--fetch", action="store_true")
    args = p.parse_args()
    if args.known:
        return known([n for n in [args.name, *args.files] if n], args.fetch)
    if not args.name or not args.files:
        p.error("NAME and FILE, or --known")
    frame = frames.read(catalog.frame(catalog.tomllib.loads(args.recipe))) if args.recipe else recipe(args.name)
    return 1 if sum([one(args.name, frame, f, args.end) for f in args.files]) else 0


if __name__ == "__main__":
    sys.exit(main())
