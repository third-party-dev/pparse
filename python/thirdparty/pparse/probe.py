"""Runs a plugin's probe step for the scanner (spec/identification.md, "The probe step").

A probe is a short exchange with a context that is thrown away: no store, no driver, no ops. The plugin may
only ask for bytes, and only a bounded amount of them. Same answers as the Rust host's ``probe.rs``."""

from __future__ import annotations

import hashlib
from typing import Callable, Optional

from . import cbor, msg
from .cbor import CborError, NodeRef, Span
from .driver import Plugins, Trap

#: How many steps a probe may take, and how many bytes it may ask for in all of them.
PROBE_STEPS = 8
PROBE_BYTES = 256 << 10


class PluginProber:
    """Probes a source (all of ``span``, whose bytes ``read`` gives) with the plugins themselves. ``bundle_file(entry)`` gives the bytes
    of the bundle file an entry opens with."""

    def __init__(self, plugins: Plugins, read: Callable[[Span], bytes], span: Span, bundle_file: Callable[[object], Optional[bytes]]):
        self.plugins, self.read, self.span, self.bundle_file = plugins, read, span, bundle_file

    def probe(self, entry, sample) -> Optional[bool]:
        fixed = None
        if entry.fixed.kind == "bundle_file":
            fixed = self.bundle_file(entry)
            if fixed is None:
                return None
        ctx = None
        try:
            if entry.fixed.kind == "value":
                fixed = cbor.decode(entry.fixed.data)
            ctx = self.plugins.probe_context(entry.plugin)
            return None if ctx is None else self._run(ctx, fixed, sample.name)
        except (CborError, Trap):
            return None
        finally:
            if hasattr(ctx, "close"):
                ctx.close()

    def _run(self, ctx, fixed, name: str) -> Optional[bool]:
        return run(ctx, self.read, self.span, fixed, name)


class Ended(Exception):
    """An exchange that ended without an answer: "trap", "limit" (too many steps or bytes), or "invalid" (something that the plugin may not do here)."""


def run(ctx, read: Callable[[Span], bytes], span: Span, fixed, name: str) -> Optional[bool]:
    """One probe of ``span``, whose bytes ``read`` gives."""
    try:
        said = exchange(ctx, read, span, fixed, ["probe", name])
    except Ended:
        return None
    return said if isinstance(said, bool) else None


def exchange(ctx, read: Callable[[Span], bytes], span: Span, fixed, state):
    """The steps of a probe or a judge, which begin with ``state``: the state that it ends with."""
    end = span.offset + span.length
    digest = hashlib.sha256(cbor.encode(fixed)).digest()
    windows: list = []
    asked = 0
    for step in range(PROBE_STEPS):
        delivery = msg.FixedFull(digest, fixed) if step == 0 else msg.FixedDigest(digest)
        ends = [msg.SourceEnd(span.source, msg.Final(end))]
        budget = msg.Budget((1 << 64) - 1, 1 << 20, 1 << 24)
        data = msg.encode_input(msg.Input(NodeRef(1, 0), span, delivery, state, windows, [], ends, budget))
        try:
            out = msg.decode_output(ctx.step(data))
        except Trap:
            raise Ended("trap") from None
        except CborError:
            raise Ended("invalid") from None
        if out.live or out.ops:
            raise Ended("invalid")
        if isinstance(out.status, msg.Done):
            return out.state
        if not isinstance(out.status, msg.Wait):
            raise Ended("invalid")
        windows = []
        for r in out.requests:
            if not isinstance(r, msg.BytesReq):
                raise Ended("invalid")
            for x in r.ranges:
                if x.source != span.source or x.offset < span.offset or x.offset + x.length > end:
                    raise Ended("invalid")
                asked += x.length
                if asked > PROBE_BYTES:
                    raise Ended("limit")
                windows.append(msg.Window(r.id, x, read(Span(x.source, x.offset, x.length))))
        state = out.state
    raise Ended("limit")
