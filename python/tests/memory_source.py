"""A source of memory that is described in a file, for the tests of hunting there: `test:/path/of/description.json`.

The description is `{"regions": [[address, "file with the bytes", state, label], ...]}` and what goes wrong: `bad`, ranges that the map calls readable and that can't be read;
`change_after`, a number of reads after which the memory is another one, as `changes` says how often; `wait`, seconds that each read takes; `once`, bytes are different the second time;
`stability`, `speed`, `block`, `align`; `log`, a file with a line for each read."""

import json
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

from thirdparty.pparse.source_process import SourceError, serve  # noqa: E402


class Memory:
    def __init__(self):
        self.reads, self.state, self.seen = 0, 0, set()

    def answer(self, name, args, stop):
        if name == "hello":
            return [1, "test", "1", ["read", "map"], ["test"], "untouched"]
        if name == "open":
            try:
                with open(args[0][1].partition(":")[2]) as f:
                    self.about = json.load(f)
            except OSError as e:
                raise SourceError("not-found", e.strerror) from None
            self.regions = []
            for start, file, state, label in self.about["regions"]:
                with open(file, "rb") as f:
                    self.regions.append((start, f.read(), state, label))
            return [1, "bytes"]
        a = self.about if name != "close" else {}
        if name == "about":
            return [None, a.get("stability", "still"), self.snapshot(), a.get("block", 65536), a.get("align", 1), a.get("speed", "fast")]
        if name == "map":
            return [[[s, len(b), state, label] for s, b, state, label in self.regions], None]
        if name == "read":
            return self.read(stop, *args)
        return []

    def snapshot(self):
        return None if self.about.get("stability") == "moving" else b"%d" % self.state

    def read(self, stop, handle, snapshot, offset, length, allowed):
        a = self.about
        if "log" in a:
            with open(a["log"], "a") as f:
                f.write("%#x %d %s\n" % (offset, length, allowed))
        self.reads += 1
        if self.reads > a.get("change_after", 1 << 60) and self.state < a.get("changes", 1):
            self.state, self.reads = self.state + 1, 0
        if snapshot != self.snapshot():
            return [b"", "changed", None]
        if stop.wait(a.get("wait", 0)):
            return [b"", "cancelled", None]
        for start, data, state, _ in self.regions:
            if start <= offset < start + len(data):
                if state == "unsafe" and not allowed:
                    return [b"", "unsafe", None]
                end = min(offset + length, start + len(data))
                for lo, hi in a.get("bad", []):
                    if lo <= offset < hi:
                        return [b"", "unreadable", None]
                    if offset < lo < end:
                        end = lo
                out = data[offset - start : end - start]
                if a.get("once"):
                    out = bytes(b ^ 0xFF if offset + i in self.seen else b for i, b in enumerate(out))
                    self.seen.update(range(offset, end))
                return [out, "complete" if len(out) == length else "unreadable", None]
        return [b"", "unreadable", None]


if __name__ == "__main__":
    serve(Memory().answer, sys.stdin.buffer, sys.stdout.buffer)
