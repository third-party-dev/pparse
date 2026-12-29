"""Unipaths (spec/unipath.md): the grammar, what a path loads, names, references to companion files, checks; and
``pparse get`` on both hosts, which must give the same dump, tree, bytes, messages and exit code."""

import dataclasses
import gzip
import io
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zlib
from concurrent.futures import ThreadPoolExecutor

from tests import FIXTURES, PYPATH, TARGET, has_plugins, needs
from tests.test_truncation import registry
from tests.test_two_host import rust_binary
from thirdparty.pparse import cbor
from thirdparty.pparse.discovery import Discovery
from thirdparty.pparse.driver import Config, Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store
from thirdparty.pparse.unipath import Resolver, UnipathError, parse, parse_part


def safetensors(**tensors):
    head, at, body = {}, 0, b""
    for name, data in tensors.items():
        head[name] = {"dtype": "U8", "shape": [len(data)], "data_offsets": [at, at + len(data)]}
        at += len(data)
        body += data
    raw = json.dumps(head).encode()
    return struct.pack("<Q", len(raw)) + raw + body


def index(**where):
    return json.dumps({"metadata": {}, "weight_map": where}).encode()


def tar(*files):
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w", format=tarfile.USTAR_FORMAT) as t:
        for name, data in files:
            info = tarfile.TarInfo(name)
            info.size = len(data)
            t.addfile(info, io.BytesIO(data))
    return out.getvalue()


def fixture(name):
    with open(os.path.join(FIXTURES, name), "rb") as f:
        return f.read()


TABLE = """
from thirdparty.pparse import msg, sdk
from thirdparty.pparse.cbor import PairMap, Span

class Table(sdk.Plugin):
    def manifest(self):
        i = msg.Identification(extensions=[".toytable"], magic=[(65528, b"TOYTABLE")], rank="magic", supersedes=[], load_policy=msg.Full(), claims=[], container=None)
        return msg.Manifest(id="toytable", version="0.1.0", kind="rpc", abi_version=1, architecture=None, roles=["parser"], identification=i, profiles=[],
                            unipath_drivers=["dev+toytable"], value_layout_cddl=None, runtime_requirements=[])

    def step(self, input, fixed):
        s = input.span
        if not input.windows:
            return msg.Output(None, [], [msg.BytesReq(1, [msg.Range(s.source, s.offset, 64)])], msg.Wait())
        ops = []
        for n, line in enumerate(input.windows[0].data.rstrip(b"\\0").decode().splitlines()):
            at, length, name = line.split()
            ops.append(msg.AddOp(n, msg.SelfNode(), "entry", Span(s.source, s.offset + 64 + int(at), int(length)), PairMap([("index", n + 1), ("name", name)])))
        return msg.Output(None, ops, [], msg.Done(s.length))

raise SystemExit(sdk.serve(Table()))
"""


class Grammar(unittest.TestCase):
    def test_parts(self):
        file, gz, st = parse("file:///a/b%23c.gz#dat+gzip:/?id.index=1#ns+safetensors:/x%2Fy%ff?is.size=4&hint.a=b%26c")
        self.assertEqual((file.type, file.driver, file.name), ("file", "", b"/a/b#c.gz"))
        self.assertEqual((gz.type, gz.driver, gz.name, gz.ids()), ("dat", "gzip", b"", [("index", "1")]))
        self.assertEqual((st.type, st.driver, st.name), ("ns", "safetensors", b"x/y\xff"))
        self.assertEqual(st.filters, (("is.size", "4"), ("hint.a", "b&c")))

    def test_one_string_or_a_list(self):
        self.assertEqual(parse("a.gz#dat+gzip:/#ns+tar:/x"), parse(["a.gz", "dat+gzip:/", "ns+tar:/x"]))
        self.assertEqual(parse("a.gz#dat+gzip:/#ns+tar:/x"), parse(["a.gz", "dat+gzip:/#ns+tar:/x"]))

    def test_a_plain_first_part_has_no_escapes(self):
        self.assertEqual(parse("dir/a%20b?c")[0].name, b"dir/a%20b?c")

    def test_the_spellings_of_a_file_url(self):
        for url in ("file:/a", "file:///a", "file://localhost/a"):
            self.assertEqual(parse_part(url).name, b"/a", url)

    def test_a_part_of_a_disk(self):
        p = parse_part("dev+gpt:/?id.index=2&is.size=4")
        self.assertEqual((p.type, p.driver, p.name, p.ids()), ("dev", "gpt", b"", [("index", "2")]))

    def test_malformed(self):
        for bad in ("", "#ns+tar:/x", "ns+tar:/x", "a#b", "a#file:///b", "a#ns:/x", "a#ns+:/x", "a#http://b/", "a#ns+tar:x", "a#dat+gzip:/x",
                    "a#ns+tar:/x?size=3", "a#dat:/?x=1", "a#dev:/", "a#dev+gpt:/x", "a#dev+gpt:/?x=1", "file://host/a", "file:a", "file:///a?x=1", "a#ns+tar:/%", "a#ns+tar:/%g0", "a#ns+tar:/x?id.a=%ff"):
            with self.subTest(bad), self.assertRaises(UnipathError):
                parse(bad)


@unittest.skipUnless(has_plugins("tar"), "needs the release plugins")
class Paths(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="pparse-unipath-")
        cls.addClassCleanup(shutil.rmtree, cls.tmp, ignore_errors=True)
        registry()
        from tests.test_truncation import _REG

        cls.plugins = os.path.join(cls.tmp, "plugins")
        shutil.copytree(_REG["d"], cls.plugins)
        if has_plugins("safetensors_index"):
            shutil.copy(os.path.join(TARGET, "release", "libpparse_plugin_safetensors_index.so"), os.path.join(cls.plugins, "safetensors_index.so"))
        cls.set, failed = Discovery().add_directory(cls.plugins).scan().plugin_set()
        assert not failed, failed
        one, two = safetensors(a=b"AAAA", b=b"BB"), safetensors(c=b"CCC")
        ix = index(a="one.safetensors", b="one.safetensors", c="two.safetensors", gone="three.safetensors")
        files = {
            "one.safetensors": one,
            "two.safetensors": two,
            "m.safetensors.index.json": ix,
            "loop.safetensors.index.json": index(a="loop.safetensors.index.json"),
            "out.safetensors.index.json": index(a="../one.safetensors", b="/etc/passwd", c="x\\..\\y"),
            "plain.tar": tar(("d/one.safetensors", one), ("d/two.safetensors", two), ("same.json", b"[1]"), ("same.json", b"[2, 3]")),
            "model.tar.gz": gzip.compress(tar(("d/one.safetensors", one), ("d/two.safetensors", two), ("d/m.safetensors.index.json", ix)), mtime=0),
            "keys.json": b'{"a/b": {"~": [10, {"0": "zero"}]}, "s": "text", "e": {}}',
            "a#b%.json": b"[true, false, null]",
            "noise.bin": bytes(range(1, 200)),
        }
        for name, data in files.items():
            with open(os.path.join(cls.tmp, name), "wb") as f:
                f.write(data)
        with open(os.path.join(FIXTURES, "weights.tar.gz"), "rb") as f:
            whole = f.read()
        for cut in (5, 12, 60, 120, 160, len(whole) - 5):
            with open(os.path.join(cls.tmp, "cut%d.tar.gz" % cut), "wb") as f:
                f.write(whole[:cut])
        cls.cuts = [5, 12, 60, 120, 160, len(whole) - 5]

    def resolver(self):
        store, sources = Store(), SourceSet()
        self.addCleanup(sources.close)

        def open_file(path):
            sid = sources.add_file(store, path)
            return sid, sources.length(sid)

        return Resolver(Driver(store, self.set, sources, ScanPolicy(), Config()), open_file)

    def at(self, name):
        return os.path.join(self.tmp, name)

    def read(self, *chain):
        r = self.resolver()
        return b"".join(r.pieces(r.data(r.resolve(*chain))))

    def fails(self, message, *chain):
        with self.assertRaises(UnipathError) as e:
            self.resolver().node(*chain)
        self.assertIn(message, str(e.exception))

    # ---------- what is loaded ----------

    @needs("safetensors")
    def test_only_the_path_is_loaded(self):
        r = self.resolver()
        n = r.node(self.at("plain.tar"), "ns+tar:/d/one.safetensors", "ns+safetensors:/a")
        self.assertEqual(r.store.node(n).kind, "tensor")
        ran = [r.store.node(c) for root in r.store.roots() for c in self.everything(r.store, root) if r.store.thunk(c) is not None and r.driver.run_state(c) != "idle"]
        self.assertEqual([v.parser.id for v in ran], ["tar", "safetensors", "json"])
        self.assertTrue(all(v.span.offset < 2048 for v in ran if v.parser.id != "tar"), "something of the second entry was loaded")

    def everything(self, store, n):
        yield n
        for c in store.children(n):
            yield from self.everything(store, c)

    @needs("safetensors")
    def test_a_second_path_uses_the_tree_of_the_first(self):
        r = self.resolver()
        first = r.node(self.at("plain.tar"), "ns+tar:/d/one.safetensors", "ns+safetensors:/a")
        count = r.store.node_count()
        self.assertEqual(r.node(self.at("plain.tar"), "ns+tar:/d/one.safetensors", "ns+safetensors:/a"), first)
        r.node(self.at("plain.tar"), "ns+tar:/d/one.safetensors", "ns+safetensors:/b")
        with self.assertRaises(UnipathError):
            r.node(self.at("plain.tar"), "ns+tar:/d/one.safetensors", "ns+safetensors:/none")
        self.assertEqual((r.store.node_count(), len(r.store.sources)), (count, 1))

    @needs("pytorch")
    def test_a_parser_the_tree_did_not_use_is_opened_once(self):
        r = self.resolver()
        for _ in range(3):
            r.node(os.path.join(FIXTURES, "torch.pt"), "ns+pytorch:/torch/data.pkl", "ns+pickle:/weight")
        self.assertEqual(len(r.store.roots()), 2)

    def test_a_handle_loads_the_rest(self):
        h = self.resolver().get(self.at("keys.json"), "ns+json:/a~1b")
        self.assertEqual((h.keys(), h.value("~", 1, "0")), (["~"], "zero"))

    def test_the_policy_is_put_back(self):
        r = self.resolver()
        r.driver.policy.depth = 7
        r.node(self.at("keys.json"), "ns+json:/s")
        with self.assertRaises(UnipathError):
            r.node(self.at("keys.json"), "ns+json:/none")
        self.assertEqual(r.driver.policy.depth, 7)

    # ---------- names ----------

    def test_keys_and_positions(self):
        r = self.resolver()
        value = lambda p: r.store.node(r.node(self.at("keys.json"), p)).value  # noqa: E731
        self.assertEqual(value("ns+json:/a~1b/~0/0"), 10)
        self.assertEqual(value("ns+json:/a~1b/~0/1/0"), "zero")
        self.assertEqual(value("ns+json:/s"), "text")
        for bad in ("a", "a~1b/~0/2", "a~1b/~0/00", "a~1b/~0/-1", "s/x", "e/x", "a~1b/"):
            self.fails("nothing is named", self.at("keys.json"), "ns+json:/" + bad)

    def test_the_last_of_two_entries_with_one_name(self):
        path = self.at("plain.tar")
        self.assertEqual(self.read(path, "ns+tar:/same.json"), b"[2, 3]")
        self.assertEqual(self.read(path, "ns+tar:/same.json?id.occurrence=1"), b"[1]")
        self.assertEqual(self.read(path, "ns+tar:/same.json?id.size=3"), b"[1]")
        for bad in ("0", "3", "first"):
            self.fails("id.occurrence is", path, "ns+tar:/same.json?id.occurrence=" + bad)
        self.fails("none of the 2 named", path, "ns+tar:/same.json?id.size=4")

    def test_a_file_name_with_marks_in_it(self):
        self.assertEqual(self.read("file://" + self.tmp + "/a%23b%25.json", "ns+json:/"), b"[true, false, null]")

    # ---------- companions ----------

    @needs("safetensors_index")
    def test_an_index_leads_to_the_tensor_in_its_shard(self):
        for name, want in (("a", b"AAAA"), ("b", b"BB"), ("c", b"CCC")):
            self.assertEqual(self.read(self.at("m.safetensors.index.json"), "ns+safetensors-index:/" + name), want)

    @needs("safetensors_index")
    def test_an_index_and_its_shards_in_one_archive(self):
        chain = (self.at("model.tar.gz"), "dat+gzip:/", "ns+tar:/d/m.safetensors.index.json", "ns+safetensors-index:/c")
        self.assertEqual(self.read(*chain), b"CCC")
        with self.assertRaises(UnipathError) as e:
            self.resolver().node(*chain[:3], "ns+safetensors-index:/gone")
        self.assertIn('nothing is named "d/three.safetensors"', str(e.exception))

    @needs("safetensors_index")
    def test_a_reference_stays_in_its_directory(self):
        for name in "abc":
            self.fails("not a file beside this one", self.at("out.safetensors.index.json"), "ns+safetensors-index:/" + name)

    @needs("safetensors_index")
    def test_references_that_go_round(self):
        self.fails("more than 8 references", self.at("loop.safetensors.index.json"), "ns+safetensors-index:/a")

    # ---------- checks ----------

    @needs("safetensors")
    def test_sizes_and_hashes(self):
        crc = "%08x" % zlib.crc32(b"AAAA")
        path = (self.at("one.safetensors"),)
        for good in ("is.size=4", "is.hash=crc32:" + crc, "is.hash=crc32:4:0:%s,crc32:2:1:%08x" % (crc, zlib.crc32(b"AA"))):
            self.assertEqual(self.read(*path, "ns+safetensors:/a?" + good), b"AAAA")
        for bad, message in (("is.size=5", "it has 4 bytes"), ("is.hash=crc32:00000000", "does not match"), ("is.hash=crc32:5::0", "covers more"), ("is.hash=x", "algorithm:length"), ("is.hash=crc32:x::0", "algorithm:length")):
            self.fails(message, *path, "ns+safetensors:/a?" + bad)

    @needs("safetensors")
    def test_what_is_not_checked_is_reported(self):
        r = self.resolver()
        r.node(self.at("one.safetensors"), "ns+safetensors:/a?is.mtime=1&is.hash=md5:00&hint.x=1")
        self.assertEqual(r.unchecked, ["is.mtime", "is.hash=md5"])

    def test_variants(self):
        """`is.variant`: a word, or a field and its value; what the node does not say is not checked."""

        def look(node, want):
            path = os.path.join(self.tmp, "variant.json")
            with open(path, "w") as f:
                json.dump(node, f)
            r = self.resolver()
            r.node(path, "ns+json:/?is.variant=" + want)
            return r.unchecked

        value = r"is.variant is %s, but it is %s"
        kept = Store.node
        self.addCleanup(setattr, Store, "node", kept)
        says = lambda v: setattr(Store, "node", lambda *a: dataclasses.replace(kept(*a), value=v))  # noqa: E731
        for said, good, bad in (
            ({"variant": "v3", "v": 9}, {"v3"}, {"v2": "v3", "v-9": "v3"}),
            ({"protocol": 4}, {"protocol-4"}, {"protocol-5": "protocol-4", "protocol-04": "protocol-4", "protocol": "protocol-4"}),
            ({"dtype": "a-b"}, {"dtype-a-b"}, {"dtype-a": "dtype-a-b"}),
        ):
            says(cbor.PairMap(list(said.items())))
            for want in good:
                self.assertEqual(look(said, want), [])
            for want, have in bad.items():
                with self.assertRaisesRegex(UnipathError, value % (want, have)):
                    look(said, want)
        for said in (cbor.PairMap([("x", 1)]), cbor.PairMap([("protocol", True)]), None, [1]):
            says(said)
            self.assertEqual(look({}, "protocol-1"), ["is.variant"])

    # ---------- both hosts ----------

    def disk(self):
        """A toy table of partitions: its plugin is a program, so that both hosts run the same one."""
        with open(self.at("table.py"), "w") as f:
            f.write(TABLE)
        with open(os.path.join(self.plugins, "toytable.pparse-rpc"), "w") as f:
            f.write("exec %s\narg %s\nenv PYTHONPATH=%s\n" % (sys.executable, self.at("table.py"), PYPATH))
        with open(self.at("disk.toytable"), "wb") as f:
            f.write(b"4 5 root\n9 3 data\n9 3 data\n".ljust(64, b"\0") + b"....[1,2]{}\n")
        disk = self.at("disk.toytable") + "#dev+toytable:/"
        return [disk, disk + "?is.size=76", disk + "?id.index=1", disk + "?id.index=1#ns+json:/1", disk + "?id.index=1&id.name=root&is.size=5", disk + "?id.name=data",
                disk + "?id.name=data&id.index=3#ns+json:/", disk + "?id.index=9", disk + "?id.index=1&is.size=6", self.at("disk.toytable") + "#dev+none:/", self.at("disk.toytable") + "#ns+toytable:/"]

    def test_a_part_of_a_disk(self):
        out = {}
        rust = rust_binary()
        for path in self.disk():
            for host in [[sys.executable, "-m", "thirdparty.pparse"]] + ([[rust]] if rust else []):
                r = subprocess.run(host + ["get", path, "--plugins", self.plugins, "--bytes"], capture_output=True, env=dict(os.environ, PYTHONPATH=PYPATH))
                out.setdefault(path.partition("#")[2], []).append((r.returncode, r.stdout, r.stderr.decode()))
        for path, r in out.items():
            self.assertEqual(r[0], r[-1], path)
        said = [(r[0][0], r[0][1]) if r[0][0] == 0 else r[0][2].strip().rpartition(": ")[2] for r in out.values()]
        whole = b"4 5 root\n9 3 data\n9 3 data\n".ljust(64, b"\0") + b"....[1,2]{}\n"
        self.assertEqual(said[:3] + said[4:], [
            (0, whole), (0, whole), (0, b"[1,2]"), (0, b"[1,2]"), "2 parts fit the id. keys", (0, b"{}\n"), "nothing in it fits the id. keys",
            "is.size is 6, but it has 5 bytes", "no plugin provides dev+none", "no plugin provides ns+toytable",
        ])  # fmt: skip

    def test_a_mark_far_from_the_start(self):
        """65,536 bytes are looked at, in a file and in an entry (spec/disks.md, "Identification far from the start")."""
        self.disk()
        near = b"1 2 a".ljust(65528, b"\0") + b"TOYTABLE"
        files = {"near": near, "far": b"\0" + near, "short": near[:-1], "in.tar": tar(("near", near), ("far", b"\0" + near))}
        for name, data in files.items():
            with open(self.at(name + ".img" if "." not in name else name), "wb") as f:
                f.write(data)
        rust, seen = rust_binary(), []
        paths = [self.at("near.img"), self.at("far.img"), self.at("short.img"), self.at("in.tar") + "#ns+tar:/near#dev+toytable:/?id.index=1", self.at("in.tar")]
        jobs = [host + [("get" if "#" in p else "parse"), p, "--plugins", self.plugins] for p in paths for host in [[sys.executable, "-m", "thirdparty.pparse"]] + ([[rust]] if rust else [])]
        with ThreadPoolExecutor(4) as pool:
            out = list(pool.map(lambda j: subprocess.run(j, capture_output=True, env=dict(os.environ, PYTHONPATH=PYPATH)), jobs))
        step = len(jobs) // len(paths)
        for i in range(0, len(jobs), step):
            a, b = out[i], out[i + step - 1]
            self.assertEqual((a.returncode, a.stdout, a.stderr), (b.returncode, b.stdout, b.stderr), jobs[i])
            seen.append((a.returncode, a.stdout.count(b'["index", 1]')))
        self.assertEqual(seen, [(0, 1), (2, 0), (2, 0), (0, 1), (0, 1)], [o.stderr for o in out])

    def cases(self):
        fx = lambda n: os.path.join(FIXTURES, n)  # noqa: E731
        fixed = "".join("%02x" % b for b in __import__("hashlib").sha256(cbor.encode(None)).digest())
        version = self.set.version("safetensors") if has_plugins("safetensors") else None
        out = [
            fx("weights.tar.gz") + "#dat+gzip:/#ns+tar:/model.safetensors#ns+safetensors:/a",
            fx("weights.tar.gz") + "#dat+gzip:/",
            fx("weights.tar.gz") + "#dat+gzip:/#ns+tar:/model.safetensors#ns+safetensors:/none",
            fx("torch.pt") + "#ns+pytorch:/weight",
            fx("torch.pt") + "#ns+zip:/torch/data.pkl#ns+pickle:/weight/1/2/0",
            fx("torch-legacy.pt") + "#ns+pytorch:/weight",
            fx("tiny.tflite") + "#ns+tflite:/operator_codes/1/custom_code",
            fx("metadata.tflite"),
            fx("multi.gz") + "#dat+gzip:/",
            fx("multi.gz") + "#dat+gzip:/?id.index=1",
            fx("sample.npz") + "#ns+zip:/a.npy?is.size=136&is.mtime=3",
            fx("sample.npz") + "#ns+zip:/a.npy?is.variant=method-0",
            fx("sample.npz") + "#ns+zip:/a.npy?is.variant=method-8",
            fx("sample.npz") + "#ns+zip:/a.npy?is.variant=none",
            fx("multi.gz") + "#dat+gzip:/?is.variant=x",
            fx("model.safetensors") + "#dat+slice:/?offset=8&length=107#ns+json:/a/dtype",
            fx("model.safetensors") + "#dat+slice:/?offset=8&length=1000",
            fx("model.safetensors") + "#ns+pparse:/0?id.parser=safetensors&id.pversion=%s&id.fixed=%s" % (version, fixed),
            fx("model.safetensors") + "#ns+pparse:/99?id.parser=safetensors&id.pversion=%s" % version,
            fx("gnu.tar") + "#dat+gzip:/",
            fx("gnu.tar") + "#ns+none:/x",
            self.at("none") + "#ns+tar:/x",
            self.at("noise.bin"),
            self.at("noise.bin") + "#dat:/?is.size=199",
            "file://" + self.tmp + "/a%23b%25.json#ns+json:/2",
            self.at("model.tar.gz") + "#dat+gzip:/#ns+tar:/d/m.safetensors.index.json#ns+safetensors-index:/c",
            self.at("model.tar.gz") + "#dat+gzip:/#ns+tar:/d/m.safetensors.index.json#ns+safetensors-index:/gone",
            self.at("m.safetensors.index.json") + "#ns+safetensors-index:/c?id.shard=file://" + self.at("two.safetensors"),
            self.at("loop.safetensors.index.json") + "#ns+safetensors-index:/a",
            self.at("out.safetensors.index.json") + "#ns+safetensors-index:/c",
            self.at("plain.tar") + "#ns+tar:/same.json?id.occurrence=1",
            self.at("plain.tar") + "#ns+tar:/same.json?id.occurrence=9",
            self.at("keys.json") + "#ns+json:/a~1b/~0/1/0?id.x=1",
            "ns+tar:/x",
        ]
        for cut in self.cuts:
            out.append(self.at("cut%d.tar.gz" % cut) + "#dat+gzip:/#ns+tar:/model.safetensors#ns+safetensors:/a")
        # Without the plugins for models, what does not need them.
        return out if has_plugins("safetensors_index", "pytorch") else [p for p in out if not re.search("safetensors:|safetensors-index:|pytorch:|parser=safetensors|torch", p)]

    @needs("gguf")
    def test_numbered_parts(self):
        self.numbered_parts()

    def numbered_parts(self):
        sys.path.insert(0, os.path.join(FIXTURES, "generators"))
        from gguf import SPLIT, gguf

        d = os.path.join(self.tmp, "parts")
        os.makedirs(d, exist_ok=True)
        for no in (1, 2, 3):
            shutil.copy(os.path.join(FIXTURES, "split-%05d-of-00003.gguf" % no), d)
        with open(os.path.join(d, "gone-00001-of-00004.gguf"), "wb") as f:
            f.write(gguf(SPLIT(0, 4, 1), [("t", [1], 0)]))
        with open(os.path.join(d, "gone-00003-of-00004.gguf"), "wb") as f:
            f.write(gguf(SPLIT(0, 4, 1), [("u", [1], 0)]))  # says it is the first
        with open(os.path.join(d, "named-00001-of-00002.gguf"), "wb") as f:
            f.write(gguf([], [("t", [1], 0)]))
        with open(os.path.join(d, "all.tar"), "wb") as f:
            f.write(tar(*(("m/split-%05d-of-00003.gguf" % n, fixture("split-%05d-of-00003.gguf" % n)) for n in (1, 2, 3))))
        first, last = (os.path.join(d, "split-0000%d-of-00003.gguf#ns+gguf:/" % n) for n in (1, 3))
        inside = os.path.join(d, "all.tar#ns+tar:/m/split-00002-of-00003.gguf#ns+gguf:/")
        r = self.resolver()
        for path, want in (
            (first + "a", b"\1" * 16), (first + "b", b"\2" * 16), (first + "c", b"\1" * 6), (last + "a", b"\1" * 16), (last + "c", b"\1" * 6),
            (first + "c?id.part=3", b"\1" * 6), (inside + "c", b"\1" * 6), (inside + "b", b"\2" * 16),
        ):
            with self.subTest(path):
                self.assertEqual(b"".join(r.pieces(r.data(r.resolve(path)))), want)
        self.assertEqual(r.store.node(r.node(last + "general.architecture")).value.pairs[2][1], "llama")
        self.assertEqual(r.store.node(r.node(first + "split.no?id.part=2")).value.pairs[2][1], 1)
        self.assertEqual(r.node(first + "?id.part=1"), r.node(first))
        gone, named = os.path.join(d, "gone-00001-of-00004.gguf#ns+gguf:/"), os.path.join(d, "named-00001-of-00002.gguf#ns+gguf:/")
        for path, says in (
            (first + "x", 'nothing is named "x" in any of the 3 parts'), (first + "a?id.part=3", 'nothing is named "a" in part 3'),
            (first + "a?id.part=4", "id.part is a number from 1 to 3 here"), (first + "?id.name=a", "id.name has nothing to choose here"),
            (gone + "u", 'nothing is named "u"; part 2 of 4 cannot be read: No such file or directory (and 2 more)'),
            (gone + "u?id.part=3", 'part 3 of 4 cannot be read: "gone-00003-of-00004.gguf" does not say that it is this part'),
            (named + "u", 'nothing is named "u"'), (named + "t?id.part=1", "the file is not one of several parts"),
        ):
            with self.subTest(path), self.assertRaises(UnipathError) as e:
                r.resolve(path)
            self.assertIn(says, e.exception.message)
        return [first + x for x in ("a", "c", "x", "?id.part=2", "a?id.part=3", "?id.part=9")] + [inside + "c", gone + "u", gone + "u?id.part=3", named + "u"]

    def test_both_hosts_give_the_same(self):
        rust = rust_binary()
        if rust is None:
            self.skipTest("the Rust host cannot be built here")
        env = dict(os.environ, PYTHONPATH=PYPATH)

        def run(job):
            host, path, mode = job
            r = subprocess.run(host + ["get", path, "--plugins", self.plugins] + mode, capture_output=True, env=env)
            return r.returncode, r.stdout, r.stderr

        modes = ([], ["--dump", "bin"], ["--bytes"], ["--budget", "1", "--fresh-contexts", "--dump", "bin"])
        jobs = [(host, path, mode) for path in self.cases() + (self.numbered_parts() if has_plugins("gguf") else []) for mode in modes for host in ([rust], [sys.executable, "-m", "thirdparty.pparse"])]
        codes = set()
        with ThreadPoolExecutor(4) as pool:
            results = list(pool.map(run, jobs))
        for i in range(0, len(jobs), 2):
            with self.subTest(path=jobs[i][1], mode=jobs[i][2]):
                self.assertEqual(results[i], results[i + 1])
                self.assertIn(results[i][0], (0, 1, 2), results[i])
                codes.add(results[i][0])
        for i in range(0, len(jobs), 8):  # the budget and fresh contexts do not change the store
            with self.subTest(path=jobs[i][1]):
                self.assertEqual(results[i + 2], results[i + 6])
        self.assertTrue({0, 2} <= codes)


if __name__ == "__main__":
    unittest.main()
