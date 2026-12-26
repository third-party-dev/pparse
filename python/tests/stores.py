"""Helpers for tests that look at a store without a resolver (no tests here)."""

import struct

from tests.test_truncation import registry
from thirdparty.pparse import cbor
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store


def parse(path, parser, config=Config(), load=True):
    """(store, root, sources) of a file."""
    plugins, failed = registry().plugin_set()
    assert not failed, failed
    store, sources = Store(), SourceSet()
    sid = sources.add_file(store, path)
    driver = Driver(store, plugins, sources, ScanPolicy(), config)
    root = driver.add_root(parser, None, None, cbor.Span(sid, 0, sources.length(sid)))
    (driver.load_all if load else driver.load)(root)
    return store, root, sources


def fields(store, n):
    return dict(store.node(n).value.pairs)


def errors(store, n):
    return [(e.code, e.message) for _, e in store.errors(n)]


def items(store, n):
    """An array node as a list; numbers that stay in the file as their count."""
    out = []
    for c in store.children(n):
        kind, v = store.node(c).kind, store.node(c).value
        out.append(items(store, c) if kind == "array" else v if kind == "string" else dict(v.pairs).get("value", dict(v.pairs)["count"]))
    return out


def text(v):
    """A value as the old parser would give it."""
    if isinstance(v, list):
        return [text(i) for i in v]
    if isinstance(v, cbor.Float):
        return struct.unpack("<f" if v.width == 32 else "<d", v.bits.to_bytes(v.width // 8, "little"))[0]
    return v.raw.decode("utf-8", "replace") if isinstance(v, cbor.EncodedText) else v
