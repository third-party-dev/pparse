"""A source in a process of its own, for the tests of both hosts.

    python3 source_script.py play NAME           answers with the bytes of a session of spec/vectors/source.json, whatever they are
    python3 source_script.py MODE [FILE]         a good source that is wrong in one way (below); FILE is written when it leaves its target"""

import os
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

from thirdparty.pparse import cbor, source  # noqa: E402
from thirdparty.pparse.sdk import read_frame, write_frame  # noqa: E402
from thirdparty.pparse.source_process import SourceError, serve  # noqa: E402

DATA = bytes((i * 31 + 7) & 255 for i in range(100_000))


def play(name):
    import json

    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "spec", "vectors", "source.json")) as f:
        steps = next(v["steps"] for v in json.load(f)["sessions"] if v["name"] == name)
    # No host asks for a write.
    steps = [s for s in steps if not s["ask"].startswith('["write"')]
    for number, step in enumerate(steps, 1):
        ask, say = read_frame(sys.stdin.buffer), bytes.fromhex(step["say_hex"])
        want = bytes.fromhex(step["ask_hex"])
        if number != cbor.decode(want)[1]:
            want, say = (source.encode(m[:1] + [number] + m[2:]) for m in (cbor.decode(want), cbor.decode(say)))
        if ask != want:
            sys.exit("%s: request %d is %s" % (name, number, ask and ask.hex()))
        if "cancel" in step and read_frame(sys.stdin.buffer) != bytes.fromhex(step["cancel_hex"]):
            sys.exit("%s: request %d is not cancelled" % (name, number))
        write_frame(sys.stdout.buffer, say)
    # After a wrong answer, the host closes everything.
    last = read_frame(sys.stdin.buffer)
    if last is not None:
        assert cbor.decode(last)[0::2] == ["close", None], last
        write_frame(sys.stdout.buffer, source.encode(["close", cbor.decode(last)[1]]))


def wrong(mode, file):
    def answer(name, args, stop):
        if name == "hello":
            return [1, "script", "1", ["read"], ["test"], "resumed"]
        if name == "open":
            return [1, "bytes"]
        if name == "about":
            return [len(DATA), "still", b"\1", 4096, 1, "fast"]
        if name == "close":
            if args == [None] and mode == "stuck":
                time.sleep(600)
            if args == [None] and file:
                with open(file, "a") as f:
                    f.write("left\n")
            return []
        if name != "read":
            raise SourceError("unsupported")
        offset, length = args[2:4]
        if offset == 0:
            part = DATA[:length]
            return [part, "complete" if len(part) == length else "end", None]
        if mode == "die":
            os._exit(1)
        if mode in ("hang", "stuck", "deaf"):
            time.sleep(600)
        if mode == "slow":  # it looks at the flag, as it should
            stop.wait(600)
            return [b"", "cancelled", None]
        if mode == "flood":
            while True:
                write_frame(sys.stdout.buffer, bytes(1 << 20))
        if mode == "huge":
            sys.stdout.buffer.write(b"\xff\xff\xff\xff")
            sys.stdout.buffer.flush()
            time.sleep(600)
        if mode == "noise":
            sys.stderr.write("noise\n" * 1000)
        part = DATA[offset : offset + length]
        return [part, "complete" if len(part) == length else "end", None]

    serve(answer, sys.stdin.buffer, sys.stdout.buffer)


if __name__ == "__main__":
    play(sys.argv[2]) if sys.argv[1] == "play" else wrong(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else None)
