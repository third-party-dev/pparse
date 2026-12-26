import ctypes
import os
import unittest

from tests import FIXTURES, TARGET
from tests.conformance_host import Host, lrec, scenarios
from thirdparty.pparse import cbor, msg, sdk
from thirdparty.pparse.examples.conformance import Conformance

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = TARGET
FILES = os.path.join(FIXTURES, "conformance")


def recorded():
    """[(name, fixed, [(digest, input, output)])] from the Python plugin."""
    out = []
    for name, fixed, source in scenarios():
        host = Host(Conformance(), fixed, source)
        host.run_root()
        out.append((name, fixed, host.recording()))
    return out


def with_full_fixed(input_bytes, fixed, first):
    """The first step of a native/wasm context carries the fixed state in full."""
    if not first:
        return input_bytes
    i = msg.decode_input(input_bytes)
    return msg.encode_input(msg.Input(**{**i.__dict__, "fixed": msg.FixedFull(i.fixed.digest, fixed)}))


class PythonPlugin(unittest.TestCase):
    def test_exercises_every_request_and_op(self):
        seen_req, seen_op, statuses = set(), set(), set()
        for name, fixed, steps in recorded():
            for _, inp, out in steps:
                o = msg.decode_output(out)
                self.assertEqual(msg.encode_output(o), out)
                seen_req |= {type(r).__name__ for r in o.requests}
                seen_op |= {type(op).__name__ for op in o.ops}
                statuses.add(type(o.status).__name__)
        self.assertEqual(
            seen_req,
            {"BytesReq", "ChildReq", "DeriveReq", "NodeValueReq", "SkipReq", "ScanReq", "DigestReq", "DerefReq"},
        )
        self.assertEqual(seen_op, {"AddOp", "SetOp", "ThunkOp", "OverlayOp", "ErrorOp"})
        self.assertEqual(statuses, {"Again", "Wait", "Done", "Failed"})

    def test_fixed_state_prefix_and_failures(self):
        by_name = {n: steps for n, _, steps in recorded()}
        kinds = lambda steps: {op.kind for _, _, out in steps for op in msg.decode_output(out).ops if isinstance(op, msg.AddOp)}
        self.assertIn("text", kinds(by_name["all"]))
        self.assertIn("p.text", kinds(by_name["all-prefixed"]))
        for name, code in (("bad-magic", "malformed"), ("too-short", "truncated"), ("empty-record", "malformed"),
                           ("truncated-record", "truncated"), ("truncated-header", "truncated")):
            last = msg.decode_output(by_name[name][-1][2])
            self.assertEqual(last.status.error.code, code, name)

    def test_recording_matches_committed_fixture(self):
        # The committed fixture is what hosts replay; regenerate with PPARSE_WRITE_FIXTURES=1.
        path = os.path.join(FILES, "steps.log")
        with_ = []
        for name, fixed, steps in recorded():
            with_.append((name, fixed, steps))
        blob = bytearray()
        for name, fixed, steps in with_:
            blob += cbor.encode([name, fixed, [[d, i, o] for d, i, o in steps]])
        if os.environ.get("PPARSE_WRITE_FIXTURES"):
            os.makedirs(FIXTURES, exist_ok=True)
            with open(path, "wb") as f:
                f.write(blob)
            with open(os.path.join(FILES, "all.lrec"), "wb") as f:
                f.write(scenarios()[0][2])
        with open(path, "rb") as f:
            self.assertEqual(f.read(), bytes(blob))


def _find(*names):
    for n in names:
        p = os.path.join(RUST, *n)
        if os.path.exists(p):
            return p
    return None


class Table(ctypes.Structure):
    _fields_ = [
        ("abi_version", ctypes.c_uint32),
        ("new_context", ctypes.CFUNCTYPE(ctypes.c_uint32)),
        ("free_context", ctypes.CFUNCTYPE(None, ctypes.c_uint32)),
        ("alloc", ctypes.CFUNCTYPE(ctypes.c_uint32, ctypes.c_uint32, ctypes.c_uint32)),
        ("step", ctypes.CFUNCTYPE(ctypes.c_uint64, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_uint32)),
        ("manifest", ctypes.CFUNCTYPE(ctypes.c_uint64, ctypes.c_uint32)),
        ("arena_base", ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_uint32)),
    ]


class Native:
    """Drives the shared library through its C table."""

    def __init__(self, path):
        lib = ctypes.CDLL(path)
        entry = lib.pparse_plugin_v1_conformance
        entry.restype = ctypes.POINTER(Table)
        self.t = entry().contents
        assert self.t.abi_version == 1

    def new(self):
        return self.t.new_context()

    def step(self, ctx, data):
        t = self.t
        off = t.alloc(ctx, len(data))
        assert off
        ctypes.memmove(t.arena_base(ctx) + off, data, len(data))
        packed = t.step(ctx, off, len(data))
        if not packed:
            return None
        return ctypes.string_at(t.arena_base(ctx) + (packed >> 32), packed & 0xFFFFFFFF)

    def manifest(self, ctx):
        packed = self.t.manifest(ctx)
        return ctypes.string_at(self.t.arena_base(ctx) + (packed >> 32), packed & 0xFFFFFFFF)


class Wasm:
    """Drives the wasm module (offsets are linear-memory addresses)."""

    def __init__(self, path):
        import wasmtime

        engine = wasmtime.Engine()
        self.store = wasmtime.Store(engine)
        module = wasmtime.Module.from_file(engine, path)
        assert not list(module.imports), "a plugin module imports nothing"
        self.inst = wasmtime.Instance(self.store, module, [])
        self.e = self.inst.exports(self.store)
        self.mem = self.e["memory"]

    def call(self, name, *args):
        return self.e[name](self.store, *args)

    def new(self):
        assert self.call("pparse_abi_version") == 1
        return self.call("pparse_new")

    def _read(self, packed):
        addr, n = packed >> 32, packed & 0xFFFFFFFF
        return bytes(self.mem.read(self.store, addr, addr + n))

    def step(self, ctx, data):
        addr = self.call("pparse_alloc", ctx, len(data))
        assert addr
        self.mem.write(self.store, data, addr)
        packed = self.call("pparse_step", ctx, addr, len(data))
        return self._read(packed) if packed else None

    def manifest(self, ctx):
        return self._read(self.call("pparse_manifest", ctx))


def replay(host, recordings):
    """Every recorded input through `host`; returns the number of steps compared."""
    n = 0
    for name, fixed, steps in recordings:
        ctx = host.new()
        assert ctx
        for k, (digest, inp, out) in enumerate(steps):
            got = host.step(ctx, with_full_fixed(inp, fixed, k == 0))
            assert got == out, "%s step %d differs" % (name, k)
            n += 1
    return n


class OtherKinds(unittest.TestCase):
    def test_manifests_agree_in_substance(self):
        so = _find(("release", "libpparse_plugin_conformance.so"), ("debug", "libpparse_plugin_conformance.so"))
        if not so:
            self.skipTest("build the Rust plugin first (cargo build -p pparse-plugin-conformance)")
        native = Native(so)
        m = msg.decode_manifest(native.manifest(native.new()))
        py = Conformance().manifest()
        self.assertEqual((m.id, m.identification.magic, m.identification.extensions, m.roles),
                         (py.id, py.identification.magic, py.identification.extensions, py.roles))

    def test_shared_library_replays_byte_for_byte(self):
        so = _find(("release", "libpparse_plugin_conformance.so"), ("debug", "libpparse_plugin_conformance.so"))
        if not so:
            self.skipTest("build the Rust plugin first (cargo build -p pparse-plugin-conformance)")
        self.assertGreater(replay(Native(so), recorded()), 50)

    def test_wasm_replays_byte_for_byte(self):
        wasm = _find(("wasm32v1-none", "release", "pparse_plugin_conformance.wasm"))
        if not wasm:
            self.skipTest("build with --target wasm32v1-none first")
        try:
            import wasmtime  # noqa: F401
        except ImportError:
            self.skipTest("wasmtime is not installed")
        # One instance per context (an instance holds one live context).
        total = 0
        for rec in recorded():
            total += replay(Wasm(wasm), [rec])
        self.assertGreater(total, 50)


if __name__ == "__main__":
    unittest.main()
