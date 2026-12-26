#!/usr/bin/env python3
"""Stores of OCDBT, written as docs/formats/FORMAT-tensorstore-ocdbt.md of the current pparse says.

    python3 fixtures/generators/ocdbt.py

writes ``fixtures/ocdbt/``: two versions, a tree of three levels, values here and there, zstd, and a part of it that another
process wrote in a folder of its own. ``fixtures/orbax/`` is a checkpoint with three arrays.
"""

import json
import os
import struct

MANIFEST, VERSIONS, KEYS = b"\x0c\xdb\x3a\x2a", b"\x0c\xdb\x12\x34", b"\x0c\xdb\x20\xde"
NOWHERE = (1 << 64) - 1
UUID = bytes(range(16))


def crc32c(data):
    crc = 0xFFFFFFFF
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = crc >> 1 ^ (0x82F63B78 if crc & 1 else 0)
    return crc ^ 0xFFFFFFFF


def varint(n):
    out = bytearray()
    while n > 127:
        out.append(n & 127 | 128)
        n >>= 7
    return bytes(out) + bytes([n])


def cols(*values):
    return b"".join(map(varint, values))


def envelope(magic, body, compress=None, version=0):
    if compress is not None:
        body = compress(body)
    head = magic + struct.pack("<Q", len(body) + 18) + bytes([version, compress is not None]) + body
    return head + struct.pack("<I", crc32c(head))


def shared(names):
    """The columns of names: how much each shares with the one before, its own length, its own bytes."""
    prefix = [len(os.path.commonprefix([a, b])) for a, b in zip(names, names[1:])]
    own = [n[p:] for n, p in zip(names, [0] + prefix)]
    return cols(*prefix), cols(*map(len, own)), b"".join(own)


def files(table):
    """[(base, path)]"""
    prefix, own, text = shared([b + p for b, p in table])
    return cols(len(table)) + prefix + own + cols(*(len(b) for b, _ in table)) + text


def leaf(rows):
    """[(key, bytes or (base, path, offset, length))]"""
    rows = sorted(rows, key=lambda r: r[0])
    table = sorted({v[:2] for _, v in rows if isinstance(v, tuple)}, key=lambda f: f[0] + f[1])
    prefix, own, text = shared([k for k, _ in rows])
    there = [v for _, v in rows if isinstance(v, tuple)]
    return (b"\0" + files(table) + cols(len(rows)) + prefix + own + text + cols(*(v[3] if isinstance(v, tuple) else len(v) for _, v in rows))
            + cols(*(isinstance(v, tuple) for _, v in rows)) + cols(*(table.index(v[:2]) for v in there)) + cols(*(v[2] for v in there))
            + b"".join(v for _, v in rows if not isinstance(v, tuple)))


def interior(height, rows):
    """[(key, how much of it all keys below share, (base, path, offset, length), statistics)]"""
    table = sorted({p[:2] for _, _, p, _ in rows}, key=lambda f: f[0] + f[1])
    prefix, own, text = shared([k for k, _, _, _ in rows])
    return (bytes([height]) + files(table) + cols(len(rows)) + prefix + own + cols(*(s for _, s, _, _ in rows)) + text + cols(*(table.index(p[:2]) for _, _, p, _ in rows))
            + cols(*(p[2] for _, _, p, _ in rows)) + cols(*(p[3] for _, _, p, _ in rows)) + b"".join(cols(*(s[i] for _, _, _, s in rows)) for i in range(3)))


def manifest(versions, compress=None, numbered=False, history=()):
    """versions: [(generation, height, (base, path, offset, length) or None, statistics)]; history: the same with the number of generations."""
    body = UUID + cols(numbered, 100, 8 << 20) + b"\4" + (cols(1) + struct.pack("<i", 0) if compress else cols(0))
    if not numbered:
        table = sorted({v[2][:2] for v in [*versions, *history] if v[2]}, key=lambda f: f[0] + f[1])
        body += files(table)
        for rows, trees in ((versions, True), (history, False)):
            place = [(table.index(p[:2]), *p[2:]) if p else (0, NOWHERE, NOWHERE) for _, _, p, _ in rows]
            body += cols(len(rows), *(r[0] for r in rows)) + (bytes(r[1] for r in rows) if trees else b"")
            body += b"".join(cols(*(p[i] for p in place)) for i in range(3))
            body += b"".join(cols(*(r[3][i] for r in rows)) for i in range(3)) if trees else cols(*(r[3] for r in rows))
            body += b"".join(struct.pack("<Q", 1_700_000_000_000_000_000 + r[0]) for r in rows) + (b"" if trees else bytes(r[1] for r in rows))
    return envelope(MANIFEST, body, compress)


class Store:
    """The files of a store; ``put`` adds bytes to one and says where they are."""

    def __init__(self, compress=None):
        self.files, self.compress = {}, compress

    def put(self, data, path, folder=b""):
        """``path`` is what the reference says; ``folder`` is what the objects above it add."""
        f = self.files.setdefault(folder + path, bytearray())
        f += data
        return b"", path, len(f) - len(data), len(data)


def cut(rows, width):
    return [rows[i : i + width] for i in range(0, len(rows), width)]


def build(store, values, path, width=8, inline=100, folder=b"", apart=None):
    """Write a B+tree of a dict; the values longer than ``inline`` are outside it, in the file ``apart``. Returns (height, place, statistics)."""
    keys = sorted(values)
    where = {k: store.put(values[k], apart or path, folder) if len(values[k]) > inline else values[k] for k in keys}
    out = {"bytes": 0}

    def node(level, some, strip):
        """Write the node for some keys, of which ``strip`` bytes were taken off above."""
        if level == 0:
            data = leaf([(k[strip:], where[k]) for k in some])
        else:
            rows, parts = [], cut(some, width**level)
            for p in parts:
                common = len(os.path.commonprefix([p[0], p[-1]]))
                place = node(level - 1, p, common)
                rows.append((p[0][strip:], common - strip, place, (len(p), place[3], sum(len(values[k]) for k in p if len(values[k]) > inline))))
            data = interior(level, rows)
        data = envelope(KEYS, data, store.compress)
        out["bytes"] += len(data)
        return store.put(data, path, folder)

    height = 0
    while width ** (height + 1) < len(keys):
        height += 1
    place = node(height, keys, 0)
    return height, (folder, *place[1:]), (len(keys), out["bytes"], sum(len(v) for v in values.values() if len(v) > inline))


def values(version=2):
    """What the store has in a version."""
    out = {b"layer.%02d/%s" % (i, k): b"%d %s " % (i, k) * (n + version) for i in range(12) for k, n in ((b".zarray", 1), (b"0.0", 20), (b"0.1", i))}
    return {**out, b"other\xff": b"not text", b"empty": b""}


def two_versions(compress):
    s = Store(compress)
    old = build(s, values(1), b"d/first", width=8, folder=b"process_0/")
    new = build(s, values(2), b"d/second", width=4)
    s.files[b"manifest.ocdbt"] = manifest([(1, 0, None, (0, 0, 0)), (4, *old), (7, *new)], compress)
    return s.files


def checkpoint(compress):
    """Arrays as Orbax stores them: Zarr, of which one chunk was never written (7 everywhere)."""
    s, out = Store(compress), {}
    for name, dtype, shape, chunks, more in ((b"params.kernel", "<f4", [4, 3], [2, 3], {}), (b"params.scale", "bfloat16", [3], [3], {}), (b"step", "<i8", [], [], {"compressor": None})):
        meta = {"zarr_format": 2, "shape": shape, "chunks": chunks, "dtype": dtype, "order": "C", "filters": None, "fill_value": 7, "compressor": {"id": "zstd", "level": 1}, "dimension_separator": "."}
        out[name + b"/.zarray"] = json.dumps({**meta, **more}, sort_keys=True).encode()
    out[b"params.kernel/0.0"] = compress(struct.pack("<6f", *range(6)))
    out[b"params.scale/0"] = compress(bytes.fromhex("803f004040c0"))
    out[b"step/0"] = struct.pack("<q", 1234)
    s.files[b"manifest.ocdbt"] = manifest([(1, *build(s, out, b"d/0", width=3, inline=20, apart=b"d/1"))], compress)
    return s.files


if __name__ == "__main__":
    from compression.zstd import compress

    here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
    stores = {"ocdbt": two_versions(compress), "orbax": checkpoint(compress)}
    for folder, name, data in [(k, name, data) for k, files in stores.items() for name, data in files.items()]:
        path = os.path.join(here, folder, name.decode())
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as f:
            f.write(data)
