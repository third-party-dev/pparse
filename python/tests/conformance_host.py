"""A tiny scripted host for the conformance plugin: just enough to answer every request kind.
It drives a plugin through an `sdk.Session`, so the same loop records the inputs and outputs
that are then replayed against the native (.so) and wasm builds."""

import io
import zlib

from thirdparty.pparse import cbor, msg, sdk
from thirdparty.pparse.cbor import NodeRef, Span

SOURCE = 1
NODE_VALUE = ["root", 1]


def lrec(*records):
    """LREC bytes: the magic, then ``(kind, body)`` records."""
    out = b"LREC"
    for kind, body in records:
        out += bytes([len(body) + 1, ord(kind)]) + body
    return out


class Host:
    def __init__(self, plugin, fixed=None, source=b""):
        self.log = io.BytesIO()
        self.session = sdk.Session(plugin, self.log)
        self.source = source
        self.digest = sdk.fixed_digest(fixed)
        reply = self.session.handle(sdk._frame("fixed", cbor.encode(self.digest), cbor.encode(fixed)))
        assert reply == sdk._frame("fixed", cbor.encode(self.digest))
        self.next_node = 1
        self.next_source = 100
        self.trace = []  # every (state-name, status) seen

    def run_root(self):
        node = self.next_node
        self.next_node += 1
        return self.run(node, Span(SOURCE, 0, len(self.source)), None)

    def run(self, node, span, state):
        windows, replies = [], []
        for _ in range(500):
            inp = msg.Input(
                NodeRef(node, 0), span, msg.FixedDigest(self.digest), state, windows, replies,
                [msg.SourceEnd(SOURCE, msg.Final(len(self.source)))], msg.Budget(1, 100, 1 << 20),
            )
            reply = self.session.handle(sdk._frame("step", msg.encode_input(inp)))
            r = cbor.Reader(reply)
            r.array()
            assert r.text() == "step", reply
            out = msg.OUTPUT.dec(r)
            state, windows, replies = out.state, [], []
            for req in out.requests:
                self.answer(req, windows, replies)
            if isinstance(out.status, (msg.Done, msg.Failed)):
                return out
        raise AssertionError("no progress")

    def answer(self, req, windows, replies):
        src = self.source
        if isinstance(req, msg.BytesReq):
            for rg in req.ranges:
                windows.append(msg.Window(req.id, rg, src[rg.offset : rg.offset + rg.length]))
        elif isinstance(req, msg.SkipReq):
            avail = max(0, min(req.range.length, len(src) - req.range.offset))
            replies.append(msg.Reply(req.id, msg.SkippedReply(avail)))
        elif isinstance(req, msg.ScanReq):
            rg = req.range
            at = src[rg.offset : rg.offset + rg.length].find(req.pattern)
            replies.append(msg.Reply(req.id, msg.ScanReply(None if at < 0 else rg.offset + at)))
        elif isinstance(req, msg.DigestReq):
            rg = req.range
            crc = zlib.crc32(src[rg.offset : rg.offset + rg.length])
            replies.append(msg.Reply(req.id, msg.DigestReply(crc.to_bytes(4, "big"))))
        elif isinstance(req, msg.NodeValueReq):
            replies.append(msg.Reply(req.id, msg.ValueReply(NODE_VALUE)))
        elif isinstance(req, msg.DerefReq):
            replies.append(msg.Reply(req.id, msg.DerefReply(msg.DerefScalar("canned"))))
        elif isinstance(req, msg.DeriveReq):
            self.next_source += 1
            replies.append(msg.Reply(req.id, msg.SourceReply(self.next_source)))
        elif isinstance(req, msg.ChildReq):
            child = self.next_node
            self.next_node += 1
            out = self.run(child, req.span, req.init_state)
            value = out.state if req.want_value else None
            replies.append(msg.Reply(req.id, msg.ChildReply(NodeRef(child, 0), value, 0)))
        else:
            raise AssertionError(req)

    def recording(self):
        """[(fixed_digest, input_bytes, output_bytes)] for every step, in order."""
        self.log.seek(0)
        out = []
        while (f := sdk.read_frame(self.log)) is not None:
            r = cbor.Reader(f)
            r.array()
            if r.text() == "step":
                out.append((self.digest, r.bytes_(), r.bytes_()))
        return out


def scenarios():
    """(name, fixed, source) triples covering every record kind and the failure paths."""
    nested = lrec(("T", b"in"), ("U", b""), ("C", lrec(("T", b"deep"))[4:]))[4:]
    # An object child: members k0, k1 (record numbers 0 and 1), then queries: k1 (found), k5 (missing).
    tree = lrec(("M", b""), ("M", b""), ("Q", b"x"), ("Q", b"abcde"), ("T", b"end"))[4:]
    everything = lrec(
        ("T", b"hello"), ("D", b"data"), ("S", b""), ("F", b"ab\x00cd"), ("F", b"abcd"), ("V", b""),
        ("X", b"xyz"), ("C", nested), ("P", lrec(("T", b"lazy"))[4:]), ("O", b""), ("U", b""),
        ("E", b""), ("?", b"unknown"), ("T", b""), ("J", tree), ("Q", b"abc"),
    )
    return [
        ("all", None, everything),
        ("all-prefixed", "p.", everything),
        ("empty", None, lrec()),
        ("bad-magic", None, b"NOPE" + b"\x02T"),
        ("too-short", None, b"LR"),
        ("empty-record", None, b"LREC\x00T"),
        ("truncated-record", None, b"LREC\x09Tab"),
        ("truncated-header", None, b"LREC\x02"),
    ]
