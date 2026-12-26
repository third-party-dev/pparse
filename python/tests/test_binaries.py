"""Programs and libraries, and GPU code in them: ELF, PE, Mach-O and fat binaries, against the current pparse."""

import os
import struct
import unittest

from tests import FIXTURES
from tests.files import Files
from tests.old import asked, number, records
from tests.test_formats import both, errors, opened
from thirdparty.pparse.unipath import UnipathError

ELF = [os.path.join(FIXTURES, "elf", n) for n in ("tiny.so", "tiny_be32.o", "sectionless.so", "extended.so", "gpu.so")]
PE = [os.path.join(FIXTURES, "pe", n) for n in ("tiny.dll", "tiny32.dll")]
MACHO = [os.path.join(FIXTURES, "macho", n) for n in ("tiny.dylib", "tiny_be32.dylib")]
UNIVERSAL = os.path.join(FIXTURES, "macho", "universal.dylib")
GPU = os.path.join(FIXTURES, "cuda_fatbin", "tiny.fatbin")

_ELF = """
def ask(p):
    from thirdparty.pparse.view.elf import Elf
    v = Elf(tolerant=True).open_fpath(p)
    s = [[x["name"], x["sh_type"], x["sh_flags"], x["sh_addr"], x["sh_size"], x["sh_offset"] if x["file_valid"] else None] for x in v.sections()]
    g = [[x["p_vaddr"], x["p_memsz"], x["p_flags"], x["p_offset"], x["p_filesz"]] for x in v.segments()]
    y = [[x["name"], x["value"], x["size"], v._symbol_offset(x)] for d in (True, False) for x in v.symbols(dynamic=d)]
    return s, g, y
"""
_VALUE = """
def ask(p):
    from thirdparty.pparse.view.%s import %s as V
    v = V(tolerant=False).open_fpath(p).root_node().value
    return {k: v[k] for k in %r if k in v}
"""


def lists(r, n):
    """The arrays under a node, by name."""
    return {value: kids for kind, value, _, kids in records(r, n) if kind == "array"}


def values(kids):
    return [(v, span) for _, v, span, _ in kids]


class Elf(Files):
    def test_against_the_current_pparse(self):
        for path, (sections, segments, symbols) in zip(ELF, asked(self, _ELF, *ELF)):
            r, n = opened(path, "ns+elf:")
            self.assertEqual([c for c, _ in errors(r, n)], [], path)
            found = lists(r, n)
            mine = [[v["name"], v["flags"], v["address"], v["size"], at and at[0]] for v, at in values(found["sections"])]
            self.assertEqual(mine, [[a, *b[1:]] for a, *b in sections], path)
            mine = [[v["address"], v["memory_size"], v["flags"], *at] for v, at in values(found["segments"])]
            self.assertEqual(mine, segments, path)
            tables = [found[k] for k in (".dynsym", "dynamic symbols", ".symtab") if k in found]
            mine = [[v["name"], v["value"], v["size"], at and at[0]] for t in tables for v, at in values(t)]
            self.assertEqual([x for x in mine if x[2]], [x for x in symbols if x[2]], path)
            self.assertEqual(len(mine), len(symbols), path)

    def test_what_it_says_of_itself(self):
        r, n = opened(ELF[0], "ns+elf:")
        root, found = number(r.store.node(n).value), lists(r, n)
        self.assertEqual([root[k] for k in ("bits", "order", "type", "machine", "interpreter")], [64, "little", "DYN", "x86-64", "/test/ld.so"])
        self.assertEqual([(v["tag"], v.get("text")) for v, _ in values(found[".dynamic"])], [("SONAME", "producer.so"), ("NEEDED", "libc.so"), ("RUNPATH", "$ORIGIN"), ("NULL", None)])
        self.assertEqual(values(found[".note.gnu.build-id"]), [({"owner": "GNU", "type": "BUILD_ID"}, (452, 3))])
        self.assertEqual([v for v, _ in values(found[".comment"])], ["fixture compiler", "fixture linker"])

    def test_paths(self):
        for path in ("ns+elf:/.rodata", "ns+elf:/__tvm_dev_mblob"):
            both(self, [path], [ELF[0]])

    def test_gpu_code(self):
        r, n = opened(ELF[4], "ns+elf:")
        (section,) = [k for k in lists(r, n)["sections"] if k[1]["name"] == ".nv_fatbin"]
        self.assertEqual([len(bundle[3]) for bundle in section[3]], [2, 1])
        self.assertEqual([e[1]["compressed"] for b in section[3] for e in b[3]], [False, False, True])

    def test_many_bundles_far_from_each_other(self):
        """They are more than one step can read."""
        with open(ELF[4], "rb") as f:
            data = bytearray(f.read())
        at, one = 1 << 20, 40000
        kind = struct.pack("<HHIQ", 1, 0x101, 16, one - 32) + bytes(one - 32)
        bundles = (struct.pack("<IHHQ", 0xBA55ED50, 1, 16, one - 16) + kind) * 300
        (table,) = struct.unpack_from("<Q", data, 40)
        struct.pack_into("<QQ", data, table + 64 + 24, at, len(bundles))
        r, n = opened(self.file(bytes(data).ljust(at, b"\0") + bundles, "a.so"), "ns+elf:")
        (section,) = [k for k in lists(r, n)["sections"] if k[1]["name"] == ".nv_fatbin"]
        self.assertEqual((len(section[3]), errors(r, n)), (300, []))

    def test_damage(self):
        for path in ELF:
            with open(path, "rb") as f:
                data = f.read()
            for i in range(4, len(data), 11):
                opened(self.file(data[:i] + bytes([data[i] ^ 0xFF]) + data[i + 1 :], "a.so"), "ns+elf:")


class Pe(Files):
    def test_against_the_current_pparse(self):
        for path, old in zip(PE, asked(self, _VALUE % ("pe", "Pe", ("sections", "exports")), *PE)):
            r, n = opened(path, "ns+pe:")
            self.assertEqual(errors(r, n), [])
            found = lists(r, n)
            self.assertEqual([v["name"] for v, _ in values(found["sections"])], [s["name"] for s in old["sections"]])
            mine = {}
            for v, at in values(found["exports"]):
                names, *rest = mine.setdefault(v["ordinal"], ([], v["address"], v["kind"], v.get("forwarder"), at))
                names += [v["name"]] if v["name"] else []
            theirs = {}
            for e in old["exports"]:
                if e["kind"] != "hole":
                    at = (e["file_offset"], e["max_length"]) if e.get("file_offset") is not None and e["kind"] == "local" else None
                    theirs[e["ordinal"]] = (e["names"], e["rva"], e["kind"], e.get("forwarder"), at)
            self.assertEqual(mine.keys(), theirs.keys())
            for k, v in mine.items():
                self.assertEqual(v[:4], theirs[k][:4])
                self.assertEqual(v[4], theirs[k][4])

    def test_paths(self):
        for path in ("ns+pe:/__tvm_dev_mblob", "ns+pe:/.edata"):
            both(self, [path], [PE[0]])

    def test_not_a_program_of_windows(self):
        dos = b"MZ" + bytes(200)
        r, n = opened(self.file(dos, "a.exe"), "ns+pe:")
        self.assertEqual([c for c, _ in errors(r, n)], ["malformed"])

    def test_damage(self):
        with open(PE[0], "rb") as f:
            data = f.read()
        for i in range(2, len(data), 3):
            opened(self.file(data[:i] + bytes([data[i] ^ 0xFF]) + data[i + 1 :], "a.dll"), "ns+pe:")


class MachO(Files):
    def test_against_the_current_pparse(self):
        for path, old in zip(MACHO, asked(self, _VALUE % ("macho", "MachO", ("sections", "symbols", "exports")), *MACHO)):
            r, n = opened(path, "ns+macho:")
            self.assertEqual(errors(r, n), [])
            found = lists(r, n)
            self.assertEqual([(v["name"], v["segment"], v["address"], v["size"]) for v, _ in values(found["sections"])], [(s["name"], s["segment"], s["address"], s["size"]) for s in old["sections"]])
            for table in ("symbols", "exports"):
                mine = [(v["name"], at) for v, at in values(found[table])]
                theirs = [(s["name"], None if s["file_offset"] is None else (s["file_offset"], s["max_length"])) for s in old[table]]
                self.assertEqual(sorted(mine, key=repr), sorted(theirs, key=repr), (path, table))

    def test_several_processors(self):
        r, n = opened(UNIVERSAL, "ns+macho:")
        slices = records(r, n)
        self.assertEqual([(s[1]["name"], s[2]) for s in slices], [("x86_64", (1024, 1000)), ("arm64", (2048, 1000))])
        self.assertEqual([s[3][0][1]["cpu"] for s in slices], ["x86_64", "arm64"])
        both(self, ["ns+macho:/arm64", "ns+macho:/___tvm_dev_mblob"], [UNIVERSAL])

    def test_a_class_of_java_is_none(self):
        with self.assertRaises(UnipathError):
            opened(self.file(b"\xca\xfe\xba\xbe\0\0\0\x34" + bytes(100), "a.class"), "ns:")

    def test_exports_in_a_circle(self):
        with open(MACHO[0], "rb") as f:
            data = f.read()
        for i in range(4, len(data), 3):
            for x in (0xFF, 0x01):
                opened(self.file(data[:i] + bytes([data[i] ^ x]) + data[i + 1 :], "a.dylib"), "ns+macho:")


class Fatbin(Files):
    def test_against_the_current_pparse(self):
        (old,) = asked(self, _VALUE % ("cuda_fatbin", "CudaFatbin", ("entries",)), GPU)
        r, n = opened(GPU, "ns+cuda_fatbin:")
        mine = [(e[1]["kind"], e[1]["architecture"], *e[2]) for e in records(r, n)]
        self.assertEqual(mine, [("cubin", 75, 80, 80), ("ptx", 75, 248, 32)])
        self.assertEqual(len(old["entries"]), 2)

    def test_code_with_the_version_of_cuda(self):
        with open(GPU, "rb") as f:
            data = bytearray(f.read())
        data[80:144] = b"\x7fELF\2\1\1\x33" + bytes(8) + struct.pack("<HHIQQQIHHHHHH", 2, 190, 124, 0, 0, 0, 0, 64, 56, 0, 64, 0, 0)
        r, n = opened(self.file(bytes(data), "a.fatbin"), "ns+cuda_fatbin:")
        (elf,) = records(r, n)[0][3]
        self.assertEqual((elf[1]["machine"], elf[1]["version"], errors(r, n)), ("CUDA", 124, []))

    def test_damage(self):
        with open(GPU, "rb") as f:
            data = f.read()
        for i in range(8, len(data)):
            opened(self.file(data[:i] + bytes([data[i] ^ 0xFF]) + data[i + 1 :], "a.fatbin"), "ns+cuda_fatbin:")


if __name__ == "__main__":
    unittest.main()
