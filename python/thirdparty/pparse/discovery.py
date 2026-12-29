"""Plugin discovery from directories (spec/abi-v1.md, "Discovery files"); the Python twin of
``pparse-platform``'s discovery.

A directory is scanned for four kinds of file: ``*.so`` (native; the id is the suffix of its
``pparse_plugin_v1_<id>`` symbol), ``*.wasm``, ``*.pparse-rpc`` (a descriptor: ``exec``, ``arg``, ``env``
lines) and ``*.pparse-bundle`` (a CBOR schema bundle whose data files sit next to it). The manifest comes
from the plugin itself and is cached by the SHA-256 of the file (for an RPC descriptor: of the descriptor
plus the program file), in memory and optionally in a cache directory. Bundles are verified on every
scan. Files that cannot be used are reported with a reason, never silently dropped.

**Embedded files** (``Discovery.add_embedded``) are files held in memory: WASM plugins, schema bundles and the
data files of bundles, by a relative name. They are found after the directories, so a plugin in a given
directory takes the place of an embedded one with the same id.

**Installed packages** (``Discovery.add_installed``, installed.py) name their plugins with entry points. They are found last: compiled plugins
and bundles in the folder of a package, as in a directory, and Python plugins, which run in this process.

**Remote sources** (``Discovery.add_remote``, remote.py) are stores on a web server, mirrored into a cache folder by hash on each scan and
then searched like a directory. From a source that is not trusted, native and RPC plugins are refused. The CLI embeds the files of the package folder
``thirdparty/pparse/embedded`` when there are any, as the Rust host embeds those of ``PPARSE_EMBED``.
"""

from __future__ import annotations

import hashlib
import os
from dataclasses import dataclass, field
from typing import Callable, Dict, List, Optional, Tuple

from . import cbor, msg
from .driver import Trap
from .installed import Installed, installed
from .loaders import (
    InProcessContext, LoadError, NativeLibrary, PluginSet, RpcCommand, RpcContext, WasmModule, library_symbols,
)
from .objects import NATIVE, OWN, source_scheme
from .scanner import Scanner
from .signature import Refused, Verifier

MAX_DEPTH = 8


@dataclass
class PluginInfo:
    id: str
    version: str
    kind: str  # how it is loaded: native, wasm or rpc (the file decides, not the manifest), or python
    hash: bytes
    path: str  # the library, module or descriptor
    command: Optional[RpcCommand]
    manifest_bytes: bytes
    data: Optional[bytes] = None  # the module, for an embedded plugin
    factory: Optional[Callable] = None  # what makes a Python plugin of an installed package

    def manifest(self) -> msg.Manifest:
        return msg.decode_manifest(self.manifest_bytes)


@dataclass
class ProfileInfo:
    name: str
    plugin: str
    source: Tuple[str, Optional[str]]  # ("manifest", None) or ("bundle", bundle id)
    fixed: Optional[bytes] = None  # canonical CBOR of an inline manifest fixed state
    bundle_file: Optional[str] = None  # a manifest profile's named bundle file, unresolved
    data_file: Optional[str] = None  # a bundle profile's verified data file
    data_embedded: Optional[bytes] = None  # the same for an embedded bundle: the data itself

    def data(self) -> Optional[bytes]:
        """The bundle data of the profile, from its file or from memory."""
        if self.data_embedded is not None:
            return self.data_embedded
        if self.data_file is None:
            return None
        try:
            with open(self.data_file, "rb") as f:
                return f.read()
        except OSError:
            return None


@dataclass
class BundleInfo:
    id: str
    plugin: str
    path: str
    bytes: bytes

    def bundle(self) -> msg.SchemaBundle:
        return msg.decode_bundle(self.bytes)


@dataclass
class Skipped:
    path: str
    reason: str


@dataclass
class DiscoveryStats:
    loads: int = 0  # plugins started or loaded to ask for their manifest
    cache_hits: int = 0  # manifests answered from the cache by file hash


class Registry:
    """Everything one scan found."""

    def __init__(self):
        self._plugins: Dict[str, PluginInfo] = {}
        self._profiles: Dict[str, ProfileInfo] = {}
        self.bundles: List[BundleInfo] = []
        self.skipped: List[Skipped] = []
        self.sources: Dict[str, str] = {}  # programs that are sources, by their schemes. Nothing has started them
        self.folders: List[str] = []  # those of the installed packages
        self._names: set = set()  # of plugins and profiles, and their aliases

    def _take(self, *entries) -> Optional[Tuple[str, str]]:
        """Reserve the names of these (name, identification). If one is taken, none is, and it comes back as (name of the entry, taken name)."""
        new = set()
        for name, i in entries:
            for n in [name] + (i.aliases or []):
                if n in self._names or n in new:
                    return name, n
                new.add(n)
        self._names |= new
        return None

    def plugin(self, id: str) -> Optional[PluginInfo]:
        return self._plugins.get(id)

    def plugins(self) -> List[PluginInfo]:
        return [self._plugins[k] for k in sorted(self._plugins)]

    def profile(self, name: str) -> Optional[ProfileInfo]:
        return self._profiles.get(name)

    def profiles(self) -> List[ProfileInfo]:
        return [self._profiles[k] for k in sorted(self._profiles)]

    def scanner(self) -> Scanner:
        """The identification table for everything found: each plugin and its manifest profiles, and the
        profiles of verified bundles (opened with the bundle file's name as a bundle file)."""
        s = Scanner()
        for p in self.plugins():
            s.add_manifest(p.manifest(), lambda name, id=p.id: name in self._profiles and self._profiles[name].plugin == id)
        for b in self.bundles:
            bundle = b.bundle()
            for p in bundle.profiles:
                s.add_bundle_profile(bundle.plugin, p.name, p.file, p.identification)
        return s

    def plugin_set(self, rpc_timeout: float = 60.0) -> Tuple[PluginSet, List[Tuple[str, str]]]:
        """The loaders for everything found, as one ``Plugins`` for the driver. Plugins that now fail to
        load (the file changed since the scan, say) are listed with the reason and left out."""
        ps, failed = PluginSet(), []
        for p in self.plugins():
            try:
                if p.kind == "native":
                    ps.add_native(p.path, p.id)
                elif p.kind == "wasm":
                    ps.add_wasm(p.path, data=p.data)
                elif p.kind == "python":
                    ps.register(p.id, p.version, lambda f=p.factory: InProcessContext(f()), p.manifest())
                else:
                    command = p.command
                    ps.register(p.id, p.version, lambda c=command: RpcContext(c, rpc_timeout), p.manifest())
            except LoadError as e:
                failed.append((p.id, str(e)))
        ps.use_scanner(self.scanner())
        ps.files = {p.name: p.data_file for p in self.profiles() if p.data_file}
        ps.embedded = {p.name: p.data_embedded for p in self.profiles() if p.data_embedded is not None}
        return ps, failed


class Discovery:
    """Scans directories for plugins and keeps the manifest cache between scans."""

    def __init__(self, cache_dir: Optional[str] = None, rpc_timeout: float = 60.0):
        self.roots: List[str] = []
        self.remotes: list = []
        self.embedded: List[Tuple[str, bytes]] = []
        self.installed: List[Installed] = []
        self.cache_dir = cache_dir
        self.rpc_timeout = rpc_timeout
        self._cache: Dict[str, bytes] = {}
        self.stats = DiscoveryStats()
        #: files of trusted keys: by ("directory" or "remote", which one), and by None for the sources without keys of their own
        self._keys: Dict[Optional[Tuple[str, int]], str] = {}
        self._signed = False
        self._verifier = Verifier()

    def add_directory(self, path: str) -> "Discovery":
        """Search this directory (recursively) on every scan."""
        self.roots.append(path)
        return self

    def add_remote(self, url: str, trusted: bool, cache: str) -> "Discovery":
        """A store on a web server with ``pparse-index.txt`` at its root (remote.py): mirrored into ``cache`` on every scan. Unless
        ``trusted``, only its WASM plugins and bundles are used."""
        from .remote import RemoteSource

        self.remotes.append(RemoteSource(url, trusted, cache))
        return self

    def trust_keys(self, source: Optional[Tuple[str, int]], file: str) -> "Discovery":
        """The keys that may sign the plugins of a source, ``("directory", i)`` or ``("remote", i)`` in the order they were added, or None
        for every source without keys of its own: a file of ``allowed_signers`` (signature.py). A file whose signature is not good is
        refused before anything of it is loaded. A remote source with keys can be used from its cache when its index cannot be had;
        every file then needs a good signature. Signatures do not make a source trusted."""
        self._keys[source] = file
        return self

    def require_signatures(self) -> "Discovery":
        """Refuse plugin files without a signature. Otherwise only a signature that is not good is a reason to refuse one."""
        self._signed = True
        return self

    def _keys_of(self, source: Tuple[str, int]) -> Optional[str]:
        return self._keys.get(source, self._keys.get(None))

    def _verify(self, path: str, source: Tuple[str, int], cached: bool) -> None:
        """``_Unusable`` if the signature of a file does not allow its use. The files of a bundle are covered by the digests in it; the
        program of an RPC plugin, if the descriptor gives a path to it, needs a signature of its own."""
        if not path.endswith((*NATIVE, ".wasm", ".pparse-rpc", ".pparse-bundle")) and not source_scheme(os.path.basename(path)):
            return
        keys, required = self._keys_of(source), self._signed or cached
        if keys is None and not required:
            return
        data = _read(path)
        try:
            self._verifier.check(path, data, keys, required)
        except Refused as e:
            raise _Unusable(str(e)) from None
        if path.endswith(".pparse-rpc"):
            program = _parse_descriptor(data, os.path.dirname(path) or ".").program
            if "/" in program:
                try:
                    self._verifier.check(program, _read(program), keys, required)
                except (Refused, _Unusable) as e:
                    raise _Unusable("its program: %s" % e) from None

    def add_embedded(self, files) -> "Discovery":
        """Files held in memory, as (relative name, bytes) pairs: found on every scan, after the directories."""
        self.embedded.extend((n.replace("\\", "/"), bytes(b)) for n, b in files)
        return self

    def add_installed(self, found: Optional[List[Installed]] = None) -> "Discovery":
        """The plugins that installed packages name with entry points (installed.py): found on every scan, after all others."""
        self.installed.extend(installed() if found is None else found)
        return self

    def scan(self) -> Registry:
        """Scan all directories now. Files added since the last scan are found; a file whose bytes changed
        has a new hash, so its cache entry is not used."""
        self.stats = DiscoveryStats()
        reg = Registry()
        # The files of each source, and whether the source could not be asked.
        sources: List[tuple] = []
        for i, root in enumerate(self.roots):
            found: List[str] = []
            _walk(root, 0, found, reg.skipped)
            sources.append((("directory", i), False, found))
        for i, remote in enumerate(self.remotes):
            found, cached = [], False
            try:
                reg.skipped.extend(Skipped(p, r) for p, r in remote.sync())
            except (OSError, ValueError) as e:
                reason = str(getattr(e, "reason", None) or e)
                cached = self._keys_of(("remote", i)) is not None and os.path.isdir(remote.mirror)
                if cached:
                    reason += "; what the cache has of it is used if its signature is good"
                reg.skipped.append(Skipped(remote.url, reason))
                if not cached:
                    continue
            _walk(remote.mirror, 0, found, reg.skipped)
            sources.append((("remote", i), cached, found))
        files: List[str] = []
        refused = set()
        for source, cached, found in sources:
            for path in sorted(found):
                try:
                    reason = next((r for r in (x.refuses(path) for x in self.remotes) if r), None)
                    if reason:
                        raise _Unusable(reason)
                    self._verify(path, source, cached)
                    files.append(path)
                except _Unusable as e:
                    reg.skipped.append(Skipped(path, str(e)))
                    refused.add(path)
        # A file that one source refuses is not used from another.
        files = [p for p in files if p not in refused]
        bundles = self._plugin_files(reg, files)
        embedded = sorted(self.embedded, key=lambda e: e[0])
        for name, data in embedded:
            if name.endswith(".wasm"):
                try:
                    h = hashlib.sha256(data).digest()
                    manifest = self._manifest(h.hex(), None, lambda data=data: WasmModule(data=data).manifest_bytes)
                except _Unusable as e:
                    reg.skipped.append(Skipped("embedded:" + name, str(e)))
                    continue
                _add_plugin(reg, "embedded:" + name, _Found(h, manifest, "wasm", "embedded:" + name, None, data))
        # Those of installed packages come after all other plugins, and so do their bundles.
        late = self._plugin_files(reg, self._installed(reg))
        self._installed_python(reg)
        for path in bundles:
            try:
                _add_bundle(reg, path)
            except _Unusable as e:
                reg.skipped.append(Skipped(path, str(e)))
        files = dict(embedded)
        for name, data in embedded:
            if name.endswith(".pparse-bundle"):
                folder = name.rpartition("/")[0]
                try:
                    _add_bundle(reg, "embedded:" + name, data, lambda rel, folder=folder: files.get(folder + "/" + rel if folder else rel))
                except _Unusable as e:
                    reg.skipped.append(Skipped("embedded:" + name, str(e)))
        for path in late:
            try:
                _add_bundle(reg, path)
            except _Unusable as e:
                reg.skipped.append(Skipped(path, str(e)))
        return reg

    def _plugin_files(self, reg: Registry, files: List[str]) -> List[str]:
        """Adds the plugins among these files. The bundles, which need all plugins to be there, come back."""
        bundles = []
        for path in sorted(set(files)):
            name = os.path.basename(path)
            if source_scheme(name):
                reg.sources.setdefault(source_scheme(name), path)
                continue
            if name.endswith(OWN):
                finder = self._native
            elif name.endswith(NATIVE):
                reg.skipped.append(Skipped(path, "a native plugin for another system"))
                continue
            elif name.endswith(".wasm"):
                finder = self._wasm
            elif name.endswith(".pparse-rpc"):
                finder = self._rpc
            elif name.endswith(".pparse-bundle"):
                bundles.append(path)
                continue
            else:
                continue
            try:
                found = finder(path)
            except _Unusable as e:
                reg.skipped.append(Skipped(path, str(e)))
                continue
            for f in found:
                _add_plugin(reg, path, f)
        return bundles

    def _installed(self, reg: Registry) -> List[str]:
        """The files in the packages without code that installed wheels name."""
        files: List[str] = []
        for i in self.installed:
            if i.is_python:
                continue
            try:
                found: List[str] = []
                for folder in i.folders():
                    reg.folders.append(folder)
                    _walk(folder, 0, found, reg.skipped)
            except ImportError as e:
                reg.skipped.append(Skipped("%s:%s" % (i.package, i.value), str(e)))
                continue
            for path in sorted(found):
                try:
                    self._verify(path, ("installed", 0), False)
                    files.append(path)
                except _Unusable as e:
                    reg.skipped.append(Skipped(path, str(e)))
        return files

    def _installed_python(self, reg: Registry) -> None:
        """Adds the Python plugins of installed packages. A compiled one with the same id goes first."""
        for i in self.installed:
            if not i.is_python:
                continue
            place = "%s:%s" % (i.package, i.value)
            try:
                if self._signed or self._keys_of(("installed", 0)) is not None:
                    raise _Unusable("a plugin in Python has no signature")
                _add_plugin(reg, place, _python_plugin(i, place))
            except _Unusable as e:
                reg.skipped.append(Skipped(place, str(e)))

    # ---------- manifests ----------

    def _manifest(self, key: str, plugin_id: Optional[str], load: Callable[[], bytes]) -> bytes:
        def acceptable(b: bytes) -> bool:
            try:
                m = msg.decode_manifest(b)
            except cbor.CborError:
                return False
            return plugin_id is None or m.id == plugin_id

        b = self._cache.get(key)
        if b is not None and acceptable(b):
            self.stats.cache_hits += 1
            return b
        if self.cache_dir:
            try:
                with open(os.path.join(self.cache_dir, key + ".manifest"), "rb") as f:
                    b = f.read()
            except OSError:
                b = None
            if b is not None and acceptable(b):
                self.stats.cache_hits += 1
                self._cache[key] = b
                return b
        self.stats.loads += 1
        try:
            b = load()
        except (LoadError, Trap) as e:
            raise _Unusable(str(e) or "the plugin could not be loaded") from None
        if not acceptable(b):
            raise _Unusable("the plugin sent a manifest that does not decode")
        if self.cache_dir:
            try:
                os.makedirs(self.cache_dir, exist_ok=True)
                tmp = os.path.join(self.cache_dir, "%s.tmp%d" % (key, os.getpid()))
                with open(tmp, "wb") as f:
                    f.write(b)
                os.replace(tmp, os.path.join(self.cache_dir, key + ".manifest"))
            except OSError:
                pass
        self._cache[key] = b
        return b

    def _native(self, path: str) -> list:
        data = _read(path)
        h = hashlib.sha256(data).digest()
        try:
            ids = [s[len("pparse_plugin_v1_"):] for s in library_symbols(path)]
        except LoadError as e:
            msg_ = str(e)
            raise _Unusable("not an ELF64 shared object with a dynamic symbol table" if msg_.startswith("not a") and OWN == ".so" else msg_) from None
        if not ids:
            raise _Unusable("exports no pparse_plugin_v1_<id> symbol")
        out = []
        for pid in ids:
            manifest = self._manifest("%s-%s" % (h.hex(), pid), pid, lambda pid=pid: NativeLibrary(path, pid).manifest_bytes)
            out.append(_Found(h, manifest, "native", path, None))
        return out

    def _wasm(self, path: str) -> list:
        data = _read(path)
        h = hashlib.sha256(data).digest()
        manifest = self._manifest(h.hex(), None, lambda: WasmModule(data=data).manifest_bytes)
        return [_Found(h, manifest, "wasm", path, None)]

    def _rpc(self, path: str) -> list:
        text = _read(path)
        command = _parse_descriptor(text, os.path.dirname(path) or ".")
        # The program's bytes count when it is a file: a new build of the plugin is a new entry.
        keyed = text
        try:
            with open(command.program, "rb") as f:
                keyed += f.read()
        except OSError:
            pass
        h = hashlib.sha256(keyed).digest()

        def load():
            ctx = RpcContext(command, self.rpc_timeout)
            try:
                return ctx.manifest()
            finally:
                ctx.close()

        manifest = self._manifest(h.hex(), None, load)
        return [_Found(h, manifest, "rpc", path, command)]


class _Unusable(Exception):
    pass


def _python_plugin(i: Installed, place: str) -> "_Found":
    """A foreign module can fail in any way when it is imported, and so can the plugin in it."""
    try:
        factory = i.factory()
        manifest = msg.encode_manifest(factory().manifest())
    except Exception as e:
        raise _Unusable("cannot be loaded: %s: %s" % (type(e).__name__, e)) from None
    return _Found(hashlib.sha256(manifest).digest(), manifest, "python", place, None, factory=factory)


@dataclass
class _Found:
    hash: bytes
    manifest: bytes
    kind: str
    path: str
    command: Optional[RpcCommand]
    data: Optional[bytes] = None
    factory: Optional[Callable] = None


def _read(path: str) -> bytes:
    try:
        with open(path, "rb") as f:
            return f.read()
    except OSError as e:
        raise _Unusable("cannot read: %s" % e.strerror) from None


def _parse_descriptor(raw: bytes, directory: str) -> RpcCommand:
    """Lines: ``exec <program>`` (once), ``arg <text>``, ``env KEY=VALUE``; ``#`` starts a comment line."""
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        raise _Unusable("descriptor is not UTF-8") from None
    program, args, env = None, [], {}
    for n, line in enumerate(text.split("\n"), 1):
        line = line.rstrip("\r")
        if line.strip() == "" or line.lstrip().startswith("#"):
            continue
        word, _, rest = line.partition(" ")
        if word == "exec" and program is None and rest:
            # A relative path with a slash is the descriptor's neighbour; a bare name is looked up on PATH.
            program = os.path.join(directory, rest) if "/" in rest and not os.path.isabs(rest) else rest
        elif word == "arg":
            args.append(rest)
        elif word == "env":
            k, eq, v = rest.partition("=")
            if not eq:
                raise _Unusable("line %d: env needs KEY=VALUE" % n)
            env[k] = v
        else:
            raise _Unusable("line %d: expected `exec <program>` (once), `arg <text>` or `env KEY=VALUE`" % n)
    if program is None:
        raise _Unusable("no `exec` line")
    return RpcCommand(program, args, env)


def _walk(directory: str, depth: int, out: List[str], skipped: List[Skipped]) -> None:
    try:
        entries = list(os.scandir(directory))
    except OSError as e:
        skipped.append(Skipped(directory, "cannot read directory: %s" % e.strerror))
        return
    for e in entries:
        # Symlinked directories are not followed (no loops); symlinked files are fine.
        if e.is_dir(follow_symlinks=False):
            if depth < MAX_DEPTH:
                _walk(e.path, depth + 1, out, skipped)
        elif e.is_file() or e.is_symlink():
            out.append(e.path)


def _add_plugin(reg: Registry, path: str, f: _Found) -> None:
    try:
        m = msg.decode_manifest(f.manifest)
    except cbor.CborError:
        reg.skipped.append(Skipped(path, "manifest does not decode"))
        return
    prev = reg._plugins.get(m.id)
    if prev is not None:
        reg.skipped.append(Skipped(path, "duplicate plugin id %s (already provided by %s)" % (m.id, prev.path)))
        return
    taken = reg._take((m.id, m.identification))
    if taken is not None:
        reg.skipped.append(Skipped(path, "name %s of plugin %s is already taken" % (taken[1], m.id)))
        return
    for p in m.profiles:
        taken = reg._take((p.name, p.identification))
        if taken is not None:
            what = "profile %s of plugin %s is already defined" % (p.name, m.id) if taken[1] == p.name else "name %s of profile %s of plugin %s is already taken" % (taken[1], p.name, m.id)
            reg.skipped.append(Skipped(path, what))
            continue
        fixed = None if p.fixed is None else cbor.encode(p.fixed)
        reg._profiles[p.name] = ProfileInfo(p.name, m.id, ("manifest", None), fixed, p.bundle_file, None)
    # `kind` is how the file is loaded: one crate built both ways reports one manifest kind.
    reg._plugins[m.id] = PluginInfo(m.id, m.version, f.kind, f.hash, f.path, f.command, f.manifest, f.data, f.factory)


def _add_bundle(reg: Registry, path: str, data: Optional[bytes] = None, embedded: Optional[Callable[[str], Optional[bytes]]] = None) -> None:
    """A bundle file, or with ``embedded`` one held in memory whose files that function gives by relative path."""
    if data is None:
        data = _read(path)
    try:
        b = msg.decode_bundle(data)
    except cbor.CborError:
        raise _Unusable("not a valid schema bundle") from None
    plugin = reg._plugins.get(b.plugin)
    if plugin is None:
        raise _Unusable("bundle for unknown plugin %s" % b.plugin)
    if plugin.version != b.plugin_version:
        raise _Unusable("bundle is for %s version %s, found %s" % (b.plugin, b.plugin_version, plugin.version))
    directory = os.path.dirname(path) or "."
    resolved: Dict[str, object] = {}  # a path, or the bytes of an embedded file
    for f in b.files:
        parts = f.path.replace("\\", "/").split("/")
        if os.path.isabs(f.path) or ".." in parts or f.path.startswith("/"):
            raise _Unusable("file path %s leaves the bundle directory" % f.path)
        if embedded is not None:
            content = embedded(f.path)
            if content is None:
                raise _Unusable("bundle file %s is not embedded" % f.path)
            full = content
        else:
            full = os.path.join(directory, f.path)
            try:
                with open(full, "rb") as fh:
                    content = fh.read()
            except OSError as e:
                raise _Unusable("cannot read bundle file %s: %s" % (f.path, e.strerror)) from None
        if hashlib.sha256(content).digest() != f.digest:
            raise _Unusable("bundle file %s does not match its digest" % f.path)
        resolved[f.path] = full
    for p in b.profiles:
        if p.file not in resolved:
            raise _Unusable("profile %s names %s, which the bundle does not list" % (p.name, p.file))
    taken = reg._take(*((p.name, p.identification) for p in b.profiles))
    if taken is not None:
        raise _Unusable("profile %s is already defined" % taken[0] if taken[0] == taken[1] else "name %s of profile %s is already taken" % (taken[1], taken[0]))
    for p in b.profiles:
        r = resolved[p.file]
        if embedded is not None:
            reg._profiles[p.name] = ProfileInfo(p.name, b.plugin, ("bundle", b.id), None, None, None, r)
        else:
            reg._profiles[p.name] = ProfileInfo(p.name, b.plugin, ("bundle", b.id), None, None, r)
    reg.bundles.append(BundleInfo(b.id, b.plugin, path, data))
