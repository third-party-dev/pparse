"""Python RPC plugin SDK (spec/abi-v1.md, "RPC plugins").

A plugin is a process speaking frames over stdio or a socket: a four-byte unsigned
big-endian length, then exactly one CBOR message. The session is strictly sequential.

    class MyPlugin(Plugin):
        def manifest(self): ...             # a msg.Manifest
        def step(self, input, fixed): ...   # input: msg.Input; fixed: the fixed-state Value

    if __name__ == "__main__":
        serve(MyPlugin())

Recording and replay: ``serve(plugin, record="steps.log")`` writes every fixed state and every
(input, output) pair as exact bytes; ``replay(other_plugin, "steps.log")`` feeds them to another
implementation (a port) and reports any step whose output bytes differ.
"""

from __future__ import annotations

import hashlib
import struct
import sys
from typing import BinaryIO, List, Optional, Tuple

from . import cbor, msg
from .cbor import CborError, Reader
from .fields import is_question

FRAME_CAP = 1 << 26  # 64 MiB; a frame is a message, never a file


class FrameError(CborError):
    """A broken or oversized frame."""


class Plugin:
    """Base class of RPC plugins."""

    def manifest(self) -> msg.Manifest:  # pragma: no cover
        raise NotImplementedError

    def step(self, input: msg.Input, fixed) -> msg.Output:  # pragma: no cover
        raise NotImplementedError

    def probe(self, name: str, input: msg.Input, fixed):
        """One step of a probe: is this source in the plugin's format? Called instead of ``step`` when a host
        identifies a source and the manifest's rank is ``structure``; ``name`` is the source's base name.
        Returns True or False, None when what was read does not say, or a list of ``msg.BytesReq`` to read
        more and probe again. Only the windows it asked for carry over from one step to the next."""
        return None

    def fields(self, asked: list, input: msg.Input, fixed):
        """One step of the question where the value of a node was read (spec/fields.md). Called instead of ``step`` if the
        manifest has the role ``fields``. ``asked`` is ``["fields", depth, kind, span, value]``, and behind that what the plugin wrote down.
        Returns a list of ``[name, path, span]``, None if it can't say, or ``(asked, requests)`` to read or search more."""
        return None


def fixed_digest(value) -> bytes:
    """SHA-256 over the canonical CBOR encoding of the fixed-state Value."""
    return hashlib.sha256(cbor.encode(value)).digest()


# ---------- framing ----------


def read_frame(stream: BinaryIO, cap: int = FRAME_CAP) -> Optional[bytes]:
    """The next frame, or None at a clean end of stream."""
    head = stream.read(4)
    if not head:
        return None
    if len(head) < 4:
        raise FrameError("truncated frame header")
    (n,) = struct.unpack(">I", head)
    if n > cap:
        raise FrameError("frame exceeds the cap")  # checked before allocating
    body = stream.read(n)
    if len(body) < n:
        raise FrameError("truncated frame")
    return body


def write_frame(stream: BinaryIO, body: bytes) -> None:
    stream.write(struct.pack(">I", len(body)) + body)
    stream.flush()


def _frame(name: str, *parts: bytes) -> bytes:
    return cbor.head(4, 1 + len(parts)) + cbor.encode(name) + b"".join(parts)


def error_frame(code: str, message: str) -> bytes:
    return _frame("error", cbor.encode(code), cbor.encode(message))


# ---------- the session ----------


class Session:
    """Handles one frame at a time; usable without any IO (tests, replay)."""

    def __init__(self, plugin: Plugin, record: Optional[BinaryIO] = None, limits: cbor.Limits = cbor.DEFAULT_LIMITS):
        self.plugin = plugin
        self.fixed = {}  # digest -> Value
        self.record = record
        self.limits = limits
        self.done = False

    def handle(self, frame: bytes) -> Optional[bytes]:
        """The reply frame for one request frame, or None (shutdown)."""
        try:
            r = Reader(frame, self.limits)
            n = r.array()
            name = r.text()
            if name == "manifest" and n == 1:
                r.finish()
                return _frame("manifest", msg.MANIFEST.encode(self.plugin.manifest()))
            if name == "fixed" and n == 3:
                digest, value = r.bytes_(), r.value()
                r.finish()
                if len(digest) != 32 or fixed_digest(value) != digest:
                    return error_frame("malformed", "fixed state digest does not match its value")
                self.fixed[digest] = value
                self._record(_frame("fixed", cbor.encode(digest), cbor.encode(value)))
                return _frame("fixed", cbor.encode(digest))
            if name == "step" and n == 2:
                start = r.pos
                input = msg.INPUT.dec(r)
                raw_input = bytes(frame[start : r.pos])
                r.finish()
                if not isinstance(input.fixed, msg.FixedDigest):
                    return error_frame("malformed", "an RPC step names its fixed state by digest")
                output = self._step(input)
                raw_output = msg.OUTPUT.encode(output)
                self._record(_frame("step", cbor.encode(raw_input), cbor.encode(raw_output)))
                return _frame("step", raw_output)
            if name == "shutdown" and n == 1:
                r.finish()
                self.done = True
                return None
            return error_frame("malformed", "unknown or malformed request")
        except CborError as e:
            return error_frame("malformed", str(e)[:200])

    def _step(self, input: msg.Input) -> msg.Output:
        def failed(code, message):
            return msg.Output(input.state, [], [], msg.Failed(msg.StepError(code, message)))

        digest = input.fixed.digest
        if digest not in self.fixed:
            return failed("internal", "fixed state digest does not match the fixed state held")
        try:
            if isinstance(input.state, list) and len(input.state) == 2 and input.state[0] == "probe" and not input.live:
                answer = self.plugin.probe(input.state[1], input, self.fixed[digest])
                if isinstance(answer, list):
                    return msg.Output(input.state, [], answer, msg.Wait())
                return msg.Output(answer, [], [], msg.Done(0))
            if is_question(input.state) and not input.live and "fields" in self.plugin.manifest().roles:
                answer = self.plugin.fields(input.state, input, self.fixed[digest])
                if isinstance(answer, tuple):
                    return msg.Output(answer[0], [], answer[1], msg.Wait())
                return msg.Output(answer, [], [], msg.Done(0))
            return self.plugin.step(input, self.fixed[digest])
        except Exception as e:  # a plugin bug fails the node, not the session
            return failed("internal", "%s: %s" % (type(e).__name__, e))

    def _record(self, frame: bytes) -> None:
        if self.record is not None:
            write_frame(self.record, frame)


def serve(
    plugin: Plugin,
    rfile: Optional[BinaryIO] = None,
    wfile: Optional[BinaryIO] = None,
    record: Optional[str] = None,
    frame_cap: int = FRAME_CAP,
) -> int:
    """Run a session until shutdown or end of input. Returns a process exit status."""
    rfile = rfile or sys.stdin.buffer
    wfile = wfile or sys.stdout.buffer
    log = open(record, "wb") if record else None
    try:
        session = Session(plugin, log)
        while not session.done:
            try:
                frame = read_frame(rfile, frame_cap)
            except FrameError:
                return 1
            if frame is None:
                return 0
            reply = session.handle(frame)
            if reply is not None:
                write_frame(wfile, reply)
                if reply.startswith(b"\x83\x65error"):  # ["error", code, message]: the host ends the session
                    return 1
        return 0
    finally:
        if log:
            log.close()


def serve_socket(plugin: Plugin, sock, record: Optional[str] = None) -> int:
    """`serve` over a connected socket."""
    with sock.makefile("rwb", buffering=0) as f:
        return serve(plugin, f, f, record)


# ---------- recording and replay ----------


def load_recording(path: str) -> List[Tuple]:
    """[("fixed", digest, value) | ("step", input_bytes, output_bytes) | ("context", None, None), ...]: the frames of a
    recording, by ``serve(record=...)`` or by the host's ``--record`` (which marks where a new context starts)."""
    out = []
    with open(path, "rb") as f:
        while True:
            frame = read_frame(f)
            if frame is None:
                return out
            r = Reader(frame)
            r.array()
            name = r.text()
            if name == "fixed":
                out.append(("fixed", r.bytes_(), r.value()))
            elif name == "step":
                out.append(("step", r.bytes_(), r.bytes_()))
            elif name == "context":
                out.append(("context", None, None))
            else:
                raise FrameError("unknown recording entry")


def replay(plugin: Plugin, path: str) -> List[int]:
    """Feed a recording to a plugin; the indexes of the steps whose output bytes differ."""
    session = Session(plugin)
    steps = 0
    bad = []
    fixed = []  # every fixed state so far: a new context is told them again
    for kind, a, b in load_recording(path):
        if kind == "context":
            session = Session(plugin)
            for f in fixed:
                session.handle(f)
            continue
        if kind == "fixed":
            fixed.append(_frame("fixed", cbor.encode(a), cbor.encode(b)))
            session.handle(fixed[-1])
            continue
        reply = session.handle(_frame("step", a))
        r = Reader(reply)
        r.array()
        if r.text() != "step" or reply[r.pos :] != b:
            bad.append(steps)
        steps += 1
    return bad


def _main(argv: List[str]) -> int:
    import importlib

    if len(argv) != 3 or argv[0] != "replay":
        print("usage: python -m thirdparty.pparse.sdk replay <module:Class> <recording>", file=sys.stderr)
        return 2
    module, _, cls = argv[1].partition(":")
    plugin = getattr(importlib.import_module(module), cls)()
    bad = replay(plugin, argv[2])
    print("replay: %s" % ("identical" if not bad else "differs at steps %s" % bad))
    return 0 if not bad else 1


if __name__ == "__main__":
    sys.exit(_main(sys.argv[1:]))
