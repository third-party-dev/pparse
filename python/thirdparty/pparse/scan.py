"""``pparse scan DIR``: every file under a directory identified and loaded, each in a store of its own that is dropped after its line, as
the Rust host does it (``pparse-host/src/scan.rs``). The lines are the same but for the bytes that a store holds: the estimate is of the
Rust store's tables, which this one does not have, so there is ``-`` in its place and no ``--memory-cap``. ``--jobs N`` runs N processes,
each with its own plugins."""

from __future__ import annotations

import multiprocessing
import os
from concurrent.futures import ProcessPoolExecutor
from typing import List

from . import cbor
from .driver import IDLE, Driver, DriverError
from .probe import PluginProber
from .scanner import Sample, ScanPolicy
from .sources import SourceSet
from .store import Store


def files_under(folder: str) -> List[str]:
    """The regular files, folder by folder in the order of the bytes of their names. Links are not followed."""
    out = []
    with os.scandir(folder) as it:
        entries = sorted(it, key=lambda e: os.fsencode(e.name))
    for e in entries:
        if e.is_dir(follow_symlinks=False):
            out += files_under(e.path)
        elif e.is_file(follow_symlinks=False):
            out.append(e.path)
    return out


class Scanning:
    def __init__(self, reg, config, depth):
        self.reg, self.config, self.depth = reg, config, depth
        self.scanner = reg.scanner()
        self.plugins, _ = reg.plugin_set()

    def bundle_file(self, entry):
        profile = self.reg.profile(entry.name)
        return profile.data() if profile is not None else None

    def line(self, folder: str, file: str) -> str:
        def report(state, parser="-", nodes=0, depth="-"):
            return "%s\t%s\t%s\t%d\t-\t%s" % (os.fsencode(os.path.relpath(file, folder)).decode("utf-8", "replace"), parser, state, nodes, depth)

        store, sources = Store(), SourceSet()
        try:
            try:
                src = sources.add_file(store, file)
                span = cbor.Span(src, 0, sources.length(src))
                head = sources.read_up_to(cbor.Span(src, 0, min(max(self.scanner.sample_len(), 16), 1 << 16, span.length)))
            except OSError as e:
                return report("unreadable: %s" % e.strerror)
            winners = self.scanner.identify(Sample(os.path.basename(file), head), PluginProber(self.plugins, sources.read_up_to, span, self.bundle_file))
            if not winners:
                return report("unidentified")
            if len(winners) > 1:
                return report("ambiguous", ",".join(m.name for m in winners))
            chosen = winners[0]
            driver = Driver(store, self.plugins, sources, ScanPolicy(self.depth), self.config)
            try:
                root, state = self.scanner.open(driver, chosen, span, lambda _: self.bundle_file(chosen))
            except DriverError as e:
                state = "cannot open: %s" % e
            else:
                if state == IDLE:
                    driver.policy.depth = self.depth
                    try:
                        state = driver.load_all(root)
                    except DriverError as e:
                        state = "load failed: %s" % e
            return report(state, chosen.name, store.node_count(), "all" if self.depth is None else str(self.depth))
        finally:
            sources.close()


_scanning = None


def _start(discover, options, config):
    global _scanning
    _scanning = Scanning(discover(options), config, options.depth)


def _line(folder: str, file: str) -> str:
    return _scanning.line(folder, file)


def lines(folder: str, files: List[str], jobs: int, discover, options, config):
    """The line of each file, in order. ``discover`` finds the plugins; each process calls it."""
    if jobs == 1:
        here = Scanning(discover(options), config, options.depth)
        for f in files:
            yield here.line(folder, f)
        return
    with ProcessPoolExecutor(jobs, multiprocessing.get_context("spawn"), _start, (discover, options, config)) as pool:
        yield from pool.map(_line, [folder] * len(files), files)


def peak_rss_kib() -> int:
    """Of this process and of the largest of the others."""
    try:
        import resource
    except ImportError:  # Windows
        return 0
    return max(resource.getrusage(who).ru_maxrss for who in (resource.RUSAGE_SELF, resource.RUSAGE_CHILDREN))
