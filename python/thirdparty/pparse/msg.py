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
class Claim:
    anchor: str
    members: list
    required: list
    parts: Optional[Parts] = None
    tree: Optional[str] = None


@dataclass(frozen=True)
class Container:
    enumerates: bool
    random_access: bool


@dataclass(frozen=True)
class Identification:
    extensions: list
    magic: list
    rank: str
    supersedes: list
    load_policy: Any
    claims: list
    container: Optional[Container]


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
    #: for a parser: the names of what a host can give it beside its file (``earlier``, ``shapes``); None is nothing
    takes: Optional[list] = None


PARTS = Message(Parts, {"name": ("name", TEXT), "number": ("number", TEXT), "first": ("first", U64), "count": ("count", TEXT)})
CLAIM = Message(
    Claim,
    {"anchor": ("anchor", TEXT), "members": ("members", lst(pair(TEXT, TEXT))), "required": ("required", lst(TEXT)), "parts": ("parts", PARTS), "tree": ("tree", TEXT)},
    optional=("parts", "tree"),
)
CONTAINER = Message(
    Container,
    {"enumerates": ("enumerates", BOOL), "random-access": ("random_access", BOOL)},
)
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
    },
)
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
        "roles": ("roles", lst(choice("parser", "codec", "resolver"), nonempty=True)),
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
