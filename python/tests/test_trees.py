"""Trees of values without a schema: BSON, UBJSON, FlexBuffers and Java's object streams, against the current pparse."""

import os
import struct
import unittest

from tests import FIXTURES
from tests.files import Files, damage
from tests.old import number, plain, values
from tests.test_formats import both, errors, nodes, opened, read
from thirdparty.pparse.cbor import Span

BSON, UBJSON, FLEX = (os.path.join(FIXTURES, n, "types." + e) for n, e in (("bson", "bson"), ("ubjson", "ubj"), ("flexbuffers", "flexbuffers")))
JAVA = [os.path.join(FIXTURES, "java", n + ".ser") for n in ("fields", "external", "custom", "handles", "jdk")]


class Trees(Files):
    def tree(self, data, part):
        r, n = opened(self.file(data, "a.bin"), "ns+%s:" % part)
        return [plain(r, c) for c in r.store.children(n)], [c for c, _ in errors(r, n)]

    def codes(self, data, part):
        r, n = opened(self.file(data, "a.bin"), "ns+%s:" % part)
        return [c for c, _ in errors(r, n)]

    def cuts(self, path, part, step=1):
        """A shorter file has a beginning of the tree, and is told that it is short."""
        with open(path, "rb") as f:
            data = f.read()
        for n in range(1, len(data), step):
            _, bad = self.tree(data[:n], part)
            self.assertIn(bad, (["truncated"], []), n)

    def damage(self, path, part):
        with open(path, "rb") as f:
            data = f.read()
        for i in range(0, min(len(data), 1200), 3):
            self.tree(data[:i] + bytes([data[i] ^ 0xFF]) + data[i + 1 :], part)


class Bson(Trees):
    def test_against_the_current_pparse(self):
        (old,) = values(self, "bson:Bson", BSON)
        r, n = opened(BSON, "ns+bson:")
        first, second = (plain(r, c) for c in r.store.children(n))
        self.assertEqual((errors(r, n), second), ([], old[1]))
        with open(BSON, "rb") as f:
            data = f.read()
        ((uuid,),) = [[r.store.node(v).span for v in r.store.children(m)] for m in r.store.children(r.store.children(n)[0]) if r.store.node(m).value == "uuid"]
        old = old[0]
        self.assertEqual((first.pop("long"), first.pop("data")), (Span(1, 455, 1500), Span(1, 1967, 1100)))
        self.assertEqual((data[455:1955], data[1967:3067].hex()), (old.pop("long").encode(), old.pop("data")))
        self.assertEqual((first.pop("uuid"), data[uuid.offset : uuid.offset + uuid.length].hex()), ({"subtype": 4}, old.pop("uuid")["data"]))
        self.assertEqual(first, old)

    def test_several_top_values(self):
        """A file of two documents has no one top value: the first step is the position of one (yannt-ddye)."""
        r, _ = opened(BSON, "ns+bson:")
        with open(BSON, "rb") as f:
            data = f.read()
        self.assertEqual(read(r, BSON, "ns+bson:/0/long"), data[455:1955])
        for path, kind, value in (("/0", "object", None), ("/1/second", "bool", True), ("/0/array/0", "int", 1)):
            n = r.node(BSON, "ns+bson:" + path)
            self.assertEqual((r.store.kind_of(n), r.store.node(n).value), (kind, value), path)
        for path in ("/2", "/long", "/01/second", "/1/x"):
            with self.assertRaises(Exception, msg=path):
                r.node(BSON, "ns+bson:" + path)
        for path in ("ns+bson:/1/second", "ns+bson:/0/array"):
            both(self, [path], [BSON])
        for path in ("ns+java:/1", "ns+java:/4"):
            both(self, [path], [JAVA[4]])

    def test_keys(self):
        doc = lambda *items: struct.pack("<i", 5 + sum(map(len, items))) + b"".join(items) + b"\0"  # noqa: E731
        one = lambda k, n: b"\x10" + k + b"\0" + struct.pack("<i", n)  # noqa: E731
        r, n = opened(self.file(doc(one(b"a", 1), one(b"a", 2), b"\x04l\0" + doc(one(b"1", 3), one(b"0", 4))), "a.bson"), "ns+bson:")
        (d,) = r.store.children(n)
        keys = [r.store.node(m).value for m in r.store.children(d)]
        self.assertEqual((keys, plain(r, d)["l"]), (["a", "a", "l"], [3, 4]))
        (array,) = [c for m in r.store.children(d) for c in r.store.children(m) if r.store.kind_of(c) == "array"]
        self.assertEqual([c for c, _ in errors(r, array)], ["malformed"])

    def test_damage(self):
        doc = lambda body, n=None: struct.pack("<i", len(body) + 5 if n is None else n) + body + b"\0"  # noqa: E731
        for data in (doc(b"", 4), doc(b"\x20a\0"), doc(b"\x08a\0\x02"), doc(b"\x02a\0\x05\0\0\0ab"), doc(b"\x02a\0\x02\0\0\0ab"), doc(b"\x05a\0\xff\xff\xff\xff\0"), doc(b"\x03a\0\x04\0\0\0\0"),
                     doc(b"\x10a\0\1\0\0\0", 14), doc(b"\x0fa\0\x0e\0\0\0\2\0\0\0x\0\5\0\0\0\0"), doc(b"\x10a")):
            with self.subTest(data):
                self.assertEqual(self.codes(data, "bson"), ["malformed"])
        self.assertEqual(self.codes(b"", "bson"), ["truncated"])
        deep = b""
        for _ in range(1100):
            deep = doc(b"\3a\0" + deep) if deep else doc(b"")
        self.assertEqual(self.codes(deep, "bson"), ["limit"])
        self.cuts(BSON, "bson", 7)
        self.damage(BSON, "bson")

    def test_both_hosts(self):
        both(self, [], [BSON], whole=True)


class Ubjson(Trees):
    def test_against_the_current_pparse(self):
        (old,), r_n = values(self, "ubjson:Ubjson", UBJSON), opened(UBJSON, "ns+ubjson:")
        r, n = r_n
        (new,) = (plain(r, c) for c in r.store.children(n))
        old = old[0]
        self.assertEqual(errors(r, n), [])
        for k in ("long", "floats"):
            new.pop(k)
        self.assertEqual(read(r, UBJSON, "ns+ubjson:/long"), old.pop("long").encode())
        self.assertEqual(read(r, UBJSON, "ns+ubjson:/floats").hex(), old.pop("floats"))
        # The current pparse has packed numbers as bytes.
        self.assertEqual((new.pop("packed"), old.pop("packed")), ([-3, 4], struct.pack(">hh", -3, 4).hex()))
        self.assertEqual((new.pop("arrs"), old.pop("arrs")), ([[9], []], ["09", []]))
        self.assertEqual((new.pop("rep"), old.pop("rep")), ({"item": True, "count": 7}, None))
        self.assertEqual(new, old)

    def test_forms(self):
        for data, want in ((b"Z", None), (b"NNT", True), (b"[$C#i\2ab", "ab"), (b"[${#i\2i\1aT}}", [{"a": True}, {}]), (b"{Ni\1aNi\1N}", {"a": 1}), (b"[#i\1Ni\1", [1]), (b"{$[#i\1i\1a#i\0", {"a": []}),
                           (b"[$Z#L\x40" + bytes(7), {"item": None, "count": 1 << 62})):
            with self.subTest(data):
                self.assertEqual(self.tree(data, "ubjson"), ([want], []))
        self.assertEqual(self.tree(b"i\1i\2", "ubjson")[0], [1, 2])

    def test_damage(self):
        for data in (b"x", b"[$i]", b"[$x#i\1", b"[#i\xff", b"[$i#L\x7f" + bytes(7), b"C\xff", b"{T}", b"Sd\0\0\0\0"):
            with self.subTest(data):
                self.assertEqual(self.codes(data, "ubjson"), ["malformed"])
        self.assertEqual(self.codes(b"[" * 1100, "ubjson"), ["limit"])
        self.assertEqual(self.codes(b"[$[#L\x40" + bytes(7) + b"]" * 5, "ubjson"), ["truncated"])
        self.cuts(UBJSON, "ubjson", 7)
        self.damage(UBJSON, "ubjson")

    def test_both_hosts(self):
        both(self, [], [UBJSON], whole=True)


class Flexbuffers(Trees):
    def test_against_the_current_pparse(self):
        (old,) = values(self, "flexbuffers:Flexbuffers", FLEX)
        r, n = opened(FLEX, "ns+flexbuffers:")
        (new,) = (plain(r, c) for c in r.store.children(n))
        self.assertEqual((number(r.store.node(n).value), errors(r, n)), ({k: old[k] for k in ("root_width", "root_type")}, []))
        old = old["value"]
        self.assertEqual((new.pop("many"), old.pop("many")), ({"dtype": "U16", "count": 1100}, list(range(1100))))
        self.assertEqual(read(r, FLEX, "ns+flexbuffers:/many"), struct.pack("<1100H", *range(1100)))
        new.pop("long")
        self.assertEqual(read(r, FLEX, "ns+flexbuffers:/long"), old.pop("long").encode())
        self.assertEqual(new, old)

    def test_offsets_that_lead_to_nothing(self):
        # A vector with an int, text outside of the data, a type that does not exist, and a float of one byte.
        r, n = opened(self.file(bytes([4, 1, 200, 0, 0, 1 << 2, 5 << 2, 30 << 2, 3 << 2, 8, 10 << 2, 1]), "a.bin"), "ns+flexbuffers:")
        self.assertEqual((plain(r, n), errors(r, n)), ({"root_width": 1, "root_type": 40}, []))
        self.assertEqual([[c for c, _ in e] for _, e in nodes(r, r.store.children(n)[0], "invalid")], [["malformed"]] * 3)
        self.assertEqual([v for v, _ in nodes(r, r.store.children(n)[0], "int")], [1])

    def test_damage(self):
        for data, code in ((b"\0\0\3", "malformed"), (b"\0\1", "truncated"), (b"\0\0\x10", "malformed")):
            self.assertEqual(self.codes(data, "flexbuffers"), [code])
        # Vectors that hold the one before them twice: there is an end to it.
        data = bytes([2, 0, 0, 4, 4])
        at = 1
        for _ in range(40):
            here = len(data) + 1
            data += bytes([2, here - at, here + 1 - at, 40, 40])
            at = here
        self.assertEqual(self.codes(data + bytes([len(data) - at, 40, 1]), "flexbuffers"), ["limit"])
        with open(FLEX, "rb") as f:
            whole = f.read()
        for n in range(0, len(whole), 11):
            self.tree(whole[:n], "flexbuffers")
        for i in range(len(whole) - 160, len(whole)):
            self.tree(whole[:i] + bytes([whole[i] ^ 0xFF]) + whole[i + 1 :], "flexbuffers")

    def test_both_hosts(self):
        both(self, ["ns+flexbuffers:"], [FLEX])


class Java(Trees):
    def test_against_the_current_pparse(self):
        """Its records are a list, and it reads no class that writes something of its own."""
        for path, old in zip(JAVA[:2], values(self, "java_serialization:JavaSerialization", *JAVA[:2])):
            r, n = opened(path, "ns+java:")
            self.assertEqual(errors(r, n), [])
            records = old["records"]
            classes = [x for x in records if x["type"] == "descriptor"]
            here = list(nodes(r, r.store.children(n)[0], "class"))
            self.assertEqual(len(here), len(classes))
            for (new, _), was in zip(here, classes):
                self.assertEqual((new["name"], new["suid"], new["flags"], new["handle"]), (was["name"], was["suid"], was["flags"], was["handle"] - 0x7E0000))
                self.assertEqual([[t, k] for t, k in new["fields"]], [[f["kind"], f["name"]] for f in was["fields"]])
            kinds = {"object": "object", "array": "array", "enum": "enum", "class": "class_of", "string": "string"}
            tops = [records[i] for i in old["roots"]]
            self.assertEqual([r.store.kind_of(c) for c in r.store.children(n)[1:]], [kinds[t["type"]] for t in tops])
            fields = {k: v["value"] for x in records for s in x.get("slots", []) for k, v in s["fields"].items() if "value" in v}
            found = plain(r, r.store.children(n)[1])
            self.assertEqual({k: found[k] for k in fields}, fields)

    def test_what_a_jdk_writes(self):
        """`jdk.ser` is written by `Jdk.java` beside it."""
        r, n = opened(JAVA[4], "ns+java:")
        self.assertEqual(errors(r, n), [])
        _, top, more, reset, long, *_ = (plain(r, c) for c in r.store.children(n))
        items = top["$java.util.HashMap"]
        node = items[2]["$java.util.ArrayList"][4]
        self.assertEqual((items[1], node["name"], node["c"], node["b"], node["l"], node["w"], node["on"], node["v"]), ("k", "a\0b\U0001f600", 233, -1, -7, 0.5, True, [1.0, 2.5]))
        self.assertEqual((node["next"]["name"], node["next"]["next"], node["m"]), (node["name"], {"handle": 17}, [[1, 2], [], None]))
        self.assertEqual((items[4]["count"], items[6], items[8]["constant"], more, reset, long.length), (200, "0102", "NEW", "00000005000175", None, 1500))

    def test_damage(self):
        head = b"\xac\xed\0\5"
        cls = b"\x72\0\1A" + bytes(8)
        for data, code in ((b"abcd", "malformed"), (head + b"\x01", "malformed"), (head + b"\x71\0\x7e\0\0", "malformed"), (head + b"\x73\x70", "malformed"), (head + b"\x73" + cls + b"\x06\0\0\x78\x70", "malformed"),
                           (head + b"\x73" + cls + b"\x04\0\0\x78\x70", "unsupported"), (head + b"\x7d", "unsupported"), (head + b"\x73" + cls + b"\x02\0\1Qx", "truncated"), (head + b"\x73" + cls + b"\x02\0\1Q\0\1x", "malformed"),
                           (head + b"\x78", "malformed"), (head + b"\x75\x72\0\2[I" + bytes(8) + b"\2\0\0\x78\x70\xff\xff\xff\xff", "malformed")):
            with self.subTest(data):
                self.assertEqual(self.codes(data, "java"), [code])
        for path in JAVA:
            self.cuts(path, "java", 1 if path != JAVA[4] else 13)
            self.damage(path, "java")

    def test_both_hosts(self):
        both(self, [], JAVA, whole=True)


if __name__ == "__main__":
    unittest.main()
