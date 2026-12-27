"""Sources that are processes of their own (spec/source.md, "Two ways to carry it" and "Time"): frames over standard input and output. The twin of
``pparse-platform``'s source/process.rs.

``Process`` is what a ``Session`` talks to; ``serve`` is the other end, for a source that is written in Python."""

from __future__ import annotations

import os
import select
import struct
import subprocess
import threading
import time
from queue import Queue
from typing import Any, BinaryIO, Callable, Dict, List, NamedTuple, Optional

from . import cbor, source
from .cbor import CborError
from .sdk import FRAME_CAP, FrameError, read_frame, write_frame


class Times(NamedTuple):
    """How long a source has for an answer, in seconds. ``cancel`` is after a cancel, and ``close`` after the close of everything, before the process is stopped."""

    hello: float = 10
    open: float = 60
    fast: float = 10
    network: float = 60
    slow: float = 300
    cancel: float = 5
    close: float = 30


#: How often the host looks whether it is to stop, while it waits.
LOOK = 0.05


class Stop(threading.Event):
    """Set from another thread, or by the clock: ``by`` is a time of ``time.monotonic``."""

    by: Optional[float] = None

    def is_set(self) -> bool:
        return super().is_set() or self.by is not None and time.monotonic() >= self.by


class Process:
    """A running source. ``OSError`` if it can't be started. ``stop`` can be set from another thread: what runs is cancelled then."""

    def __init__(self, command: List[str], times: Times = Times(), env: Optional[Dict[str, str]] = None):
        self._p = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, env={**os.environ, **(env or {})})
        self._in, self._out = self._p.stdin.fileno(), self._p.stdout.fileno()
        # A source that doesn't read can't hold the host.
        os.set_blocking(self._in, False)
        self.times, self.stop = times, Stop()
        self._to_send, self._read = b"", bytearray()
        self._speeds: Dict[int, str] = {}
        self._done = False

    def __call__(self, data: bytes) -> bytes:
        name, number, *args = cbor.decode(data)
        if name == "close" and args[0] is None:
            self._close(data, number)
            return source.encode(["close", number])
        if self._done:
            raise EOFError
        self._to_send += struct.pack(">I", len(data)) + data
        try:
            say = self._frame(time.monotonic() + self._time(name, args), self.stop)
        except TimeoutError:
            cancel = source.encode(["cancel", number])
            self._to_send += struct.pack(">I", len(cancel)) + cancel
            say = self._frame(time.monotonic() + self.times.cancel)
        if name == "about":
            try:
                v = source.decode(source.SAYS, say)
                if v[0] == "about":
                    self._speeds[args[0]] = v[7]
            except CborError:
                pass  # the session says so
        return say

    def _time(self, name: str, args: list) -> float:
        t = self.times
        if name == "hello":
            return t.hello
        if name == "open":
            return max(t.open, getattr(t, self._speeds.get(args[0][1], "fast"))) if args[0][0] == "entry" else t.open
        # How fast it is isn't known before the first `about`, which is as slow as it is to open.
        speed = self._speeds.get(args[0])
        return t.open if name == "about" and speed is None else getattr(t, speed or "fast")

    def _more(self, by: float, stop: Optional[threading.Event]) -> None:
        """Wait until there is something to read, and send what can be sent."""
        while True:
            left = by - time.monotonic()
            if left <= 0 or stop is not None and stop.is_set():
                left = 0
            ready, can, _ = select.select([self._out], [self._in] if self._to_send else [], [], left if stop is None else min(left, LOOK))
            if can:
                try:
                    self._to_send = self._to_send[os.write(self._in, self._to_send[: 1 << 16]) :]
                except BlockingIOError:
                    pass
                except OSError:
                    self._to_send = b""  # it has ended, and reading says so
            if ready:
                chunk = os.read(self._out, 1 << 20)
                if not chunk:
                    raise EOFError
                self._read += chunk
                return
            if left == 0 and not can:
                raise TimeoutError

    def _frame(self, by: float, stop: Optional[threading.Event] = None) -> bytes:
        while len(self._read) < 4:
            self._more(by, stop)
        (n,) = struct.unpack(">I", self._read[:4])
        if n > FRAME_CAP:  # checked before anything of it is kept
            raise EOFError
        while len(self._read) < 4 + n:
            self._more(by, stop)
        frame = bytes(self._read[4 : 4 + n])
        del self._read[: 4 + n]
        return frame

    def _close(self, data: bytes, number: int) -> None:
        """``close`` for everything, whatever else still comes, and then the end of the process."""
        if self._done:
            return
        self._done = True
        self._to_send += struct.pack(">I", len(data)) + data
        by = time.monotonic() + self.times.close
        try:
            while True:
                try:
                    v = source.decode(source.SAYS, self._frame(by))
                except CborError:
                    continue
                if v[1] == number:
                    break
        except (EOFError, TimeoutError):
            pass
        self._p.stdin.close()
        try:
            self._p.wait(max(0.0, by - time.monotonic()))
        except subprocess.TimeoutExpired:
            self._p.kill()
            self._p.wait()
        self._p.stdout.close()


class SourceError(Exception):
    """What an answer function raises: a code of the specification, and a message for people."""

    def __init__(self, code: str, message: str = ""):
        super().__init__(code, message)
        self.code, self.message = code, message


def _numbered(v: Any) -> bool:
    return isinstance(v, list) and len(v) >= 2 and isinstance(v[0], str) and type(v[1]) is int


def serve(answer: Callable[[str, list, threading.Event], list], stdin: BinaryIO, stdout: BinaryIO) -> None:
    """Answer a host until it closes everything, or goes away; then ``answer`` gets the ``close`` with None that the host didn't send.

    ``answer(name, args, stop)`` has the arguments of a request, and gives what its answer has behind the number. It looks at ``stop`` between two blocks."""
    asked: Queue = Queue()
    lock, stop = threading.Lock(), threading.Event()
    now: Dict[str, Any] = {"running": None, "cancelled": None, "ended": False}

    def listen() -> None:
        try:
            while True:
                frame = read_frame(stdin)
                if frame is None:
                    break
                try:
                    v = cbor.decode(frame)
                except CborError:
                    v = None
                if isinstance(v, list) and len(v) == 2 and v[0] == "cancel":
                    with lock:
                        now["cancelled"] = v[1]
                        if now["running"] == v[1]:
                            stop.set()
                    continue
                asked.put(v)
                # A thread that waits for more when Python ends would break it.
                if not _numbered(v) or v[0] == "close" and v[2:] == [None]:
                    return
        except (FrameError, OSError, ValueError):
            pass
        with lock:
            now["ended"] = True
            stop.set()
        asked.put(EOFError)

    threading.Thread(target=listen, daemon=True).start()
    while True:
        v = asked.get()
        # Without a number, nobody could tell what an answer is for.
        if v is EOFError or not _numbered(v):
            break
        name, number, *args = v
        with lock:
            now["running"] = number
            stop.set() if now["ended"] or now["cancelled"] == number else stop.clear()
        try:
            if name not in source.ASKS or name == "hello" and args != [source.VERSION]:
                raise SourceError("unsupported", "no such request or version")
            if not source.ASKS[name](args):
                raise SourceError("invalid", "not a request of the schema")
            say = [name, number, *answer(name, args, stop)]
        except SourceError as e:
            say = ["error", number, e.code, e.message]
        try:
            write_frame(stdout, source.encode(say))
        except (OSError, ValueError):
            break
        if name == "close" and args == [None]:
            return
    answer("close", [None], threading.Event())
