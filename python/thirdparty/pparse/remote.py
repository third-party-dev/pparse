"""Remote discovery (plan 8.6, 8.7; yannt-xjyk), the Python twin of ``pparse-platform``'s remote.rs: plugins and bundles fetched on demand
from a store on a web server (an S3 bucket with public objects, or any static server), cached by hash.

The store has ``pparse-index.txt`` at its root: ``<sha256 hex> <size> <path>`` per line, ``#`` comments. A scan fetches the index, then
each file the cache does not hold with that hash, verifies it, and writes it into ``<cache>/<sha256 of the base URL>/<path>``; files the
index no longer lists are removed from the mirror, which is then discovered like a directory. Unless the source is trusted, only its WASM
plugins and schema bundles are used: a native library or an RPC descriptor (which starts a program) is refused. This host reads ``http:``
and ``https:``."""

from __future__ import annotations

import hashlib
import os
import urllib.request
from typing import List, Optional, Tuple

from .objects import NATIVE, source_scheme

INDEX = "pparse-index.txt"
MOST = 256 << 20


def _fetch(url: str) -> bytes:
    with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "pparse"}), timeout=60) as r:
        data = r.read(MOST + 1)
    if len(data) > MOST:
        raise OSError("%s: more than %d bytes" % (url, MOST))
    return data


def _entry(line: str):
    line = line.strip()
    if not line or line.startswith("#"):
        return None
    parts = line.split(" ", 2)
    if len(parts) != 3 or len(parts[0]) != 64:
        raise ValueError("index line %r: expected <sha256> <size> <path>" % line)
    try:
        digest, size = bytes.fromhex(parts[0]), int(parts[1])
    except ValueError:
        raise ValueError("index line %r: expected <sha256> <size> <path>" % line) from None
    path = parts[2].strip()
    pieces = path.split("/")
    if not path or path.startswith("/") or any(p in ("", ".", "..") for p in pieces) or "\\" in path:
        raise ValueError("index path %s leaves the store" % path)
    return digest, size, path


class RemoteSource:
    def __init__(self, url: str, trusted: bool, cache: str):
        self.url = url if url.endswith("/") else url + "/"
        self.trusted = trusted
        self.mirror = os.path.join(cache, hashlib.sha256(self.url.encode()).hexdigest())

    def sync(self) -> List[Tuple[str, str]]:
        """Bring the mirror up to date; the problems with single files. OSError when the index cannot be had."""
        text = _fetch(self.url + INDEX).decode("utf-8")
        os.makedirs(self.mirror, exist_ok=True)
        problems, listed = [], set()
        for line in text.splitlines():
            try:
                e = _entry(line)
            except ValueError as x:
                problems.append((self.mirror, str(x)))
                continue
            if e is None:
                continue
            digest, size, path = e
            local = os.path.join(self.mirror, *path.split("/"))
            listed.add(local)
            try:
                with open(local, "rb") as f:
                    if hashlib.sha256(f.read()).digest() == digest:
                        continue
            except OSError:
                pass
            try:
                got = _fetch(self.url + path)
            except OSError as x:
                problems.append((local, "%s%s: %s" % (self.url, path, getattr(x, "reason", None) or x)))
                continue
            if len(got) != size or hashlib.sha256(got).digest() != digest:
                problems.append((local, "%s%s does not match the hash of the index" % (self.url, path)))
                continue
            os.makedirs(os.path.dirname(local), exist_ok=True)
            tmp = "%s.tmp%d" % (local, os.getpid())
            with open(tmp, "wb") as f:
                f.write(got)
            os.replace(tmp, local)
        for folder, _, names in os.walk(self.mirror):
            for n in names:
                p = os.path.join(folder, n)
                if p not in listed:
                    os.remove(p)
        return problems

    def refuses(self, path: str) -> Optional[str]:
        if self.trusted or not path.startswith(self.mirror + os.sep):
            return None
        if path.endswith(NATIVE):
            return "a native plugin from %s, which is not trusted: only WASM plugins and bundles are used from it" % self.url
        if source_scheme(os.path.basename(path)):
            return "a source (a program) from %s, which is not trusted: only WASM plugins and bundles are used from it" % self.url
        if path.endswith(".pparse-rpc"):
            return "an RPC plugin (it starts a program) from %s, which is not trusted: only WASM plugins and bundles are used from it" % self.url
        return None


def make_index(directory: str) -> str:
    """The index of a folder, to put at the root of a store: ``python3 -m thirdparty.pparse.remote DIR > DIR/pparse-index.txt``."""
    lines = []
    for folder, dirs, names in os.walk(directory):
        dirs.sort()
        for n in sorted(names):
            if n == INDEX:
                continue
            p = os.path.join(folder, n)
            with open(p, "rb") as f:
                data = f.read()
            lines.append("%s %d %s" % (hashlib.sha256(data).hexdigest(), len(data), os.path.relpath(p, directory).replace(os.sep, "/")))
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    import sys

    sys.stdout.write(make_index(sys.argv[1]))
