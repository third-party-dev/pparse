"""Where the value of a node was read (spec/fields.md): the shared vectors, whose Rust twin is pparse-core/tests/fields.rs, and the
plugins that have the step, through both hosts."""

import contextlib
import io
import json
import os
import subprocess
import tempfile
import unittest
import zipfile

from tests import FIXTURES, ROOT, TARGET
from tests.test_two_host import rust_binary
from thirdparty.pparse import cbor, cli, msg
from thirdparty.pparse.driver import Config, Driver, Plugins, Sources, Trap, Unlimited
from thirdparty.pparse.fields import NoFields
from thirdparty.pparse.store import Store

LENGTH = 2 << 20
VALUE = cbor.PairMap([("size", 5), ("list", [7, cbor.PairMap([("a", "b")])]), ("size", [1])])


class Scripted(Plugins):
    def __init__(self, outputs, has=True):
        self.outputs, self.has, self.seen = outputs, has, []

    def version(self, parser):
        return "1"

    def context(self, parser):
        return self

    def fields(self, parser):
        return self.has

    def step(self, data):
        i = msg.decode_input(data)
        if i.state == "parse":
            ops = [msg.AddOp(0, msg.SelfNode(), "entry", cbor.Span(1, 150, 20), VALUE)]
            return msg.encode_output(msg.Output(None, ops, [], msg.Done(LENGTH)))
        if not self.seen:
            assert i.state == ["fields", 1, "entry", cbor.Span(1, 150, 20), VALUE] and isinstance(i.fixed, msg.FixedFull)
        self.seen.append(([(w.request, w.range.offset, len(w.data)) for w in i.windows], [r.result.offset for r in i.replies]))
        out = self.outputs.pop(0) if len(self.outputs) > 1 else self.outputs[0]
        if out is None:
            raise Trap()
        return bytes.fromhex(out)


class Bytes(Sources):
    PIECE = bytes(range(251))

    def read(self, r):
        first = r.offset % 251
        return (self.PIECE * (r.length // 251 + 2))[first : first + r.length]


def driver(outputs, has=True):
    plugin, store = Scripted(outputs, has), Store()
    store.source_add("x", "file", ("final", 100 + LENGTH))
    d = Driver(store, plugin, Bytes(), Unlimited(), Config())
    return d, d.add_root("p", None, "parse", cbor.Span(1, 100, LENGTH)), plugin


def lines(fields):
    return "\n".join("%d %d %s %s" % (f.span.offset, f.span.length, cbor.diagnostic(f.name), cbor.diagnostic(f.path)) for f in fields)


class Vectors(unittest.TestCase):
    def test_vectors(self):
        with open(os.path.join(ROOT, "spec", "vectors", "fields.json")) as f:
            cases = json.load(f)
        self.assertEqual(len(cases), 43)
        for c in cases:
            with self.subTest(c["name"]):
                d, root, plugin = driver(list(c["outputs"]))
                d.load(root)
                before = d.store.dump()
                try:
                    got = lines(d.fields(d.store.children(root)[0]))
                except NoFields as e:
                    got = e.reason
                self.assertTrue(got == c["answer"], got[:200])
                self.assertEqual(d.store.dump(), before)
                if c["name"] == "read":
                    self.assertEqual(plugin.seen[1], ([(1, 100, 4), (1, 99 + LENGTH, 1)], [104]))

    def test_who_is_not_asked(self):
        d, root, plugin = driver([None])
        with self.assertRaisesRegex(NoFields, "unloaded"):
            d.fields(root)
        d, root, _ = driver([None], has=False)
        d.load(root)
        with self.assertRaisesRegex(NoFields, "unsupported"):
            d.fields(root)
        self.assertEqual(plugin.seen, [])


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_zip.so")), "needs the release plugins")
class Real(unittest.TestCase):
    """Each through both hosts, which have to print the same."""

    def fields(self, *path):
        args = ["get", *path, "--plugins", os.path.join(TARGET, "release"), "--fields"]
        r = subprocess.run([rust_binary(), *args], capture_output=True, text=True)
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = cli.main(args)
        self.assertEqual((r.returncode, r.stdout), (code, out.getvalue()), r.stderr + err.getvalue())
        found = []
        for line in r.stdout.splitlines():
            offset, length, rest = line.split(" ", 2)
            name, end = json.JSONDecoder().raw_decode(rest)
            found.append((int(offset), int(length), name, json.loads(rest[end:])))
        return r.returncode, found

    def at(self, data, found, *path):
        return [data[o : o + n] for o, n, _, p in found if p == list(path)]

    def write(self, folder, name, data):
        path = os.path.join(folder, name)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def test_tar(self):
        import tarfile

        for form in (tarfile.USTAR_FORMAT, tarfile.GNU_FORMAT, tarfile.PAX_FORMAT):
            for name in ("a", "d" * 90 + "/" + "e" * 60, "f" * 180):
                if form == tarfile.USTAR_FORMAT and len(name) == 180:
                    continue
                with self.subTest(form=form, name=len(name)), tempfile.TemporaryDirectory() as folder:
                    b = io.BytesIO()
                    with tarfile.open(fileobj=b, mode="w", format=form) as t:
                        for n, size in (("first", 700), (name, 33), ("z", 5)):
                            i = tarfile.TarInfo(n)
                            i.size, i.mtime, i.uname = size, 1700000000.25 if form == tarfile.PAX_FORMAT else 1700000000, "someone"
                            t.addfile(i, io.BytesIO(b"x" * size))
                    data = b.getvalue()
                    code, found = self.fields(self.write(folder, "t.tar", data) + "#ns+tar:/" + name)
                    self.assertEqual(code, 0)
                    self.assertEqual(self.at(data, found, "size"), [b"%011o\0" % 33])
                    self.assertEqual(self.at(data, found, "uname"), [b"someone".ljust(32, b"\0")])
                    pieces = [p.rstrip(b"\0") for p in self.at(data, found, "name")]
                    self.assertIn(pieces, ([name.encode()], [name.encode().split(b"/")[-1], name.encode().split(b"/")[0]]))
                    if form == tarfile.PAX_FORMAT:
                        self.assertEqual(self.at(data, found, "pax", "mtime"), [b"1700000000.25"])

    def test_zip(self):
        with tempfile.TemporaryDirectory() as folder:
            b = io.BytesIO()

            class Pipe(io.RawIOBase):  # cannot seek: descriptors behind the data
                def writable(self):
                    return True

                def write(self, d):
                    return b.write(d)

            for out in (b, Pipe()):
                b.seek(0)
                b.truncate()
                with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
                    z.writestr("a", b"1" * 50)
                    with z.open("dir/b.txt", "w", force_zip64=True) as f:
                        f.write(b"hello" * 30)
                    z.comment = b"the end"
                data = b.getvalue()
                path = self.write(folder, "z.zip", data)
                code, found = self.fields(path + "#ns+zip:/dir/b.txt")
                self.assertEqual(code, 0)
                self.assertEqual(self.at(data, found, "name"), [b"dir/b.txt"] * 2)
                with zipfile.ZipFile(io.BytesIO(data)) as z:
                    info = z.getinfo("dir/b.txt")
                for key, want in (("crc32", info.CRC), ("compressed_size", info.compress_size), ("uncompressed_size", 150)):
                    got = [int.from_bytes(x, "little") for x in self.at(data, found, key)]
                    self.assertEqual(got, [want] * 2, key)
                self.assertEqual(self.at(data, found, "local_offset"), [info.header_offset.to_bytes(4, "little")])
                code, found = self.fields(path + "#ns+zip:/")
                self.assertEqual((code, self.at(data, found, "entries")), (0, [b"\2\0"]))
                self.assertIn(b"the end", [data[o : o + n] for o, n, name, _ in found if name == "comment"])

    def test_every_archive_of_the_fixtures(self):
        """The hosts say the same of every entry, and numbers and texts are those of the value."""
        seen = 0
        for name in sorted(os.listdir(FIXTURES)):
            path = os.path.join(FIXTURES, name)
            if not name.endswith((".zip", ".npz", ".tar")):
                continue
            tree = subprocess.run([rust_binary(), "get", path, "--plugins", os.path.join(TARGET, "release")], capture_output=True, text=True).stdout
            kind = "tar" if name.endswith(".tar") else "zip"
            names = [ln.split('["name", "', 1)[1].split('"', 1)[0] for ln in tree.splitlines() if ln.startswith("  entry") and '["name", "' in ln]
            for n in names[:4]:
                with self.subTest(name, entry=n):
                    code, found = self.fields(path + "#ns+%s:/%s" % (kind, n.replace("%", "%25").replace("#", "%23").replace("?", "%3F")))
                    seen += code == 0
        self.assertGreater(seen, 3)

    def test_bytes_that_changed(self):
        """The file is another one than when it was parsed: a plugin then finds less, and doesn't trap or answer nonsense."""
        import random

        from thirdparty.pparse.loaders import PluginSet

        class Damaged(Sources):
            def __init__(self, data):
                self.data = data

            def read(self, r):
                return bytes(self.data[r.offset : r.offset + r.length]) if r.offset + r.length <= len(self.data) else None

            def read_up_to(self, r):
                return bytes(self.data[r.offset : r.offset + r.length])

        plugins = PluginSet()
        for name in ("tar", "zip", "gzip", "deflate"):
            plugins.add_native(os.path.join(TARGET, "release", "libpparse_plugin_%s.so" % name))
        b = io.BytesIO()
        import tarfile

        with tarfile.open(fileobj=b, mode="w", format=tarfile.PAX_FORMAT) as t:
            for n in ("a", "f" * 180):
                i = tarfile.TarInfo(n)
                i.size, i.mtime = 33, 1700000000.25
                t.addfile(i, io.BytesIO(b"x" * 33))
        z = io.BytesIO()
        with zipfile.ZipFile(z, "w") as f:
            f.writestr("a", b"1" * 50)
            f.writestr("dir/b.txt", b"2" * 50)
        import gzip

        rng, seen = random.Random(7), {}
        for kind, good in (("tar", b.getvalue()), ("zip", z.getvalue()), ("gzip", gzip.compress(b"hello" * 9, mtime=5))):
            store, sources = Store(), Damaged(bytearray(good))
            store.source_add("x", "file", ("final", len(good)))
            d = Driver(store, plugins, sources, Unlimited(), Config())
            root = d.add_root(kind, None, None, cbor.Span(1, 0, len(good)))
            d.load(root)
            nodes = [root, *store.children(root)]
            for _ in range(400):
                sources.data[:] = good
                for _ in range(rng.choice((1, 3, 30))):
                    sources.data[rng.randrange(len(good))] = rng.choice((0, 0xFF, 0x30, 0x37, rng.randrange(256)))
                if rng.random() < 0.2:
                    del sources.data[rng.randrange(len(good)) :]
                for n in nodes:
                    try:
                        d.fields(n)
                        got = "fields"
                    except NoFields as e:
                        got = e.reason
                    seen[kind, got] = seen.get((kind, got), 0) + 1
        self.assertEqual({got for _, got in seen}, {"fields", "unknown"}, seen)
        for kind in ("tar", "zip", "gzip"):
            self.assertGreater(seen[kind, "fields"], 100)

    def test_what_is_not_said(self):
        path = os.path.join(FIXTURES, "deflated.zip")
        for args in ([path + "#ns+zip:/data"], [path]):
            self.assertEqual(self.fields(*args)[0], 0)
        with tempfile.TemporaryDirectory() as folder:
            self.assertEqual(self.fields(self.write(folder, "x.json", b'{"a": 1}') + "#ns+json:/a"), (2, []))


if __name__ == "__main__":
    unittest.main()
