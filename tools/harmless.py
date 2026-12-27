#!/usr/bin/env python3
"""Does a package commit a file that a virus scanner could stop at, or that somebody could run by accident?

    python3 tools/harmless.py [FOLDER of a repository...]        lists them, and fails if there is one

It looks at what git has or would take: programs (ELF, PE, Mach-O, DEX) that aren't encoded (xor_fixtures.py), files with an executable bit that aren't
scripts, compressed files that unpack to very much more, and pickles that name something like eval or os.system. Pickles are read and never loaded.
"""

import bz2
import io
import lzma
import os
import pickletools
import re
import struct
import subprocess
import sys
import zipfile
import zlib

#: More than this many times its size, and more than this many bytes: a bomb, or something that looks like one.
RATIO, UNPACKED = 500, 16 << 20
#: What a pickle can do harm with. Modules, and names in the modules that everything uses.
MODULES = {"os", "posix", "nt", "subprocess", "pty", "socket", "shutil", "sys", "runpy", "importlib", "ctypes", "_ctypes", "webbrowser", "pip", "code", "codeop", "bdb", "pdb", "timeit", "commands",
           "requests", "urllib", "http", "asyncio", "multiprocessing", "marshal", "types", "pydoc", "platform", "imp"}
NAMES = {(m, n) for m in ("builtins", "__builtin__") for n in ("eval", "exec", "execfile", "compile", "open", "file", "__import__", "getattr", "setattr", "globals", "locals", "vars", "breakpoint", "input", "apply")}


def program(data):
    """What kind of program it is, or None. The first bytes alone are not enough: a Java stream begins like some Mach-O files."""
    if data[:4] == b"\x7fELF":
        return "ELF"
    if data[:2] == b"MZ" and len(data) >= 64:
        (at,) = struct.unpack_from("<I", data, 60)
        return "PE" if data[at : at + 4] == b"PE\0\0" else "DOS program"
    if data[:4] in (b"\xcf\xfa\xed\xfe", b"\xce\xfa\xed\xfe", b"\xfe\xed\xfa\xcf", b"\xfe\xed\xfa\xce"):
        return "Mach-O"
    if data[:4] in (b"\xca\xfe\xba\xbe", b"\xca\xfe\xba\xbf") and len(data) >= 8:
        return "universal Mach-O" if struct.unpack_from(">I", data, 4)[0] < 40 else "Java class"
    if re.match(rb"dex\n\d{3}\0", data):
        return "DEX"
    return None


def called(data):
    """The harmful names in a pickle, or in what begins like one."""
    out, texts, kept = [], [], {}
    try:
        for op, arg, _ in pickletools.genops(data):
            if "UNICODE" in op.name or "STRING" in op.name:
                texts.append(arg)
            elif op.name in ("MEMOIZE", "BINPUT", "LONG_BINPUT", "PUT"):
                kept[len(kept) if arg is None else arg] = texts[-1] if texts else None
            elif op.name in ("BINGET", "LONG_BINGET", "GET"):
                texts.append(kept.get(arg))
            elif op.name in ("GLOBAL", "INST", "STACK_GLOBAL"):
                module, name = texts[-2:] if op.name == "STACK_GLOBAL" and len(texts) > 1 else (arg or " ").split(" ", 1)
                if str(module).split(".")[0] in MODULES or (module, name) in NAMES:
                    out.append("%s.%s" % (module, name))
    except Exception:  # not a pickle, or a damaged one: what came before counts
        pass
    return out


def unpacked(make, data, most):
    """How much a decoder makes of it, up to a little over ``most``."""
    total, d = 0, make()
    try:
        total += len(d.decompress(data, most + 1))
    except Exception:
        pass
    return total


def problems(data, depth=0):
    """What is wrong with a file's content."""
    out = []
    kind = program(data)
    if kind:
        out.append("%s: encode it with tools/xor_fixtures.py" % kind)
    if data[:1] == b"\x80" or data[-1:] == b".":
        out += ["a pickle that calls %s" % n for n in dict.fromkeys(called(data))]
    if b"X5O!" + b"P%@AP" in data:  # in two parts, or this file would be one
        out.append("the EICAR test file")
    most = max(UNPACKED, RATIO * len(data))
    for magic, make in ((b"\x1f\x8b", lambda: zlib.decompressobj(31)), (b"\x78", zlib.decompressobj), (b"BZh", bz2.BZ2Decompressor), (b"\xfd7zXZ", lzma.LZMADecompressor)):
        if data.startswith(magic) and unpacked(make, data, most) > most:
            out.append("unpacks to more than %d times its size" % RATIO)
    if data[:4] in (b"PK\3\4", b"PK\5\6"):
        try:
            z = zipfile.ZipFile(io.BytesIO(data))
            entries = z.infolist()
            if sum(e.file_size for e in entries) > most:
                out.append("unpacks to more than %d times its size" % RATIO)
            for e in entries:
                if depth < 3 and e.file_size <= 64 << 20 and not e.flag_bits & 1:
                    try:
                        out += ["%s: %s" % (e.filename, p) for p in problems(z.read(e), depth + 1)]
                    except Exception:  # damaged, or a method that zipfile does not know
                        pass
        except Exception:
            pass
    return out


def committed(repository):
    """{path: is it executable} of the files that git has, and of those that it would take."""

    def files(*which):
        out = subprocess.run(["git", "-C", repository, "ls-files", "-z", *which], capture_output=True, check=True).stdout
        return [line for line in out.decode("utf-8", "surrogateescape").split("\0") if line]

    new = {p: os.access(os.path.join(repository, p), os.X_OK) for p in files("--others", "--exclude-standard")}
    return {**new, **{p: e.startswith("100755") for e, p in (line.split("\t", 1) for line in files("-s"))}}


def check(repository, allowed=()):
    """[(path, what is wrong)]. ``allowed`` has paths that may stay, as a dict with the reasons."""
    out = []
    for path, executable in committed(repository).items():
        full = os.path.join(repository, path)
        if path in allowed or not os.path.isfile(full):
            continue
        with open(full, "rb") as f:
            data = f.read()
        out += [(path, p) for p in problems(data)]
        if executable and not data.startswith(b"#!"):
            out.append((path, "executable, and not a script"))
    return out


if __name__ == "__main__":
    bad = [(r, *x) for r in sys.argv[1:] or [os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")] for x in check(r)]
    for r, path, what in bad:
        print("%s: %s" % (os.path.normpath(os.path.join(r, path)), what))
    sys.exit(1 if bad else 0)
