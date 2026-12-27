"""The ``pparse`` command line: parse a file with discovered plugins and print the tree, dump the store,
record the plugin steps, or replay a recording against a plugin. Same commands, options, output and exit
codes as the Rust CLI (``pparse-host``)."""

from __future__ import annotations

import base64
import hashlib
import math
import os
import sys
import uuid
from dataclasses import replace
from typing import List, Optional

from . import __version__
from . import cbor, identity
from .discovery import Discovery
from .driver import DONE, FAILED, IDLE, WAITING, Config, Driver, DriverError
from .fields import NoFields
from .memory import Memory, credentials, scheme, unknown
from .record import RecordingPlugins, replay as replay_recording
from . import hunt_search, scan, xmlproj
from .probe import PluginProber
from .scanner import Sample, ScanPolicy
from .objects import NATIVE
from .source_process import Process
from .sources import SourceSet, is_url
from .stopped import DAMAGED, CannotGoOn, files, settings, stretches
from .store import Store, StoreError
from .unipath import Resolver, UnipathError, is_source

USAGE = """\
usage:
  pparse parse FILE [--plugins DIR]... [--parser NAME] [--dump diag|json|bin|xml] [--fidelity index|values|resume]
                    [--budget N] [--size BYTES | --resume DUMP]
                    [--earlier UNIPATH]... [--shapes UNIPATH]
                    [--depth N] [--order breadth|depth] [--fresh-contexts] [--record DIR] [-v]
  pparse get UNIPATH... [--plugins DIR]... [--bytes | --id | --fields | --dump FORMAT] [the other options of parse]
  pparse scan DIR [--plugins DIR]... [--jobs N] [--depth N]   (every file under DIR: parser, state, nodes)
  pparse replay RECORDING --plugin ID [--plugins DIR]...
  pparse xml FILE [--fidelity index|values|resume]   (a binary dump to XML; FILE.xml to the binary dump)
  pparse plugins [--plugins DIR]... [--remote URL]... [--remote-trusted URL]... [--remote-cache DIR]

Plugin directories come from --plugins, or PPARSE_PLUGINS (separated as in PATH).
--signers FILE names the keys that may sign the plugins of the source given before it (--plugins, --remote), or if there is none those of
every source without keys of its own; --require-signatures refuses plugins that are not signed.
parse prints the tree; --dump prints the whole store instead. --budget N is the substeps a plugin
gets per step. --order picks which unloaded node loads next (default breadth). --record DIR writes DIR/<plugin>.steps for every plugin that ran; replay checks a
recording against a plugin.
get opens the one object a unipath leads to (FILE#ns+zip:/name#ns+json:/key; spec/unipath.md) and prints
its tree, loading only that object and what the path goes through. Several UNIPATHs are the parts of one.
--bytes writes the object's bytes instead, --id its UUIDs (spec/identity.md): of the path, of the node and of the data.
--fields says which bytes the values of a node were read from, for formats that tell (spec/fields.md): offset, length, name and path.
get also opens memory that a source gives, if this pparse has one for it (a program pparse-source-SCHEME among the plugins):
SCHEME:LOCATOR#dat+slice:/?offset=ADDRESS&length=N, such as dump:/tmp/core#dat+slice:/?offset=32512&length=512 (spec/source.md).
--parse-id UUID gives the parse this UUID instead of a new random one; --parse-id none leaves it out of the dump.
--earlier UNIPATH (once for each) names the updates that came before the file that is read, and --shapes UNIPATH the model whose
tensors have the shapes that the file leaves out, for formats that need them (NNR). They are never guessed.
--size BYTES says how long the file will be when all of it has arrived. A parse that needs bytes which are not there yet stops, with exit
code 3; --dump bin saves it. parse FILE --resume DUMP goes on from there, with what has arrived since."""


class CliError(Exception):
    pass


class Options:
    def __init__(self):
        self.positional: List[str] = []
        self.plugins: List[str] = []
        self.remotes: List[tuple] = []  # (URL, trusted)
        self.remote_cache: Optional[str] = None
        self.signers: List[tuple] = []  # (the source they are for, or None; a file)
        self.require_signatures = False
        self.source: Optional[tuple] = None  # the source given last
        self.programs: dict = {}  # the programs beside the plugins that are sources, by their schemes
        self.memories: list = []  # what was opened with them
        self.parser: Optional[str] = None
        self.plugin: Optional[str] = None
        self.dump: Optional[str] = None
        self.fidelity: Optional[str] = None
        self.budget: Optional[int] = None
        self.depth: Optional[int] = None
        self.jobs: Optional[int] = None
        self.order: Optional[str] = None
        self.fresh = False
        self.record: Optional[str] = None
        self.verbose = False
        self.bytes = False
        self.fields = False
        self.ids = False
        self.parse_id: Optional[str] = None
        self.size: Optional[int] = None
        self.resume: Optional[str] = None
        self.hunt = hunt_search.Choices()
        self.stats = False
        self.given: List[tuple] = []  # what the user gives beside the file: the option's name and a unipath


def _number(name: str, text: str) -> int:
    if not text.isascii() or not text.isdigit():
        raise CliError("%s takes a number" % name)
    return int(text)


def parse_args(args: List[str], environ=None) -> Options:
    environ = os.environ if environ is None else environ
    o = Options()
    it = iter(args)
    for a in it:
        def value(name: str) -> str:
            try:
                return next(it)
            except StopIteration:
                raise CliError("%s needs a value" % name) from None

        if a == "--plugins":
            o.source = ("directory", len(o.plugins))
            o.plugins.append(value(a))
        elif a in ("--remote", "--remote-trusted"):
            o.source = ("remote", len(o.remotes))
            o.remotes.append((value(a), a == "--remote-trusted"))
        elif a == "--signers":
            o.signers.append((o.source, value(a)))
        elif a == "--require-signatures":
            o.require_signatures = True
        elif a == "--remote-cache":
            o.remote_cache = value(a)
        elif a == "--parser":
            o.parser = value(a)
        elif a == "--plugin":
            o.plugin = value(a)
        elif a == "--dump":
            f = value(a)
            if f not in ("diag", "json", "bin", "xml"):
                raise CliError("--dump takes diag, json, bin or xml, not %s" % f)
            o.dump = f
        elif a == "--fidelity":
            f = value(a)
            if f not in ("index", "values", "resume"):
                raise CliError("--fidelity takes index, values or resume, not %s" % f)
            o.fidelity = f
        elif a == "--budget":
            o.budget = _number(a, value(a))
        elif a == "--depth":
            o.depth = _number(a, value(a))
        elif a == "--jobs":
            o.jobs = _number(a, value(a))
        elif a == "--memory-cap":
            raise CliError("--memory-cap needs the Rust host, whose estimate of what a store holds it is about")
        elif a == "--order":
            f = value(a)
            if f not in ("breadth", "depth"):
                raise CliError("--order takes breadth or depth, not %s" % f)
            o.order = f
        elif a == "--fresh-contexts":
            o.fresh = True
        elif a == "--record":
            o.record = value(a)
        elif a == "--bytes":
            o.bytes = True
        elif a == "--fields":
            o.fields = True
        elif a == "--id":
            o.ids = True
        elif a == "--earlier":
            o.given.append(("earlier", value(a)))
        elif a == "--shapes":
            o.given = [g for g in o.given if g[0] != "shapes"] + [("shapes", value(a))]
        elif a == "--size":
            o.size = _number(a, value(a))
        elif a == "--resume":
            o.resume = value(a)
        elif a == "--parse-id":
            o.parse_id = value(a)
        elif a in ("-v", "--verbose"):
            o.verbose = True
        elif a == "--stats":
            o.stats = True
        elif hunt_search.option(o.hunt, a, value):
            pass
        elif a == "--version":
            o.positional.insert(0, "version")
        elif a in ("-h", "--help"):
            o.positional.append("help")
        elif a.startswith("--"):
            raise CliError("unknown option %s\n%s" % (a, USAGE))
        else:
            o.positional.append(a)
    if not o.plugins and environ.get("PPARSE_PLUGINS"):
        o.plugins = [d for d in environ["PPARSE_PLUGINS"].split(os.pathsep) if d]
    return o


EMBEDDED = os.path.join(os.path.dirname(os.path.abspath(__file__)), "embedded")


def _embedded():
    """The files of the package folder ``embedded`` (put there when the package is built), by relative name."""
    out = []
    for folder, dirs, names in os.walk(EMBEDDED):
        dirs.sort()
        for n in sorted(names):
            if n.endswith((".wasm", ".pparse-bundle")) or not n.endswith((".py", ".pyc", *NATIVE, ".pparse-rpc")):
                path = os.path.join(folder, n)
                with open(path, "rb") as f:
                    out.append((os.path.relpath(path, EMBEDDED).replace(os.sep, "/"), f.read()))
    return out


def _discover(o: Options):
    embedded = _embedded()
    if not o.plugins and not embedded and not o.remotes:
        raise CliError("no plugin directory: use --plugins DIR or set PPARSE_PLUGINS")
    d = Discovery()
    for p in o.plugins:
        d.add_directory(p)
    # Remote stores are mirrored into the cache and searched after the directories.
    cache = o.remote_cache or os.path.join(os.environ.get("XDG_CACHE_HOME") or os.path.join(os.path.expanduser("~"), ".cache"), "pparse", "remote")
    for url, trusted in o.remotes:
        d.add_remote(url, trusted, cache)
    for source, file in o.signers:
        d.trust_keys(source, file)
    if o.require_signatures:
        d.require_signatures()
    # Built into the package: found after the directories, so a given directory takes the place of an embedded plugin.
    d.add_embedded(embedded)
    reg = d.scan()
    if o.verbose:
        for s in reg.skipped:
            print("skipped %s: %s" % (s.path, s.reason), file=sys.stderr)
    o.programs = reg.sources
    return reg


def _new_store(o: Options) -> Store:
    """An empty store with the UUID of this parse: that of --parse-id (or PPARSE_PARSE_ID), else a new one."""
    given = o.parse_id if o.parse_id is not None else os.environ.get("PPARSE_PARSE_ID") or None
    store = Store()
    if given is None:
        store.parse_id = uuid.uuid4()
    elif given != "none":
        try:
            store.parse_id = uuid.UUID(given)
            if len(given) != 36:
                raise ValueError
        except ValueError:
            raise CliError("--parse-id takes a UUID or none, not %s" % given) from None
    return store


def _plugins(o: Options, out) -> int:
    reg = _discover(o)
    for p in reg.plugins():
        print("%s %s %s" % (p.id, p.version, p.kind), file=out)
    for p in reg.profiles():
        print("profile %s (%s)" % (p.name, p.plugin), file=out)
    return 0


def _parse(o: Options, out) -> int:
    if len(o.positional) != 1:
        raise CliError("parse takes one FILE\n" + USAGE)
    file = o.positional[0]
    if o.resume is not None:
        return _resume(o, out, file)
    reg = _discover(o)
    scanner = reg.scanner()

    plugins, failed = reg.plugin_set()
    for pid, why in failed:
        print("plugin %s unavailable: %s" % (pid, why), file=sys.stderr)
    store = _new_store(o)
    sources = SourceSet()
    if o.size is not None and is_url(file):
        raise CliError("--size is for a file, not for a URL")
    try:
        if o.size is not None and os.stat(file).st_size > o.size:
            raise CliError("%s has %d bytes already, more than --size %d" % (file, os.stat(file).st_size, o.size))
        src = sources.add_file(store, file, length=o.size)
    except OSError as e:
        raise CliError("%s: %s" % (file, e.strerror)) from None
    span = cbor.Span(src, 0, sources.length(src))
    wanted = min(max(scanner.sample_len(), 16), 1 << 16, span.length)
    try:
        head = sources.read_up_to(cbor.Span(src, 0, wanted))
    except OSError as e:
        raise CliError("%s: %s" % (file, e.strerror)) from None

    def bundle_file(entry) -> Optional[bytes]:
        """The bytes of the bundle file that a scanner entry or a match opens with."""
        profile = reg.profile(entry.name)
        return profile.data() if profile is not None else None

    name = os.path.basename(file)
    if o.parser is not None:
        chosen = scanner.match_for(o.parser)
        if chosen is None:
            raise CliError("no parser or profile named %s" % o.parser)
    else:
        short = []

        def read(r):
            if sources.missing(r):
                short.append(r)
            return sources.read_up_to(r)

        winners = scanner.identify(Sample(name, head), PluginProber(plugins, read, span, bundle_file))
        if short or len(head) < wanted and sources.missing(cbor.Span(src, 0, wanted)):  # with more of it there, the answer could be another
            raise CliError("too little of %s is there to say what it is; name its format with --parser, or wait for more" % name)
        if not winners:
            raise CliError("no plugin identifies %s; name one with --parser" % name)
        if len(winners) > 1:
            raise CliError("%s is identified by several parsers (%s); choose one with --parser" % (name, ", ".join(m.name for m in winners)))
        chosen = winners[0]
    if o.verbose:
        print("parser %s (plugin %s) confidence %s" % (chosen.name, chosen.plugin, _confidence(chosen.confidence)), file=sys.stderr)

    chosen = hunt_search.choose(o, chosen, os.fsencode(name), scanner)
    recording = plugins = _recorded(o, plugins)
    # The command line asks for the tree: load it, to the depth given or all of it. Of a finding, only the root of its format.
    depth = 2 if o.hunt.on and o.depth is None else o.depth
    driver = Driver(store, plugins, sources, ScanPolicy(depth), _config(o))
    try:
        _give(driver, o)
        try:
            root, state = scanner.open(driver, chosen, span, lambda _: bundle_file(chosen))
        except DriverError as e:
            raise CliError("cannot open %s: %s" % (chosen.name, e)) from None
        if state == IDLE:
            driver.policy.depth = depth
            try:
                state = driver.load_all(root)
            except DriverError as e:
                raise CliError("load failed: %s" % e) from None
        state = _end(driver, root, state)
        if not driver.stopped:
            _taken(driver, o)
    finally:
        if o.record is not None:
            recording.close()

    _show(o, out, store, root)
    return 0 if state == DONE else 1 if state == FAILED else 3


def _end(driver: Driver, root, state: str) -> str:
    if driver.stopped or state == WAITING:
        print("pparse: the parse is waiting for more of the source", file=sys.stderr)
    driver.freeze(root)
    return WAITING if driver.stopped else state


def _resume(o: Options, out, file: str) -> int:
    """Go on with a parse that has stopped, from its dump and what is there of the file now."""
    other = [n for n, v in (("--size", o.size), ("--parser", o.parser), ("--depth", o.depth), ("--order", o.order), ("--budget", o.budget), ("--parse-id", o.parse_id), ("--%s" % (o.given or [("", "")])[0][0], o.given)) if v not in (None, [])]
    if other:
        raise CliError("--resume takes what %s says from the dump" % other[0])
    if is_url(file):
        raise CliError("--resume is for a file, not for a URL")
    try:
        with open(o.resume, "rb") as f:
            data = f.read()
    except OSError as e:
        raise CliError("%s: %s" % (o.resume, e.strerror)) from None
    try:
        store = Store.import_dump(data)
    except StoreError:
        raise CliError("%s: not a dump, or a damaged one" % o.resume) from None
    del data
    plugins, failed = _discover(o).plugin_set()
    for pid, why in failed:
        print("plugin %s unavailable: %s" % (pid, why), file=sys.stderr)
    recording = plugins = _recorded(o, plugins)
    sources = SourceSet()
    try:
        try:
            root, o.order, o.depth, o.budget = settings(store)
            for sid, unipath, length, before, digests in files(store):
                path, file = file or unipath[len("file://"):], None
                if not unipath.startswith("file://"):
                    raise CannotGoOn("%s cannot be read again for it" % unipath)
                try:
                    there = sources.adopt_file(sid, path, length)
                    size = os.stat(path).st_size
                except OSError as e:
                    raise CliError("%s: %s" % (path, e.strerror)) from None
                if size > length:
                    raise CannotGoOn("%s has %d bytes, and the dump says that it will have %d" % (path, size, length))
                if there < before:
                    raise CannotGoOn("%s has %d bytes, fewer than the %d that were there" % (path, there, before))
                if [hashlib.sha256(sources.read_up_to(cbor.Span(sid, at, n))).digest() for at, n in stretches(before)] != digests:
                    raise CannotGoOn("%s has changed: what was there of it is not the same" % path)
            driver = Driver(store, plugins, sources, ScanPolicy(o.depth), _config(o))
            root = driver.thaw()
        except (CannotGoOn, cbor.CborError) as e:
            raise CliError("%s: %s" % (o.resume, e if isinstance(e, CannotGoOn) else DAMAGED)) from None
        try:
            state = driver.load_all(root) if driver.go_on() else driver.run_state(root)
        except DriverError as e:
            raise CliError("load failed: %s" % e) from None
        state = _end(driver, root, state)
    finally:
        if o.record is not None:
            recording.close()
    _show(o, out, store, root)
    return 0 if state == DONE else 1 if state == FAILED else 3


def _scan(o: Options, out) -> int:
    if len(o.positional) != 1:
        raise CliError("scan takes one DIR")
    folder = o.positional[0]
    try:
        files = scan.files_under(folder)
    except OSError as e:
        raise CliError("%s: %s" % (folder, e.strerror)) from None
    jobs = min(max(o.jobs if o.jobs is not None else 1, 1), 64, max(len(files), 1))
    for line in scan.lines(folder, files, jobs, _discover, o, _config(o)):
        print(line, file=out)
    print("files=%d jobs=%d memory_cap=none peak_footprint=- over_cap=0 peak_rss_kib=%d" % (len(files), jobs, scan.peak_rss_kib()), file=out)
    return 0


def _config(o: Options) -> Config:
    config = Config(reuse_contexts=not o.fresh, order=o.order or "breadth")
    if o.budget is not None:
        config = replace(config, budget=replace(config.budget, substeps=o.budget))
    return hunt_search.settings(config, o.hunt) if o.hunt.on else config


def print_stats(o: Options) -> None:
    if o.stats:
        print("bytes_read=%d peak_rss_kib=%d" % (SourceSet.bytes_read, scan.peak_rss_kib()), file=sys.stderr)


def _recorded(o: Options, plugins):
    if o.record is None:
        return plugins
    try:
        return RecordingPlugins(plugins, o.record)
    except OSError as e:
        raise CliError("%s: %s" % (o.record, e.strerror)) from None


def _open_source(o: Options, part: str) -> Memory:
    locator = part.partition("#")[0]
    program = o.programs.get(scheme(locator))
    if program is None:
        raise OSError(0, unknown(locator))
    known = credentials(locator)
    try:
        process = Process([program])
    except OSError as e:
        raise OSError(0, "cannot start %s: %s" % (program, e.strerror)) from None
    memory = Memory(process, locator, known)
    o.memories.append(memory)
    if memory.leaves():
        print("pparse: when this ends, the target stays as the source leaves it: it can be halted", file=sys.stderr)
    return memory


def _resolver(driver: Driver, o: Options) -> Resolver:
    def open_file(path):
        if isinstance(path, str) and is_source(path):
            sid = driver.sources.add_reader(driver.store, path, _open_source(o, path).named(path))
            return sid, driver.sources.length(sid)
        sid = driver.sources.add_file(driver.store, path)
        return sid, driver.sources.length(sid)

    return Resolver(driver, open_file)


def _give(driver: Driver, o: Options) -> None:
    """Find what --earlier and --shapes name, and give it to the parsers that take it."""
    resolver = _resolver(driver, o)
    for name in sorted({name for name, _ in o.given}):
        try:
            resolver.give(name, *(path for n, path in o.given if n == name))
        except UnipathError as e:
            raise CliError("--%s: %s" % (name, e)) from None


def _taken(driver: Driver, o: Options) -> None:
    """Nothing that was given may be without effect."""
    for name, _ in o.given:
        if not driver.was_taken(name):
            raise CliError("--%s: no parser that was used takes it" % name)


def _get(o: Options, out) -> int:
    if not o.positional:
        raise CliError("get takes a UNIPATH\n" + USAGE)
    if o.bytes and o.dump is not None:
        raise CliError("--bytes and --dump exclude each other")
    if o.ids and (o.bytes or o.dump is not None):
        raise CliError("--id excludes --bytes and --dump")
    if o.fields and (o.ids or o.bytes or o.dump is not None):
        raise CliError("--fields excludes --bytes, --id and --dump")
    plugins, failed = _discover(o).plugin_set()
    for pid, why in failed:
        print("plugin %s unavailable: %s" % (pid, why), file=sys.stderr)
    plugins = _recorded(o, plugins)
    store, sources = _new_store(o), SourceSet()
    driver = Driver(store, plugins, sources, ScanPolicy(), _config(o))
    resolver = _resolver(driver, o)
    try:
        _give(driver, o)
        if o.bytes:
            span = resolver.data(resolver.resolve(*o.positional))
            _taken(driver, o)
            out.flush()
            done = 0
            for piece in resolver.pieces(span):
                out.buffer.write(piece)
                done += len(piece)
            out.buffer.flush()
            if done != span.length:
                why = resolver.why_short(cbor.Span(span.source, span.offset + done, span.length - done))
                raise CliError("only %d of %d bytes are there%s" % (done, span.length, ": " + why if why else ""))
            _unchecked(resolver)
            return 0
        if o.ids:
            path = identity.canonical(o.positional)
            at = resolver.resolve(*o.positional)
            _taken(driver, o)
            print("locator %s %s" % (identity.locator(path), path), file=out)
            try:
                span = resolver.data(at)
            except UnipathError:
                span = None
            if span is not None:
                d = resolver.digest(span)
                if d is None:
                    raise CliError("the bytes are not all there, so the data has no id")
                print("data %s sha256:%s %d" % (identity.data_id(d), d.hex(), span.length), file=out)
            _unchecked(resolver)
            if at.node is not None and store.parse_id is not None:
                print("node %s" % identity.node_id(store.parse_id, at.node), file=out)
            return 0
        node = resolver.node(*o.positional)
        _unchecked(resolver)
        if o.fields:
            driver.policy.depth = 0
            owner = driver.owner(node)
            if owner is not None:
                driver.load(owner[0])
            _taken(driver, o)
            try:
                found = driver.fields(node)
            except NoFields as e:
                raise CliError("no fields: %s" % e.reason) from None
            for f in found:
                print(f.span.offset, f.span.length, cbor.diagnostic(f.name), cbor.diagnostic(f.path), file=out)
            return 0
        driver.policy.depth = o.depth
        state = driver.load_all(node)
        _taken(driver, o)
    except UnipathError as e:
        raise CliError(str(e)) from None
    except DriverError as e:
        raise CliError("load failed: %s" % e) from None
    finally:
        if o.record is not None:
            plugins.close()
    if state == WAITING:
        print("pparse: the parse is waiting for more of the source", file=sys.stderr)
    _show(o, out, store, node)
    # A node that a parser made while it built another one has no run of its own.
    return 0 if state == DONE or store.thunk(node) is None else 1 if state == FAILED else 3


def _unchecked(resolver: Resolver) -> None:
    if resolver.unchecked:
        print("pparse: not checked: %s" % ", ".join(resolver.unchecked), file=sys.stderr)


def _show(o: Options, out, store: Store, root) -> None:
    if store.stopped is not None and o.dump == "xml":
        raise CliError("a parse that has stopped has no XML form: save it with --dump bin")
    if o.dump is None and o.hunt.on and o.depth is None:
        hunt_search.show(o, out, store, root, _discover(o))
    elif o.dump is None:
        _print_tree(out, store, root)
    else:
        raw = store.dump()
        if o.dump == "bin":
            out.flush()
            out.buffer.write(raw)
            out.buffer.flush()
        elif o.dump == "xml":
            out.flush()
            for chunk in xmlproj.iter_xml(raw, o.fidelity or "resume"):
                out.buffer.write(chunk.encode("utf-8"))
            out.buffer.flush()
        else:
            r = cbor.Reader(raw)
            items = []
            while r.pos < len(raw):
                items.append(r.value())
            if o.dump == "diag":
                for item in items:
                    print(cbor.diagnostic(item), file=out)
            else:
                print(to_json(items), file=out)


def _confidence(c: int) -> str:
    from .scanner import CONFIDENCE_NAMES

    return CONFIDENCE_NAMES[c].capitalize()


def _print_tree(out, store: Store, root) -> None:
    def visit(n, depth: int) -> bool:
        v = store.node(n)
        span = "" if v.span is None else " @%d:%d+%d" % (v.span.source, v.span.offset, v.span.length)
        flags = (" [failed]" if v.failed else "") + (" [truncated]" if v.truncated else "")
        value = "" if v.value is None else " = " + cbor.diagnostic(v.value)
        print("%s%s%s%s%s" % ("  " * depth, v.kind, span, value, flags), file=out)
        for _, e in store.errors(n):
            print("%s  ! %s: %s" % ("  " * depth, e.code, e.message), file=out)
        return True

    store.walk(root, visit)


def _replay(o: Options, out) -> int:
    if len(o.positional) != 1:
        raise CliError("replay takes one RECORDING\n" + USAGE)
    file = o.positional[0]
    pid = o.plugin
    if pid is None:
        pid = os.path.splitext(os.path.basename(file))[0] or None
        if pid is None:
            raise CliError("name the plugin with --plugin ID")
    reg = _discover(o)
    plugins, failed = reg.plugin_set()
    for fid, why in failed:
        if fid == pid:
            raise CliError("plugin %s unavailable: %s" % (pid, why))
    if plugins.version(pid) is None:
        raise CliError("no plugin %s found" % pid)
    try:
        steps, contexts, problems = replay_recording(file, pid, plugins)
    except OSError as e:
        raise CliError("%s: %s" % (file, e.strerror)) from None
    except ValueError as e:
        raise CliError(str(e)) from None
    print("%d step(s) in %d context(s) replayed against %s" % (steps, contexts, pid), file=out)
    for p in problems:
        print(p, file=out)
    return 0 if not problems else 1


# ---------- the JSON projection of a Value (spec/cbor-profile.md) ----------


def to_json(v) -> str:
    out: List[str] = []
    _json(out, v)
    return "".join(out)


def _b64(raw: bytes) -> str:
    return base64.urlsafe_b64encode(bytes(raw)).decode().rstrip("=")


def _jstr(s: str) -> str:
    esc = {'"': '\\"', "\\": "\\\\", "\n": "\\n", "\r": "\\r", "\t": "\\t"}
    return '"' + "".join(esc.get(c, c if ord(c) >= 0x20 else "\\u%04x" % ord(c)) for c in s) + '"'


def _jfloat(f: float) -> str:
    if math.isnan(f) or math.isinf(f):
        return "null"
    if f == int(f) and abs(f) < 1e16:
        return str(int(f))  # Rust prints 1.0 as 1
    return repr(f)


def _json(out: List[str], v) -> None:
    if v is None:
        out.append("null")
    elif v is True or v is False:
        out.append("true" if v else "false")
    elif isinstance(v, int):
        out.append(str(v))
    elif isinstance(v, cbor.Float):
        out.append(_jfloat(v.value))
    elif isinstance(v, str):
        out.append(_jstr(v))
    elif isinstance(v, (bytes, bytearray)):
        out.append('"%s"' % _b64(v))
    elif isinstance(v, cbor.EncodedText):
        out.append('"%s"' % _b64(v.raw))
    elif isinstance(v, cbor.Span):
        out.append("[%d,%d,%d]" % (v.source, v.offset, v.length))
    elif isinstance(v, cbor.NodeRef):
        out.append("[%d,%d]" % (v.id, v.generation))
    elif isinstance(v, (list, tuple)):
        out.append("[")
        for i, x in enumerate(v):
            if i:
                out.append(",")
            _json(out, x)
        out.append("]")
    elif isinstance(v, cbor.PairMap):
        keys = [k for k, _ in v.pairs if isinstance(k, str)]
        if len(keys) == len(v.pairs) and len(set(keys)) == len(keys):
            out.append("{")
            for i, (k, x) in enumerate(v.pairs):
                if i:
                    out.append(",")
                _json(out, k)
                out.append(":")
                _json(out, x)
            out.append("}")
        else:
            out.append("[")
            for i, (k, x) in enumerate(v.pairs):
                if i:
                    out.append(",")
                out.append("[")
                _json(out, k)
                out.append(",")
                _json(out, x)
                out.append("]")
            out.append("]")
    else:
        raise cbor.CborError("not a Value: %s" % type(v).__name__)


def _xml(o: Options, out) -> int:
    """`pparse xml FILE`: a binary dump becomes XML (at --fidelity, default resume); an XML document becomes the binary dump."""
    if len(o.positional) != 1:
        raise CliError("xml takes one FILE\n%s" % USAGE)
    try:
        with open(o.positional[0], "rb") as f:
            data = f.read()
    except OSError as e:
        raise CliError("%s: %s" % (o.positional[0], e.strerror)) from None
    try:
        out.flush()
        if data[:1] == b"<":
            out.buffer.write(xmlproj.read_dump(data))
        else:
            for chunk in xmlproj.iter_xml(data, o.fidelity or "resume"):
                out.buffer.write(chunk.encode("utf-8"))
        out.buffer.flush()
    except (xmlproj.XmlError, cbor.CborError) as e:
        raise CliError(str(e)) from None
    return 0


def main(argv: Optional[List[str]] = None, out=None) -> int:
    out = out or sys.stdout
    args = sys.argv[1:] if argv is None else argv
    o = Options()
    try:
        o = parse_args(args)
        if not o.positional or o.positional[0] == "help":
            print(USAGE, file=out)
            print(hunt_search.USAGE, file=out)
            return 0
        command = o.positional.pop(0)
        if command == "version":
            print("pparse " + __version__, file=out)
            return 0
        commands = {"parse": _parse, "get": _get, "replay": _replay, "plugins": _plugins, "xml": _xml, "scan": _scan, "hunt": hunt_search.hunt}
        if command not in commands:
            raise CliError("unknown command %s\n%s" % (command, USAGE))
        code = commands[command](o, out)
        out.flush()
        return code
    except CliError as e:
        print("pparse: %s" % e, file=sys.stderr)
        return 2
    except BrokenPipeError:
        # The reader stopped early (pparse ... | head): that is its choice, not an error. Nothing more is written, and
        # Python is kept from complaining when it flushes the output at exit.
        if out is sys.stdout:
            os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())
        return 0
    finally:
        for memory in o.memories:
            memory.close()
