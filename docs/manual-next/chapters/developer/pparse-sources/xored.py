import sys

from thirdparty.pparse.source_process import SourceError, serve

KEY = 0x5A


class Xored:
    """A source for xored:FILE, in which each byte was combined with 5a."""

    def answer(self, name, args, stop):
        if name == "hello":
            return [1, "xored", "1", ["read"], ["xored"], "untouched"]
        if name == "open":
            try:
                self.file = open(args[0][1].partition(":")[2], "rb")
            except OSError as e:
                raise SourceError("not-found", e.strerror) from None
            self.size = self.file.seek(0, 2)
            return [1, "bytes"]
        if name == "about":
            return [self.size, "still", b"1", 65536, 1, "fast"]
        if name == "read":
            handle, snapshot, offset, length, unsafe = args
            self.file.seek(offset)
            data = bytes(b ^ KEY for b in self.file.read(length))
            why = "complete" if len(data) == length else "end"
            return [data, why, None]
        if name == "close":
            return []
        raise SourceError("unsupported", name)


serve(Xored().answer, sys.stdin.buffer, sys.stdout.buffer)
