#!/usr/bin/env python3
"""A pparse plugin for .mug files."""
import math
import struct

from thirdparty.pparse import msg, sdk
from thirdparty.pparse.cbor import PairMap, Span

TYPES = {1: ("F32", 4), 4: ("I8", 1)}
FIRST = 4096  # bytes to ask for at first; a longer table is asked for again


class Mug(sdk.Plugin):
    def manifest(self):
        return msg.Manifest(
            id="mug", version="0.1.0", kind="rpc", abi_version=1, architecture=None,
            roles=["parser"],
            identification=msg.Identification(
                extensions=[".mug"], magic=[(0, b"MUG\x1a")], rank="magic",
                supersedes=[], load_policy=msg.Full(), claims=[], container=None),
            profiles=[], unipath_drivers=[], value_layout_cddl=None,
            runtime_requirements=[],
        )

    def step(self, input, fixed):
        span = input.span
        if not input.windows:  # the first call: nothing has been read yet
            return self.ask(span, FIRST)
        data = bytes(input.windows[0].data)
        try:
            table, at = read_table(data)
        except (IndexError, struct.error):  # the table goes on behind what we have
            if len(data) < span.length and len(data) == input.state:
                return self.ask(span, 4 * len(data))
            return self.fail("truncated", "the file ends in its table of tensors")
        except ValueError as e:
            return self.fail("malformed", str(e))
        root = msg.SelfNode()
        about = PairMap([("version", 1), ("tensor_count", len(table))])
        ops = [msg.SetOp(root, [], about)]
        for name, code, shape in table:
            at += -at % 16
            dtype, size = TYPES.get(code, ("unknown", 0))
            length = math.prod(shape) * size
            here = msg.Local(len(ops))
            kept = max(0, min(length, span.length - at))
            value = PairMap([("name", name), ("dtype", dtype), ("shape", shape)])
            place = Span(span.source, span.offset + at, kept)
            ops.append(msg.AddOp(here.n, root, "tensor", place, value))
            if kept < length:
                what = "%d of %d bytes are there" % (kept, length)
                ops.append(msg.ErrorOp(here, msg.StepError("truncated", what)))
            at += length
        return msg.Output(None, ops, [], msg.Done(min(at + 4, span.length)))

    def ask(self, span, count):
        count = min(count, span.length)
        want = msg.Range(span.source, span.offset, count)
        return msg.Output(count, [], [msg.BytesReq(1, [want])], msg.Wait())

    def fail(self, code, message):
        return msg.Output(None, [], [], msg.Failed(msg.StepError(code, message)))


def read_table(data):
    """[(name, type code, shape)] and where the table ends."""
    magic, version, count = struct.unpack_from("<4sHH", data)
    if magic != b"MUG\x1a" or version != 1:
        raise ValueError("not a .mug file of version 1")
    at, table = 8, []
    for _ in range(count):
        n = data[at]
        code, dims = data[at + 1 + n], data[at + 2 + n]
        shape = list(struct.unpack_from("<%dI" % dims, data, at + 3 + n))
        name = data[at + 1 : at + 1 + n].decode("utf-8", "replace")
        table.append((name, code, shape))
        at += 3 + n + 4 * dims
    return table, at


if __name__ == "__main__":
    raise SystemExit(sdk.serve(Mug()))
