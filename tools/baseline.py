"""What parse and scan print for every fixture, to see whether a change of the hosts changed any of it.

    python3 tools/baseline.py save FILE                    before the change
    python3 tools/baseline.py check FILE [--keep DIR]      after it: names each output that differs, and fails if there is one

For each file: the tree and the binary dump (without a parse id) from the hosts in Rust and in Python; for each folder of fixtures: the
output of scan from both. FILE has a digest and a size for each, not the output itself; --keep writes the output that differs into DIR.
Fixtures that are committed encoded (xor_fixtures.py) are parsed with their plain names, too, from memory.
It takes the release builds and the fixtures of this package, and those of pparse-models if they were built (outputs/stage there).
--host rust or python is only that host. Build before both. The file is of this computer and this moment: it is not committed.
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

import xor_fixtures

ROOT = os.path.realpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
MODELS = os.path.join(ROOT, "..", "pparse-models")
STAGE = os.path.join(MODELS, "outputs", "stage")
TIMEOUT = 300


def places():
    """The fixture folders by name, and the plugin folders."""
    folders = {"pparse": os.path.join(ROOT, "fixtures")}
    plugins = [os.path.join(ROOT, "rust", "target", "release")]
    if os.path.isdir(os.path.join(STAGE, "plugins")):
        folders["pparse-models"] = os.path.join(MODELS, "fixtures")
        plugins = [os.path.join(STAGE, "plugins"), os.path.join(STAGE, "bundles")]
    return folders, plugins


def hosts(which):
    commands = {"rust": [os.path.join(ROOT, "rust", "target", "release", "pparse")], "python": [sys.executable, "-m", "thirdparty.pparse"]}
    return {k: v for k, v in commands.items() if which in (None, k)}


def files(folder):
    for d, dirs, names in os.walk(folder):
        dirs[:] = sorted(x for x in dirs if x != "__pycache__")
        for n in sorted(names):
            yield os.path.relpath(os.path.join(d, n), folder)


def jobs(which):
    """(name, command, folder) of each run. Paths are relative, since they are part of a dump."""
    folders, _ = places()
    for host, command in hosts(which).items():
        for name, folder in folders.items():
            yield "%s scan %s" % (host, name), [*command, "scan", "."], folder
            plain = xor_fixtures.encoded(folder)
            hidden = {path for path, _ in plain.values()}
            for f in [f for f in files(folder) if f not in hidden] + sorted(plain):
                at = folder if f not in plain else xor_fixtures.path(folder, f)[: -len(f)]
                parse = [*command, "parse", "./" + f, "--parse-id", "none"]
                yield "%s tree %s/%s" % (host, name, f), parse, at
                yield "%s dump %s/%s" % (host, name, f), [*parse, "--dump", "bin"], at


def run(job, env):
    name, command, folder = job
    try:
        r = subprocess.run(command, cwd=folder, env=env, stdin=subprocess.DEVNULL, capture_output=True, timeout=TIMEOUT)
        out = b"exit %d\n" % r.returncode + r.stdout + b"\n-- stderr\n" + r.stderr
    except subprocess.TimeoutExpired:
        out = b"no answer after %d s\n" % TIMEOUT
    return name, re.sub(rb"peak_rss_kib=\d+", b"peak_rss_kib=N", out)  # scan: the memory of the process is never the same twice


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("what", choices=["save", "check"])
    p.add_argument("file")
    p.add_argument("--host", choices=["rust", "python"])
    p.add_argument("--keep", metavar="DIR")
    p.add_argument("--jobs", type=int, default=max(2, (os.cpu_count() or 4) // 2))
    a = p.parse_args()
    _, plugins = places()
    env = dict(os.environ, PPARSE_PLUGINS=os.pathsep.join(plugins), PYTHONPATH=os.path.join(ROOT, "python"), PYTHONDONTWRITEBYTECODE="1")
    env.pop("PPARSE_PARSE_ID", None)
    began, now = time.time(), {}
    old = json.load(open(a.file)) if a.what == "check" else {}
    if a.host:
        old = {k: v for k, v in old.items() if k.startswith(a.host + " ")}
    different = []
    with ThreadPoolExecutor(a.jobs) as pool:
        for name, out in pool.map(lambda j: run(j, env), list(jobs(a.host))):
            now[name] = [hashlib.sha256(out).hexdigest(), len(out)]
            if a.what == "check" and name in old and old[name] != now[name]:
                different.append(name)
                if a.keep:
                    os.makedirs(a.keep, exist_ok=True)
                    with open(os.path.join(a.keep, name.replace("/", "_").replace(" ", "-")), "wb") as f:
                        f.write(out)
    took = "%.0f s" % (time.time() - began)
    if a.what == "save":
        with open(a.file, "w") as f:
            json.dump(now, f, indent=0, sort_keys=True)
        print("%d outputs saved in %s, %s" % (len(now), a.file, took))
        return 0
    gone, new = sorted(old.keys() - now.keys()), sorted(now.keys() - old.keys())
    for what, names in (("different", different), ("gone", gone), ("new, not compared", new)):
        for n in names:
            print("%s: %s" % (what, n))
    print("%d outputs compared, %d different, %d gone, %d new, %s" % (len(now) - len(new), len(different), len(gone), len(new), took))
    return 1 if different or gone else 0


if __name__ == "__main__":
    sys.exit(main())
