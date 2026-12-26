"""Strict canonical CBOR Value codec (spec/cbor-profile.md). No third-party CBOR library.

Value representation:

=============  ==========================================================
Value          Python
=============  ==========================================================
null, bool     ``None``, ``bool``
int, bigint    ``int`` (any size; encoded as bigint beyond 64 bits)
float          ``Float(width, bits)``: width 16, 32 or 64, raw IEEE bits
text           ``str``
encoded text   ``EncodedText(encoding, raw)``
bytes          ``bytes``
span           ``Span(source, offset, length)``
list           ``list``
map            ``PairMap(pairs)``: ordered ``[(key, value), ...]``
noderef        ``NodeRef(id, generation)``
=============  ==========================================================
"""

from __future__ import annotations

import math
import struct
from dataclasses import dataclass, field
from typing import Any, NamedTuple

TAG_BIGPOS, TAG_BIGNEG = 2, 3
TAG_TEXT, TAG_SPAN, TAG_MAP, TAG_NODEREF = 40001, 40002, 40003, 40004


class CborError(ValueError):
    """Malformed, non-canonical, unsupported or over-limit input."""


class Limits(NamedTuple):
    depth: int = 64
    items: int = 1_048_576
    string_bytes: int = 16_777_216
    total_bytes: int = 67_108_864


DEFAULT_LIMITS = Limits()


@dataclass(frozen=True)
class Float:
    width: int  # 16, 32 or 64
    bits: int  # raw IEEE 754 bits; NaN is canonical

    def __post_init__(self):
        if self.width not in (16, 32, 64):
            raise ValueError("float width must be 16, 32 or 64")

    @classmethod
    def from_float(cls, value: float, width: int = 64) -> "Float":
        if math.isnan(value):
            return cls(width, _CANON_NAN[width])
        fmt = {16: ">e", 32: ">f", 64: ">d"}[width]
        raw = struct.pack(fmt, value)
        return cls(width, int.from_bytes(raw, "big"))

    @property
    def value(self) -> float:
        fmt = {16: ">e", 32: ">f", 64: ">d"}[self.width]
        return struct.unpack(fmt, self.bits.to_bytes(self.width // 8, "big"))[0]


_CANON_NAN = {16: 0x7E00, 32: 0x7FC00000, 64: 0x7FF8000000000000}
_FLOAT_LAYOUT = {16: (0x7C00, 0x03FF), 32: (0x7F800000, 0x007FFFFF), 64: (0x7FF0000000000000, 0x000FFFFFFFFFFFFF)}


def _is_nan(width: int, bits: int) -> bool:
    exp, man = _FLOAT_LAYOUT[width]
    return bits & exp == exp and bits & man != 0


@dataclass(frozen=True)
class EncodedText:
    encoding: str
    raw: bytes


@dataclass(frozen=True)
class Span:
    source: int
    offset: int
    length: int


@dataclass(frozen=True)
class NodeRef:
    id: int
    generation: int


@dataclass(frozen=True)
class PairMap:
    pairs: tuple = field(default_factory=tuple)

    def __init__(self, pairs=()):
        object.__setattr__(self, "pairs", tuple((k, v) for k, v in pairs))


# ---------- decoding ----------


class Reader:
    """Low-level strict reader; message codecs (msg.py) build on it."""

    def __init__(self, buf: bytes, limits: Limits = DEFAULT_LIMITS):
        self.buf = memoryview(buf)
        self.pos = 0
        self.limits = limits
        self.items = 0
        if len(buf) > limits.total_bytes:
            raise CborError("total size exceeds limit")

    def peek(self) -> int:
        return self.buf[self.pos] if self.pos < len(self.buf) else -1

    def finish(self) -> None:
        if self.pos != len(self.buf):
            raise CborError("trailing bytes")

    def uint(self) -> int:
        return self.expect(0, 1)

    def text(self) -> str:
        return self.expect(3, 1)

    def bytes_(self) -> bytes:
        return self.expect(2, 1)

    def array(self) -> int:
        return self.array_len(1)

    def map_head(self) -> int:
        major, _, arg = self.head()
        if major != 5:
            raise CborError("expected a map")
        return self.count(arg)

    def take(self, n: int) -> memoryview:
        if n > len(self.buf) - self.pos:
            raise CborError("truncated")
        s = self.buf[self.pos : self.pos + n]
        self.pos += n
        return s

    def head(self):
        self.items += 1
        if self.items > self.limits.items:
            raise CborError("item count exceeds limit")
        b = self.take(1)[0]
        major, info = b >> 5, b & 31
        if info < 24:
            return major, info, info
        if info < 28:
            n = 1 << (info - 24)
            arg = int.from_bytes(self.take(n), "big")
            if major != 7 and arg < (24, 0x100, 0x10000, 0x100000000)[info - 24]:
                raise CborError("nonminimal argument")
            return major, info, arg
        if info < 31:
            raise CborError("reserved additional information")
        raise CborError("indefinite length or break")

    def string(self, n: int) -> bytes:
        if n > self.limits.string_bytes:
            raise CborError("string exceeds limit")
        return bytes(self.take(n))

    def count(self, n: int) -> int:
        if n > len(self.buf) - self.pos:
            raise CborError("truncated")
        return n

    def value(self, depth: int = 1) -> Any:
        if depth > self.limits.depth:
            raise CborError("depth exceeds limit")
        major, info, arg = self.head()
        if major == 0:
            return arg
        if major == 1:
            return -1 - arg
        if major == 2:
            return self.string(arg)
        if major == 3:
            try:
                return self.string(arg).decode("utf-8")
            except UnicodeDecodeError:
                raise CborError("invalid UTF-8") from None
        if major == 4:
            return [self.value(depth + 1) for _ in range(self.count(arg))]
        if major == 5:
            raise CborError("a native map is not a Value")
        if major == 6:
            return self.tagged(arg, depth)
        return self.simple(info, arg)

    def simple(self, info: int, arg: int):
        if info == 20:
            return False
        if info == 21:
            return True
        if info == 22:
            return None
        if info in (25, 26, 27):
            width = {25: 16, 26: 32, 27: 64}[info]
            if _is_nan(width, arg) and arg != _CANON_NAN[width]:
                raise CborError("noncanonical NaN")
            return Float(width, arg)
        raise CborError("unsupported simple value")

    def tagged(self, tag: int, depth: int):
        if tag not in (TAG_BIGPOS, TAG_BIGNEG, TAG_TEXT, TAG_SPAN, TAG_MAP, TAG_NODEREF):
            raise CborError("unknown tag")
        d = depth + 1
        if tag in (TAG_BIGPOS, TAG_BIGNEG):
            mag = self.expect(2, d)
            if mag[:1] == b"\x00" or len(mag) <= 8:
                raise CborError("noncanonical bigint")
            n = int.from_bytes(mag, "big")
            return n if tag == TAG_BIGPOS else -1 - n
        if tag == TAG_TEXT:
            self.fixed_array(2, d)
            return EncodedText(self.expect(3, d + 1), self.expect(2, d + 1))
        if tag == TAG_SPAN:
            self.fixed_array(3, d)
            return Span(*(self.expect(0, d + 1) for _ in range(3)))
        if tag == TAG_NODEREF:
            self.fixed_array(2, d)
            return NodeRef(*(self.expect(0, d + 1) for _ in range(2)))
        n = self.array_len(d)
        pairs = []
        for _ in range(n):
            self.fixed_array(2, d + 1)
            k = self.value(d + 2)
            pairs.append((k, self.value(d + 2)))
        return PairMap(pairs)

    def array_len(self, depth: int) -> int:
        if depth > self.limits.depth:
            raise CborError("depth exceeds limit")
        major, _, arg = self.head()
        if major != 4:
            raise CborError("profile tag content is not an array")
        return self.count(arg)

    def fixed_array(self, n: int, depth: int) -> None:
        if self.array_len(depth) != n:
            raise CborError("profile tag array has the wrong length")

    def expect(self, want: int, depth: int):
        if depth > self.limits.depth:
            raise CborError("depth exceeds limit")
        major, _, arg = self.head()
        if major != want:
            raise CborError("profile tag content has the wrong type")
        if want == 0:
            return arg
        raw = self.string(arg)
        if want == 3:
            try:
                return raw.decode("utf-8")
            except UnicodeDecodeError:
                raise CborError("invalid UTF-8") from None
        return raw


def decode(data, limits: Limits = DEFAULT_LIMITS) -> Any:
    """Decode exactly one Value from ``data``; raise CborError otherwise."""
    d = Reader(bytes(data), limits)
    v = d.value()
    if d.pos != len(d.buf):
        raise CborError("trailing bytes")
    return v


# ---------- encoding ----------


def head(major: int, arg: int) -> bytes:
    m = major << 5
    if arg < 24:
        return bytes([m | arg])
    if arg < 0x100:
        return bytes([m | 24, arg])
    if arg < 0x10000:
        return bytes([m | 25]) + arg.to_bytes(2, "big")
    if arg < 0x100000000:
        return bytes([m | 26]) + arg.to_bytes(4, "big")
    if arg < 1 << 64:
        return bytes([m | 27]) + arg.to_bytes(8, "big")
    raise CborError("argument out of range")


def _uint(n: int) -> bytes:
    if not isinstance(n, int) or isinstance(n, bool) or n < 0:
        raise CborError("expected an unsigned integer")
    return head(0, n)


def encode(v: Any) -> bytes:
    """Canonical encoding of a Value."""
    out = bytearray()
    _encode(out, v)
    return bytes(out)


def _encode(out: bytearray, v: Any) -> None:
    if v is None:
        out.append(0xF6)
    elif v is True or v is False:
        out.append(0xF5 if v else 0xF4)
    elif isinstance(v, int):
        if 0 <= v < 1 << 64:
            out += head(0, v)
        elif -(1 << 64) <= v < 0:
            out += head(1, -1 - v)
        else:
            n = v if v > 0 else -1 - v
            mag = n.to_bytes((n.bit_length() + 7) // 8, "big")
            out += head(6, TAG_BIGPOS if v > 0 else TAG_BIGNEG) + head(2, len(mag)) + mag
    elif isinstance(v, Float):
        bits = _CANON_NAN[v.width] if _is_nan(v.width, v.bits) else v.bits
        out.append({16: 0xF9, 32: 0xFA, 64: 0xFB}[v.width])
        out += bits.to_bytes(v.width // 8, "big")
    elif isinstance(v, str):
        raw = v.encode("utf-8")  # lone surrogates raise UnicodeEncodeError
        out += head(3, len(raw)) + raw
    elif isinstance(v, (bytes, bytearray, memoryview)):
        out += head(2, len(v)) + bytes(v)
    elif isinstance(v, EncodedText):
        raw = v.encoding.encode("utf-8")
        out += head(6, TAG_TEXT) + head(4, 2) + head(3, len(raw)) + raw
        out += head(2, len(v.raw)) + v.raw
    elif isinstance(v, Span):
        out += head(6, TAG_SPAN) + head(4, 3) + _uint(v.source) + _uint(v.offset) + _uint(v.length)
    elif isinstance(v, NodeRef):
        out += head(6, TAG_NODEREF) + head(4, 2) + _uint(v.id) + _uint(v.generation)
    elif isinstance(v, (list, tuple)):
        out += head(4, len(v))
        for x in v:
            _encode(out, x)
    elif isinstance(v, PairMap):
        out += head(6, TAG_MAP) + head(4, len(v.pairs))
        for k, x in v.pairs:
            out += head(4, 2)
            _encode(out, k)
            _encode(out, x)
    else:
        raise CborError(f"not a Value: {type(v).__name__}")


# ---------- diagnostic notation ----------


def diagnostic(v: Any) -> str:
    """RFC 8949 section 8 notation with width-suffixed floats (``1.5_2``)."""
    if v is None:
        return "null"
    if v is True or v is False:
        return "true" if v else "false"
    if isinstance(v, int):
        if -(1 << 64) <= v < 1 << 64:
            return str(v)
        n = v if v > 0 else -1 - v
        mag = n.to_bytes((n.bit_length() + 7) // 8, "big")
        return f"{2 if v > 0 else 3}(h'{mag.hex()}')"
    if isinstance(v, Float):
        f = v.value
        suffix = {16: 1, 32: 2, 64: 3}[v.width]
        if math.isnan(f):
            return f"NaN_{suffix}"
        if math.isinf(f):
            return f"{'-' if f < 0 else ''}Infinity_{suffix}"
        return f"{f!r}_{suffix}"
    if isinstance(v, str):
        return _quote(v)
    if isinstance(v, (bytes, bytearray)):
        return f"h'{bytes(v).hex()}'"
    if isinstance(v, EncodedText):
        return f"{TAG_TEXT}([{_quote(v.encoding)}, h'{v.raw.hex()}'])"
    if isinstance(v, Span):
        return f"{TAG_SPAN}([{v.source}, {v.offset}, {v.length}])"
    if isinstance(v, NodeRef):
        return f"{TAG_NODEREF}([{v.id}, {v.generation}])"
    if isinstance(v, (list, tuple)):
        return "[" + ", ".join(diagnostic(x) for x in v) + "]"
    if isinstance(v, PairMap):
        return f"{TAG_MAP}([" + ", ".join(f"[{diagnostic(k)}, {diagnostic(x)}]" for k, x in v.pairs) + "])"
    raise CborError(f"not a Value: {type(v).__name__}")


_ESC = {'"': '\\"', "\\": "\\\\", "\n": "\\n", "\r": "\\r", "\t": "\\t"}


def _quote(s: str) -> str:
    return '"' + "".join(_ESC.get(c, f"\\u{ord(c):04x}" if ord(c) < 0x20 or ord(c) == 0x7F else c) for c in s) + '"'
