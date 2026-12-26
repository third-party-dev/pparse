"""The Python loaders (ctypes, wasmtime-py, RPC process, in-process): the conformance plugin must replay
its recorded steps byte for byte and drive the Python driver to the same store in every way."""

import os
import sys
import tempfile
import time
import unittest

from tests import PYPATH, TARGET
from tests.conformance_host import scenarios
from tests.test_conformance import recorded, with_full_fixed
from thirdparty.pparse import msg
from thirdparty.pparse.cbor import Span
from thirdparty.pparse.driver import DONE, Config, Driver, Sources, Trap, Unlimited
from thirdparty.pparse.examples.conformance import Conformance
from thirdparty.pparse.loaders import LoadError, NativeLibrary, PluginSet, RpcCommand, RpcContext, elf_symbols
from thirdparty.pparse.store import Store, final

SO = next((p for p in (os.path.join(TARGET, d, "libpparse_plugin_conformance.so") for d in ("release", "debug")) if os.path.exists(p)), None)
#: Without libc: tools/bare.sh.
BARE = os.path.join(TARGET, "bare", "release", "libpparse_plugin_conformance.so")
WASM = os.path.join(TARGET, "wasm32v1-none", "release", "pparse_plugin_conformance.wasm")

try:
    import wasmtime  # noqa: F401

    HAVE_WASMTIME = True
except ImportError:
    HAVE_WASMTIME = False


def rpc_command(*args):
    return RpcCommand(sys.executable, list(args), {"PYTHONPATH": PYPATH})


def conformance_rpc():
    return rpc_command("-m", "thirdparty.pparse.examples.conformance")


def plugin_set(way):
    ps = PluginSet()
    if way == "python":
        ps.add_python(Conformance, "conformance")
    elif way == "rpc":
        ps.add_rpc(conformance_rpc(), "conformance")
    elif way == "native":
        ps.add_native(SO, "conformance")
    elif way == "bare":
        ps.add_native(BARE, "conformance")
    elif way == "wasm":
        ps.add_wasm(WASM)
    return ps


def ways():
    out = ["python", "rpc"]
    if SO:
        out.append("native")
    if os.path.exists(BARE):
        out.append("bare")
    if HAVE_WASMTIME and os.path.exists(WASM):
        out.append("wasm")
    return out


class Mem(Sources):
    def __init__(self, data):
        self.data = data

    def read(self, r):
        e = r.offset + r.length
        return self.data[r.offset:e] if r.source == 1 and e <= len(self.data) else None


def parse(plugins, fixed, source):
    store = Store()
    store.source_add("file:///x.lrec", "file", final(len(source)))
    d = Driver(store, plugins, Mem(source), Unlimited(), Config())
    root = d.add_root("conformance", fixed, None, Span(1, 0, len(source)))
    state = d.load(root)
    return state, store.dump()


class Replay(unittest.TestCase):
    def test_every_way_replays_the_recorded_steps_byte_for_byte(self):
        recs = recorded()
        for way in ways():
            ps = plugin_set(way)
            steps = 0
            for name, fixed, rec in recs:
                ctx = ps.context("conformance")
                for k, (_, inp, out) in enumerate(rec):
                    got = ctx.step(with_full_fixed(inp, fixed, k == 0))
                    self.assertEqual(got, out, "%s: %s step %d" % (way, name, k))
                    steps += 1
                ctx.close()
            self.assertGreater(steps, 50, way)

    def test_every_way_drives_the_driver_to_the_same_store(self):
        for name, fixed, source in scenarios():
            want = parse(plugin_set("python"), fixed, source)
            for way in ways():
                self.assertEqual(parse(plugin_set(way), fixed, source), want, "%s: %s" % (way, name))
        self.assertEqual(parse(plugin_set("python"), None, scenarios()[0][2])[0], DONE)

    def test_at_least_python_and_rpc_run_everywhere(self):
        self.assertTrue({"python", "rpc"} <= set(ways()))


class Manifests(unittest.TestCase):
    def test_the_manifest_comes_from_the_plugin(self):
        for way in ways():
            ps = plugin_set(way)
            self.assertEqual(ps.ids(), ["conformance"], way)
            self.assertIsNotNone(ps.version("conformance"), way)
            self.assertIsNone(ps.version("nope"))
            self.assertIsNone(ps.context("nope"))

    def test_a_manifest_must_match_the_requested_id(self):
        with self.assertRaises(LoadError):
            PluginSet().add_python(Conformance, "other")
        ps = PluginSet()
        ps.add_python(Conformance)
        with self.assertRaises(LoadError):
            ps.add_python(Conformance)  # a duplicate id


@unittest.skipUnless(SO, "build the Rust plugin first (cargo build --release -p pparse-plugin-conformance)")
class Native(unittest.TestCase):
    def test_the_entry_symbol_names_the_id(self):
        self.assertEqual(elf_symbols(SO), ["pparse_plugin_v1_conformance"])
        lib = NativeLibrary(SO)
        self.assertEqual(lib.id, "conformance")

    def test_wrong_files_and_ids_are_refused(self):
        with self.assertRaises(LoadError):
            NativeLibrary(SO, "echo")
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "x.so")
            with open(p, "wb") as f:
                f.write(b"not an elf file at all, no way " * 4)
            with self.assertRaises(LoadError):
                NativeLibrary(p)
            with open(p, "wb") as f:  # an ELF header for another CPU, too short for sections
                f.write(b"\x7fELF\x02\x01\x01" + bytes(9) + bytes([3, 0, 0x28, 0]) + bytes(100))
            with self.assertRaises(LoadError):
                elf_symbols(p)


class Rpc(unittest.TestCase):
    def test_a_process_that_does_not_speak_the_protocol_is_refused(self):
        for args in (["-c", "pass"], ["-c", "import sys; sys.stdout.buffer.write(b'garbage!'); sys.stdout.flush()"]):
            with self.assertRaises(LoadError):
                PluginSet().add_rpc(rpc_command(*args), timeout=5)
        with self.assertRaises(LoadError):
            PluginSet().add_rpc(RpcCommand("/nonexistent/program"))

    def test_a_crash_or_a_hang_traps_and_a_fresh_context_works(self):
        ps = PluginSet()
        ps.add_rpc(conformance_rpc(), "conformance", timeout=5)
        name, fixed, rec = recorded()[0]
        ctx = ps.context("conformance")
        first = with_full_fixed(rec[0][1], fixed, True)
        self.assertEqual(ctx.step(first), rec[0][2])
        ctx._p.kill()  # the process dies between steps
        ctx._p.wait()
        with self.assertRaises(Trap):
            ctx.step(rec[1][1])
        with self.assertRaises(Trap):
            ctx.step(rec[1][1])  # and stays dead
        ctx2 = ps.context("conformance")
        self.assertEqual(ctx2.step(first), rec[0][2])
        ctx2.close()

        # A process that never answers: the timeout kills it.
        hang = RpcContext(rpc_command("-c", "import time; time.sleep(60)"), timeout=0.3)
        t0 = time.monotonic()
        with self.assertRaises(Trap):
            hang.manifest()
        self.assertLess(time.monotonic() - t0, 10)
        self.assertIsNotNone(hang._p.poll(), "the hung process was killed")

    def test_an_oversized_frame_is_refused_before_reading_it(self):
        c = RpcContext(rpc_command("-c", "import sys,struct; sys.stdout.buffer.write(struct.pack('>I', 1<<30)); sys.stdout.flush(); import time; time.sleep(30)"), timeout=5)
        with self.assertRaises(Trap):
            c.manifest()


@unittest.skipUnless(HAVE_WASMTIME, "wasmtime is not installed")
class Wasm(unittest.TestCase):
    def refused(self, wat, why):
        import wasmtime
        from thirdparty.pparse.loaders import WasmModule

        try:
            data = wasmtime.wat2wasm(wat)
        except Exception as e:  # the text format of this wasmtime-py cannot even express it
            self.skipTest("cannot assemble %s: %s" % (why, e))
        with self.assertRaises(LoadError) as cm:
            WasmModule(data=data)
        return str(cm.exception)

    def test_features_outside_the_profile_are_refused_at_validation(self):
        for why, wat in [
            ("multi-memory", "(module (memory 1) (memory 1))"),
            ("memory64", "(module (memory i64 1))"),
        ]:
            self.assertIn("not a valid WASM module", self.refused(wat, why), why)

    def test_a_module_with_an_import_is_refused(self):
        msg_ = self.refused('(module (import "a" "b" (func)))', "import")
        self.assertIn("imports nothing", msg_)

    def test_the_switches_that_could_not_be_set_are_known(self):
        from thirdparty.pparse.loaders import WasmModule

        m = WasmModule(WASM)
        # Reported to hosts that care: wasmtime-py cannot turn these off without crashing.
        self.assertTrue({"wasm_reference_types", "wasm_simd"} <= set(m.unswitched))


if __name__ == "__main__":
    unittest.main()
