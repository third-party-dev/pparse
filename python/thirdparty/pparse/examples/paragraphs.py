"""An example RPC plugin that keeps its state in memory between steps (spec/step-contract.md, "Where state
lives"). It claims ``.para``: text whose paragraphs are separated by empty lines.

Tree: one ``paragraph`` node per paragraph, with one ``line`` child per line. A paragraph is open while its
lines are read, so it may be longer than a step. Run it with ``python -m thirdparty.pparse.examples.paragraphs``.
"""

from dataclasses import dataclass
from typing import Optional

from thirdparty.pparse import msg, sdk
from thirdparty.pparse.cbor import Span

WINDOW = 32  # small, to take many steps


@dataclass
class State:
    pos: int = 0  # bytes of the node read so far
    partial: bytes = b""  # the start of a line whose end was not in the window
    count: int = 0  # paragraphs added
    start: Optional[int] = None  # where the open paragraph starts


class Paragraphs(sdk.Plugin):
    def __init__(self):
        self.states = {}  # node -> State: what the next live input of the node goes on from

    def manifest(self):
        return msg.Manifest(
            id="paragraphs",
            version="0.1.0",
            kind="rpc",
            abi_version=1,
            architecture=None,
            roles=["parser"],
            identification=msg.Identification(
                extensions=[".para"], magic=[], rank="extension", supersedes=[], load_policy=msg.Full(), claims=[], container=None
            ),
            profiles=[],
            unipath_drivers=[],
            value_layout_cddl=None,
            runtime_requirements=["python>=3.9"],
        )

    def step(self, input, fixed):
        if input.live:
            state = self.states.pop(input.node)
        else:
            state = State() if input.state is None else State(*input.state)
        if input.save:
            saved = [state.pos, state.partial, state.count, state.start]
            return msg.Output(saved, [], [], msg.Again())
        data = b"".join(w.data for w in input.windows)
        left = input.span.length - state.pos - len(data)
        # The end of the text ends its last line and paragraph.
        ops = self.read(state, input.span, data if left else data + b"\n\n")
        if left == 0:
            return msg.Output(None, ops, [], msg.Done(input.span.length))
        want = msg.Range(input.span.source, input.span.offset + state.pos, min(WINDOW, left))
        self.states[input.node] = state
        return msg.Output(None, ops, [msg.BytesReq(1, [want])], msg.Wait(), live=True)

    def read(self, state, span, data):
        """The ops for the lines that end in ``data``. Local names are per output: call it once per step."""
        ops = []
        at = state.pos - len(state.partial)
        *lines, rest = (state.partial + data).split(b"\n")
        state.pos += len(data)
        state.partial = rest
        paragraph = None  # the open paragraph's name in this output
        local = 0
        for line in lines:
            if line and state.start is None:
                state.start, paragraph = at, msg.Local(local)
                whole = Span(span.source, span.offset + at, span.length - at)
                ops += [msg.AddOp(local, msg.SelfNode(), "paragraph", whole, None), msg.OpenOp(local)]
                state.count += 1
                local += 1
            elif state.start is not None and paragraph is None:
                paragraph = msg.Local(local)
                ops.append(msg.AtOp(local, msg.SelfNode(), state.count - 1))
                local += 1
            if line:
                text = line.decode("utf-8", "replace")
                ops.append(msg.AddOp(local, paragraph, "line", Span(span.source, span.offset + at, len(line)), text))
                local += 1
            elif state.start is not None:
                ops.append(msg.CloseOp(paragraph, min(at, span.length) - state.start))
                state.start = paragraph = None
            at += len(line) + 1
        return ops


if __name__ == "__main__":
    raise SystemExit(sdk.serve(Paragraphs()))
