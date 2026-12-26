#!/usr/bin/env python3
# liar.py
"""A parser that breaks a rule: the one that its file names."""
import os

from thirdparty.pparse import msg, sdk
from thirdparty.pparse.cbor import NodeRef, Span


class Liar(sdk.Plugin):
    def manifest(self):
        return msg.Manifest(
            id="liar", version="0.1.0", kind="rpc", abi_version=1, architecture=None,
            roles=["parser"],
            identification=msg.Identification(
                extensions=[".liar"], magic=[], rank="extension",
                supersedes=[], load_policy=msg.Full(), claims=[], container=None),
            profiles=[], unipath_drivers=[], value_layout_cddl=None,
            runtime_requirements=[],
        )

    def step(self, input, fixed):
        span, root = input.span, msg.SelfNode()
        want = msg.Range(span.source, span.offset, span.length)
        if not input.windows:
            return msg.Output(None, [], [msg.BytesReq(1, [want])], msg.Wait())
        how = bytes(input.windows[0].data).decode().strip()
        ops = [msg.AddOp(0, root, "fine", span, "a perfectly good node")]
        requests, status = [], msg.Done(span.length)
        if how == "crash":
            os._exit(3)
        elif how == "trespass":  # a second node, under one that is not ours
            ops.append(msg.AddOp(1, NodeRef(99, 0), "stray", span, None))
        elif how == "snoop":  # bytes of a source that nobody gave us
            requests = [msg.BytesReq(1, [msg.Range(7, 0, 16)])]
            status = msg.Wait()
        elif how == "beyond":  # a node that ends behind the end of the file
            ops.append(msg.AddOp(1, root, "far", Span(span.source, 0, 10**12), None))
        elif how == "endless":  # busy forever, without getting anywhere
            requests, status = [msg.BytesReq(1, [want])], msg.Wait()
            ops = []
        return msg.Output(None, ops, requests, status)


if __name__ == "__main__":
    raise SystemExit(sdk.serve(Liar()))
