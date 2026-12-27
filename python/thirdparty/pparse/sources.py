"""Platform sources for the Python host: files read with ``pread``, and ``http:`` and ``https:`` URLs read in byte ranges (the twin of
``pparse-platform``'s ``SourceSet``). A source's end is final unless the file is added as growing (test mode)."""

from __future__ import annotations

import os
from typing import Dict, List, Optional

from .driver import Extent, Sources
from .store import Store, final, pending


class _File:
    def __init__(self, fd: int, growing: bool):
        self.fd = fd
        self.growing = growing
        self.sealed = False
        self.expected: Optional[int] = None  # the length it will have, if it is not all there yet

    def size(self) -> int:
        there = os.fstat(self.fd).st_size
        return there if self.expected is None else min(there, self.expected)

    def end(self) -> tuple:
        if self.expected is not None:
            return final(self.expected)
        n = self.size()
        return pending(n) if self.growing and not self.sealed else final(n)

    def read_at(self, offset: int, length: int) -> bytes:
        # Offsets and lengths come from files: os.pread refuses those beyond 63 bits, and takes memory for all it is asked for.
        length = min(length, max(0, self.size() - offset))
        out = b""
        while len(out) < length:
            try:
                chunk = os.pread(self.fd, length - len(out), offset + len(out))
            except OSError:
                if not out:
                    raise
                break
            SourceSet.bytes_read += len(chunk)
            if not chunk:
                break
            out += chunk
        return out


def is_url(path: str) -> bool:
    return path.startswith(("http://", "https://"))


class _Url:
    """A resource read with HTTP range requests, one per read; its length is asked for once. A server that does not serve ranges is an
    error, since the whole resource would come for every read."""

    TIMEOUT = 30

    def __init__(self, url: str):
        self.url = url
        self.growing = self.sealed = False
        self.length = self._total()

    def _get(self, first: int, last: int):
        import urllib.error
        import urllib.request

        req = urllib.request.Request(self.url, headers={"Range": "bytes=%d-%d" % (first, last), "Accept-Encoding": "identity", "User-Agent": "pparse"})
        try:
            return urllib.request.urlopen(req, timeout=self.TIMEOUT)
        except urllib.error.HTTPError as e:
            if e.code == 416:
                return e
            raise OSError(0, "the server answers %d" % e.code) from None
        except urllib.error.URLError as e:
            raise OSError(0, str(e.reason)) from None

    def _total(self) -> int:
        r = self._get(0, 0)
        with r:
            spec = r.headers.get("Content-Range", "")
            if r.status not in (206, 416) or "/" not in spec:
                raise OSError(0, "the server does not serve byte ranges")
            total = spec.rsplit("/", 1)[1].strip()
            if not total.isdigit():
                raise OSError(0, "the server does not say how long it is")
            return int(total)

    def size(self) -> int:
        return self.length

    def end(self) -> tuple:
        return final(self.length)

    def read_at(self, offset: int, length: int) -> bytes:
        length = min(length, max(0, self.length - offset))
        if length <= 0:
            return b""
        r = self._get(offset, offset + length - 1)
        with r:
            if r.status != 206:
                raise OSError(0, "the server does not serve byte ranges")
            return r.read(length)

    def close(self) -> None:
        pass


#: Of what has no page cache of the system: the size of a block, that of one after a jump, and how many are kept, as in the host in Rust.
BLOCK, JUMP_BLOCK, BLOCKS = 64 << 10, 8 << 10, 8


class Blocks:
    """A reader whose small reads go through a few blocks, so that a parser that goes back and forth does not ask a server or a program for each of its reads."""

    growing = sealed = False

    def __init__(self, reader):
        self.reader = reader
        self.kept: list = []  # (offset, bytes), the latest used at the end
        self.last = 0

    def size(self) -> int:
        return self.reader.size()

    def end(self) -> tuple:
        return self.reader.end()

    def read_at(self, offset: int, length: int) -> bytes:
        if length > BLOCK // 2:
            return self._raw(offset, length)
        last, self.last = self.last, offset + length
        for i in range(len(self.kept) - 1, -1, -1):
            at, data = self.kept[i]
            if at <= offset and offset + length <= at + len(data):
                self.kept.append(self.kept.pop(i))
                break
        else:
            at = offset & ~4095
            near = any(offset <= end + 4096 and offset + BLOCK >= a for a, end in [(last, last), *((a, a + len(d)) for a, d in self.kept)])
            size = BLOCK if near else max(-((at - offset - length) // 4096) * 4096, JUMP_BLOCK)
            data = self._raw(at, size)
            if at + len(data) < offset + length:
                return self._raw(offset, length)  # past the end, or behind a hole
            self.kept = [*self.kept[-BLOCKS + 1 :], (at, data)]
        return data[offset - at : offset - at + length]

    def _raw(self, offset: int, length: int) -> bytes:
        data = self.reader.read_at(offset, length)
        SourceSet.bytes_read += len(data)
        return data

    def close(self) -> None:
        self.reader.close()


class SourceSet(Sources):
    """Source bytes for the driver, keyed by the store's source ids. With ``forgiving``, what can't be read is the end of a read and no ``OSError``."""

    bytes_read = 0  # from all of them together

    def __init__(self, forgiving: bool = False):
        self.forgiving = forgiving
        self._files: Dict[int, _File] = {}

    def add_file(self, store: Store, path: str, growing: bool = False, length: Optional[int] = None) -> int:
        """``length``: what it will have when all of it is there. A parse stops where it needs what is not (stopped.py)."""
        if is_url(path):
            return self.add_url(store, path)
        fd = os.open(path, os.O_RDONLY)
        f = _File(fd, growing)
        f.expected = length
        real = os.path.realpath(path)
        if not os.path.exists(real):  # a file that is only in memory; the same as the host in Rust
            real = path
        sid = store.source_add("file://" + real, "file", f.end())
        self._files[sid] = f
        return sid

    def add_reader(self, store: Store, unipath: str, reader) -> int:
        """Bytes that something else reads: ``read_at``, ``size``, ``end``, ``close`` and ``growing``, as a file here has them."""
        sid = store.source_add(unipath, "file", reader.end())
        self._files[sid] = Blocks(reader)
        return sid

    def add_url(self, store: Store, url: str) -> int:
        """An ``http:`` or ``https:`` resource; its end is final at the length the server gives."""
        f = Blocks(_Url(url))
        sid = store.source_add(url, "file", f.end())
        self._files[sid] = f
        return sid

    def adopt_file(self, sid: int, path: str, length: int) -> int:
        """The bytes of a source that is in the store already; how many the file has."""
        f = self._files[sid] = _File(os.open(path, os.O_RDONLY), False)
        there = f.size()
        f.expected = length
        return there

    def there(self, sid: int) -> Optional[int]:
        f = self._files.get(sid)
        if not isinstance(f, _File) or f.expected is None or f.size() == f.expected:
            return None
        return f.size()

    def missing(self, r: Extent) -> bool:
        there = self.there(r.source)
        return there is not None and r.length > 0 and there < min(r.offset + r.length, self._files[r.source].expected)

    def refresh(self, store: Store, sid: int) -> tuple:
        end = self._files[sid].end()
        store.source_set_end(sid, end)
        return end

    def seal(self, store: Store, sid: int) -> tuple:
        self._files[sid].sealed = True
        return self.refresh(store, sid)

    def length(self, sid: int) -> int:
        return self._files[sid].end()[1]

    def read(self, r: Extent) -> Optional[bytes]:
        f = self._files.get(r.source)
        if f is None:
            return None
        data = f.read_at(r.offset, r.length)
        return data if len(data) == r.length else None

    def read_up_to(self, r: Extent) -> bytes:
        f = self._files.get(r.source)
        try:
            return b"" if f is None else f.read_at(r.offset, r.length)
        except OSError:
            if not self.forgiving:
                raise
            return b""

    def close(self) -> None:
        for f in self._files.values():
            if isinstance(f, _File):
                os.close(f.fd)
        self._files.clear()
