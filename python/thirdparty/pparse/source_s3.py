"""A source for objects in S3, or in a store that speaks like it (spec/source.md): ``s3:BUCKET/KEY`` is an object, ``s3:BUCKET`` and ``s3:BUCKET/PREFIX/`` hold names.

It is a program of its own, as every source is. Beside the plugins it is called ``pparse-source-s3``, and runs ``python3 -m thirdparty.pparse.source_s3``. It only reads: HEAD, GET, and the list
of a bucket. Where the store is, and in which region, it takes from ``AWS_ENDPOINT_URL_S3`` or ``AWS_ENDPOINT_URL``, and ``AWS_REGION`` or ``AWS_DEFAULT_REGION``. The keys come from the
host, and only from there: ``access-key``, ``secret-key`` and ``session-token``. Without them, requests are not signed, which is enough for a public bucket."""

from __future__ import annotations

import calendar
import hashlib
import hmac
import http.client
import os
import re
import ssl
import sys
import time
from typing import Dict, List, NamedTuple, Optional, Tuple
from urllib.parse import quote, quote_from_bytes, unquote_to_bytes, urlsplit
from xml.parsers import expat

from .source_process import SourceError, serve

BLOCK = 8 << 20
STEP = 1 << 20
#: Of a page of names, and of an error.
MOST_XML = 16 << 20
TIMEOUT = 50
EMPTY = hashlib.sha256(b"").hexdigest()
#: What answers of the store mean. Others are ``unavailable``.
CODES = {400: "invalid", 401: "credentials", 404: "not-found", 416: "invalid"}


class Keys(NamedTuple):
    access: str
    secret: bytes
    token: Optional[str]


def signed(keys: Keys, region: str, path: str, query: str, headers: Dict[str, str], when: str, method: str = "GET") -> Dict[str, str]:
    """``headers`` with those of a signature, version 4. ``path`` and ``query`` are encoded, and the query is in order. ``when`` is like 20130524T000000Z."""
    out = {**headers, "x-amz-content-sha256": EMPTY, "x-amz-date": when}
    if keys.token is not None:
        out["x-amz-security-token"] = keys.token
    names = ";".join(sorted(n.lower() for n in out))
    lines = "".join("%s:%s\n" % (n, v) for n, v in sorted((n.lower(), v.strip()) for n, v in out.items()))
    scope = "%s/%s/s3/aws4_request" % (when[:8], region)
    asked = hashlib.sha256("\n".join((method, path, query, lines, names, EMPTY)).encode()).hexdigest()
    key = b"AWS4" + keys.secret
    for part in scope.split("/"):
        key = hmac.new(key, part.encode(), hashlib.sha256).digest()
    sign = hmac.new(key, "\n".join(("AWS4-HMAC-SHA256", when, scope, asked)).encode(), hashlib.sha256).hexdigest()
    out["Authorization"] = "AWS4-HMAC-SHA256 Credential=%s/%s,SignedHeaders=%s,Signature=%s" % (keys.access, scope, names, sign)
    return out


def names_of(data: bytes) -> Tuple[List[Tuple[bytes, Optional[int], Optional[int]]], Optional[str]]:
    """A page of a list: (key, size, time of change), and the token for the next page. It comes from a server, so nothing but plain elements is taken."""
    out: List[dict] = []
    top: Dict[str, str] = {}
    way: List[str] = []
    text: List[str] = []

    def start(name, _):
        way.append(name.rpartition(" ")[2])
        text.clear()
        if way[1:] == ["Contents"]:
            out.append({})

    def end(_):
        if len(way) == 3 and way[1] == "Contents":
            out[-1][way[2]] = "".join(text)
        elif len(way) == 2:
            top[way[1]] = "".join(text)
        way.pop()
        text.clear()

    def refuse(*_):
        raise ValueError("a list has no DOCTYPE")

    p = expat.ParserCreate(namespace_separator=" ")
    p.StartElementHandler, p.EndElementHandler, p.CharacterDataHandler, p.StartDoctypeDeclHandler = start, end, text.append, refuse
    p.Parse(data, True)
    names = []
    for c in out:
        key = c.get("Key", "")
        raw = unquote_to_bytes(key.replace("+", " ")) if top.get("EncodingType") == "url" else key.encode("utf-8", "surrogatepass")
        size = c.get("Size", "")
        names.append((raw, int(size) if re.fullmatch("[0-9]{1,18}", size) else None, _seconds(c.get("LastModified", ""))))
    return names, top.get("NextContinuationToken") if top.get("IsTruncated") == "true" else None


def _seconds(text: str) -> Optional[int]:
    try:
        return calendar.timegm(time.strptime(text[:19], "%Y-%m-%dT%H:%M:%S"))
    except ValueError:
        return None


class Object:
    def __init__(self, bucket: str, key: bytes):
        self.path = "/%s/%s" % (bucket, quote_from_bytes(key, "/"))
        self.length, self.tag = 0, ""


class Names:
    def __init__(self, bucket: str, prefix: bytes):
        self.bucket, self.prefix = bucket, prefix


class S3:
    def __init__(self, env=os.environ):
        self.region = env.get("AWS_REGION") or env.get("AWS_DEFAULT_REGION") or "us-east-1"
        self.endpoint = env.get("AWS_ENDPOINT_URL_S3") or env.get("AWS_ENDPOINT_URL") or "https://s3.%s.amazonaws.com" % self.region
        self.keys: Optional[Keys] = None
        self.handles: dict = {}
        self.count = 0
        self.line: Optional[http.client.HTTPConnection] = None

    def answer(self, name, args, stop):
        if name == "hello":
            return [1, "s3", "1", ["read", "list"], ["s3"], "untouched"]
        if name == "open":
            return self.open(*args)
        if name == "close":
            self.handles.pop(args[0], None)
            if args[0] is None and self.line is not None:
                self.line.close()
            return []
        thing = self.handles.get(args[0])
        if name == "about" and thing is not None:
            return self.about(thing)
        if name == "read" and isinstance(thing, Object):
            return self.read(stop, thing, *args[1:4])
        if name == "list" and isinstance(thing, Names):
            return self.list(thing, *args[1:])
        raise SourceError("invalid", "no such handle")

    # ----- requests -----

    def open(self, target, options, credentials):
        if options:
            raise SourceError("unsupported", "there are no options")
        if credentials is not None:
            self.keys = self._keys(credentials)
        if target[0] == "locator":
            m = re.fullmatch("s3:([a-z0-9][a-z0-9.-]{1,61}[a-z0-9])(?:/(.*))?", target[1], re.DOTALL)
            if m is None or "?" in target[1] or "#" in target[1]:
                raise SourceError("invalid", "a locator is s3:BUCKET, s3:BUCKET/PREFIX/ or s3:BUCKET/KEY")
            key = unquote_to_bytes(m[2] or "")
            thing = Names(m[1], key) if not key or m[2].endswith("/") else Object(m[1], key)
        else:
            of = self.handles.get(target[1])
            if not isinstance(of, Names):
                raise SourceError("invalid", "it holds no names")
            thing = Object(of.bucket, of.prefix + target[2])
        self.count += 1
        # What isn't there is said now, and not by the first read.
        if isinstance(thing, Object):
            self.about(thing)
        self.handles[self.count] = thing
        return [self.count, "bytes" if isinstance(thing, Object) else "namespace"]

    def about(self, thing):
        if isinstance(thing, Names):
            return [0, "watched", b"names", BLOCK, 1, "network"]
        r = self._ask("HEAD", thing.path)
        r.read()
        length, tag = r.getheader("Content-Length") or "", r.getheader("ETag") or ""
        if not re.fullmatch("[0-9]{1,18}", length):
            raise SourceError("unavailable", "the store doesn't say how long it is")
        thing.length, thing.tag = int(length), tag if 0 < len(tag) <= 256 and tag.isascii() else ""
        if not thing.tag:
            return [thing.length, "moving", None, BLOCK, 1, "network"]
        return [thing.length, "watched", thing.tag.encode(), BLOCK, 1, "network"]

    def read(self, stop, thing, snapshot, offset, length):
        if snapshot != (thing.tag.encode() or None):
            return [b"", "changed", None]
        want = max(0, min(length, thing.length - offset))
        if not want:
            return [b"", "end", None]
        headers = {"Range": "bytes=%d-%d" % (offset, offset + want - 1)}
        if thing.tag:
            headers["If-Match"] = thing.tag
        r = self._ask("GET", thing.path, "", headers, (206, 412))
        if r.status == 412:
            r.read(MOST_XML)
            self._drop()
            return [b"", "changed", None]
        if not (r.getheader("Content-Range") or "").startswith("bytes %d-" % offset):
            self._drop()
            return [b"", "failed", "the store gives other bytes than those that were asked for"]
        out = bytearray()
        while len(out) < want:
            if stop.is_set():
                self._drop()
                return [bytes(out), "cancelled", None]
            try:
                data = r.read(min(STEP, want - len(out)))
            except (OSError, http.client.HTTPException):
                data = b""
            if not data:
                self._drop()
                return [bytes(out), "failed", "the connection ended too early"]
            out += data
        r.read(0)
        if not r.isclosed():
            self._drop()  # it sends more than it should
        return [bytes(out), "complete" if want == length else "end", None]

    def list(self, thing, cursor, most):
        query = {"list-type": "2", "encoding-type": "url", "max-keys": str(min(most, 1000))}
        if thing.prefix:
            query["prefix"] = thing.prefix
        if cursor is not None:
            query["continuation-token"] = cursor
        r = self._ask("GET", "/" + thing.bucket, "&".join("%s=%s" % (k, quote(v, safe="-._~")) for k, v in sorted(query.items())))
        data = r.read(MOST_XML + 1)
        if len(data) > MOST_XML:
            self._drop()
            raise SourceError("limit", "a page of the list is too long")
        try:
            names, following = names_of(data)
        except (expat.ExpatError, ValueError):
            raise SourceError("unavailable", "the list of the store can't be read") from None
        entries = []
        for key, size, changed in names[:most]:
            name = key[len(thing.prefix) :] if key.startswith(thing.prefix) else b""
            # A folder that somebody made in a console is an empty object.
            if name and len(name) <= 4096 and not (name.endswith(b"/") and not size):
                entries.append([name, "bytes", size, changed])
        return [entries, following.encode() if following else None]

    # ----- the store -----

    def _keys(self, credentials) -> Keys:
        got = dict(credentials)
        if set(got) - {"access-key", "secret-key", "session-token"} or not {"access-key", "secret-key"} <= set(got):
            raise SourceError("credentials", "they are access-key and secret-key, and session-token if there is one")
        try:
            access, token = got["access-key"].decode("ascii"), got["session-token"].decode("ascii") if "session-token" in got else None
        except UnicodeDecodeError:
            access = token = "\n"
        if re.search("[^!-~]", access + (token or "")) or not access:
            raise SourceError("credentials", "a key has signs that no key has")
        return Keys(access, got["secret-key"], token)

    def _drop(self) -> None:
        if self.line is not None:
            self.line.close()
        self.line = None

    def _connect(self) -> http.client.HTTPConnection:
        try:
            url = urlsplit(self.endpoint)
            host, port = url.hostname, url.port
        except ValueError:
            host = None
        if not host or url.scheme not in ("http", "https") or url.path.strip("/") or url.query or url.username:
            raise SourceError("invalid", "AWS_ENDPOINT_URL is https://HOST or https://HOST:PORT")
        if url.scheme == "https":
            return http.client.HTTPSConnection(host, port, timeout=TIMEOUT, context=ssl.create_default_context())
        if self.keys is not None and host not in ("localhost", "127.0.0.1", "::1"):
            raise SourceError("credentials", "they are only sent with https:, or to this computer")
        return http.client.HTTPConnection(host, port, timeout=TIMEOUT)

    def _ask(self, method: str, path: str, query: str = "", headers: Optional[Dict[str, str]] = None, good=(200,)) -> http.client.HTTPResponse:
        """The answer, whose status is in ``good``. No redirect is followed: it leads to another store than the one that was named."""
        for again in (True, False):
            old = self.line is not None
            line = self.line = self.line or self._connect()
            port = ":%d" % line.port if line.port != line.default_port else ""
            whole = {"Host": ("[%s]" % line.host if ":" in line.host else line.host) + port, **(headers or {})}
            if self.keys is not None:
                whole = signed(self.keys, self.region, path, query, whole, time.strftime("%Y%m%dT%H%M%SZ", time.gmtime()), method)
            try:
                line.request(method, path + ("?" + query if query else ""), headers={**whole, "Accept-Encoding": "identity", "User-Agent": "pparse"})
                r = line.getresponse()
                break
            except (OSError, http.client.HTTPException) as e:
                self._drop()
                # A store closes connections that it thinks are not used any more.
                if not (again and old):
                    raise SourceError("unavailable", "the store can't be reached: %s" % (getattr(e, "strerror", None) or type(e).__name__)) from None
        if r.status in good:
            return r
        self._drop()
        if r.status == 403:
            raise SourceError("credentials" if self.keys is None else "denied", "the store refuses it" + (" without credentials" if self.keys is None else ""))
        if 300 <= r.status < 400:
            raise SourceError("unavailable", "the store sends elsewhere (%d): is AWS_REGION right?" % r.status)
        raise SourceError(CODES.get(r.status, "unavailable"), "there is nothing with this name" if r.status == 404 else "the store answers %d" % r.status)


def main() -> None:
    serve(S3().answer, sys.stdin.buffer, sys.stdout.buffer)


if __name__ == "__main__":
    main()
