"""Plugin loaders for the Python host: native shared libraries (ctypes), WASM modules (wasmtime-py,
imported only when a module is opened), RPC processes, and Python plugins in-process. They are the
Python twins of ``pparse-platform`` and plug into ``driver.Driver`` through ``PluginSet``.

Every context has ``step(input_bytes) -> output_bytes`` and raises ``driver.Trap`` on a trap, crash,
timeout or broken framing; the driver then retries once on a fresh context (rule 1). The first step of
a context carries the fixed state in full, later steps its digest (rule 15). RPC and in-process
contexts translate that to the RPC protocol (a ``fixed`` frame once per fixed state, steps by digest).
"""

from __future__ import annotations

import ctypes
import os
import platform
import select
import struct
import subprocess
import time
from dataclasses import replace
from typing import Dict, List, Optional, Tuple

from . import cbor, msg, sdk
from .driver import Plugins, Trap
from .objects import MACHO_MACHINES, OWN, PE_MACHINES, Refusal, macho_symbols, pe_symbols

SYMBOL_PREFIX = "pparse_plugin_v1_"
STEP_FUEL = 1 << 34  # a safety limit, separate from the step budget
MAX_MEMORY = 256 << 20


class LoadError(Exception):
    """A plugin that cannot be loaded (wrong file, wrong CPU, wrong id or ABI, a profile violation)."""


# ---------- ELF check and symbol lookup ----------

_MACHINES = {"x86_64": 62, "amd64": 62, "aarch64": 183, "arm64": 183, "riscv64": 243}


def elf_symbols(path: str) -> List[str]:
    """The ``pparse_plugin_v1_*`` dynamic symbols of an ELF64 little-endian shared library for this CPU."""
    with open(path, "rb") as f:
        data = f.read()
    if len(data) < 64 or data[:4] != b"\x7fELF":
        raise LoadError("not an ELF file")
    if data[4] != 2 or data[5] != 1:
        raise LoadError("not a 64-bit little-endian ELF file")
    machine = struct.unpack_from("<H", data, 18)[0]
    want = _MACHINES.get(platform.machine().lower())
    if want is not None and machine != want:
        raise LoadError("the library is built for another CPU (machine %d, this host %d)" % (machine, want))
    shoff, shentsize, shnum = struct.unpack_from("<Q", data, 40)[0], struct.unpack_from("<H", data, 58)[0], struct.unpack_from("<H", data, 60)[0]
    sections = []
    for i in range(shnum):
        base = shoff + i * shentsize
        if base + 64 > len(data):
            raise LoadError("truncated ELF section headers")
        _, stype, _, _, offset, size, link, _, _, entsize = struct.unpack_from("<IIQQQQIIQQ", data, base)
        sections.append((stype, offset, size, link, entsize))
    names = []
    for stype, offset, size, link, entsize in sections:
        if stype != 11 or entsize != 24 or link >= len(sections):  # SHT_DYNSYM
            continue
        _, stroff, strsize, _, _ = sections[link]
        strtab = data[stroff : stroff + strsize]
        for k in range(size // 24):
            name, info, _, shndx = struct.unpack_from("<IBBH", data, offset + k * 24)
            end = strtab.find(b"\0", name)
            sym = strtab[name:end].decode("ascii", "replace") if end >= 0 else ""
            if sym.startswith(SYMBOL_PREFIX) and shndx != 0 and info >> 4 == 1:  # defined, global
                names.append(sym)
    return names


def library_symbols(path: str) -> List[str]:
    """The ``pparse_plugin_v1_*`` symbols that a library for this system and CPU exports."""
    if OWN == ".so":
        return elf_symbols(path)
    machine, read = platform.machine().lower(), pe_symbols if OWN == ".dll" else macho_symbols
    with open(path, "rb") as f:
        data = f.read()
    try:
        return read(data, (PE_MACHINES if OWN == ".dll" else MACHO_MACHINES).get(machine, 0))
    except Refusal as e:
        raise LoadError(str(e)) from None


# ---------- native shared libraries ----------


class _Table(ctypes.Structure):
    _fields_ = [
        ("abi_version", ctypes.c_uint32),
        ("new_context", ctypes.CFUNCTYPE(ctypes.c_uint32)),
        ("free_context", ctypes.CFUNCTYPE(None, ctypes.c_uint32)),
        ("alloc", ctypes.CFUNCTYPE(ctypes.c_uint32, ctypes.c_uint32, ctypes.c_uint32)),
        ("step", ctypes.CFUNCTYPE(ctypes.c_uint64, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_uint32)),
        ("manifest", ctypes.CFUNCTYPE(ctypes.c_uint64, ctypes.c_uint32)),
        ("arena_base", ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_uint32)),
    ]


class NativeLibrary:
    """A loaded plugin shared library. A library is never unloaded; the host process keeps it."""

    def __init__(self, path: str, plugin_id: Optional[str] = None):
        symbols = library_symbols(path)
        ids = [s[len(SYMBOL_PREFIX):] for s in symbols]
        if plugin_id is None:
            if len(ids) != 1:
                raise LoadError("expected exactly one %s* symbol, found %d" % (SYMBOL_PREFIX, len(ids)))
            plugin_id = ids[0]
        elif plugin_id not in ids:
            raise LoadError("no symbol %s%s" % (SYMBOL_PREFIX, plugin_id))
        self.path, self.id = path, plugin_id
        try:
            lib = ctypes.CDLL(os.path.abspath(path))
        except OSError as e:
            raise LoadError(str(e)) from None
        entry = getattr(lib, SYMBOL_PREFIX + plugin_id)
        entry.restype = ctypes.POINTER(_Table)
        entry.argtypes = []
        ptr = entry()
        if not ptr:
            raise LoadError("the entry returned no table")
        self._lib, self._t = lib, ptr.contents
        if self._t.abi_version != 1:
            raise LoadError("unsupported ABI version %d" % self._t.abi_version)
        ctx = self.context()
        try:
            self.manifest_bytes = ctx.manifest()
        finally:
            ctx.close()

    def context(self) -> "NativeContext":
        h = self._t.new_context()
        if not h:
            raise Trap()
        return NativeContext(self, h)


class NativeContext:
    def __init__(self, lib: NativeLibrary, handle: int):
        self._lib, self._h = lib, handle
        self._t = lib._t

    def close(self) -> None:
        if self._h:
            self._t.free_context(self._h)
            self._h = 0

    def __del__(self):
        try:
            self.close()
        except Exception:
            pass

    def _out(self, packed: int) -> bytes:
        if not packed:
            raise Trap()
        base = self._t.arena_base(self._h)  # the arena may have moved: ask again after every call
        if not base:
            raise Trap()
        return ctypes.string_at(base + (packed >> 32), packed & 0xFFFFFFFF)

    def step(self, data: bytes) -> bytes:
        if not self._h:
            raise Trap()
        off = self._t.alloc(self._h, len(data))
        base = self._t.arena_base(self._h)
        if not off or not base:
            raise Trap()
        ctypes.memmove(base + off, data, len(data))
        return self._out(self._t.step(self._h, off, len(data)))

    def manifest(self) -> bytes:
        return self._out(self._t.manifest(self._h))


# ---------- WASM modules ----------


class WasmModule:
    """A WASM plugin module run by wasmtime-py configured to the profile (spec/wasm-profile.md): the
    allowed features on, everything else off, no imports. ``wasmtime`` is imported here, not at import
    of this module, so hosts without it can use the other loaders."""

    # Switches that must be off; names are wasmtime-py Config properties (write-only, so they cannot be
    # probed with hasattr). A switch this wasmtime-py version lacks is listed in ``unswitched``: the
    # profile's feature cannot be turned off through it, so the host must not trust it for that feature.
    _OFF = (
        "wasm_simd", "wasm_relaxed_simd", "wasm_threads", "wasm_memory64", "wasm_multi_memory", "wasm_reference_types",
        "wasm_function_references", "wasm_gc", "wasm_tail_call", "wasm_extended_const", "wasm_custom_page_sizes",
        "wasm_wide_arithmetic", "wasm_exceptions", "wasm_component_model", "wasm_stack_switching",
    )

    # wasmtime-py 51 segfaults when these two are turned off (Engine creation), so they are left at the
    # library default and reported in ``unswitched``: the Python WASM loader does not enforce them.
    _CRASHES = ("wasm_simd", "wasm_reference_types")

    def __init__(self, path: Optional[str] = None, data: Optional[bytes] = None):
        try:
            import wasmtime
        except ImportError:
            raise LoadError("wasmtime is not installed (pip install wasmtime)") from None
        self._w = wasmtime
        cfg = wasmtime.Config()
        cfg.consume_fuel = True
        for name in ("wasm_multi_value", "wasm_bulk_memory"):
            setattr(cfg, name, True)
        self.unswitched: List[str] = []
        for name in self._OFF:
            if name in self._CRASHES:
                self.unswitched.append(name)
                continue
            # A plain setattr of an unknown name would silently create an attribute: check it is a property.
            if not isinstance(getattr(type(cfg), name, None), property):
                self.unswitched.append(name)
                continue
            try:
                setattr(cfg, name, False)
            except Exception:
                self.unswitched.append(name)
        self.engine = wasmtime.Engine(cfg)
        try:
            self.module = wasmtime.Module(self.engine, data) if data is not None else wasmtime.Module.from_file(self.engine, path)
        except Exception as e:
            raise LoadError("not a valid WASM module for the profile: %s" % e) from None
        if list(self.module.imports):
            raise LoadError("a plugin module imports nothing")
        ctx = self.context()
        try:
            self.manifest_bytes = ctx.manifest()
        finally:
            ctx.close()

    def context(self) -> "WasmContext":
        return WasmContext(self)


class WasmContext:
    """One instance with one live context; a trap makes it unusable (the host takes a fresh one)."""

    def __init__(self, module: WasmModule):
        w = module._w
        self._w = w
        self._store = w.Store(module.engine)
        self._store.set_limits(memory_size=MAX_MEMORY, instances=1, memories=1, tables=1)
        self._dead = False
        try:
            self._store.set_fuel(STEP_FUEL)
            inst = w.Instance(self._store, module.module, [])
            self._e = inst.exports(self._store)
            self._mem = self._e["memory"]
            if self._call("pparse_abi_version") != 1:
                raise LoadError("unsupported ABI version")
            self._ctx = self._call("pparse_new")
        except (w.WasmtimeError, w.Trap, KeyError) as e:
            raise LoadError("cannot instantiate the module: %s" % e) from None
        if not self._ctx:
            raise Trap()

    def _call(self, name: str, *args):
        return self._e[name](self._store, *args)

    def close(self) -> None:
        if not self._dead and getattr(self, "_ctx", 0):
            try:
                self._call("pparse_free", self._ctx)
            except Exception:
                pass
        self._dead = True

    def _read(self, packed: int) -> bytes:
        if not packed:
            raise Trap()
        addr, n = packed >> 32, packed & 0xFFFFFFFF
        return bytes(self._mem.read(self._store, addr, addr + n))

    def _guard(self, f):
        if self._dead:
            raise Trap()
        try:
            self._store.set_fuel(STEP_FUEL)
            return f()
        except (self._w.WasmtimeError, self._w.Trap):
            self._dead = True
            raise Trap() from None

    def step(self, data: bytes) -> bytes:
        def go():
            addr = self._call("pparse_alloc", self._ctx, len(data))
            if not addr:
                raise Trap()
            self._mem.write(self._store, data, addr)
            return self._read(self._call("pparse_step", self._ctx, addr, len(data)))

        return self._guard(go)

    def manifest(self) -> bytes:
        return self._guard(lambda: self._read(self._call("pparse_manifest", self._ctx)))


# ---------- RPC processes ----------


class RpcCommand:
    def __init__(self, program: str, args=(), env: Optional[Dict[str, str]] = None):
        self.program, self.args, self.env = program, list(args), dict(env or {})


class _SessionBase:
    """Maps the driver's inputs (full fixed state first, then digest) to the RPC protocol."""

    def __init__(self):
        self._sent_fixed = set()

    def exchange(self, frame: bytes) -> bytes:  # pragma: no cover
        raise NotImplementedError

    def step(self, data: bytes) -> bytes:
        try:
            i = msg.decode_input(data)
        except cbor.CborError:
            raise Trap() from None
        if isinstance(i.fixed, msg.FixedFull):
            digest = i.fixed.digest
            if digest not in self._sent_fixed:
                reply = self.exchange(sdk._frame("fixed", cbor.encode(digest), cbor.encode(i.fixed.value)))
                if _frame_name(reply) != "fixed":
                    raise Trap()
                self._sent_fixed.add(digest)
            i = replace(i, fixed=msg.FixedDigest(digest))
            data = msg.encode_input(i)
        reply = self.exchange(sdk._frame("step", data))
        r = cbor.Reader(reply)
        try:
            r.array()
            if r.text() != "step":
                raise Trap()
        except cbor.CborError:
            raise Trap() from None
        return bytes(reply[r.pos:])


def _frame_name(frame: bytes) -> Optional[str]:
    try:
        r = cbor.Reader(frame)
        r.array()
        return r.text()
    except cbor.CborError:
        return None


class RpcContext(_SessionBase):
    """One session with a plugin process. A timeout, a broken frame or a crash kills the process and
    traps; the retry then starts a fresh process."""

    def __init__(self, command: RpcCommand, timeout: float = 60.0):
        super().__init__()
        self.timeout, self._dead = timeout, False
        env = dict(os.environ)
        env.update(command.env)
        try:
            self._p = subprocess.Popen([command.program] + command.args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
        except OSError as e:
            raise LoadError("cannot start the plugin process: %s" % e) from None
        self._fd = self._p.stdout.fileno()
        self._buf = b""

    def _read_exact(self, n: int, deadline: float) -> bytes:
        while len(self._buf) < n:
            left = deadline - time.monotonic()
            if left <= 0:
                raise TimeoutError
            ready, _, _ = select.select([self._fd], [], [], left)
            if not ready:
                raise TimeoutError
            chunk = os.read(self._fd, max(n - len(self._buf), 1 << 16))
            if not chunk:
                raise EOFError
            self._buf += chunk
        out, self._buf = self._buf[:n], self._buf[n:]
        return out

    def exchange(self, frame: bytes) -> bytes:
        if self._dead:
            raise Trap()
        try:
            self._p.stdin.write(struct.pack(">I", len(frame)) + frame)
            self._p.stdin.flush()
            deadline = time.monotonic() + self.timeout
            (n,) = struct.unpack(">I", self._read_exact(4, deadline))
            if n > sdk.FRAME_CAP:  # checked before allocating
                raise ValueError("frame over the cap")
            return self._read_exact(n, deadline)
        except (OSError, EOFError, TimeoutError, ValueError, struct.error):
            self.kill()
            raise Trap() from None

    def manifest(self) -> bytes:
        reply = self.exchange(sdk._frame("manifest"))
        r = cbor.Reader(reply)
        try:
            r.array()
            if r.text() != "manifest":
                raise ValueError
            start = r.pos
            msg.MANIFEST.dec(r)
            return bytes(reply[start : r.pos])
        except (cbor.CborError, ValueError):
            self.kill()
            raise Trap() from None

    def kill(self) -> None:
        self._dead = True
        try:
            self._p.stdin.close()
        except OSError:
            pass
        if self._p.poll() is None:
            self._p.kill()
        self._p.wait()
        self._p.stdout.close()

    def close(self) -> None:
        if not self._dead:
            try:
                self._p.stdin.write(struct.pack(">I", len(sdk._frame("shutdown"))) + sdk._frame("shutdown"))
                self._p.stdin.flush()
            except OSError:
                pass
            self._dead = True
            try:
                self._p.stdin.close()
            except OSError:
                pass
            try:
                self._p.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self._p.kill()
                self._p.wait()
            self._p.stdout.close()

    def __del__(self):
        try:
            if getattr(self, "_p", None) is not None and self._p.poll() is None:
                self.kill()
        except Exception:
            pass


# ---------- Python plugins in-process ----------


class InProcessContext(_SessionBase):
    """A Python plugin (``sdk.Plugin``) run through the SDK's own session, with no process: the same
    code path an RPC plugin runs, minus the pipes."""

    def __init__(self, plugin: sdk.Plugin):
        super().__init__()
        self.session = sdk.Session(plugin)

    def exchange(self, frame: bytes) -> bytes:
        reply = self.session.handle(frame)
        if reply is None:
            raise Trap()
        return reply

    def close(self) -> None:
        pass


# ---------- the set the driver uses ----------


class PluginSet(Plugins):
    """Plugins by id, from any loaders. Implements ``driver.Plugins``."""

    def __init__(self):
        self._by_id: Dict[str, Tuple[str, object]] = {}  # id -> (version, context factory)
        self._extra: Dict[str, Tuple[int, list]] = {}  # of their manifests: inputs and takes
        self._with_fields = set()  # those with the role ``fields``
        self._scanner = None
        #: The bundle file of each profile that has one.
        self.files: Dict[str, str] = {}
        self.embedded: Dict[str, bytes] = {}

    def _register(self, manifest_bytes: bytes, factory, plugin_id: Optional[str] = None) -> msg.Manifest:
        try:
            m = msg.decode_manifest(manifest_bytes)
        except cbor.CborError as e:
            raise LoadError("invalid manifest: %s" % e) from None
        if m.abi_version != 1:
            raise LoadError("unsupported ABI version %d" % m.abi_version)
        if plugin_id is not None and m.id != plugin_id:
            raise LoadError("the manifest id %r does not match the plugin id %r" % (m.id, plugin_id))
        if m.id in self._by_id:
            raise LoadError("duplicate plugin id %s" % m.id)
        self._by_id[m.id] = (m.version, factory)
        self._extra[m.id] = (m.inputs or 1, m.takes or [])
        if "fields" in m.roles:
            self._with_fields.add(m.id)
        self._table().add_manifest(m)
        return m

    def _table(self):
        if self._scanner is None:
            from .scanner import Scanner

            self._scanner = Scanner()
        return self._scanner

    def scanner(self):
        return self._scanner

    def use_scanner(self, scanner) -> None:
        """Identify with this table (which may have the profiles of bundles) for the plugins of this set."""
        scanner.retain_plugins(self._by_id)
        self._scanner = scanner

    def bundle_file(self, profile: str) -> Optional[bytes]:
        if profile in self.embedded:
            return self.embedded[profile]
        try:
            with open(self.files[profile], "rb") as f:
                return f.read()
        except (KeyError, OSError):
            return None

    def register(self, plugin_id: str, version: str, factory, manifest: Optional[msg.Manifest] = None) -> None:
        """Add a plugin whose manifest the caller already has (discovery read it): ``factory()`` gives a context."""
        if plugin_id in self._by_id:
            raise LoadError("duplicate plugin id %s" % plugin_id)
        self._by_id[plugin_id] = (version, factory)
        if manifest is not None:
            self._extra[plugin_id] = (manifest.inputs or 1, manifest.takes or [])
            if "fields" in manifest.roles:
                self._with_fields.add(plugin_id)

    def add_native(self, path: str, plugin_id: Optional[str] = None) -> msg.Manifest:
        lib = NativeLibrary(path, plugin_id)
        return self._register(lib.manifest_bytes, lib.context, lib.id)

    def add_wasm(self, path: Optional[str], data: Optional[bytes] = None) -> msg.Manifest:
        """A WASM plugin from its file, or from its bytes (an embedded plugin)."""
        mod = WasmModule(data=data) if data is not None else WasmModule(path)
        return self._register(mod.manifest_bytes, mod.context)

    def add_rpc(self, command: RpcCommand, plugin_id: Optional[str] = None, timeout: float = 60.0) -> msg.Manifest:
        probe = RpcContext(command, timeout)
        try:
            manifest = probe.manifest()
        except Trap:
            raise LoadError("the plugin process did not answer the manifest request with a valid manifest") from None
        finally:
            probe.close()
        return self._register(manifest, lambda: RpcContext(command, timeout), plugin_id)

    def add_python(self, factory, plugin_id: Optional[str] = None) -> msg.Manifest:
        """``factory()`` returns a fresh ``sdk.Plugin``."""
        manifest = msg.encode_manifest(factory().manifest())
        return self._register(manifest, lambda: InProcessContext(factory()), plugin_id)

    def inputs(self, codec: str) -> int:
        return self._extra.get(codec, (1, []))[0]

    def takes(self, parser: str) -> list:
        return self._extra.get(parser, (1, []))[1]

    def fields(self, parser: str) -> bool:
        return parser in self._with_fields

    def ids(self) -> List[str]:
        return sorted(self._by_id)

    def version(self, parser: str) -> Optional[str]:
        e = self._by_id.get(parser)
        return e[0] if e else None

    def context(self, parser: str):
        e = self._by_id.get(parser)
        if e is None:
            return None
        try:
            return e[1]()
        except (Trap, LoadError):
            return None
