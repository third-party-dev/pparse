"""The pparse-2 XML projection of the store dump (spec/xml-pparse-2.md): writer and reader, the Python twin of
``rust/pparse-xml`` (same bytes out for the same dump). Standard library only; the writer yields one row at a
time and the reader parses with ``xml.etree.ElementTree`` pull events and converts one row at a time.

Layout: no whitespace inside a row; one row per line; an element without content is self-closing.
A name in an attribute (a unipath, a kind, a codec) or an error message holding a character XML 1.0 forbids
cannot be written (``Unrepresentable``); Values can (base64).
"""

from __future__ import annotations

import uuid
import base64
import binascii
import xml.etree.ElementTree as ET
from typing import Iterator, List

from . import cbor
from .cbor import EncodedText, Float, NodeRef, PairMap, Span

INDEX, VALUES, RESUME = "index", "values", "resume"
FIDELITIES = (INDEX, VALUES, RESUME)

SECTIONS = [
    ("sources", "source"),
    ("nodes", "node"),
    ("fixed", "fixed-state"),
    ("thunks", "thunk"),
    ("overlays", "overlay"),
    ("errors", "error"),
    ("requests", "request"),
]
TABLES = ["source", "node", "fixed", "thunk", "overlay", "error", "request"]
CHEAP_BYTES = 64


class XmlError(ValueError):
    """A document that is not pparse-2, or a dump that is not shaped like store.cddl."""


class Unrepresentable(XmlError):
    pass


class NotResumable(XmlError):
    pass


def _char_ok(c: str) -> bool:
    o = ord(c)
    return o in (9, 10, 13) or 0x20 <= o <= 0xD7FF or 0xE000 <= o <= 0xFFFD or 0x10000 <= o <= 0x10FFFF


def _all_ok(s: str) -> bool:
    return all(_char_ok(c) for c in s)


_DATA = {"<": "&lt;", ">": "&gt;", "&": "&amp;", '"': "&quot;", "\r": "&#13;"}
_ATTR = dict(_DATA, **{"\t": "&#9;", "\n": "&#10;"})


def _esc(s: str, table) -> str:
    return "".join(table.get(c, c) for c in s)


def _b64(b: bytes) -> str:
    return base64.b64encode(bytes(b)).decode("ascii")


def _hex(b: bytes) -> str:
    return bytes(b).hex()


def _cheap(v) -> bool:
    if isinstance(v, int) and not isinstance(v, bool):
        return -(1 << 64) <= v < (1 << 64)  # a bigint is not cheap
    if v is None or isinstance(v, (bool, Float)):
        return True
    return isinstance(v, (str, bytes)) and len(v.encode("utf-8") if isinstance(v, str) else v) <= CHEAP_BYTES


# ---------- writer ----------


def _attr(name: str, v: str) -> str:
    if not _all_ok(v):
        raise Unrepresentable("a name holds a character XML 1.0 forbids")
    return ' %s="%s"' % (name, _esc(v, _ATTR))


def _u(name: str, n) -> str:
    if not isinstance(n, int) or isinstance(n, bool) or n < 0:
        raise XmlError("an unsigned integer was expected")
    return ' %s="%d"' % (name, n)


def _b(name: str, v) -> str:
    if not isinstance(v, bool):
        raise XmlError("a bool was expected")
    return ' %s="%s"' % (name, "true" if v else "false")


def _text(v) -> str:
    if not isinstance(v, str):
        raise XmlError("text was expected")
    return v


def value(v) -> str:
    """The XML of one Value."""
    if v is None:
        return "<null/>"
    if v is True or v is False:
        return '<bool value="%s"/>' % ("true" if v else "false")
    if isinstance(v, int):
        if -(1 << 64) <= v < (1 << 64):
            return "<int>%d</int>" % v
        return "<bigint>%d</bigint>" % v
    if isinstance(v, Float):
        return '<float width="%d" bits="%0*x"/>' % (v.width, v.width // 4, v.bits)
    if isinstance(v, str):
        if v == "":
            return "<text/>"
        if _all_ok(v):
            return "<text>%s</text>" % _esc(v, _DATA)
        return '<text form="base64">%s</text>' % _b64(v.encode("utf-8"))
    if isinstance(v, EncodedText):
        head = "<encoded-text" + _attr("encoding", v.encoding)
        return head + "/>" if not v.raw else head + ">%s</encoded-text>" % _b64(v.raw)
    if isinstance(v, (bytes, bytearray, memoryview)):
        return "<bytes/>" if len(v) == 0 else "<bytes>%s</bytes>" % _b64(v)
    if isinstance(v, Span):
        return '<span source="%d" offset="%d" length="%d"/>' % (v.source, v.offset, v.length)
    if isinstance(v, NodeRef):
        return '<noderef id="%d" generation="%d"/>' % (v.id, v.generation)
    if isinstance(v, (list, tuple)):
        return "<list/>" if not v else "<list>%s</list>" % "".join(value(i) for i in v)
    if isinstance(v, PairMap):
        if not v.pairs:
            return "<map/>"
        return "<map>%s</map>" % "".join("<pair>%s%s</pair>" % (value(k), value(x)) for k, x in v.pairs)
    raise XmlError("not a Value: %s" % type(v).__name__)


def _child(name: str, v) -> str:
    return "<%s>%s</%s>" % (name, value(v), name)


def _row(v, n: int) -> list:
    if not isinstance(v, list) or len(v) != n:
        raise XmlError("a row has the wrong number of fields")
    return v


def _digest(d, name: str) -> str:
    if not isinstance(d, bytes) or len(d) != 32:
        raise XmlError("a digest of 32 bytes was expected")
    return ' %s="%s"' % (name, _hex(d))


def _parser(p) -> str:
    f = _row(p, 3)
    return "<parser" + _attr("id", _text(f[0])) + _attr("version", _text(f[1])) + _digest(f[2], "fixed-digest") + "/>"


def _error_elem(e) -> str:
    f = _row(e, 2)
    code, msg = _text(f[0]), _text(f[1])
    head = "<error" + _attr("code", code)
    if msg == "":
        return head + "/>"
    if not _all_ok(msg):
        raise Unrepresentable("an error message holds a character XML 1.0 forbids")
    return head + ">%s</error>" % _esc(msg, _DATA)


def _omittable(name: str, v, full: bool) -> str:
    if full or _cheap(v):
        return _child(name, v)
    return '<%s omitted="true"/>' % name


class _Writer:
    def __init__(self, fidelity: str):
        if fidelity not in FIDELITIES:
            raise XmlError("an unknown fidelity")
        self.fid = fidelity
        self.open = None
        self.next = 0
        self.started = False
        self.done = False

    def _empty(self) -> str:
        name = SECTIONS[self.next][0]
        omitted = ' omitted="true"' if self.next == 6 and self.fid != RESUME else ""
        self.next += 1
        return "<%s%s/>\n" % (name, omitted)

    def _leave(self) -> str:
        if self.open is None:
            return ""
        j, self.open = self.open, None
        return "</%s>\n" % SECTIONS[j][0]

    def _enter(self, idx: int) -> str:
        if self.open == idx:
            return ""
        out = self._leave()
        if idx < self.next:
            raise XmlError("records are out of table order")
        while self.next < idx:
            out += self._empty()
        self.open = idx
        self.next = idx + 1
        return out + "<%s>\n" % SECTIONS[idx][0]

    def record(self, rec) -> str:
        if not isinstance(rec, list) or not rec or not isinstance(rec[0], str):
            raise XmlError("a bad record")
        tag = rec[0]
        if tag == "header":
            if self.started or len(rec) not in (2, 3) or rec[1] != 1:
                raise XmlError("a bad header record")
            self.started = True
            pid = ""
            if len(rec) == 3:
                if not isinstance(rec[2], (bytes, bytearray)) or len(rec[2]) != 16:
                    raise XmlError("a bad parse id")
                pid = _attr("parse-id", str(uuid.UUID(bytes=bytes(rec[2]))))
            return '<pparse version="2" fidelity="%s"%s>\n' % (self.fid, pid)
        if tag == "end":
            if not self.started or self.done or len(rec) != 1:
                raise XmlError("a bad end record")
            out = self._leave()
            while self.next < 7:
                out += self._empty()
            self.done = True
            return out + "</pparse>\n"
        if tag == "stopped":
            raise XmlError("a parse that has stopped has no XML form: go on with its binary dump first")
        if tag not in TABLES:
            raise XmlError("an unknown record kind")
        if not self.started or self.done or len(rec) != 2:
            raise XmlError("a record outside the header and the end")
        idx = TABLES.index(tag)
        if idx == 6 and self.fid != RESUME:
            return self._leave()
        out = self._enter(idx)
        body = rec[1]
        out += (self._source, self._node, self._fixed, self._thunk, self._overlay, self._error_row, self._request)[idx](body)
        return out + "\n"

    def _source(self, body) -> str:
        f = _row(body, 9)
        s = "<source" + _u("id", f[0]) + _u("generation", f[1]) + _attr("unipath", _text(f[2])) + _attr("kind", _text(f[3])) + ">"
        e = f[4]
        if not isinstance(e, list) or not e:
            raise XmlError("a bad end state")
        s += '<end state="%s"' % _text(e[0])
        if e[0] == "unknown" and len(e) == 1:
            pass
        elif e[0] in ("pending", "final") and len(e) == 2:
            s += _u("length", e[1])
        else:
            raise XmlError("a bad end state")
        s += "/>"
        if f[5] is None:
            s += "<verification><null/></verification>"
        else:
            v = _row(f[5], 3)
            s += "<verification" + _u("size", v[0]) + _attr("algorithm", _text(v[1]))
            if not v[2]:
                s += "/>"
            else:
                s += ">"
                for smp in v[2]:
                    sf = _row(smp, 2)
                    rg = _row(sf[0], 2)
                    if not isinstance(sf[1], bytes):
                        raise XmlError("a digest was expected")
                    s += "<sample" + _u("offset", rg[0]) + _u("length", rg[1]) + ' digest="%s"/>' % _hex(sf[1])
                s += "</verification>"
        if f[6] is None:
            s += "<derivation><null/></derivation>"
        else:
            d = _row(f[6], 3)
            s += "<derivation" + _attr("codec", _text(d[0])) + ">" + _child("params", d[1]) + "<inputs>" + "".join(value(i) for i in d[2]) + "</inputs></derivation>"
        if not f[7]:
            s += "<holes/>"
        else:
            s += "<holes>"
            for h in f[7]:
                hf = _row(h, 3)
                s += "<hole" + _u("offset", hf[0]) + _u("length", hf[1]) + ">" + _error_elem(hf[2]) + "</hole>"
            s += "</holes>"
        if self.fid != RESUME:
            s += '<checkpoints omitted="true"/>'
        elif not f[8]:
            s += "<checkpoints/>"
        else:
            s += "<checkpoints>"
            for c in f[8]:
                cf = _row(c, 3)
                if not isinstance(cf[2], bytes):
                    raise XmlError("checkpoint state bytes were expected")
                head = "<checkpoint" + _u("input-offset", cf[0]) + _u("output-offset", cf[1])
                s += head + "/>" if not cf[2] else head + ">%s</checkpoint>" % _b64(cf[2])
            s += "</checkpoints>"
        return s + "</source>"

    def _node(self, body) -> str:
        f = _row(body, 13)
        s = "<node" + _u("id", f[0]) + _u("generation", f[1]) + _u("ordinal", f[3]) + _attr("kind", _text(f[4]))
        s += _b("loaded", f[9]) + _b("truncated", f[10]) + _b("failed", f[11]) + _b("required", f[12]) + ">"
        s += _child("parent", f[2]) + _child("span", f[5]) + _parser(f[6])
        s += _omittable("state", f[7], self.fid == RESUME) + _omittable("value", f[8], self.fid != INDEX)
        return s + "</node>"

    def _fixed(self, body) -> str:
        f = _row(body, 2)
        s = "<fixed-state" + _digest(f[0], "digest") + ">"
        s += _child("contents", f[1]) if self.fid == RESUME else '<contents omitted="true"/>'
        return s + "</fixed-state>"

    def _thunk(self, body) -> str:
        f = _row(body, 5)
        s = "<thunk" + _b("required", f[4]) + ">" + _child("node", f[0]) + _parser(f[1])
        s += _omittable("init-state", f[2], self.fid == RESUME) + _child("span", f[3])
        return s + "</thunk>"

    def _overlay(self, body) -> str:
        f = _row(body, 7)
        s = "<overlay" + _attr("kind", _text(f[0])) + _u("source", f[4])
        if f[5] is not None:
            s += _u("source-order", f[5])
        s += _u("emission-order", f[6]) + ">"
        return s + _child("target", f[1]) + _child("by", f[2]) + _child("detail", f[3]) + "</overlay>"

    def _error_row(self, body) -> str:
        f = _row(body, 3)
        return "<error" + _u("ordinal", f[1]) + ">" + _child("node", f[0]) + _error_elem(f[2]) + "</error>"

    def _request(self, body) -> str:
        f = _row(body, 2)
        return "<request>" + _child("node", f[0]) + _child("request", f[1]) + "</request>"


def records(dump: bytes) -> Iterator:
    """The records of a dump (a CBOR sequence), one at a time."""
    r = cbor.Reader(dump)
    while r.pos < len(dump):
        yield r.value()


def iter_xml(dump: bytes, fidelity: str = RESUME) -> Iterator[str]:
    """The document for ``dump`` in chunks (the header, then one chunk per row, the end)."""
    w = _Writer(fidelity)
    for rec in records(dump):
        yield w.record(rec)
    if not w.done:
        raise XmlError("the dump has no end record")


def write_dump(dump: bytes, fidelity: str = RESUME) -> bytes:
    return "".join(iter_xml(dump, fidelity)).encode("utf-8")


# ---------- reader ----------


def _ws(s) -> bool:
    return s is None or s.strip(" \t\n\r") == ""


def _only(e, names) -> None:
    if set(e.attrib) != set(names):
        raise XmlError("<%s> has unexpected attributes" % e.tag)


def _elems(e) -> list:
    if not _ws(e.text) or any(not _ws(k.tail) for k in e):
        raise XmlError("text inside <%s>" % e.tag)
    return list(e)


def _fields(e, names) -> list:
    k = _elems(e)
    if [c.tag for c in k] != list(names):
        raise XmlError("<%s> must hold %s" % (e.tag, ", ".join(names)))
    return k


def _data(e) -> str:
    if len(e):
        raise XmlError("an element inside <%s>" % e.tag)
    return e.text or ""


def _dec_u64(s: str) -> int:
    if not s or not s.isascii() or not s.isdigit() or (len(s) > 1 and s[0] == "0") or int(s) >= 1 << 64:
        raise XmlError("`%s` is not an unsigned decimal" % s)
    return int(s)


def _attr_u(e, n: str) -> int:
    return _dec_u64(e.attrib[n])


def _attr_b(e, n: str) -> bool:
    v = e.attrib[n]
    if v not in ("true", "false"):
        raise XmlError("%s must be true or false" % n)
    return v == "true"


def _hexd(s: str, n=None) -> bytes:
    if (n is not None and len(s) != n * 2) or len(s) % 2 or any(c not in "0123456789abcdef" for c in s):
        raise XmlError("a digest must be lowercase hex")
    return bytes.fromhex(s)


def _b64d(s: str) -> bytes:
    try:
        raw = base64.b64decode(s.encode("ascii"), validate=True)
    except (binascii.Error, UnicodeEncodeError):
        raise XmlError("bad base64") from None
    if base64.b64encode(raw).decode("ascii") != s:
        raise XmlError("bad base64")
    return raw


def _canon_int(s: str) -> int:
    body = s[1:] if s.startswith("-") else s
    if not body or not body.isascii() or not body.isdigit() or (len(body) > 1 and body[0] == "0") or s == "-0":
        raise XmlError("`%s` is not a canonical integer" % s)
    return int(s)


def read_value(e):
    t = e.tag
    if t == "null":
        _only(e, []); _fields(e, [])
        return None
    if t == "bool":
        _only(e, ["value"]); _fields(e, [])
        return _attr_b(e, "value")
    if t == "int":
        _only(e, [])
        n = _canon_int(_data(e))
        if not -(1 << 64) <= n < (1 << 64):
            raise XmlError("an <int> outside the 64-bit CBOR range must be a <bigint>")
        return n
    if t == "bigint":
        _only(e, [])
        s = _data(e)
        n = _canon_int(s)
        if -(1 << 64) <= n < (1 << 64):
            raise XmlError("a <bigint> inside the 64-bit range must be an <int>")
        return n
    if t == "float":
        _only(e, ["width", "bits"]); _fields(e, [])
        w = e.attrib["width"]
        if w not in ("16", "32", "64"):
            raise XmlError("a float width must be 16, 32 or 64")
        bits = e.attrib["bits"]
        if len(bits) != int(w) // 4 or any(c not in "0123456789abcdef" for c in bits):
            raise XmlError("float bits must be lowercase hex of the width")
        return Float(int(w), int(bits, 16))
    if t == "text":
        s = _data(e)
        form = e.attrib.get("form")
        if form is None:
            _only(e, [])
            return s
        if form == "base64" and set(e.attrib) == {"form"}:
            try:
                return _b64d(s).decode("utf-8")
            except UnicodeDecodeError:
                raise XmlError("base64 text is not UTF-8") from None
        raise XmlError("an unknown text form")
    if t == "encoded-text":
        _only(e, ["encoding"])
        return EncodedText(e.attrib["encoding"], _b64d(_data(e)))
    if t == "bytes":
        _only(e, [])
        return _b64d(_data(e))
    if t == "span":
        _only(e, ["source", "offset", "length"]); _fields(e, [])
        return Span(_attr_u(e, "source"), _attr_u(e, "offset"), _attr_u(e, "length"))
    if t == "noderef":
        _only(e, ["id", "generation"]); _fields(e, [])
        return NodeRef(_attr_u(e, "id"), _attr_u(e, "generation"))
    if t == "list":
        _only(e, [])
        return [read_value(c) for c in _elems(e)]
    if t == "map":
        _only(e, [])
        pairs = []
        for p in _elems(e):
            if p.tag != "pair":
                raise XmlError("a <map> holds <pair> elements")
            _only(p, [])
            kv = _elems(p)
            if len(kv) != 2:
                raise XmlError("a <pair> holds exactly two Values")
            pairs.append((read_value(kv[0]), read_value(kv[1])))
        return PairMap(pairs)
    raise XmlError("<%s> is not a Value element" % t)


def _vc(e):
    """`<name><VALUE/></name>`."""
    if "omitted" in e.attrib:
        raise NotResumable("the document is not at resume fidelity")
    k = _elems(e)
    if e.attrib or len(k) != 1:
        raise XmlError("<%s> must hold exactly one Value" % e.tag)
    return read_value(k[0])


def _read_parser(e):
    if e.tag != "parser":
        raise XmlError("<parser> was expected")
    _only(e, ["id", "version", "fixed-digest"]); _fields(e, [])
    return [e.attrib["id"], e.attrib["version"], _hexd(e.attrib["fixed-digest"], 32)]


def _read_error(e):
    if e.tag != "error":
        raise XmlError("<error> was expected")
    _only(e, ["code"])
    return [e.attrib["code"], _data(e)]


def _read_source(e):
    _only(e, ["id", "generation", "unipath", "kind"])
    c = _fields(e, ["end", "verification", "derivation", "holes", "checkpoints"])
    en = c[0]
    st = en.attrib.get("state")
    if st == "unknown":
        _only(en, ["state"])
        end = ["unknown"]
    elif st in ("pending", "final"):
        _only(en, ["state", "length"])
        end = [st, _attr_u(en, "length")]
    else:
        raise XmlError("a bad end state")
    v = c[1]
    if not v.attrib:
        k = _elems(v)
        if len(k) != 1 or k[0].tag != "null":
            raise XmlError("a verification needs size and algorithm, or <null/>")
        verification = None
    else:
        _only(v, ["size", "algorithm"])
        samples = []
        for s in _elems(v):
            if s.tag != "sample":
                raise XmlError("a <verification> holds <sample> elements")
            _only(s, ["offset", "length", "digest"])
            samples.append([[_attr_u(s, "offset"), _attr_u(s, "length")], _hexd(s.attrib["digest"])])
        verification = [_attr_u(v, "size"), v.attrib["algorithm"], samples]
    d = c[2]
    if not d.attrib:
        k = _elems(d)
        if len(k) != 1 or k[0].tag != "null":
            raise XmlError("a derivation needs a codec, or <null/>")
        derivation = None
    else:
        _only(d, ["codec"])
        p, i = _fields(d, ["params", "inputs"])
        derivation = [d.attrib["codec"], _vc(p), [read_value(x) for x in _elems(i)]]
    holes = []
    for h in _elems(c[3]):
        if h.tag != "hole":
            raise XmlError("<holes> holds <hole> elements")
        _only(h, ["offset", "length"])
        (er,) = _fields(h, ["error"])
        holes.append([_attr_u(h, "offset"), _attr_u(h, "length"), _read_error(er)])
    if "omitted" in c[4].attrib:
        raise NotResumable("the document is not at resume fidelity")
    cps = []
    for k in _elems(c[4]):
        if k.tag != "checkpoint":
            raise XmlError("<checkpoints> holds <checkpoint> elements")
        _only(k, ["input-offset", "output-offset"])
        cps.append([_attr_u(k, "input-offset"), _attr_u(k, "output-offset"), _b64d(_data(k))])
    return [_attr_u(e, "id"), _attr_u(e, "generation"), e.attrib["unipath"], e.attrib["kind"], end, verification, derivation, holes, cps]


def _read_node(e):
    _only(e, ["id", "generation", "ordinal", "kind", "loaded", "truncated", "failed", "required"])
    c = _fields(e, ["parent", "span", "parser", "state", "value"])
    return [_attr_u(e, "id"), _attr_u(e, "generation"), _vc(c[0]), _attr_u(e, "ordinal"), e.attrib["kind"], _vc(c[1]), _read_parser(c[2]), _vc(c[3]), _vc(c[4]),
            _attr_b(e, "loaded"), _attr_b(e, "truncated"), _attr_b(e, "failed"), _attr_b(e, "required")]


def _read_fixed(e):
    _only(e, ["digest"])
    (c,) = _fields(e, ["contents"])
    return [_hexd(e.attrib["digest"], 32), _vc(c)]


def _read_thunk(e):
    _only(e, ["required"])
    c = _fields(e, ["node", "parser", "init-state", "span"])
    return [_vc(c[0]), _read_parser(c[1]), _vc(c[2]), _vc(c[3]), _attr_b(e, "required")]


def _read_overlay(e):
    has = "source-order" in e.attrib
    _only(e, ["kind", "source", "source-order", "emission-order"] if has else ["kind", "source", "emission-order"])
    c = _fields(e, ["target", "by", "detail"])
    return [e.attrib["kind"], _vc(c[0]), _vc(c[1]), _vc(c[2]), _attr_u(e, "source"), _attr_u(e, "source-order") if has else None, _attr_u(e, "emission-order")]


def _read_error_row(e):
    _only(e, ["ordinal"])
    c = _fields(e, ["node", "error"])
    return [_vc(c[0]), _attr_u(e, "ordinal"), _read_error(c[1])]


def _read_request(e):
    _only(e, [])
    c = _fields(e, ["node", "request"])
    return [_vc(c[0]), _vc(c[1])]


_READERS = (_read_source, _read_node, _read_fixed, _read_thunk, _read_overlay, _read_error_row, _read_request)


class _Reader:
    """Event handler of the pull parser: checks the frame, converts each row at its end and clears it."""

    def __init__(self):
        self.out = bytearray()
        self.depth = 0
        self.section = -1
        self.seen = 0
        self.root = None

    def rec(self, tag, body=None):
        self.out.extend(cbor.encode([tag] if body is None else [tag, body]))

    def event(self, kind, e):
        if kind == "start":
            self.depth += 1
            if self.depth == 1:
                self.root = e
                if e.tag != "pparse":
                    raise XmlError("the root element must be <pparse>")
                pid = e.attrib.get("parse-id")
                _only(e, ["version", "fidelity"] + ([] if pid is None else ["parse-id"]))
                if e.attrib["version"] != "2":
                    raise XmlError("only pparse version 2 is read")
                f = e.attrib["fidelity"]
                if f not in FIDELITIES:
                    raise XmlError("an unknown fidelity")
                if f != RESUME:
                    raise NotResumable("the document is not at resume fidelity")
                if pid is None:
                    self.rec("header", 1)
                else:
                    try:
                        raw = uuid.UUID(pid)
                    except ValueError:
                        raw = None
                    if raw is None or str(raw) != pid:
                        raise XmlError("a bad parse-id")
                    self.out.extend(cbor.encode(["header", 1, raw.bytes]))
            elif self.depth == 2:
                self.section += 1
                if self.section >= 7 or e.tag != SECTIONS[self.section][0]:
                    raise XmlError("<%s> was expected" % SECTIONS[min(self.section, 6)][0])
                if e.attrib:
                    if set(e.attrib) == {"omitted"}:
                        raise NotResumable("the document is not at resume fidelity")
                    raise XmlError("unexpected attributes on a section")
                self.seen += 1
            elif self.depth == 3 and e.tag != SECTIONS[self.section][1]:
                raise XmlError("<%s> holds <%s> elements" % (SECTIONS[self.section][0], SECTIONS[self.section][1]))
        else:
            if self.depth == 3:
                self.rec(TABLES[self.section], _READERS[self.section](e))
                e.clear()
            elif self.depth == 2:
                if not _ws(e.text):
                    raise XmlError("text inside a section")
            self.depth -= 1


def read_dump(data: bytes, chunk: int = 1 << 16) -> bytes:
    """The dump a ``resume`` document stands for. The parser is fed in chunks and each row is converted (and
    cleared) as soon as it ends, so memory is bounded by the largest row plus the output."""
    if b"<!DOCTYPE" in data:
        raise XmlError("a DOCTYPE is not part of pparse-2")
    parser = ET.XMLPullParser(events=("start", "end"))
    r = _Reader()
    try:
        for i in range(0, max(len(data), 1), chunk):
            parser.feed(data[i : i + chunk])
            for kind, e in parser.read_events():
                r.event(kind, e)
        parser.close()
        for kind, e in parser.read_events():
            r.event(kind, e)
    except ET.ParseError as e:
        raise XmlError("not well formed: %s" % e) from None
    if r.root is None:
        raise XmlError("no document")
    if r.seen != 7:
        raise XmlError("a section is missing")
    r.rec("end")
    return bytes(r.out)
