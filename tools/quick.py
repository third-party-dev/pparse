"""Only the tests of what you are working on.

    python3 tools/quick.py zip            builds the zip plugin (native, WASM) and runs its tests
    python3 tools/quick.py                the same for every plugin whose files changed since its tests passed last
    python3 tools/quick.py host           the tests of both hosts, after a change in pparse-core, -msg, -platform or in python/thirdparty
    python3 tools/quick.py hunt           hunting: the plugin, the pparse that hunts, and their tests; "sources" is the same for memory and other sources
    python3 tools/quick.py --python       all Python tests, each in a process of its own (builds nothing)
    python3 tools/quick.py --python test_zip test_scan      only these modules
    python3 tools/quick.py --python --fast    the same without the sweeps and the two-host runs

This is enough while a feature is made. Everything is ``tools/test.sh --full``, which is for the time before a release.
``PPARSE_CARGO`` is the command to use as cargo.
"""

import argparse
import glob
import importlib.util
import json
import os
import platform
import re
import shutil
import shlex
import subprocess
import sys
import time
import unittest
import zipfile
from concurrent.futures import ThreadPoolExecutor

HERE = ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
RUST, PYTHON = os.path.join(ROOT, "rust"), os.path.join(ROOT, "python")
STAMPS = os.path.join(RUST, "target", "quick.json")
#: pparse-models has a quick.py of its own, which is this one with other values for what is here in capitals.
HOST_RUST = RUST
PYPATH = [PYTHON]
FUZZ = os.path.join(ROOT, "tools", "fuzz_codecs.py")
#: Test modules of other packages that --python runs, too.
SHARED = []
CARGO = shlex.split(os.environ.get("PPARSE_CARGO", "cargo"))

#: Tests of a plugin that do not have its name (test_NAME.py, test_NAME_*.py), and the names of its parsers.
MORE = {
    "snapml": ["test_probe"],
    "dot": ["test_probe", "test_dot"],
    "cpio": ["test_probe"],
    "gif": ["test_media", "test_probe"],
    "flac": ["test_media", "test_probe"],
    "tiff": ["test_media", "test_probe"],
    "mbr": ["test_probe", "test_disks"],
    "gpt": ["test_probe", "test_disks"],
    "vfat": ["test_probe"],
    "exfat": ["test_probe"],
    "ext4": ["test_probe"],
    "squashfs": ["test_probe"],
    "erofs": ["test_probe"],
    "f2fs": ["test_probe"],
    "ubi": ["test_probe"],
    "ubifs": ["test_probe", "test_ubi"],
    "jffs2": ["test_probe"],
    "logfs": ["test_probe"],
    "yaffs2": ["test_probe"],
    "android_sparse": ["test_probe"],
    "android_super": ["test_probe"],
    "android_boot": ["test_probe"],
    "android_ota": ["test_probe"],
    "avb": ["test_android_boot", "test_probe"],
    "nand": ["test_yaffs2", "test_probe"],
    "rtime": ["test_jffs2", "test_codecs"],
    "iso9660": ["test_probe", "test_udf"],
    "udf": ["test_probe"],
    "qcow2": ["test_probe"],
    "vmdk": ["test_probe"],
    "fdt": ["test_probe"],
    "uimage": ["test_uboot", "test_probe"],
    "uboot_env": ["test_uboot", "test_probe"],
    "mtd": ["test_uboot"],
    "lvm": ["test_probe"],
    "rawcd": ["test_probe"],
    "cue": ["test_probe", "test_rawcd"],
    "apk": ["test_probe", "test_android"],
    "dex": ["test_probe", "test_hunt_frames"],
    "axml": ["test_probe", "test_android"],
    "arsc": ["test_probe", "test_android"],
    "cuda_fatbin": ["test_probe", "test_binaries"],
    "macho": ["test_probe", "test_binaries"],
    "pe": ["test_probe", "test_binaries"],
    "elf": ["test_probe", "test_binaries"],
    "flexbuffers": ["test_probe", "test_trees"],
    "java": ["test_probe", "test_trees"],
    "ubjson": ["test_probe", "test_trees"],
    "bson": ["test_probe", "test_trees"],
    "flatbuffers": ["test_tflite", "test_tflite_oracle", "test_probe"],
    "latin1": ["test_codecs.Codecs"],
    "ppmd": ["test_archives.SevenZip"],
    "mlir": ["test_mlir", "test_probe"],
    "protobuf": ["test_probe"],
    "rar": ["test_archives.Rar"],
    "sevenzip": ["test_archives.SevenZip"],
    "stream": ["test_codecs.Files"],
    "tar": ["test_archive_oracle"],
    "unrar": ["test_archives.Rar"],
    "xml": ["test_xml_files", "test_probe"],
    "zip": ["test_archive_oracle", "test_probe"],
}
PARSERS = {"flatbuffers": ["tflite"], "protobuf": ["onnx"], "zip": ["npz"]}
#: A plugin whose codec library has another name.
LIBRARY = {"unrar": "rar"}
#: Folders of rust/ that a plugin is made from, too.
SHARED_CODE = {"zip": ["pparse-zip"], "apk": ["pparse-zip", "pparse-android"], "axml": ["pparse-android"], "arsc": ["pparse-android"], "dex": ["pparse-android"]}
HOST = ["test_cbor", "test_msg", "test_store", "test_driver", "test_derive", "test_mapped", "test_requests", "test_deref", "test_unipath", "test_scanner", "test_identify", "test_probe",
        "test_fixed", "test_conformance", "test_loaders", "test_live_rpc", "test_sources", "test_xml", "test_cli", "test_depth", "test_bundles", "test_xsd", "test_sdk"]
HOST_CRATES = ["pparse-cbor", "pparse-msg", "pparse-core", "pparse-platform", "pparse-host", "pparse-xml"]


#: Hunting, and the sources, which are not in a default build: tests in Python, and what cargo tests. They have a target folder of their own.
AREAS = {
    "hunt": (["test_hunt", "test_hunt_buried", "test_hunt_catalog", "test_hunt_frames", "test_hunt_inside", "test_hunt_relate", "test_hunt_report"],
             [["-p", "pparse-core", "-p", "pparse-host", "--features", "hunt", "--test", "hunt", "--test", "live_codec", "--test", "map"]]),
    "sources": (["test_source", "test_source_vectors", "test_memory", "test_source_s3"],
                [["-p", "pparse-msg", "-p", "pparse-platform", "-p", "pparse-source-dump", "--test", "source", "--test", "memory", "--test", "dump"]]),
}


def prepare():
    """Called after each build."""


SWEEPS = ("test_two_host", "test_truncation", "test_xml", "test_index_replay")


def plugins():
    return sorted(os.path.basename(os.path.dirname(p)) for p in glob.glob(os.path.join(RUST, "plugins", "*", "Cargo.toml")) if "example" not in p)


def crates(name):
    library = LIBRARY.get(name, name)
    return ["pparse-plugin-" + name] + (["pparse-" + library] if os.path.exists(os.path.join(RUST, "codecs", library, "Cargo.toml")) else [])


def newest(name):
    folders = [os.path.join(RUST, "plugins", name), os.path.join(RUST, "codecs", LIBRARY.get(name, name)), *(os.path.join(RUST, d) for d in SHARED_CODE.get(name, []))]
    files = [os.path.join(d, f) for top in folders for d, _, fs in os.walk(top) for f in fs]
    return max(map(os.path.getmtime, files + glob.glob(os.path.join(PYTHON, "tests", "test_%s.py" % name))))


def stamps():
    try:
        with open(STAMPS) as f:
            return json.load(f)
    except (OSError, ValueError):
        return {}


def cargo(*args, cwd=None, target=None):
    r = subprocess.run([*CARGO, *args], cwd=cwd or RUST, capture_output=True, text=True, env=dict(os.environ, CARGO_TARGET_DIR=target) if target else None)
    if r.returncode:
        print("cargo %s\n%s%s" % (" ".join(args), r.stdout[-6000:], r.stderr[-6000:]))
    return r.returncode == 0


def flags(names):
    return [x for n in names for x in ("-p", n)]


def tests_of(name):
    """What to run for a plugin, as names for unittest."""
    from tests import test_codecs, test_truncation, test_two_host

    modules = [os.path.basename(p)[:-3] for p in glob.glob(os.path.join(PYTHON, "tests", "test_%s.py" % name)) + glob.glob(os.path.join(PYTHON, "tests", "test_%s_*.py" % name))]
    modules = [m for m in modules if not (name == "safetensors" and "index" in m)]
    out = ["tests." + m for m in dict.fromkeys(modules + MORE.get(name, []))]
    if name in test_codecs.CODECS:
        out += ["tests.test_codecs.Codecs", "tests.test_codecs.Cases"] if ROOT == HERE else ["tests.test_codecs.Codecs"]
    clean = lambda s: s.replace(".", "_").replace("-", "_")
    for c in test_truncation.CASES:
        if c[0] in [name, *PARSERS.get(name, [])]:
            out.append("tests.test_truncation.Truncation.test_%s_%s" % (c[0], clean(c[1])))
    for p in test_two_host.PAIRS:
        if p[0] == name:
            out.append("tests.test_two_host.TwoHosts.test_%s_%s" % (name, clean(os.path.basename(p[3]))))
    return out


def each_test(names):
    """The single tests; a class of tests whose setup is costly is not taken apart."""
    out = []

    def walk(suite):
        for t in suite:
            walk(t) if isinstance(t, unittest.TestSuite) else out.append(t.id())

    for n in names:
        walk(unittest.defaultTestLoader.loadTestsFromName(n))
    return list(dict.fromkeys(out))


def wasmtime():
    """A folder with wasmtime for the Python host, from the wheel in the cache; None if it is installed, or not in the cache."""
    if importlib.util.find_spec("wasmtime"):
        return None
    caches = [os.environ.get("PPARSE_CACHE"), os.path.join(HERE, "..", "..", "cache"), os.path.join(HERE, "cache")]
    wheels = [w for c in caches if c for w in sorted(glob.glob(os.path.join(c, "pip_pkgs", "*", "wasmtime-*-py3-none-*%s.whl" % platform.machine())))]
    if not wheels:
        return None
    folder = os.path.join(HERE, "outputs", "wheels", os.path.basename(wheels[-1])[:-4])
    if not os.path.isdir(folder):
        part = "%s.%d.part" % (folder, os.getpid())
        with zipfile.ZipFile(wheels[-1]) as z:
            z.extractall(part)
        try:
            os.rename(part, folder)
        except OSError:  # another run was faster
            shutil.rmtree(part)
    return folder


def python(names, jobs, codecs=()):
    env = dict(os.environ, PYTHONPATH=os.pathsep.join(PYPATH), OPENBLAS_NUM_THREADS="1", OMP_NUM_THREADS="1")
    env.pop("PPARSE_PLUGINS", None)
    found = wasmtime()
    if found:
        env["PYTHONPATH"] += os.pathsep + found
    if codecs:
        env["PPARSE_TEST_CODECS"] = ",".join(codecs)

    def run(test):
        began = time.time()
        r = subprocess.run([sys.executable, "-m", "unittest", "-v", test], cwd=PYTHON, env=env, capture_output=True, text=True)
        return test, r.returncode, r.stderr, time.time() - began

    failed, skipped, slow, tests = 0, {}, [], each_test(names)
    with ThreadPoolExecutor(jobs) as pool:
        for test, code, err, took in pool.map(run, tests):
            slow.append((took, test))
            why = re.findall(r"\.\.\. skipped (['\"])(.*)\1$", err, re.M)
            if why:
                skipped.setdefault("; ".join(dict.fromkeys(w for _, w in why)), []).append(test)
            if code:
                failed += 1
                print("FAIL %s\n%s" % (test, err[-3000:]))
    for why, which in sorted(skipped.items()):
        print("skipped, %s:\n%s" % (why, "\n".join("  " + t for t in which)))
    print("%d Python tests, %d failed, %d skipped; the slowest: %s" % (len(tests), failed, sum(map(len, skipped.values())), ", ".join("%s %.0f s" % (t.split(".")[-1], s) for s, t in sorted(slow, reverse=True)[:3])))
    return not failed


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("names", nargs="*")
    p.add_argument("--python", action="store_true")
    p.add_argument("--fast", action="store_true")
    p.add_argument("--jobs", type=int, default=max(2, (os.cpu_count() or 4) // 2))
    args = p.parse_args()
    sys.path[:0] = PYPATH
    os.chdir(PYTHON)
    began = time.time()
    if args.python:
        prepare()
        names = args.names or sorted(os.path.basename(f)[:-3] for f in glob.glob("tests/test_*.py")) + SHARED
        return 0 if python(["tests." + n for n in names if not (args.fast and n in SWEEPS)], args.jobs) else 1

    known, old = plugins(), stamps()
    names = args.names or [n for n in known if newest(n) > old.get(n, 0)]
    others = ["host", *AREAS] if HOST else []
    if unknown := [n for n in names if n not in known + others]:
        return "there is no plugin %s; there are %s%s" % (", ".join(unknown), ", ".join(known), " and " + ", ".join(others) if HOST else "")
    if not names:
        print("no plugin changed since its tests passed")
        return 0
    print("testing " + ", ".join(names))
    mine = [n for n in names if n in known]
    areas = [AREAS[n] for n in names if n in others and n in AREAS]
    built = [c for n in mine for c in crates(n)]
    host = HOST_CRATES if "host" in names else []
    # Some tests run the release build of the host.
    ok = cargo("build", "--offline", "-p", "pparse-host", cwd=HOST_RUST) and cargo("build", "--offline", "--release", "-p", "pparse-host", cwd=HOST_RUST)
    if mine:
        ok = ok and cargo("build", "--offline", *flags(built)) and cargo("build", "--offline", "--release", *flags(["pparse-plugin-" + n for n in mine]))
        ok = ok and cargo("build", "--offline", "--release", "--target", "wasm32v1-none", *flags(["pparse-plugin-" + n for n in mine]))
    hunts = os.path.join(HOST_RUST, "target", "hunt")
    if areas:
        ok = ok and cargo("build", "--offline", "--release", "-p", "pparse-host", "--features", "catalog,source-dump", target=hunts) and cargo("build", "--offline", "--release", "-p", "pparse-source-dump", "-p", "pparse-source-process")
    if not ok:
        return 1
    prepare()
    print("built after %.0f s" % (time.time() - began))

    from tests import test_codecs

    codecs = [n for n in mine if n in test_codecs.CODECS]
    with ThreadPoolExecutor(3) as pool:
        rust = pool.submit(cargo, "test", "--offline", *flags(built + host), "--", "--skip", "every_prefix_of_every_fixture") if built + host else None
        fuzz = pool.submit(subprocess.run, [sys.executable, FUZZ, "--seconds", "5", "--jobs", "4", *codecs], env=dict(os.environ, PYTHONPATH=os.pathsep.join(PYPATH))) if codecs else None
        more = [pool.submit(cargo, "test", "--offline", *a, target=hunts) for _, runs in areas for a in runs]
        good = python(list(dict.fromkeys([t for n in mine for t in tests_of(n)] + ["tests." + t for a, _ in areas for t in a])) + (["tests." + t for t in HOST] if "host" in names else []), args.jobs, codecs)
        if rust and not rust.result() or not all([m.result() for m in more]):
            good = False
        if fuzz and fuzz.result().returncode:
            good = False
    if good:
        with open(STAMPS, "w") as f:
            json.dump({**old, **{n: began for n in mine}}, f)
    print("%s after %.0f s" % ("passed" if good else "FAILED", time.time() - began))
    return 0 if good else 1


if __name__ == "__main__":
    sys.exit(main())
