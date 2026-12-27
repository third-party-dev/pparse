"""Recording and replaying plugin steps (the twin of ``pparse-host``'s record.rs).

A recording is a file of frames (four-byte length, then CBOR) in the format ``sdk.Session`` writes:
``["fixed", digest, value]`` before the first step that uses a fixed state, ``["step", input, output]``
with both messages as byte strings (the input naming its fixed state by digest), and ``["context"]``
where a new plugin context starts, so a replay can start fresh contexts at the same places.
"""

from __future__ import annotations

import os
from dataclasses import replace
from typing import Dict, List, Optional

from . import cbor, msg
from .driver import Plugins, Trap
from .sdk import FrameError, _frame, read_frame, write_frame


class _Recording:
    def __init__(self, path: str):
        self.out = open(path, "wb")
        self.fixed: set = set()

    def frame(self, body: bytes) -> None:
        try:
            write_frame(self.out, body)
        except OSError:
            pass  # a recording that cannot be written is a lost debugging aid, not a reason to stop


class _Recorder:
    def __init__(self, ctx, rec: _Recording):
        self.ctx = ctx
        self.rec = rec

    def step(self, data: bytes) -> bytes:
        output = self.ctx.step(data)
        try:
            inp = msg.decode_input(data)
        except cbor.CborError:
            return output
        f = inp.fixed
        if isinstance(f, msg.FixedFull):
            digest = bytes(f.digest)
            if digest not in self.rec.fixed:
                self.rec.frame(_frame("fixed", cbor.encode(digest), cbor.encode(f.value)))
                self.rec.fixed.add(digest)
        else:
            digest = bytes(f.digest)
        by_digest = msg.encode_input(replace(inp, fixed=msg.FixedDigest(digest)))
        self.rec.frame(_frame("step", cbor.encode(by_digest), cbor.encode(output)))
        return output

    def close(self) -> None:
        close = getattr(self.ctx, "close", None)
        if close:
            close()


class RecordingPlugins(Plugins):
    """Wraps plugins so every context step is recorded in ``dir/<plugin>.steps``."""

    def __init__(self, inner: Plugins, directory: str):
        os.makedirs(directory, exist_ok=True)
        self.inner = inner
        self.directory = directory
        self.files: Dict[str, _Recording] = {}

    def version(self, parser: str) -> Optional[str]:
        return self.inner.version(parser)

    def probe_context(self, parser: str):
        return self.inner.probe_context(parser)

    def judge_context(self, parser: str):
        """Each judge is in a context of its own, so a replay begins one there, too."""
        return self._recorded(parser, self.inner.judge_context(parser))

    def scanner(self):
        return self.inner.scanner()

    def inputs(self, codec: str) -> int:
        return self.inner.inputs(codec)

    def takes(self, parser: str) -> list:
        return self.inner.takes(parser)

    def fields(self, parser: str) -> bool:
        return self.inner.fields(parser)

    def bundle_file(self, profile: str) -> Optional[bytes]:
        return self.inner.bundle_file(profile)

    def context(self, parser: str):
        return self._recorded(parser, self.inner.context(parser))

    def _recorded(self, parser: str, ctx):
        if ctx is None:
            return None
        rec = self.files.get(parser)
        if rec is None:
            rec = self.files[parser] = _Recording(os.path.join(self.directory, parser + ".steps"))
        rec.frame(cbor.head(4, 1) + cbor.encode("context"))
        return _Recorder(ctx, rec)

    def close(self) -> None:
        for r in self.files.values():
            r.out.close()
        self.files.clear()


def _with_state(ctx, inp: bytes, got: bytes, want: bytes) -> bytes:
    """A plugin that keeps the state of a node is asked for it, so that it can be compared with a recording of one that does not."""
    try:
        out, recorded = msg.decode_output(got), msg.decode_output(want)
    except cbor.CborError:  # the recording is damaged
        return got
    if out.live and not recorded.live:
        ask = replace(msg.decode_input(inp), live=True, save=True, state=None, windows=[], replies=[])
        out = replace(out, live=False, state=msg.decode_output(ctx.step(msg.encode_input(ask))).state)
    return msg.encode_output(out)


def replay(path: str, plugin: str, plugins: Plugins):
    """Replay a recording against ``plugin``'s contexts: (steps, contexts, problems)."""
    steps = contexts = 0
    problems: List[str] = []
    fixed: Dict[bytes, object] = {}
    ctx = None
    fresh = True
    n = 0
    with open(path, "rb") as f:
        while True:
            try:
                frame = read_frame(f)
            except FrameError as e:
                raise ValueError("frame %d: %s" % (n + 1, e)) from None
            if frame is None:
                break
            n += 1
            try:
                r = cbor.Reader(frame)
                r.array()
                name = r.text()
                if name == "context":
                    ctx, fresh = None, True
                elif name == "fixed":
                    digest = r.bytes_()
                    fixed[digest] = r.value()
                elif name == "step":
                    inp, want = r.bytes_(), r.bytes_()
                    if ctx is None:
                        ctx = plugins.context(plugin)
                        if ctx is None:
                            raise ValueError("no context for plugin %s" % plugin)
                        contexts += 1
                        fresh = True
                    sent = inp
                    if fresh:
                        parsed = msg.decode_input(inp)
                        if not isinstance(parsed.fixed, msg.FixedDigest):
                            raise ValueError("frame %d: recorded input is not by digest" % n)
                        d = bytes(parsed.fixed.digest)
                        if d not in fixed:
                            raise ValueError("frame %d: fixed state was never recorded" % n)
                        sent = msg.encode_input(replace(parsed, fixed=msg.FixedFull(d, fixed[d])))
                        fresh = False
                    steps += 1
                    try:
                        got = ctx.step(sent)
                        if got != want:
                            got = _with_state(ctx, inp, got, want)
                    except Trap:
                        problems.append("step %d: the plugin trapped" % steps)
                        continue
                    if got != want:
                        problems.append("step %d: the output differs from the recording" % steps)
                else:
                    raise ValueError("frame %d: unknown frame %r" % (n, name))
            except cbor.CborError as e:
                raise ValueError("frame %d: %s" % (n, e)) from None
    return steps, contexts, problems
