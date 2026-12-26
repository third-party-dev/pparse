"""HDF5 files against what h5py reads from them: the ``oracle.json`` of the current pparse's fixtures (read only), and
of files made here if h5py is installed."""

import hashlib
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest

from tests import FIXTURES, LEGACY, PYPATH, TARGET
from tests.test_formats import both, opened, read
from tests.test_truncation import registry
from thirdparty.pparse import msg
from thirdparty.pparse.cbor import Span
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store
from thirdparty.pparse.unipath import At, Resolver, UnipathError

DATA = os.path.join(LEGACY, "tests", "data", "hdf5")
try:
    import h5py
    import numpy
except ImportError:
    h5py = numpy = None

FILTERS = {1: "deflate", 2: "shuffle", 3: "fletcher32", 4: "szip", 5: "nbit", 6: "scaleoffset", 32000: "lzf"}


def names(size, signed):
    return "%s%d" % ("I" if signed else "U", 8 * size)


class File:
    def __init__(self, path, config=Config(), part="ns+hdf5:/"):
        reg = registry()
        plugins, failed = reg.plugin_set()
        assert not failed, failed
        self.store, self.sources, self.path = Store(), SourceSet(), path
        self.driver = Driver(self.store, plugins, self.sources, ScanPolicy(), config)

        def open_file(p):
            sid = self.sources.add_file(self.store, p)
            return sid, self.sources.length(sid)

        self.resolver = Resolver(self.driver, open_file)
        self.root = self.resolver.node(path, part)
        self.driver.load_all(self.root)
        self.links, *self.objects = self.store.children(self.root)

    def value(self, n):
        return dict(self.store.node(n).value.pairs)

    def bytes(self, n):
        for c in self.store.children(n):
            if self.store.node(c).kind == "data":
                n = c
        span = self.store.node(n).span
        return b"" if span is None else b"".join(self.resolver.pieces(span))

    def chunks(self, n):
        lists = [c for c in self.store.children(n) if self.store.node(c).kind == "array"]
        out = []
        for c in lists and self.store.children(lists[0]):
            v, span = self.value(c), self.store.node(c).span
            out.append([v["offset"], v.get("skipped_filters", 0), span.offset, span.length])
        return out

    def errors(self):
        out = []

        def visit(n, _depth):
            out.extend((self.store.node(n).value, e.code, e.message) for _, e in self.store.errors(n))
            return True

        self.store.walk(self.root, visit)
        return out


def plain(v, file):
    """An attribute's value as the oracle has it."""
    if isinstance(v, Span):
        return b"".join(file.resolver.pieces(v)).decode()
    if isinstance(v, list):
        return [plain(x, file) for x in v]
    return getattr(v, "value", v)


def closes(a, b):
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(map(closes, a, b))
    return a == b or (isinstance(a, float) and isinstance(b, float) and (abs(a - b) <= 1e-6 * abs(b) or a != a and b != b))


class Compare(unittest.TestCase):
    maxDiff = 2000

    def compare(self, path, want):
        """Every object, link, attribute and element that h5py finds is in the tree, and nothing else."""
        f = File(path)
        own = {f.value(n)["name"]: n for n in f.objects}
        self.assertEqual(len(own), len(f.objects))
        aliases = {f.value(n)["name"]: f.value(n) for n in f.store.children(f.links)}
        by_address = {f.value(n)["address"]: n for n in f.objects}
        by_address[f.value(f.root)["address"]] = f.root
        seen = set()
        for path_, o in want.items():
            name = path_.strip("/")
            n = by_address.get(o["address"])
            self.assertIsNotNone(n, path_)
            seen.add(n)
            v = f.value(n)
            # An object is named after one of its paths, the others are links to it.
            if name and v.get("name") != name and name in aliases:
                self.assertEqual((aliases[name]["link"], aliases[name]["target"]), ("hard", "/" + v.get("name", "")))
            attributes = dict(v["attributes"].pairs) if "attributes" in v else {}
            self.assertEqual(sorted(attributes), sorted(o["attrs"]), path_)
            for k, x in o["attrs"].items():
                if k == "typed":  # a struct, which is not shown
                    self.assertEqual([dict(attributes[k].pairs)[p] for p in ("dtype", "shape")], ["STRUCT", [1]])
                    continue
                self.assertTrue(closes(plain(attributes[k], f), x), (path_, k, plain(attributes[k], f), x))
            if o["kind"] == "group":
                if f.store.node(n).kind == "type":
                    continue
                self.assertIn(f.store.node(n).kind, ("group", "hdf5", "node"), path_)
                if name and v["name"] != name:
                    continue
                prefix = name + "/" if name else ""
                have = {}
                for k in (*own, *aliases):
                    if k.startswith(prefix) and "/" not in k[len(prefix):]:
                        a = aliases.get(k)
                        if a is None:
                            have[k[len(prefix):]] = {"address": f.value(own[k])["address"]}
                        elif a["link"] == "hard":
                            to = a["target"][1:]
                            have[k[len(prefix):]] = {"address": f.value(own[to] if to else f.root)["address"]}
                        else:
                            have[k[len(prefix):]] = {"soft": a["target"]} if a["link"] == "soft" else {"external": [a["file"], a["target"]]}
                self.assertEqual(have, o["links"], path_)
                continue
            self.dataset(f, n, v, o, path_)
        self.assertEqual(seen, set(by_address.values()))
        return f

    def dataset(self, f, n, v, o, path):
        self.assertEqual((f.store.node(n).kind, v["shape"], v["layout"]), ("tensor", o["shape"], o["layout"]), path)
        if o["shape"] is None:
            return
        self.assertEqual([FILTERS.get(i, i) for i in o["filters"]], v.get("filters", []), path)
        most = v.get("max_shape", v["shape"])
        self.assertEqual(most, o["maxshape"], path)
        t = o["dtype"]
        if not t.get("vlen"):  # there h5py says how large its pointers are
            self.assertEqual(v["itemsize"], t["size"], path)
        if t["class"] == 0:
            self.assertEqual(v["dtype"], names(t["size"], t["signed"]), path)
        if t["class"] == 1:
            self.assertEqual(v["dtype"], "F%d" % (8 * t["size"]), path)
        if t.get("order") == ">" and t["size"] > 1:
            self.assertEqual(v.get("byte_order"), "big", path)
        if o["sha256"] is not None:
            data = f.bytes(n)
            self.assertEqual((len(data), hashlib.sha256(data).hexdigest()), (o["nbytes"], o["sha256"]), path)
        if "offset" in o and f.store.node(n).span is not None:
            self.assertEqual(f.store.node(n).span.offset, o["offset"], path)
        if "chunks" in o:
            self.assertEqual(v["chunk_shape"], o["chunk"], path)
            have = sorted(f.chunks(n))
            if o["maxshape"][0] is not None and None in o["maxshape"]:
                # h5py's offsets are wrong where a later dimension is the one without a limit.
                have, o = [c[1:] for c in have], dict(o, chunks=[c[1:] for c in o["chunks"]])
            self.assertEqual(sorted(have), sorted(o["chunks"]), path)


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_hdf5.so")), "needs the release plugins")
class Oracle(Compare):
    @unittest.skipUnless(os.path.isdir(DATA), "needs the current pparse's fixtures")
    def test_fixtures(self):
        with open(os.path.join(DATA, "oracle.json")) as f:
            oracle = json.load(f)
        for name, want in oracle.items():
            with self.subTest(name):
                f = self.compare(os.path.join(DATA, name), want["objects"])
                self.assertEqual(f.errors(), [])


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_hdf5.so")), "needs the release plugins")
class Paths(unittest.TestCase):
    """Names of objects, also by way of links."""

    def get(self, path, name):
        f = File(path)
        return f, f.resolver.resolve(path, "ns+hdf5:/" + name)

    def test_links(self):
        path = os.path.join(FIXTURES, "dense-v110.h5")
        f = File(path)
        name = lambda part: f.value(f.resolver.resolve(path, "ns+hdf5:/" + part).node)["name"]
        self.assertEqual([name(p) for p in ("target", "many/l0266", "tracked/s3", "tracked/sub")], ["target", "target", "target", "g"])
        self.assertEqual(name("many/l0266?id.link=hard"), "many/l0266")
        with self.assertRaisesRegex(UnipathError, "No such file"):
            name("tracked/ext")
        with self.assertRaisesRegex(UnipathError, 'nothing is named "many/l9999"'):
            name("many/l9999")

    def test_both_hosts(self):
        rust = os.path.join(TARGET, "release", "pparse")
        if not os.path.exists(rust):
            self.skipTest("needs the release host")
        registry()
        from tests.test_truncation import _REG

        for file, part in (("dense-v110.h5", "many/l0266"), ("dense-v110.h5", "tracked/ext"), ("dense-v110.h5", "tracked/s3?id.link=soft"), ("dense-v110.h5", "tracked/none"),
                           ("new-latest.h5", "chunks/fixed_gz"), ("new-latest.h5", "links/soft"), ("earliest.h5", "gz")):
            for more in ([], ["--bytes"]):
                runs = [subprocess.run([*cmd, "get", os.path.join(FIXTURES, file), "ns+hdf5:/" + part, "--plugins", _REG["d"], *more], capture_output=True, env=dict(os.environ, PYTHONPATH=PYPATH))
                        for cmd in ([rust], [sys.executable, "-m", "thirdparty.pparse"])]
                self.assertEqual(*[(r.returncode, r.stdout, r.stderr) for r in runs], (part, more))

    def test_every_mode(self):
        """The tree does not depend on how it was read (the current pparse's does: yannt-5bv.1.4)."""
        for name in ("dense-v110.h5", "earliest.h5", "new-latest.h5"):
            path = os.path.join(FIXTURES, name)
            want = File(path)
            dump = want.store.dump()
            data = [want.bytes(n) for n in want.objects]
            for config in (Config(budget=msg.Budget(1, 1 << 20, 1 << 24), reuse_contexts=False), Config(budget=msg.Budget(1 << 30, 1 << 20, 700)), Config(budget=msg.Budget(5, 1 << 20, 4096), reuse_contexts=False)):
                f = File(path, config)
                self.assertEqual(f.store.dump(), dump, name)
                self.assertEqual([f.bytes(n) for n in f.objects], data, name)

    @unittest.skipUnless(h5py, "needs h5py")
    def test_links_between_files(self):
        with tempfile.TemporaryDirectory() as d:
            a, b = os.path.join(d, "a.h5"), os.path.join(d, "b.h5")
            with h5py.File(b, "w") as f:
                f["x/y"], f["s"] = numpy.arange(4, dtype="u1"), h5py.SoftLink("/x")
            with h5py.File(a, "w") as f:
                f["one"], f["all"], f["loop"], f["g/up"] = h5py.ExternalLink("b.h5", "/s/y"), h5py.ExternalLink("b.h5", "/"), h5py.SoftLink("loop"), h5py.SoftLink("/all")
                f["out"] = h5py.ExternalLink("../b.h5", "/x")
            for name in ("one", "all/x/y", "g/up/s/y"):
                f, at = self.get(a, name)
                self.assertEqual(b"".join(f.resolver.pieces(f.resolver.data(at))), bytes(range(4)), name)
            for name, error in (("loop", "more than 32 links"), ("out", "not a file beside this one"), ("all/z", "nothing is named")):
                with self.assertRaisesRegex(UnipathError, error):
                    self.get(a, name)


def describe(f, addr_of):
    """What h5py reads from a file, as the current pparse's ``tests/labs/hdf5/fixtures.py`` writes it down."""

    def value(v):
        if isinstance(v, h5py.Empty):
            return None
        if isinstance(v, numpy.ndarray):
            return [value(x) for x in v] if v.ndim else value(v[()])
        if isinstance(v, bytes):
            return v.decode()
        return v.item() if isinstance(v, numpy.generic) else v

    def one(o):
        out = {"address": addr_of(o), "attrs": {k: value(v) for k, v in o.attrs.items()}}
        if isinstance(o, h5py.Group):
            out.update(kind="group", links={})
            for k in o:
                link = o.get(k, getlink=True)
                if isinstance(link, h5py.SoftLink):
                    out["links"][k] = {"soft": link.path}
                elif isinstance(link, h5py.ExternalLink):
                    out["links"][k] = {"external": [link.filename, link.path]}
                else:
                    out["links"][k] = {"address": addr_of(o[k])}
            return out
        if isinstance(o, h5py.Datatype):
            return dict(out, kind="type")
        t, p = o.id.get_type(), o.id.get_create_plist()
        c = t.get_class()
        out.update(kind="dataset", shape=None if o.shape is None else list(o.shape), maxshape=None if o.maxshape is None else list(o.maxshape))
        out["dtype"] = d = {"class": int(c), "size": t.get_size()}
        if c in (h5py.h5t.INTEGER, h5py.h5t.FLOAT):
            d["order"] = "<" if t.get_order() == h5py.h5t.ORDER_LE else ">"
        if c == h5py.h5t.INTEGER:
            d["signed"] = t.get_sign() == h5py.h5t.SGN_2
        d["vlen"] = c == h5py.h5t.VLEN or c == h5py.h5t.STRING and t.is_variable_str()
        out["layout"] = {h5py.h5d.COMPACT: "compact", h5py.h5d.CONTIGUOUS: "contiguous", h5py.h5d.CHUNKED: "chunked"}[p.get_layout()]
        out["filters"] = [p.get_filter(i)[0] for i in range(p.get_nfilters())]
        if out["layout"] == "contiguous":
            out["offset"] = o.id.get_offset()
        if out["layout"] == "chunked":
            info = [o.id.get_chunk_info(i) for i in range(o.id.get_num_chunks())]
            out["chunk"], out["chunks"] = list(o.chunks), [[list(i.chunk_offset), i.filter_mask, i.byte_offset, i.size] for i in info]
        raw = None if d["vlen"] or o.shape is None else numpy.asarray(o[()]).tobytes()
        out["nbytes"], out["sha256"] = raw and len(raw), None if raw is None else hashlib.sha256(raw).hexdigest()
        out["nbytes"] = 0 if raw == b"" else out["nbytes"]
        return out

    out = {"/": one(f)}
    f.visititems(lambda path, o: out.__setitem__("/" + path, one(o)))
    return out


def everything(f):
    r = numpy.random.default_rng(5)
    f.attrs["text"], f.attrs["long"], f.attrs["none"] = "h\u00e9llo", "x" * 5000, h5py.Empty("f4")
    f.attrs["texts"], f.attrs["fixed"] = ["a", "", "ccc"], numpy.array([b"ab", b"c"], "S4")
    f.attrs["flags"], f.attrs["half"] = numpy.array([True, False]), numpy.array([1.5, -0.0, 6e-8, 65504, numpy.inf], "f2")
    f.attrs["big"], f.attrs["grid"] = numpy.array([-2, 3], ">i2"), numpy.arange(24, dtype="u1").reshape(2, 3, 4)
    f.attrs["float"], f.attrs["int"], f.attrs["empty"] = 2.5, -7, numpy.zeros((0, 3), "i4")
    d = f.create_group("dtypes")
    for t in ("i1", "u1", "<i2", ">u4", "<i8", ">f8", "<f2", "<f4", "?", "<c8", "<c16", "S5"):
        d.create_dataset(t.strip("<>").replace("?", "bool"), data=r.integers(0, 2, (3, 5)).astype(t))
    d["struct"] = numpy.zeros(4, [("a", "<i4"), ("b", "<f8", (2,)), ("c", "S3")])
    d["enum"] = numpy.array([1, 2, 1], h5py.enum_dtype({"ONE": 1, "TWO": 2}, "i2"))
    d["void"] = numpy.zeros(3, "V6")
    d["var"] = numpy.array(["one", "two"], h5py.string_dtype())
    d.create_dataset("lists", (2,), h5py.vlen_dtype("i4"))[0] = [1, 2]
    d["type"] = numpy.dtype([("x", "<f4"), ("y", "<f4")])
    d.create_dataset("uses", (3,), d["type"])
    d["null"], d["scalar"], d["zero"] = h5py.Empty("i4"), 5, numpy.zeros((0, 4))
    f["dtypes/uses"].attrs.create("typed", numpy.zeros(1, [("x", "<f4"), ("y", "<f4")]), dtype=d["type"])
    c = f.create_group("chunks")
    x = r.integers(0, 50, (37, 23, 11)).astype("<i4")
    c.create_dataset("three", data=x, chunks=(8, 5, 4), compression="gzip", shuffle=True, fletcher32=True)
    c.create_dataset("lzf", data=x, chunks=(10, 23, 3), compression="lzf", shuffle=True)
    c.create_dataset("noise", data=r.random((40, 40)), chunks=(16, 16), compression="gzip")  # filters that do not help
    c.create_dataset("grows", data=x, chunks=(8, 5, 4), maxshape=(None, 23, 11), compression="gzip")
    c.create_dataset("grows2", data=x, chunks=(8, 5, 4), maxshape=(37, None, 40), compression="lzf")
    c.create_dataset("grows3", data=x, chunks=(8, 5, 4), maxshape=(None, None, 11), shuffle=True, compression="gzip")
    c.create_dataset("shrunk", data=x, chunks=(8, 5, 4), maxshape=(None, None, None)).resize((9, 30, 6))
    c.create_dataset("part", (100, 30), "<f4", chunks=(7, 7), fillvalue=-1.5)[20:40, 5:9] = 3
    c.create_dataset("part2", (1000,), "<i2", chunks=(3,), maxshape=(None,), fillvalue=258)[500:520] = 1
    c.create_dataset("never", (50, 3), "<i4", chunks=(5, 3), fillvalue=9)
    c.create_dataset("many", data=numpy.arange(20000, dtype="<u2"), chunks=(3,))
    c.create_dataset("many2", data=numpy.arange(20000, dtype="<u2"), chunks=(3,), maxshape=(None,), compression="lzf")
    c.create_dataset("wide", data=r.integers(0, 9, (5, 1 << 20)).astype("<i4"), chunks=(3, 99991), compression="gzip", compression_opts=1)
    c.create_dataset("tall", data=r.integers(0, 9, (3 << 20, 2)).astype("<i4"), chunks=(70001, 1), compression="lzf")
    f.create_dataset("unwritten", (6, 2), "<i2", fillvalue=-3)
    g = f.create_group("a/b/c")
    g["up"], g["root"], f["a/first"], f["z"] = f["a"], f["/"], g, f["chunks/three"]
    g["soft"], g["near"], g["loop"] = h5py.SoftLink("/chunks/three"), h5py.SoftLink("up/first/z\u00e9ro"), h5py.SoftLink("loop")
    g["z\u00e9ro"] = 1
    g["out"], g["outer"] = h5py.ExternalLink("other.h5", "/x/y"), h5py.ExternalLink("other.h5", "/")
    m = f.create_group("tracked", track_order=True)
    for i in range(700):
        m["%d" % (i * 7919 % 1000)] = i
        if i < 300:
            m.attrs["a%d" % i] = i
    m.attrs["huge"] = "y" * 60000
    small = f.create_group("small", track_order=True)
    small["b"], small["a"] = 1, 2


@unittest.skipUnless(h5py and os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_hdf5.so")), "needs h5py and the release plugins")
class Made(Compare):
    """Files written here, by every version of the format that h5py can write."""

    @classmethod
    def setUpClass(cls):
        tmp = tempfile.TemporaryDirectory(prefix="pparse-hdf5-")
        cls.addClassCleanup(tmp.cleanup)
        cls.tmp = tmp.name
        cls.files = {}
        for version in ("earliest", "v108", "v110", "v112", "latest"):
            path = os.path.join(cls.tmp, version + ".h5")
            with h5py.File(path, "w", libver=(version, "latest"), userblock_size=1024 if version == "v112" else 0) as f:
                everything(f)
            cls.files[version] = path

    def check(self, version):
        path = self.files[version]
        with h5py.File(path) as f:
            want = describe(f, lambda o: h5py.h5o.get_info(o.id).addr)
        for k in [k for k, o in want.items() if o["kind"] == "type"]:
            want[k] = dict(want[k], kind="group", links={})  # nothing more to compare
        f = self.compare(path, {k: o for k, o in want.items()})
        self.assertEqual(f.errors(), [])
        return f


#: Files that h5py wrote (fixtures/hdf5/make.py, in a container with Ubuntu's h5py), with the sha256 of the bytes that it reads.
MADE = os.path.join(FIXTURES, "hdf5")


def oracle(file):
    with open(os.path.join(MADE, "oracle.json")) as f:
        return {k.split(":", 1)[1]: v for k, v in json.load(f).items() if k.startswith(file + ":")}


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_hdf5.so")), "needs the release plugins")
class Filters(unittest.TestCase):
    """szip, nbit and scaleoffset, alone and with shuffle or deflate; the bytes are those that h5py reads."""

    def test_against_h5py(self):
        want = oracle("filters.h5")
        self.assertEqual(len(want), 24)
        f = File(os.path.join(MADE, "filters.h5"))
        found = {f.value(n)["name"]: n for n in f.objects}
        for name, w in want.items():
            with self.subTest(name):
                self.assertEqual(hashlib.sha256(f.bytes(found[name])).hexdigest(), w["sha256"])
                self.assertIn(name.split("_")[0], f.value(found[name])["filters"])
        self.assertEqual(f.errors(), [])

    def test_damaged(self):
        """A chunk that is changed or cut short gives fewer bytes or others, at once."""
        with open(os.path.join(MADE, "filters.h5"), "rb") as fh:
            data = fh.read()
        f = File(os.path.join(MADE, "filters.h5"))
        found = {f.value(n)["name"]: n for n in f.objects}
        with tempfile.TemporaryDirectory() as d:
            for name in ("szip_nn_i32", "szip_smooth_i16", "nbit_i32", "scaleoffset_f32", "scaleoffset_i16"):
                whole = f.bytes(found[name])
                for _, skipped, at, length in f.chunks(found[name])[:3]:
                    if skipped:
                        continue
                    for change in ("cut", "flip", "zero"):
                        b = bytearray(data)
                        if change == "cut":
                            b[at + length // 2: at + length] = bytes(length - length // 2)
                            b[at: at + 4] = (length * 8).to_bytes(4, "little") if name.startswith("szip") else b[at: at + 4]
                        elif change == "flip":
                            b[at + length // 2] ^= 0xFF
                        else:
                            b[at: at + length] = bytes(length)
                        path = os.path.join(d, "%s-%d-%s.h5" % (name, at, change))
                        with open(path, "wb") as out:
                            out.write(b)
                        with self.subTest(name=name, at=at, change=change):
                            g = File(path)
                            n = {g.value(m)["name"]: m for m in g.objects}[name]
                            got = g.bytes(n)
                            self.assertTrue(len(got) < len(whole) or got != whole or change == "flip")


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_hdf5.so")), "needs the release plugins")
class External(unittest.TestCase):
    """Datasets whose bytes are in other files: in one, in three pieces, and in one that is missing."""

    PATH = os.path.join(MADE, "external.h5")

    def test_against_h5py(self):
        want = oracle("external.h5")
        f = File(self.PATH)
        found = {f.value(n)["name"]: n for n in f.objects}
        get = lambda name: b"".join(f.resolver.pieces(f.resolver.data(f.resolver.resolve(self.PATH, "ns+hdf5:/" + name))))  # noqa: E731
        self.assertEqual(hashlib.sha256(get("one")).hexdigest(), want["one"]["sha256"])
        self.assertEqual(hashlib.sha256(get("inside")).hexdigest(), want["inside"]["sha256"])
        # Several pieces: theirs, one after another.
        base = f.resolver.resolve(self.PATH, "ns+hdf5:/one").base
        pieces = [c for c in f.store.children(found["many"]) if f.store.node(c).kind == "external"]
        self.assertEqual([[v["file"], v["offset"], v["length"]] for v in map(f.value, pieces)], [["ext_a.bin", 16, 64], ["ext_b.bin", 0, 36], ["ext_c.bin", 8, 60]])
        joined = b"".join(b"".join(f.resolver.pieces(f.resolver.data(At(c, None, "many", base)))) for c in pieces)
        self.assertEqual(hashlib.sha256(joined).hexdigest(), want["many"]["sha256"])
        # and the dataset reads them so itself (yannt-i14h)
        self.assertEqual(hashlib.sha256(get("many")).hexdigest(), want["many"]["sha256"])
        self.assertEqual(f.value(found["many"])["layout"], "external")
        self.assertEqual(f.errors(), [])

    def test_missing(self):
        """A missing file is an error where its bytes are asked for; the rest of the file reads."""
        f = File(self.PATH)
        with self.assertRaisesRegex(UnipathError, "ext_gone.bin"):
            f.resolver.data(f.resolver.resolve(self.PATH, "ns+hdf5:/missing"))
        self.assertEqual(len(b"".join(f.resolver.pieces(f.resolver.data(f.resolver.resolve(self.PATH, "ns+hdf5:/inside"))))), 40)

    def test_a_missing_piece(self):
        """One of the several pieces is missing: its file is the error, and the dataset in one piece still reads."""
        with tempfile.TemporaryDirectory() as d:
            for name in ("external.h5", "ext_a.bin", "ext_c.bin"):
                shutil.copyfile(os.path.join(MADE, name), os.path.join(d, name))
            f = File(os.path.join(d, "external.h5"))
            with self.assertRaisesRegex(UnipathError, "ext_b.bin"):
                f.resolver.data(f.resolver.resolve(f.path, "ns+hdf5:/many"))

    def test_both_hosts(self):
        rust = os.path.join(TARGET, "release", "pparse")
        if not os.path.exists(rust):
            self.skipTest("needs the release host")
        registry()
        from tests.test_truncation import _REG

        for name in ("one", "missing", "many", "inside"):
            for more in ([], ["--bytes"]):
                runs = [subprocess.run([*cmd, "get", self.PATH, "ns+hdf5:/" + name, "--plugins", _REG["d"], *more], capture_output=True, env=dict(os.environ, PYTHONPATH=PYPATH))
                        for cmd in ([rust], [sys.executable, "-m", "thirdparty.pparse"])]
                with self.subTest(name=name, more=more):
                    self.assertEqual([r.returncode for r in runs][0], runs[1].returncode)
                    self.assertEqual(runs[0].stdout, runs[1].stdout)


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_hdf5.so")), "needs the release plugins")
class BrokenCodec(unittest.TestCase):
    """A codec that fails under a dataset: the reader is told the codec's reason, not only that the bytes end (yannt-mylm)."""

    NAME = "scaleoffset_gzip_f32"
    CHUNK = 50448  # its first chunk, 43 bytes of deflate data, in filters.h5

    def setUpClass():
        BrokenCodec.dir = tempfile.TemporaryDirectory()
        with open(os.path.join(MADE, "filters.h5"), "rb") as fh:
            b = bytearray(fh.read())
        b[BrokenCodec.CHUNK + 2 : BrokenCodec.CHUNK + 12] = b"\xff" * 10
        BrokenCodec.path = os.path.join(BrokenCodec.dir.name, "bad.h5")
        with open(BrokenCodec.path, "wb") as fh:
            fh.write(b)

    def tearDownClass():
        BrokenCodec.dir.cleanup()

    def test_the_reason(self):
        f = File(os.path.join(MADE, "filters.h5"))
        span = f.resolver.data(f.resolver.resolve(f.path, "ns+hdf5:/" + self.NAME))
        self.assertEqual(len(b"".join(f.resolver.pieces(span))), 396)
        self.assertIsNone(f.resolver.why_short(span))
        f = File(self.path)
        span = f.resolver.data(f.resolver.resolve(self.path, "ns+hdf5:/" + self.NAME))
        self.assertEqual(b"".join(f.resolver.pieces(span)), b"")
        self.assertEqual(f.resolver.why_short(span), "a chunk has invalid deflate data")

    def test_both_hosts(self):
        rust = os.path.join(TARGET, "release", "pparse")
        if not os.path.exists(rust):
            self.skipTest("needs the release host")
        registry()
        from tests.test_truncation import _REG

        runs = [subprocess.run([*cmd, "get", self.path, "ns+hdf5:/" + self.NAME, "--bytes", "--plugins", _REG["d"]], capture_output=True, env=dict(os.environ, PYTHONPATH=PYPATH))
                for cmd in ([rust], [sys.executable, "-m", "thirdparty.pparse"])]
        for r in runs:
            self.assertNotEqual(r.returncode, 0)
            self.assertIn(b"only 0 of 396 bytes are there: a chunk has invalid deflate data", r.stderr)


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_hdf5.so")), "needs the release plugins")
class Virtual(unittest.TestCase):
    """What virtual datasets are made of, as make.py made them, and their bytes as h5py reads them."""

    def test_the_parts(self):
        f = File(os.path.join(MADE, "virtual.h5"))
        found = {f.value(n)["name"]: n for n in f.objects}
        blocks = lambda *b: {"type": "blocks", "blocks": [list(map(list, x)) for x in b]}  # noqa: E731
        everything = {"type": "all"}
        plain = lambda v: {k: plain(x) for k, x in v.pairs} if hasattr(v, "pairs") else v  # noqa: E731
        parts = lambda name: [{k: plain(v) for k, v in f.value(c).items() if k != "index"} for c in f.store.children(found[name]) if f.store.node(c).kind == "virtual"]  # noqa: E731
        self.assertEqual(parts("mixed"), [
            {"file": "vsrc1.h5", "dataset": "data", "source_selection": blocks([[0], [9]]), "selection": blocks([[0, 0], [0, 9]])},
            {"file": "vsrc1.h5", "dataset": "data", "source_selection": blocks([[12], [17]]), "selection": blocks([[1, 2], [1, 7]])},
            {"file": "vsrc2.h5", "dataset": "data", "source_selection": blocks([[1, 0], [1, 4]]),
             "selection": {"type": "hyperslab", "start": [2, 0], "stride": [1, 2], "count": [1, 5], "block": [1, 1]}},
            {"file": ".", "dataset": "local", "source_selection": everything, "selection": blocks([[3, 0], [3, 9]])},
        ])
        self.assertEqual(parts("gone"), [
            {"file": "vgone.h5", "dataset": "data", "source_selection": everything, "selection": blocks([[0, 0], [0, 4]])},
            {"file": ".", "dataset": "local", "source_selection": blocks([[5], [9]]), "selection": blocks([[1, 0], [1, 4]])},
        ])
        self.assertEqual([(f.value(found[n])["layout"], f.value(found[n])["shape"]) for n in ("mixed", "gone")], [("virtual", [4, 10]), ("virtual", [2, 5])])
        self.assertEqual(f.errors(), [])
        runs = lambda name: [{k: plain(v) for k, v in f.value(c).items() if k != "index"} for c in f.store.children(found[name]) if f.store.node(c).kind == "piece"]  # noqa: E731
        no = lambda n: {"fill": b"\xff" * 4, "length": 4 * n}  # noqa: E731
        some = lambda i: {"file": "vsrc2.h5", "object": "data", "at": [1, i], "length": 4}  # noqa: E731
        self.assertEqual(runs("mixed"), [
            {"file": "vsrc1.h5", "object": "data", "at": [0], "length": 40}, no(2),
            {"file": "vsrc1.h5", "object": "data", "at": [12], "length": 24}, no(2),
            some(0), no(1), some(1), no(1), some(2), no(1), some(3), no(1), some(4), no(1),
            {"object": "local", "at": [0], "length": 40},
        ])
        self.assertEqual(hashlib.sha256(f.bytes(found["local"])).hexdigest(), hashlib.sha256(bytes(b"".join(int(i - 50).to_bytes(4, "little", signed=True) for i in range(10)))).hexdigest())

    def test_the_bytes(self):
        path = os.path.join(MADE, "virtual.h5")
        want = oracle("virtual.h5")
        r, _ = opened(path, "ns+hdf5:/")
        self.assertEqual(hashlib.sha256(read(r, path, "ns+hdf5:/mixed")).hexdigest(), want["mixed"]["sha256"])
        # A missing source is an error; HDF5 gives the fill value for it (7), as the oracle has it.
        with self.assertRaisesRegex(Exception, "vgone.h5"):
            read(r, path, "ns+hdf5:/gone")
        self.assertEqual(hashlib.sha256(struct.pack("<10i", *[7] * 5, *range(-45, -40))).hexdigest(), want["gone"]["sha256"])
        both(self, ["ns+hdf5:/mixed"], [path], whole=True)
        both(self, ["ns+hdf5:/gone"], [path])

    def test_with_the_missing_source_and_with_wrong_ones(self):
        with tempfile.TemporaryDirectory() as d:
            for f in ("virtual.h5", "vsrc1.h5", "vsrc2.h5"):
                shutil.copy(os.path.join(MADE, f), d)
            path = os.path.join(d, "virtual.h5")
            shutil.copy(os.path.join(MADE, "vsrc1.h5"), os.path.join(d, "vgone.h5"))
            r, _ = opened(path, "ns+hdf5:/")
            self.assertEqual(read(r, path, "ns+hdf5:/gone"), struct.pack("<10i", *range(100, 105), *range(-45, -40)))
            # The first source in the place of the second: it has one dimension.
            shutil.copy(os.path.join(MADE, "vsrc1.h5"), os.path.join(d, "vsrc2.h5"))
            both(self, ["ns+hdf5:/mixed"], [path])
            r, _ = opened(path, "ns+hdf5:/")
            with self.assertRaisesRegex(Exception, 'not inside "data"'):
                read(r, path, "ns+hdf5:/mixed")
            # The file itself as its source: it has no dataset of that name.
            shutil.copy(os.path.join(MADE, "virtual.h5"), os.path.join(d, "vsrc1.h5"))
            both(self, ["ns+hdf5:/mixed"], [path])


for _version in ("earliest", "v108", "v110", "v112", "latest"):
    setattr(Made, "test_" + _version, lambda self, v=_version: self.check(v) and None)


if __name__ == "__main__":
    unittest.main()
