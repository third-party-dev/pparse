"""Typed step messages and the plugin manifest (mirror of Rust ``pparse-msg``).

Messages are canonical CBOR: native maps with fixed text keys in canonical
order, variants as ``["name", ...]`` arrays. Fields typed ``value`` hold
``thirdparty.pparse.cbor`` Values.
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from typing import Any, Optional

from . import cbor
from .cbor import CborError, DEFAULT_LIMITS, Limits, NodeRef, Reader, Span, head


class MessageError(CborError):
    """The CBOR is fine but the message is not (field, type or variant)."""


@dataclass(frozen=True)
class Range:
    source: int
    offset: int
    length: int


# ---------- field codecs ----------


class Codec:
    def dec(self, r: Reader):  # pragma: no cover
        raise NotImplementedError

    def enc(self, out: bytearray, v) -> None:  # pragma: no cover
        raise NotImplementedError


class _Fn(Codec):
    def __init__(self, dec, enc):
        self.dec, self.enc = dec, enc


def _enc_value(out, v):
    out += cbor.encode(v)


U64 = _Fn(lambda r: r.uint(), lambda o, v: o.extend(cbor.encode(_u64(v))))
TEXT = _Fn(lambda r: r.text(), lambda o, v: o.extend(cbor.encode(v)))
BYTES = _Fn(lambda r: r.bytes_(), lambda o, v: o.extend(cbor.encode(bytes(v))))
#: As a file has it: text, or bytes if it isn't UTF-8.
NAME = _Fn(lambda r: r.bytes_() if 0x40 <= r.peek() < 0x60 else r.text(), lambda o, v: o.extend(cbor.encode(v)))
VALUE = _Fn(lambda r: r.value(), _enc_value)


def _u64(v):
    if not isinstance(v, int) or isinstance(v, bool) or not 0 <= v < 1 << 64:
        raise MessageError("expected an unsigned 64-bit integer")
    return v


def _dec_bool(r: Reader):
    major, info, _ = r.head()
    if major == 7 and info in (20, 21):
        return info == 21
    raise MessageError("expected a boolean")


BOOL = _Fn(_dec_bool, lambda o, v: o.append(0xF5 if v else 0xF4))


def _dec_yes(r: Reader):
    if not _dec_bool(r):
        raise MessageError("false is not written")
    return True


#: Left out if it is false.
YES = _Fn(_dec_yes, lambda o, v: o.append(0xF5))


def _tag(r: Reader, want: int):
    major, _, arg = r.head()
    if major != 6 or arg != want:
        raise MessageError("expected a profile tag")


def _arr(r: Reader, n: int):
    if r.array() != n:
        raise MessageError("wrong array length")


def _dec_triple(cls):
    def dec(r):
        _arr(r, 3)
        return cls(r.uint(), r.uint(), r.uint())

    return dec


def _enc_triple(o, v):
    o += head(4, 3) + b"".join(head(0, _u64(x)) for x in (v.source, v.offset, v.length))


SPAN = _Fn(lambda r: (_tag(r, cbor.TAG_SPAN), _dec_triple(Span)(r))[1], lambda o, v: o.extend(cbor.encode(v)))
RANGE = _Fn(_dec_triple(Range), _enc_triple)
NODEREF = _Fn(lambda r: (_tag(r, cbor.TAG_NODEREF), _arr(r, 2), NodeRef(r.uint(), r.uint()))[2], lambda o, v: o.extend(cbor.encode(v)))


def _dec_digest(r):
    b = r.bytes_()
    if len(b) != 32:
        raise MessageError("digest must be 32 bytes")
    return b


DIGEST = _Fn(_dec_digest, BYTES.enc)


class opt(Codec):
    """``x / null``."""

    def __init__(self, inner):
        self.inner = inner

    def dec(self, r):
        if r.peek() == 0xF6:
            r.head()
            return None
        return self.inner.dec(r)

    def enc(self, out, v):
        if v is None:
            out.append(0xF6)
        else:
            self.inner.enc(out, v)


class lst(Codec):
    """``[* x]``, or ``[+ x]`` when ``nonempty``."""

    def __init__(self, inner, nonempty=False):
        self.inner, self.nonempty = inner, nonempty

    def dec(self, r):
        v = [self.inner.dec(r) for _ in range(r.array())]
        if self.nonempty and not v:
            raise MessageError("list must not be empty")
        return v

    def enc(self, out, v):
        out += head(4, len(v))
        for x in v:
            self.inner.enc(out, x)


class choice(Codec):
    """A text enum."""

    def __init__(self, *names):
        self.names = names

    def dec(self, r):
        t = r.text()
        if t not in self.names:
            raise MessageError("unknown enum value")
        return t

    def enc(self, out, v):
        if v not in self.names:
            raise MessageError("unknown enum value")
        out += cbor.encode(v)


class pair(Codec):
    def __init__(self, a, b):
        self.a, self.b = a, b

    def dec(self, r):
        _arr(r, 2)
        return (self.a.dec(r), self.b.dec(r))

    def enc(self, out, v):
        out += head(4, 2)
        self.a.enc(out, v[0])
        self.b.enc(out, v[1])


class num(Codec):
    """A whole number from ``low`` to ``high``."""

    def __init__(self, low, high):
        self.low, self.high = low, high

    def check(self, v):
        if not isinstance(v, int) or isinstance(v, bool) or not self.low <= v <= self.high:
            raise MessageError("a number is out of range")
        return v

    def dec(self, r):
        major, _, arg = r.head()
        if major not in (0, 1):
            raise MessageError("expected a whole number")
        return self.check(arg if major == 0 else -1 - arg)

    def enc(self, out, v):
        out += cbor.encode(self.check(v))


class checked(Codec):
    """``inner``, with a rule that a codec alone can't say: ``rule`` raises a MessageError. For reading and writing."""

    def __init__(self, inner, rule):
        self.inner, self.rule = inner, rule

    def dec(self, r):
        v = self.inner.dec(r)
        self.rule(v)
        return v

    def enc(self, out, v):
        self.rule(v)
        self.inner.enc(out, v)


def _need(ok, why):
    if not ok:
        raise MessageError(why)


class Union(Codec):
    """``["name", ...]`` variants, each a dataclass whose fields follow the array."""

    def __init__(self):
        self.by_name, self.by_type = {}, {}

    def variant(self, name, cls, *codecs):
        self.by_name[name] = (cls, codecs)
        self.by_type[cls] = (name, codecs)
        return cls

    def dec(self, r):
        n = r.array()
        if n == 0:
            raise MessageError("empty variant")
        name = r.text()
        if name not in self.by_name:
            raise MessageError(f"unknown variant {name!r}")
        cls, codecs = self.by_name[name]
        if n - 1 != len(codecs):
            raise MessageError("wrong variant length")
        return cls(*(c.dec(r) for c in codecs))

    def enc(self, out, v):
        try:
            name, codecs = self.by_type[type(v)]
        except KeyError:
            raise MessageError(f"not a variant: {type(v).__name__}") from None
        out += head(4, len(codecs) + 1) + cbor.encode(name)
        for c, x in zip(codecs, vars_of(v)):
            c.enc(out, x)


def vars_of(v):
    return tuple(getattr(v, f) for f in v.__dataclass_fields__)


class Message(Codec):
    """A native map with fixed text keys, written in canonical key order."""

    def __init__(self, cls, fields, optional=()):
        # fields: {key: (attribute, codec)}; canonical order is by encoded key. The optional ones are None when they are left out.
        self.cls = cls
        self.fields = sorted(fields.items(), key=lambda kv: cbor.encode(kv[0]))
        self.optional = optional

    def dec(self, r):
        left = r.map_head()
        if not len(self.fields) - len(self.optional) <= left <= len(self.fields):
            raise MessageError("wrong field set")
        vals, got = {}, None
        for key, (attr, codec) in self.fields:
            if got is None and left:
                left -= 1
                try:
                    got = r.text()
                except CborError:
                    raise MessageError("bad field key") from None
            if got == key:
                vals[attr], got = codec.dec(r), None
            elif key not in self.optional:
                raise MessageError(f"expected field {key!r}, got {got!r}")
        if got is not None or left:
            raise MessageError("wrong field set")
        return self.cls(**vals)

    def enc(self, out, v):
        fields = [f for f in self.fields if f[0] not in self.optional or getattr(v, f[1][0]) is not None]
        out += head(5, len(fields))
        for key, (attr, codec) in fields:
            out += cbor.encode(key)
            codec.enc(out, getattr(v, attr))

    def decode(self, data, limits: Limits = DEFAULT_LIMITS):
        r = Reader(bytes(data), limits)
        v = self.dec(r)
        r.finish()
        return v

    def encode(self, v) -> bytes:
        out = bytearray()
        self.enc(out, v)
        return bytes(out)


# ---------- errors, fixed state, targets ----------

ERROR_CODES = ("unsupported", "malformed", "truncated", "limit", "scope", "internal")


@dataclass(frozen=True)
class StepError:
    code: str
    message: str


class _ErrorCodec(Codec):
    def dec(self, r):
        _arr(r, 2)
        return StepError(choice(*ERROR_CODES).dec(r), r.text())

    def enc(self, out, v):
        out += head(4, 2)
        choice(*ERROR_CODES).enc(out, v.code)
        TEXT.enc(out, v.message)


ERROR = _ErrorCodec()

FIXED_DELIVERY, FIXED_SOURCE, TARGET = Union(), Union(), Union()


@dataclass(frozen=True)
class FixedFull:
    digest: bytes
    value: Any


@dataclass(frozen=True)
class FixedDigest:
    digest: bytes


FIXED_DELIVERY.variant("full", FixedFull, DIGEST, VALUE)
FIXED_DELIVERY.variant("digest", FixedDigest, DIGEST)


@dataclass(frozen=True)
class Inherit:
    pass


@dataclass(frozen=True)
class Empty:
    pass


@dataclass(frozen=True)
class FromValue:
    value: Any


@dataclass(frozen=True)
class FromSpan:
    span: Span


@dataclass(frozen=True)
class FromNode:
    node: NodeRef


@dataclass(frozen=True)
class FromProfile:
    """The fixed state of a profile of the child's parser, by name (an ``identify`` reply gives it)."""

    name: str


FIXED_SOURCE.variant("inherit", Inherit)
FIXED_SOURCE.variant("empty", Empty)
FIXED_SOURCE.variant("value", FromValue, VALUE)
FIXED_SOURCE.variant("span", FromSpan, SPAN)
FIXED_SOURCE.variant("node", FromNode, NODEREF)
FIXED_SOURCE.variant("profile", FromProfile, TEXT)


@dataclass(frozen=True)
class SelfNode:
    pass


@dataclass(frozen=True)
class Local:
    n: int


TARGET.variant("self", SelfNode)
TARGET.variant("local", Local, U64)


class _TargetCodec(Codec):
    """A node reference, ``["self"]`` or ``["local", n]``."""

    def dec(self, r):
        if r.peek() >> 5 == 6:
            return NODEREF.dec(r)
        return TARGET.dec(r)

    def enc(self, out, v):
        if isinstance(v, NodeRef):
            NODEREF.enc(out, v)
        else:
            TARGET.enc(out, v)


NODE_TARGET = _TargetCodec()

# ---------- Input ----------

END_STATE = Union()


@dataclass(frozen=True)
class Unknown:
    pass


@dataclass(frozen=True)
class Pending:
    n: int


@dataclass(frozen=True)
class Final:
    n: int


END_STATE.variant("unknown", Unknown)
END_STATE.variant("pending", Pending, U64)
END_STATE.variant("final", Final, U64)


@dataclass(frozen=True)
class SourceEnd:
    source: int
    end: Any


@dataclass(frozen=True)
class Budget:
    substeps: int
    ops: int
    bytes: int


@dataclass(frozen=True)
class Window:
    request: int
    range: Range
    data: bytes


REPLY_RESULT = Union()


@dataclass(frozen=True)
class ChildReply:
    node: NodeRef
    value: Any  # None unless the request asked for it (null on the wire)
    consumed: int


@dataclass(frozen=True)
class ValueReply:
    value: Any


@dataclass(frozen=True)
class SourceReply:
    source: int


@dataclass(frozen=True)
class DerivedReply:
    length: int
    consumed: Optional[int]
    error: Optional[StepError]


@dataclass(frozen=True)
class SkippedReply:
    available: int


@dataclass(frozen=True)
class ScanReply:
    offset: Optional[int]


@dataclass(frozen=True)
class DigestReply:
    digest: bytes


@dataclass(frozen=True)
class ErrorReply:
    error: StepError


# ---------- deref results (cddl: deref-item, deref-result) ----------

DEREF_ITEM, DEREF_RESULT = Union(), Union()


@dataclass(frozen=True)
class DerefScalar:
    value: Any


@dataclass(frozen=True)
class DerefArray:
    len: int
    node: NodeRef
    complete: bool
    #: the container node's own value: what its parser says about it, usually None
    value: Any = None


@dataclass(frozen=True)
class DerefObject:
    len: int
    node: NodeRef
    complete: bool
    #: the container node's own value: what its parser says about it, usually None
    value: Any = None


@dataclass(frozen=True)
class DerefUnloaded:
    node: NodeRef
    kind: str


@dataclass(frozen=True)
class DerefLen:
    len: int
    complete: bool


@dataclass(frozen=True)
class DerefList:
    items: list


@dataclass(frozen=True)
class DerefMissing:
    pass


for _u in (DEREF_ITEM, DEREF_RESULT):
    _u.variant("scalar", DerefScalar, VALUE)
    _u.variant("array", DerefArray, U64, NODEREF, BOOL, VALUE)
    _u.variant("object", DerefObject, U64, NODEREF, BOOL, VALUE)
    _u.variant("unloaded", DerefUnloaded, NODEREF, TEXT)
DEREF_RESULT.variant("len", DerefLen, U64, BOOL)
DEREF_RESULT.variant("list", DerefList, lst(DEREF_ITEM))
DEREF_RESULT.variant("missing", DerefMissing)


@dataclass(frozen=True)
class DerefReply:
    result: Any


REPLY_RESULT.variant("child", ChildReply, NODEREF, opt(VALUE), U64)
REPLY_RESULT.variant("value", ValueReply, VALUE)
REPLY_RESULT.variant("source", SourceReply, U64)
REPLY_RESULT.variant("derived", DerivedReply, U64, opt(U64), opt(ERROR))
REPLY_RESULT.variant("skipped", SkippedReply, U64)
REPLY_RESULT.variant("scan", ScanReply, opt(U64))
REPLY_RESULT.variant("digest", DigestReply, BYTES)
REPLY_RESULT.variant("deref", DerefReply, DEREF_RESULT)
REPLY_RESULT.variant("error", ErrorReply, ERROR)

# ---------- hunting (spec/hunting.md) ----------

MAX_HITS = 65536  # that a sweep can ask for
MAX_JUDGED = 256  # hits in one judge request
MAX_TAGS = 16  # of an entry
MAX_CHECKS = 16  # of a tag
_WORD = re.compile(r"[a-z0-9.-]{1,32}\Z")
WORD = checked(TEXT, lambda v: _need(_WORD.match(v), "a word is 1 to 32 of a-z, 0-9, - and ."))


@dataclass(frozen=True)
class SweepHit:
    entry: str
    tag: str
    offset: int
    passed: int
    unknown: int


@dataclass(frozen=True)
class SweepReply:
    hits: list
    next: Optional[int]


VERDICT = Union()


@dataclass(frozen=True)
class No:
    pass


@dataclass(frozen=True)
class Undecided:
    reason: str


@dataclass(frozen=True)
class Candidate:
    start: int
    length: int
    end: str
    checked: int
    part: bool
    evidence: list
    variant: Optional[str]


VERDICT.variant("no", No)
VERDICT.variant("undecided", Undecided, WORD)
VERDICT.variant("candidate", Candidate, U64, U64, choice("exact", "claimed", "open"), U64, BOOL, checked(lst(WORD, nonempty=True), lambda v: _need(len(v) <= 16, "too much evidence")), opt(WORD))


def _verdict_rule(v):
    _need(not isinstance(v, Candidate) or v.checked <= v.length, "more is checked than there is")


_JUDGED = checked(VERDICT, _verdict_rule)


def verdict(v):
    """The verdict that a judge step's last state is."""
    r = Reader(cbor.encode(v), DEFAULT_LIMITS)
    out = _JUDGED.dec(r)
    r.finish()
    return out


@dataclass(frozen=True)
class JudgeReply:
    verdicts: list


@dataclass(frozen=True)
class StatsReply:
    counts: bytes
    next: Optional[int]


@dataclass(frozen=True)
class ContentItem:
    kind: str
    range: Optional[Range]
    #: str, or bytes.
    name: object
    formats: list
    error: Optional[str]
    same: Optional[Range]
    #: Positions among the children, from the container on, and which one of those with that name.
    at: list
    occurrence: Optional[int]
    #: Where it ends in the container's source.
    to: Optional[int]


@dataclass(frozen=True)
class ContentsReply:
    items: list
    next: Optional[int]
    left: int



@dataclass(frozen=True)
class Reply:
    id: int
    result: Any


class _Fixed(Codec):
    """Positional record codec: a dataclass as a fixed-length array."""

    def __init__(self, cls, *codecs):
        self.cls, self.codecs = cls, codecs

    def dec(self, r):
        _arr(r, len(self.codecs))
        return self.cls(*(c.dec(r) for c in self.codecs))

    def enc(self, out, v):
        out += head(4, len(self.codecs))
        for c, x in zip(self.codecs, vars_of(v)):
            c.enc(out, x)


REPLY_RESULT.variant("sweep", SweepReply, lst(_Fixed(SweepHit, TEXT, TEXT, U64, U64, U64)), opt(U64))
REPLY_RESULT.variant("judge", JudgeReply, lst(_JUDGED, nonempty=True))
REPLY_RESULT.variant("stats", StatsReply, checked(BYTES, lambda v: _need(len(v) % 1024 == 0, "a block has 1024 bytes of counts")), opt(U64))
REPLY_RESULT.variant("contents", ContentsReply, lst(_Fixed(ContentItem, choice("entry", "gap", "rest"), opt(RANGE), opt(NAME), lst(TEXT), opt(TEXT), opt(RANGE), lst(U64), opt(U64), opt(U64))), opt(U64), U64)


@dataclass(frozen=True)
class Input:
    node: NodeRef
    span: Span
    fixed: Any
    state: Any
    windows: list
    replies: list
    ends: list
    budget: Budget
    #: the context holds the node's state from its last step (``state`` is None)
    live: bool = False
    #: return the live state and do nothing else: the node is being parked
    save: bool = False
    #: the inputs of a codec after the first, which is ``span``; None if there are none
    inputs: Optional[list] = None


INPUT = Message(
    Input,
    {
        "node": ("node", NODEREF),
        "span": ("span", SPAN),
        "fixed": ("fixed", FIXED_DELIVERY),
        "state": ("state", VALUE),
        "windows": ("windows", lst(_Fixed(Window, U64, RANGE, BYTES))),
        "replies": ("replies", lst(_Fixed(Reply, U64, REPLY_RESULT))),
        "ends": ("ends", lst(_Fixed(SourceEnd, U64, END_STATE), nonempty=True)),
        "budget": ("budget", _Fixed(Budget, U64, U64, U64)),
        "live": ("live", BOOL),
        "save": ("save", BOOL),
        "inputs": ("inputs", lst(SPAN, nonempty=True)),
    },
    optional=("inputs",),
)

# ---------- Output ----------

STATUS, REQUEST, OP = Union(), Union(), Union()


@dataclass(frozen=True)
class Again:
    pass


@dataclass(frozen=True)
class Wait:
    pass


@dataclass(frozen=True)
class Done:
    consumed: int


@dataclass(frozen=True)
class Failed:
    error: StepError


STATUS.variant("again", Again)
STATUS.variant("wait", Wait)
STATUS.variant("done", Done, U64)
STATUS.variant("failed", Failed, ERROR)


@dataclass(frozen=True)
class BytesReq:
    id: int
    ranges: list


@dataclass(frozen=True)
class ChildReq:
    id: int
    parser: str
    fixed: Any
    init_state: Any
    span: Span
    required: bool
    want_value: bool
    kind: Optional[str] = None


@dataclass(frozen=True)
class DeriveReq:
    id: int
    codec: str
    params: Any
    inputs: list


@dataclass(frozen=True)
class DerivedReq:
    id: int
    source: int


@dataclass(frozen=True)
class ChildAtReq:
    id: int
    ordinal: int


@dataclass(frozen=True)
class NodeValueReq:
    id: int
    node: NodeRef


@dataclass(frozen=True)
class SkipReq:
    id: int
    range: Range


@dataclass(frozen=True)
class ScanReq:
    id: int
    pattern: bytes
    range: Range


@dataclass(frozen=True)
class DigestReq:
    id: int
    algorithm: str
    range: Range


@dataclass(frozen=True)
class IdentifyReq:
    """What ``range`` is, by the rules the host identifies a file with; ``name`` is its file name or path."""

    id: int
    name: str
    range: Range


REQUEST.variant("bytes", BytesReq, U64, lst(RANGE, nonempty=True))
REQUEST.variant("child", ChildReq, U64, TEXT, FIXED_SOURCE, VALUE, SPAN, BOOL, BOOL, opt(TEXT))
REQUEST.variant("derive", DeriveReq, U64, TEXT, VALUE, lst(SPAN, nonempty=True))
REQUEST.variant("derived", DerivedReq, U64, U64)
REQUEST.variant("child_at", ChildAtReq, U64, U64)
REQUEST.variant("node_value", NodeValueReq, U64, NODEREF)
REQUEST.variant("skip", SkipReq, U64, RANGE)
REQUEST.variant("scan", ScanReq, U64, BYTES, RANGE)
REQUEST.variant("digest", DigestReq, U64, choice("crc32", "crc32c", "sha256"), RANGE)
REQUEST.variant("identify", IdentifyReq, U64, TEXT, RANGE)


@dataclass(frozen=True)
class SweepReq:
    """Where tags are in ``range``. ``tags``: (entry, tag) pairs, or None for all."""

    id: int
    range: Range
    tags: Optional[list]
    align: int
    max: int


@dataclass(frozen=True)
class JudgeHit:
    entry: str
    tag: str
    offset: int


@dataclass(frozen=True)
class JudgeReq:
    id: int
    range: Range
    hits: list


@dataclass(frozen=True)
class StatsReq:
    id: int
    range: Range
    block: int


REQUEST.variant("sweep", SweepReq, U64, RANGE, opt(lst(pair(TEXT, TEXT), nonempty=True)), num(1, (1 << 64) - 1), num(1, MAX_HITS))
REQUEST.variant("judge", JudgeReq, U64, RANGE, checked(lst(_Fixed(JudgeHit, TEXT, TEXT, U64), nonempty=True), lambda v: _need(len(v) <= MAX_JUDGED, "too many hits")))
REQUEST.variant("stats", StatsReq, U64, RANGE, num(256, 1 << 24))


@dataclass(frozen=True)
class ContentsReq:
    """What the container that ``node`` is holds."""

    id: int
    node: NodeRef
    after: int
    max: int


REQUEST.variant("contents", ContentsReq, U64, NODEREF, U64, num(1, 4096))
HUNT_REQUESTS = (SweepReq, JudgeReq, StatsReq, ContentsReq)


def _dec_step(r):
    b = r.peek()
    if b == 0xF6:
        r.head()
        return None
    if b is not None and b >> 5 == 3:
        return r.text()
    if b is not None and b >> 5 == 0:
        return r.uint()
    raise MessageError("a path step is text, an unsigned integer or null")


def _enc_step(o, v):
    if v is None:
        o.append(0xF6)
    elif isinstance(v, (str, int)) and not isinstance(v, bool):
        o.extend(cbor.encode(_u64(v) if isinstance(v, int) else v))
    else:
        raise MessageError("a path step is text, an unsigned integer or null")


PATH_STEP = _Fn(_dec_step, _enc_step)


def _dec_deref_op(r):
    b = r.peek()
    if b is not None and b >> 5 == 3:
        t = r.text()
        if t not in ("value", "content", "len"):
            raise MessageError("unknown deref op")
        return t
    n = r.array()
    name = r.text()
    if n != 3 or name not in ("keys", "values"):
        raise MessageError("unknown deref op")
    return (name, r.uint(), r.uint())


def _enc_deref_op(o, v):
    if v in ("value", "content", "len"):
        o.extend(cbor.encode(v))
    elif isinstance(v, tuple) and len(v) == 3 and v[0] in ("keys", "values"):
        o += head(4, 3) + cbor.encode(v[0]) + cbor.encode(_u64(v[1])) + cbor.encode(_u64(v[2]))
    else:
        raise MessageError("unknown deref op")


# An op is "value", "content", "len", ("keys", from, count) or ("values", from, count).
DEREF_OP = _Fn(_dec_deref_op, _enc_deref_op)


@dataclass(frozen=True)
class DerefReq:
    id: int
    node: NodeRef
    path: list  # str (key), int (index) or None (up)
    op: Any
    load: bool


REQUEST.variant("deref", DerefReq, U64, NODEREF, lst(PATH_STEP), DEREF_OP, BOOL)


@dataclass(frozen=True)
class AddOp:
    local: int
    parent: Any
    kind: str
    span: Optional[Span]
    value: Any


@dataclass(frozen=True)
class SetOp:
    node: Any
    path: list
    value: Any


@dataclass(frozen=True)
class ThunkOp:
    local: int
    parent: Any
    parser: str
    fixed: Any
    init_state: Any
    span: Span
    required: bool
    kind: Optional[str] = None


@dataclass(frozen=True)
class OverlayOp:
    kind: str
    target: Any
    by: Any
    detail: Any

    def __post_init__(self):
        if isinstance(self.target, SelfNode):
            raise MessageError("an overlay target is a node reference or a local")


@dataclass(frozen=True)
class ErrorOp:
    node: Any
    error: StepError


OP.variant("add", AddOp, U64, NODE_TARGET, TEXT, opt(SPAN), VALUE)
OP.variant("set", SetOp, NODE_TARGET, lst(VALUE), VALUE)
OP.variant("thunk", ThunkOp, U64, NODE_TARGET, TEXT, FIXED_SOURCE, VALUE, SPAN, BOOL, opt(TEXT))
OP.variant("overlay", OverlayOp, choice("supersedes", "masks", "patches"), NODE_TARGET, NODE_TARGET, VALUE)
@dataclass(frozen=True)
class Checkpoint:
    input_offset: int
    state: Any


@dataclass(frozen=True)
class EmitOp:
    """Codec only: append data to the derived source, with an optional checkpoint."""

    data: bytes
    checkpoint: Optional[Checkpoint]


@dataclass(frozen=True)
class HoleOp:
    """Codec only: `length` bytes of output could not be produced."""

    length: int
    error: StepError


@dataclass(frozen=True)
class AtOp:
    """Name the child of `parent` with this ordinal as `local` for the rest of this output."""

    local: int
    parent: Any
    ordinal: int


@dataclass(frozen=True)
class OpenOp:
    """The node `local`, added earlier in this output, gets children from later steps too."""

    local: int


@dataclass(frozen=True)
class CloseOp:
    """An open node is finished; `length` is the final length of its span."""

    node: Any
    length: int


OP.variant("error", ErrorOp, NODE_TARGET, ERROR)
OP.variant("at", AtOp, U64, NODE_TARGET, U64)
OP.variant("open", OpenOp, U64)
OP.variant("close", CloseOp, NODE_TARGET, U64)
OP.variant("emit", EmitOp, BYTES, opt(_Fixed(Checkpoint, U64, VALUE)))
OP.variant("hole", HoleOp, U64, ERROR)


@dataclass(frozen=True)
class Output:
    state: Any
    ops: list
    requests: list
    status: Any
    #: the context keeps the node's state in memory (``state`` is None)
    live: bool = False


OUTPUT = Message(
    Output,
    {
        "state": ("state", VALUE),
        "ops": ("ops", lst(OP)),
        "requests": ("requests", lst(REQUEST)),
        "status": ("status", STATUS),
        "live": ("live", BOOL),
    },
)

# ---------- Manifest ----------

LOAD_POLICY = Union()


@dataclass(frozen=True)
class Identify:
    pass


@dataclass(frozen=True)
class Lazy:
    pass


@dataclass(frozen=True)
class Depth:
    n: int


@dataclass(frozen=True)
class Full:
    pass


LOAD_POLICY.variant("identify", Identify)
LOAD_POLICY.variant("lazy", Lazy)
LOAD_POLICY.variant("depth", Depth, U64)
LOAD_POLICY.variant("full", Full)


@dataclass(frozen=True)
class Parts:
    """Files with numbered names that are one thing (spec/unipath.md)."""

    name: str
    number: str
    first: int
    count: str


@dataclass(frozen=True)
class ById:
    """The fields of a root that say which others it belongs to (spec/hunting.md, "Relating findings")."""

    id: str
    #: a number that is higher in what was written later
    age: Optional[str]
    group: str
    #: the ids of all of them
    needs: str


@dataclass(frozen=True)
class Claim:
    anchor: str
    members: list
    required: list
    parts: Optional[Parts] = None
    tree: Optional[str] = None
    #: Files whose names fit are members, and the roles are no fields (spec/hunting.md, "Relating findings"); None is no
    by_name: Optional[bool] = None
    by_id: Optional[ById] = None


@dataclass(frozen=True)
class Container:
    enumerates: bool
    random_access: bool


@dataclass(frozen=True)
class RangeTest:
    low: int
    high: int


@dataclass(frozen=True)
class InTest:
    numbers: list


@dataclass(frozen=True)
class MaskTest:
    mask: int
    value: int


@dataclass(frozen=True)
class MultipleTest:
    of: int


@dataclass(frozen=True)
class SameTest:
    at: int
    type: str


@dataclass(frozen=True)
class FitsTest:
    extra: int


@dataclass(frozen=True)
class Check:
    """A number near a tag's pattern, and what it has to be."""

    need: str  # "required" or "supporting"
    at: int
    type: str
    test: Any


@dataclass(frozen=True)
class Tag:
    """A small pattern that says where a format could be (spec/hunting.md, "Tags")."""

    name: str
    at: Optional[int]
    bytes: Optional[bytes] = None
    mask: Optional[bytes] = None
    shape: Optional[str] = None
    align: Optional[int] = None  # None is 1
    checks: Optional[list] = None


@dataclass(frozen=True)
class Identification:
    extensions: list
    magic: list
    rank: str
    supersedes: list
    load_policy: Any
    claims: list
    container: Optional[Container]
    #: for hunting; None gives an entry the tags of its ``magic``, and [] none
    tags: Optional[list] = None
    #: who can judge a hit: "step", "probe" or None
    judge: Optional[str] = None
    #: older names that find the entry, too
    aliases: Optional[list] = None
    mime: Optional[str] = None


@dataclass(frozen=True)
class Profile:
    name: str
    fixed: Any
    bundle_file: Optional[str]
    identification: Identification


@dataclass(frozen=True)
class Manifest:
    id: str
    version: str
    kind: str
    abi_version: int
    architecture: Optional[str]
    roles: list
    identification: Identification
    profiles: list
    unipath_drivers: list
    value_layout_cddl: Optional[str]
    runtime_requirements: list
    #: for a codec: how many inputs it takes at most; None is one
    inputs: Optional[int] = None
    #: for a parser: the names of what a host can give it beside its file (``earlier``, ``shapes``, ``volumes``); None is nothing
    takes: Optional[list] = None


PARTS = Message(Parts, {"name": ("name", TEXT), "number": ("number", TEXT), "first": ("first", U64), "count": ("count", TEXT)})
BY_ID = Message(ById, {"id": ("id", TEXT), "age": ("age", opt(TEXT)), "group": ("group", TEXT), "needs": ("needs", TEXT)})
CLAIM = Message(
    Claim,
    {"anchor": ("anchor", TEXT), "members": ("members", lst(pair(TEXT, TEXT))), "required": ("required", lst(TEXT)), "parts": ("parts", PARTS), "tree": ("tree", TEXT), "by-name": ("by_name", YES), "by-id": ("by_id", BY_ID)},
    optional=("parts", "tree", "by-name", "by-id"),
)
CONTAINER = Message(
    Container,
    {"enumerates": ("enumerates", BOOL), "random-access": ("random_access", BOOL)},
)
NUMBER_TYPE = choice("u8", "u16le", "u16be", "u32le", "u32be", "u64le", "u64be")
_NEAR = num(-4096, 4096)
TEST = Union()
TEST.variant("range", RangeTest, U64, U64)
TEST.variant("in", InTest, checked(lst(U64, nonempty=True), lambda v: _need(len(v) <= 64, "too many numbers")))
TEST.variant("mask", MaskTest, U64, U64)
TEST.variant("multiple", MultipleTest, num(1, (1 << 64) - 1))
TEST.variant("same", SameTest, _NEAR, NUMBER_TYPE)
TEST.variant("fits", FitsTest, U64)


def _check_rule(c):
    _need(c.need != "required" or not isinstance(c.test, FitsTest), "fits is never required")


def _tag_rule(t):
    _need(1 <= len(t.name.encode()) <= 63, "a tag's name has 1 to 63 bytes")
    if t.shape is not None:
        _need(t.bytes is None and t.mask is None and t.checks is None and t.at == 0 and t.align == 4, "a shape has at 0, its align, and nothing else")
        return
    _need(t.bytes is not None and 2 <= len(t.bytes) <= 64, "a pattern has 2 to 64 bytes")
    _need(t.mask is None or (len(t.mask) == len(t.bytes) and t.mask.count(255) >= 2), "a mask is as long as the pattern, with two bytes ff")
    _need(t.at is not None or t.align is None, "align needs a start")
    _need(t.checks is None or len(t.checks) <= MAX_CHECKS, "too many checks")


def _tags_rule(tags):
    _need(len(tags) <= MAX_TAGS, "too many tags")
    _need(len({t.name for t in tags}) == len(tags), "two tags with one name")


TAG = checked(
    Message(
        Tag,
        {
            "name": ("name", TEXT),
            "at": ("at", opt(num(0, 65536))),
            "bytes": ("bytes", BYTES),
            "mask": ("mask", BYTES),
            "shape": ("shape", choice("flatbuffer")),
            "align": ("align", num(2, 65536)),
            "checks": ("checks", lst(checked(_Fixed(Check, choice("required", "supporting"), _NEAR, NUMBER_TYPE, TEST), _check_rule), nonempty=True)),
        },
        optional=("bytes", "mask", "shape", "align", "checks"),
    ),
    _tag_rule,
)
_MIME = re.compile(r"[a-z0-9!#$&^_.+-]+/[a-z0-9!#$&^_.+-]+\Z")
MIME = checked(TEXT, lambda v: _need(len(v) <= 127 and _MIME.match(v), "a MIME type is type/subtype"))
IDENTIFICATION = Message(
    Identification,
    {
        "extensions": ("extensions", lst(TEXT)),
        "magic": ("magic", lst(pair(U64, BYTES))),
        "rank": ("rank", choice("extension", "magic", "structure")),
        "supersedes": ("supersedes", lst(TEXT)),
        "load-policy": ("load_policy", LOAD_POLICY),
        "claims": ("claims", lst(CLAIM)),
        "container": ("container", opt(CONTAINER)),
        "tags": ("tags", checked(lst(TAG), _tags_rule)),
        "judge": ("judge", choice("step", "probe")),
        "aliases": ("aliases", lst(TEXT, nonempty=True)),
        "mime": ("mime", MIME),
    },
    optional=("tags", "judge", "aliases", "mime"),
)


@dataclass(frozen=True)
class CatalogRow:
    """A format that no plugin reads (spec/hunting.md, "The catalog")."""

    name: str
    title: str
    source: int
    sweep: bool
    tags: list
    mime: Optional[str] = None
    extensions: Optional[list] = None
    frame: Any = None  # as it is in the file: ``frames.read`` makes something of it


@dataclass(frozen=True)
class Catalog:
    id: str
    version: str
    sources: list
    rows: list


MAX_CATALOG, MAX_ROWS = 16 << 20, 65536
_FORMAT = re.compile(r"[a-z0-9][a-z0-9_.+-]{0,62}\Z")
_TITLE = re.compile(r"[ -~]{1,80}\Z")


def _row_tags_rule(tags):
    _tags_rule(tags)
    _need(all(t.at is not None and t.shape is None for t in tags), "a tag of a catalog has a place and bytes")


def _dec_plain(r, depth=1):
    """Numbers, bytes, text, lists and native maps with text keys, which become dicts."""
    major, _, n = r.head()
    if major == 0:
        return n
    if major in (2, 3):
        b = r.string(n)
        try:
            return b if major == 2 else b.decode()
        except UnicodeDecodeError:
            raise MessageError("invalid UTF-8") from None
    if major not in (4, 5) or depth > 16:
        raise MessageError("this does not belong in a frame")
    if major == 4:
        return [_dec_plain(r, depth + 1) for _ in range(r.count(n))]
    out, last = {}, b""
    for _ in range(r.count(n)):
        key = r.text()
        if cbor.encode(key) <= last:
            raise MessageError("the fields are not in order")
        last = cbor.encode(key)
        out[key] = _dec_plain(r, depth + 1)
    return out


def _enc_plain(out, v):
    if isinstance(v, dict):
        out += head(5, len(v))
        for k in sorted(v, key=cbor.encode):
            out += cbor.encode(k)
            _enc_plain(out, v[k])
    elif isinstance(v, list):
        out += head(4, len(v))
        for x in v:
            _enc_plain(out, x)
    else:
        out += cbor.encode(v)


def _frame_rule(v):
    from .frames import read

    read(v)


def _catalog_rule(c):
    _need(re.match(r"[a-z][a-z0-9_]{0,62}\Z", c.id), "the id is not a name")
    _need(len(c.rows) <= MAX_ROWS, "too many rows")
    _need(all(r.source < len(c.sources) for r in c.rows), "a row has a source that is not there")


CATALOG_ROW = Message(
    CatalogRow,
    {
        "name": ("name", checked(TEXT, lambda v: _need(_FORMAT.match(v), "the name of a format is not one"))),
        "title": ("title", checked(TEXT, lambda v: _need(_TITLE.match(v), "a title is 1 to 80 bytes of ASCII"))),
        "source": ("source", U64),
        "sweep": ("sweep", BOOL),
        "tags": ("tags", checked(lst(TAG), _row_tags_rule)),
        "mime": ("mime", MIME),
        "extensions": ("extensions", lst(TEXT, nonempty=True)),
        "frame": ("frame", checked(_Fn(_dec_plain, _enc_plain), _frame_rule)),
    },
    optional=("mime", "extensions", "frame"),
)
CATALOG = Message(Catalog, {"id": ("id", TEXT), "version": ("version", TEXT), "sources": ("sources", lst(TEXT, nonempty=True)), "rows": ("rows", lst(CATALOG_ROW))})
PROFILE = Message(
    Profile,
    {
        "name": ("name", TEXT),
        "fixed": ("fixed", VALUE),
        "bundle-file": ("bundle_file", opt(TEXT)),
        "identification": ("identification", IDENTIFICATION),
    },
)

_PLUGIN_ID = re.compile(r"[a-z][a-z0-9_]{0,62}\Z")


class _PluginId(Codec):
    def dec(self, r):
        s = r.text()
        if not _PLUGIN_ID.match(s):
            raise MessageError("invalid plugin id")
        return s

    def enc(self, out, v):
        TEXT.enc(out, v)


class _Several(Codec):
    def dec(self, r):
        n = r.uint()
        if n < 2:
            raise MessageError("one input is what is meant without a number")
        return n

    def enc(self, out, v):
        U64.enc(out, v)


class _AbiVersion(Codec):
    def dec(self, r):
        if r.uint() != 1:
            raise MessageError("unsupported abi-version")
        return 1

    def enc(self, out, v):
        U64.enc(out, v)


MANIFEST = Message(
    Manifest,
    {
        "id": ("id", _PluginId()),
        "version": ("version", TEXT),
        "kind": ("kind", choice("native", "wasm", "rpc", "static")),
        "abi-version": ("abi_version", _AbiVersion()),
        "architecture": ("architecture", opt(TEXT)),
        "roles": ("roles", lst(choice("parser", "codec", "resolver", "fields", "map"), nonempty=True)),
        "identification": ("identification", IDENTIFICATION),
        "profiles": ("profiles", lst(PROFILE)),
        "unipath-drivers": ("unipath_drivers", lst(TEXT)),
        "value-layout-cddl": ("value_layout_cddl", opt(TEXT)),
        "runtime-requirements": ("runtime_requirements", lst(TEXT)),
        "inputs": ("inputs", _Several()),
        "takes": ("takes", lst(TEXT, nonempty=True)),
    },
    optional=("inputs", "takes"),
)


# ---------- Schema bundles ----------


@dataclass(frozen=True)
class BundleProfile:
    name: str
    file: str
    identification: Identification


@dataclass(frozen=True)
class BundleFile:
    path: str
    format: str  # "bfbs", "FileDescriptorSet" or "value"
    digest: bytes


@dataclass(frozen=True)
class SchemaBundle:
    id: str
    version: str
    plugin: str
    plugin_version: str
    profiles: list
    files: list


SCHEMA_BUNDLE = Message(
    SchemaBundle,
    {
        "id": ("id", TEXT),
        "version": ("version", TEXT),
        "plugin": ("plugin", _PluginId()),
        "plugin-version": ("plugin_version", TEXT),
        "profiles": (
            "profiles",
            lst(
                Message(
                    BundleProfile,
                    {"name": ("name", TEXT), "file": ("file", TEXT), "identification": ("identification", IDENTIFICATION)},
                ),
                nonempty=True,
            ),
        ),
        "files": (
            "files",
            lst(
                Message(
                    BundleFile,
                    {"path": ("path", TEXT), "format": ("format", choice("bfbs", "FileDescriptorSet", "value")), "digest": ("digest", DIGEST)},
                ),
                nonempty=True,
            ),
        ),
    },
)


def decode_bundle(data, limits: Limits = DEFAULT_LIMITS) -> SchemaBundle:
    return SCHEMA_BUNDLE.decode(data, limits)


def encode_bundle(v: SchemaBundle) -> bytes:
    return SCHEMA_BUNDLE.encode(v)


def decode_frame(data):
    """A frame alone, as ``frames.look`` takes it. The files have it in a row."""
    from .frames import read

    r = Reader(bytes(data))
    v = read(_dec_plain(r))
    r.finish()
    return v


def decode_catalog(data) -> Catalog:
    _need(len(data) <= MAX_CATALOG, "the catalog is too large")
    c = CATALOG.decode(data, DEFAULT_LIMITS)
    _catalog_rule(c)
    return c


def encode_catalog(v: Catalog) -> bytes:
    _catalog_rule(v)
    return CATALOG.encode(v)


def decode_input(data, limits: Limits = DEFAULT_LIMITS) -> Input:
    return INPUT.decode(data, limits)


def encode_input(v: Input) -> bytes:
    return INPUT.encode(v)


def decode_output(data, limits: Limits = DEFAULT_LIMITS) -> Output:
    return OUTPUT.decode(data, limits)


def encode_output(v: Output) -> bytes:
    return OUTPUT.encode(v)


def decode_manifest(data, limits: Limits = DEFAULT_LIMITS) -> Manifest:
    return MANIFEST.decode(data, limits)


def encode_manifest(v: Manifest) -> bytes:
    return MANIFEST.encode(v)
