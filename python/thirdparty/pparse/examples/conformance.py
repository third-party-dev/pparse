"""The conformance parser, Python RPC version (the Rust SDK version is rust/plugins/conformance).

Format "LREC": the magic ``LREC`` then records ``[len u8][kind u8][body len-1 bytes]`` up to the
end of the node. Every record kind exercises one request or one op, so a host that runs this
plugin has used all of them. The fixed state is an optional text prefix for node kinds.
The step function is pure: the position and counter live in the state.

======  =======================================================  =====================
kind    action                                                   exercises
======  =======================================================  =====================
T       read the body, add a ``text`` node                       bytes, add
D       crc32 of the body, add a ``crc`` node                    digest
S       ask how many bytes exist after the record, add ``skip``  skip
F       scan the body for a 0 byte, add ``scan``                 scan
V       value of this node, add ``value``                        node_value
X       derive a source from the body, add ``derived``           derive
C       parse the body as records in a child, add ``child``      child
P       thunk: a lazy child over the body                        thunk
O       add two nodes and make the second supersede the first    overlay
E       an error op on this node                                 error op
U       set ``count`` on this node to the record number          set
J       like C, but the child's kind is ``object``               child kind, consumed
M       add a ``member`` named k<n> with a ``text`` value v<n>    the tree convention
Q       deref key k<body length> of this node, add ``answer``    deref
other   an error op (unsupported)                                error op
======  =======================================================  =====================

Failures use the step status ``failed`` (bad magic, empty record, record past the node).
"""

from thirdparty.pparse import msg, sdk
from thirdparty.pparse.cbor import NodeRef, Span

MAGIC = b"LREC"
ADD_KINDS = {"T": "text", "D": "crc", "S": "skip", "F": "scan", "V": "value", "X": "derived", "C": "child", "J": "objchild", "Q": "answer"}
KEYS = ["k%d" % i for i in range(10)]


class Conformance(sdk.Plugin):
    def manifest(self):
        return msg.Manifest(
            id="conformance",
            version="0.1.0",
            kind="rpc",
            abi_version=1,
            architecture=None,
            roles=["parser"],
            identification=msg.Identification(
                extensions=[".lrec"],
                magic=[(0, MAGIC)],
                rank="magic",
                supersedes=[],
                load_policy=msg.Full(),
                claims=[],
                container=None,
            ),
            profiles=[],
            unipath_drivers=[],
            value_layout_cddl=None,
            runtime_requirements=["python>=3.9"],
        )

    def step(self, input, fixed):
        return step(input, fixed if isinstance(fixed, str) else "")


def failed(state, code, message):
    return msg.Output(state, [], [], msg.Failed(msg.StepError(code, message)))


def request_for(c, src, rend, body, node):
    """The request a record of kind `c` waits on."""
    if c == "D":
        return msg.DigestReq(1, "crc32", msg.Range(src, body.offset, body.length))
    if c == "S":
        return msg.SkipReq(1, msg.Range(src, rend, 4))
    if c == "F":
        return msg.ScanReq(1, b"\x00", msg.Range(src, body.offset, body.length))
    if c == "V":
        return msg.NodeValueReq(1, node)
    if c == "X":
        return msg.DeriveReq(1, "slice", body.length, [body])
    if c == "J":
        return msg.ChildReq(1, "conformance", msg.Inherit(), ["records"], body, True, True, "object")
    if c == "Q":
        return msg.DerefReq(1, node, [KEYS[(body.length) % 10]], "value", False)
    return msg.ChildReq(1, "conformance", msg.Inherit(), ["records"], body, True, True)


def step(input, prefix):
    state, span = input.state, input.span
    src, end = span.source, span.offset + span.length

    def bytes_req(off, n):
        return msg.BytesReq(1, [msg.Range(src, off, n)])

    def wait(st, req):
        return msg.Output(st, [], [req], msg.Wait())

    if state is None:
        if span.length < 4:
            return failed(state, "truncated", "no magic")
        return msg.Output(["magic"], [], [], msg.Again())
    if state == ["records"]:
        return msg.Output(["head", span.offset, 0], [], [], msg.Again())
    kind = state[0]
    if kind == "magic":
        if not input.windows:
            return wait(state, bytes_req(span.offset, 4))
        if input.windows[0].data != MAGIC:
            return failed(state, "malformed", "bad magic")
        return msg.Output(["head", span.offset + 4, 0], [], [], msg.Again())
    if kind == "head":
        _, pos, n = state
        if pos >= end:
            return msg.Output(state, [], [], msg.Done(pos - span.offset))
        if end - pos < 2:
            return failed(state, "truncated", "record header")
        return msg.Output(["rec", pos, n], [], [], msg.Again())
    if kind == "rec":
        _, pos, n = state
        if not input.windows:
            return wait(state, bytes_req(pos, 2))
        if len(input.windows[0].data) != 2:
            return failed(state, "internal", "missing header window")
        ln, k = input.windows[0].data
        if ln == 0:
            return failed(state, "malformed", "empty record")
        rend = pos + 1 + ln
        if rend > end:
            return failed(state, "truncated", "record exceeds node")
        body = Span(src, pos + 2, ln - 1)
        nxt = ["head", rend, n + 1]
        c = chr(k)
        pending = ["await", pos, rend, n, c]
        local = 4 * n
        # A wait never changes the state: move to the state that asks, then ask.
        if c == "T":
            return msg.Output(["body", pos, rend, n], [], [], msg.Again())
        if c in "DSFVXCJQ":
            return msg.Output(pending, [], [], msg.Again())
        if c == "P":
            op = msg.ThunkOp(local, msg.SelfNode(), "conformance", msg.FromValue(body.length), ["records"], body, False)
            return msg.Output(nxt, [op], [], msg.Again())
        if c == "O":
            ops = [
                msg.AddOp(local, msg.SelfNode(), prefix + "a", None, n),
                msg.AddOp(local + 1, msg.SelfNode(), prefix + "b", None, n),
                msg.OverlayOp("supersedes", msg.Local(local), msg.Local(local + 1), None),
            ]
            return msg.Output(nxt, ops, [], msg.Again())
        if c == "M":
            key = KEYS[n % 10]
            ops = [msg.AddOp(local, msg.SelfNode(), "member", None, key), msg.AddOp(local + 1, msg.Local(local), prefix + "text", None, n)]
            return msg.Output(nxt, ops, [], msg.Again())
        if c == "U":
            return msg.Output(nxt, [msg.SetOp(msg.SelfNode(), ["count"], n)], [], msg.Again())
        if c == "E":
            op = msg.ErrorOp(msg.SelfNode(), msg.StepError("malformed", "record E"))
        else:
            op = msg.ErrorOp(msg.SelfNode(), msg.StepError("unsupported", "unknown record kind"))
        return msg.Output(nxt, [op], [], msg.Again())
    if kind == "body":
        _, pos, rend, n = state
        body = Span(src, pos + 2, rend - pos - 2)
        if not input.windows:
            return wait(state, bytes_req(body.offset, body.length))
        op = msg.AddOp(4 * n, msg.SelfNode(), prefix + "text", body, input.windows[0].data)
        return msg.Output(["head", rend, n + 1], [op], [], msg.Again())
    if kind == "await":
        _, pos, rend, n, c = state
        nxt = ["head", rend, n + 1]
        body = Span(src, pos + 2, rend - pos - 2)
        if not input.replies:
            return wait(state, request_for(c, src, rend, body, input.node))
        r = input.replies[0].result
        if isinstance(r, msg.ErrorReply):
            return msg.Output(nxt, [msg.ErrorOp(msg.SelfNode(), r.error)], [], msg.Again())
        name = prefix + ADD_KINDS[c]
        if c == "D" and isinstance(r, msg.DigestReply):
            add = msg.AddOp(4 * n, msg.SelfNode(), name, body, r.digest)
        elif c == "S" and isinstance(r, msg.SkippedReply):
            add = msg.AddOp(4 * n, msg.SelfNode(), name, None, r.available)
        elif c == "F" and isinstance(r, msg.ScanReply):
            add = msg.AddOp(4 * n, msg.SelfNode(), name, body, r.offset)
        elif c == "V" and isinstance(r, msg.ValueReply):
            add = msg.AddOp(4 * n, msg.SelfNode(), name, None, r.value)
        elif c == "X" and isinstance(r, msg.SourceReply):
            add = msg.AddOp(4 * n, msg.SelfNode(), name, body, r.source)
        elif c == "Q" and isinstance(r, msg.DerefReply):
            d = r.result
            if isinstance(d, msg.DerefScalar):
                value = d.value
            elif isinstance(d, (msg.DerefObject, msg.DerefArray)):
                value = ["object" if isinstance(d, msg.DerefObject) else "array", d.len, d.complete, d.value]
            elif isinstance(d, msg.DerefUnloaded):
                value = "unloaded"
            else:
                value = "missing"
            add = msg.AddOp(4 * n, msg.SelfNode(), name, None, value)
        elif c in "CJ" and isinstance(r, msg.ChildReply):
            add = msg.AddOp(4 * n, msg.SelfNode(), name, body, [r.node, r.value])
        else:
            return failed(state, "internal", "unexpected reply")
        return msg.Output(nxt, [add], [], msg.Again())
    return failed(state, "internal", "unknown state")


if __name__ == "__main__":
    raise SystemExit(sdk.serve(Conformance()))
