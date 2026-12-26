"""The numpy plugin and the zip plugin's npz profile, against numpy itself (skipped without it), and headers that
numpy would not write."""

import io
import os
import tempfile
import unittest

from tests import FIXTURES, TARGET
from tests.stores import errors, fields, parse, text

try:
    import numpy as np
except ImportError:
    np = None


def npy(text, payload=b"", version=(1, 0), length=None):
    raw = text.encode("latin1" if version[0] < 3 else "utf-8")
    raw += b"\n"
    return b"\x93NUMPY" + bytes(version) + (len(raw) if length is None else length).to_bytes(2 if version[0] == 1 else 4, "little") + raw + payload


def head(descr="'<i4'", order="False", shape="(2,)"):
    return "{'descr': %s, 'fortran_order': %s, 'shape': %s, }" % (descr, order, shape)


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_numpy.so")), "needs the release plugins")
class Numpy(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)

    def open(self, data, parser="numpy"):
        path = os.path.join(self.tmp.name, "t.npy")
        with open(path, "wb") as f:
            f.write(data)
        store, root, sources = parse(path, parser)
        self.addCleanup(sources.close)
        return store, root, sources

    def tensor(self, data):
        store, root, _ = self.open(data)
        self.assertEqual(errors(store, root), [])
        (n,) = store.children(root)
        return fields(store, n), store.node(n).span, store.node(root).span

    def test_the_fixtures(self):
        for name, want, start in (("matrix.npy", ("F32", ">f4", [2, 3], True, 4, 24), 128), ("records.npy", ("STRUCT", None, [2], False, 32, 64), 192)):
            store, root, _ = parse(os.path.join(FIXTURES, name), "numpy")
            (n,) = store.children(root)
            v, span = fields(store, n), store.node(n).span
            self.assertEqual((v["dtype"], v["shape"], v["fortran_order"], v["itemsize"], v["nbytes"]), want[:1] + want[2:])
            self.assertEqual((span.offset, span.length), (start, want[-1]))
        self.assertEqual(v["descr"], [["id", "<u2"], ["", "|V6"], ["λ", [["x", "<f8", [2]], ["when", "<M8[ns]"]]]])

    def test_objects_are_a_pickle_that_is_not_run(self):
        store, root, _ = parse(os.path.join(FIXTURES, "objects.npy"), "numpy")
        tensor, objects = store.children(root)
        v = fields(store, tensor)
        self.assertEqual((v["dtype"], v["shape"], v["nbytes"], store.node(tensor).span), ("OBJECT", [4], None, None))
        self.assertEqual((store.node(objects).kind, store.node(objects).parser.id, errors(store, root)), ("objects", "pickle", []))
        todo, seen = [objects], []
        for n in todo:
            seen.append(text(store.node(n).value))
            todo.extend(store.children(n))
        self.assertTrue({"two", "k", 2.5} <= {x for x in seen if isinstance(x, (str, float))}, seen)

    @unittest.skipIf(np is None, "needs numpy")
    def test_numpy_writes_what_the_parser_reads(self):
        arrays = [np.zeros((), "<f8"), np.zeros((0, 3), "|u1"), np.arange(4, dtype=">c16"), np.array(["ab", "c"]), np.array([b"abc"]),
                  np.zeros(3, "<M8[ms]"), np.zeros(2, "<f2"), np.zeros(5, "?"), np.zeros((2, 2), "V3"), np.zeros(1, [("a", "<i4"), ("b", "S5", (2, 2))]),
                  np.zeros(1, [(("title", "a"), "<i8")]), np.zeros(1, [("n%d" % i, "<f4") for i in range(4000)])]
        for a in arrays:
            for version in ((1, 0), (2, 0), (3, 0)):
                out = io.BytesIO()
                try:
                    np.lib.format.write_array(out, a, version=version)
                except ValueError:
                    continue  # the header does not fit version 1
                with self.subTest(dtype=str(a.dtype)[:40], version=version):
                    v, span, root = self.tensor(out.getvalue())
                    self.assertEqual((tuple(v["shape"]), v["itemsize"], v["nbytes"]), (a.shape, a.dtype.itemsize, a.nbytes))
                    self.assertEqual(out.getvalue()[span.offset :], a.tobytes())
                    self.assertEqual(root.length, len(out.getvalue()))

    @unittest.skipIf(np is None, "needs numpy")
    def test_the_files_numpy_ships_for_its_own_tests(self):
        data = os.path.join(os.path.dirname(np.__file__), "lib", "tests", "data")
        names = [n for n in ("py2-np0-objarr.npy", "py2-objarr.npy", "py3-objarr.npy", "python3.npy", "win64python2.npy") if os.path.exists(os.path.join(data, n))]
        if not names:
            self.skipTest("numpy was installed without them")
        for name in names:
            with self.subTest(name):
                path = os.path.join(data, name)
                store, root, _ = parse(path, "numpy")
                self.assertEqual(errors(store, root), [])
                with open(path, "rb") as f:
                    np.lib.format.read_magic(f)
                    shape, order, dtype = np.lib.format.read_array_header_1_0(f)
                    start = f.tell()
                v = fields(store, next(iter(store.children(root))))
                self.assertEqual((tuple(v["shape"]), v["fortran_order"], v["dtype"] == "OBJECT"), (shape, order, dtype.hasobject))
                self.assertEqual(fields(store, root)["data_offset"], start)
        for name in ("py2-objarr.npz", "py3-objarr.npz"):
            store, root, _ = parse(os.path.join(data, name), "zip")
            found = [store.node(n).parser.id for e in store.children(root) for d in store.children(e) for n in store.children(d)]
            self.assertEqual(found, ["numpy"] * store.child_count(root))

    def test_headers_numpy_would_not_write(self):
        dictionary = "the header is not the dictionary numpy writes"
        bad_type = "the description of the type is not valid"
        cases = [(head(shape=s), dictionary) for s in ("(2)", "[2]", "2", "(-1,)", "(2,,)", "(9223372036854775808,)", "(True,)", "(" + "1," * 65 + ")", "__import__('os')")]
        cases += [(t, dictionary) for t in (" ", "{}", "{'descr': '<i4', 'shape': (2,)}", head() + "x", head()[:-1], head() + head(), head(order="0"), head("'<i4' '<i4'"), head("'\\N{DASH}'"),
                                            head().replace("}", "'descr': '<i4'}"), head().replace("}", "'more': 1}"), head("(" * 40 + ")" * 40))]
        cases += [(head(d), bad_type) for d in ("3", "None", "[1]", "[('a',)]", "[(1, '<i4')]", "[('a', '<i4', 2)]", "('<i4', (2,))", "[('a', '<V9223372036854775807'), ('b', '<i4')]")]
        cases += [(head(shape="(4611686018427387904, 4)"), "the array is too large"), (head(shape="(2305843009213693951,)"), "the array is too large")]
        for text, message in cases:
            with self.subTest(text[:70]):
                store, root, _ = self.open(npy(text, bytes(8)))
                self.assertEqual(errors(store, root), [("malformed", message)])
        for data, want in [
            (npy(head(), version=(4, 0)), ("unsupported", "the format version is not 1.0, 2.0 or 3.0")),
            (npy(head(), version=(2, 0), length=1 << 21), ("limit", "the header is longer than 1 MiB")),
            (npy(head(), length=0), ("malformed", "the header is empty")),
            (npy(head(), length=900), ("truncated", "the file ends inside the header")),
            (npy(head(), bytes(7)), ("truncated", "the file ends inside the array")),
            (b"PK\x03\x04" + bytes(30), ("unsupported", "not an npy file")),
        ]:
            with self.subTest(want):
                store, root, _ = self.open(data)
                self.assertEqual(errors(store, root), [want])

    def test_what_older_and_odder_writers_wrote(self):
        self.assertEqual(self.tensor(npy(head(shape="(2L, 1L)"), bytes(8)))[0]["shape"], [2, 1])
        self.assertEqual(self.tensor(npy(head('u"<i4"'), bytes(8)))[0]["descr"], "<i4")
        self.assertEqual(self.tensor(npy(head("[('\\xe9\\u03bb', '<i4')]"), bytes(8)))[0]["descr"], [["éλ", "<i4"]])
        # A zero dimension makes the array empty however large the others are.
        self.assertEqual(self.tensor(npy(head(shape="(9223372036854775807, 9223372036854775807, 0)")))[0]["nbytes"], 0)
        # Arrays saved one after another: the root ends with the first.
        one = npy(head(), bytes(8))
        self.assertEqual(self.tensor(one + one)[2].length, len(one))

    def test_a_type_of_unknown_size(self):
        store, root, _ = self.open(npy(head("'<q9x'"), bytes(8)))
        (n,) = store.children(root)
        self.assertEqual((fields(store, n)["dtype"], store.node(n).span, errors(store, n)), ("<q9x", None, [("unsupported", "the size of this type is not known")]))


if __name__ == "__main__":
    unittest.main()
