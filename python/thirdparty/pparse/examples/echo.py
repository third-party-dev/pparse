"""An example RPC plugin: claims ``.echo``, adds one node holding the first window's
length as its value, and finishes. Run it with ``python -m thirdparty.pparse.examples.echo``.
"""

from thirdparty.pparse import msg, sdk


class Echo(sdk.Plugin):
    def manifest(self):
        return msg.Manifest(
            id="echo",
            version="0.1.0",
            kind="rpc",
            abi_version=1,
            architecture=None,
            roles=["parser"],
            identification=msg.Identification(
                extensions=[".echo"],
                magic=[],
                rank="extension",
                supersedes=[],
                load_policy=msg.Identify(),
                claims=[],
                container=None,
            ),
            profiles=[],
            unipath_drivers=[],
            value_layout_cddl=None,
            runtime_requirements=["python>=3.9"],
        )

    def step(self, input, fixed):
        if not input.windows:
            # First call: ask for the first four bytes of the node.
            span = input.span
            want = msg.Range(span.source, span.offset, min(4, span.length))
            return msg.Output(input.state, [], [msg.BytesReq(1, [want])], msg.Wait())
        data = input.windows[0].data
        op = msg.AddOp(0, msg.SelfNode(), "head", input.span, len(data))
        return msg.Output(len(data), [op], [], msg.Done(len(data)))


if __name__ == "__main__":
    raise SystemExit(sdk.serve(Echo()))
