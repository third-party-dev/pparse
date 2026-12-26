import importlib.util
import json
import os
import re
import unittest

from thirdparty.pparse import cbor, msg
from thirdparty.pparse.cbor import NodeRef, Span

SPEC = os.path.join(os.path.dirname(__file__), "..", "..", "spec")
_spec = importlib.util.spec_from_file_location("validate", os.path.join(SPEC, "tools", "validate.py"))
validate = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(validate)  # stdlib-only diagnostic-notation encoder, shared with the spec checks


def read(*parts):
    with open(os.path.join(SPEC, *parts), encoding="utf-8") as f:
        return f.read()


class Examples(unittest.TestCase):
    def test_step_examples(self):
        blocks = re.findall(r"```cbor-diag\n(.*?)```", read("step-contract.md"), re.S)
        self.assertEqual(len(blocks), 8)
        for i, block in enumerate(blocks):
            data = validate.diagnostic(block)
            if i % 2 == 0:
                self.assertEqual(msg.encode_input(msg.decode_input(data)), data)
            else:
                self.assertEqual(msg.encode_output(msg.decode_output(data)), data)

    def test_manifest_example(self):
        data = validate.diagnostic(read("manifest-example.cbor-diag"))
        m = msg.decode_manifest(data)
        self.assertEqual(m.id, "flatbuffers")
        self.assertEqual(m.profiles[0].identification.magic, [(4, b"TFL3")])
        self.assertEqual(msg.encode_manifest(m), data)

    def test_several_inputs(self):
        """What is left out when it has its default, and what comes back when it does not."""
        i = msg.Input(NodeRef(1, 0), Span(1, 0, 4), msg.FixedDigest(bytes(32)), None, [], [], [msg.SourceEnd(1, msg.Unknown())], msg.Budget(1, 2, 3))
        m = msg.decode_manifest(validate.diagnostic(read("manifest-example.cbor-diag")))
        n = msg.Manifest(**{**m.__dict__, "inputs": 2, "takes": ["earlier"]})
        for v, enc, dec, size in (
            (i, msg.encode_input, msg.decode_input, 0xAA),
            (msg.Input(**{**i.__dict__, "inputs": [Span(2, 5, 6)]}), msg.encode_input, msg.decode_input, 0xAB),
            (m, msg.encode_manifest, msg.decode_manifest, 0xAB),
            (n, msg.encode_manifest, msg.decode_manifest, 0xAD),
        ):
            data = enc(v)
            self.assertEqual((data[0], dec(data)), (size, v))
        with self.assertRaises(cbor.CborError):
            msg.decode_manifest(msg.encode_manifest(msg.Manifest(**{**m.__dict__, "inputs": 1})))

    def test_rejections(self):
        ok = '{"ops": [], "live": false, "state": 0, "status": ["wait"], "requests": []}'
        msg.decode_output(validate.diagnostic(ok))
        for bad in (
            '{"ops": [], "live": false, "state": 0, "status": ["wait"], "requests": [], "extra": 1}',
            '{"ops": [], "live": false, "state": 0, "status": ["wait"]}',
            '{"ops": [], "live": false, "other": 0, "status": ["wait"], "requests": []}',
            '{"ops": 1, "live": false, "state": 0, "status": ["wait"], "requests": []}',
            '{"ops": [], "live": false, "state": 0, "status": ["sleep"], "requests": []}',
            '{"ops": [], "live": false, "state": 0, "status": ["done"], "requests": []}',
            '{"ops": [], "live": false, "state": 0, "status": ["done", "x"], "requests": []}',
            '{"ops": [], "live": false, "state": 0, "status": ["failed", ["nope", "m"]], "requests": []}',
            '{"ops": [], "live": false, "state": {}, "status": ["wait"], "requests": []}',
            '{"ops": [["overlay", "masks", ["self"], ["self"], null]], "live": false, "state": 0, "status": ["wait"], "requests": []}',
            "[1]",
        ):
            with self.subTest(bad):
                with self.assertRaises(cbor.CborError):
                    msg.decode_output(validate.diagnostic(bad))
        # keys out of canonical order
        data = bytes([0xA5]) + b"".join(
            cbor.encode(k) + v
            for k, v in [("state", b"\x00"), ("live", b"\xf4"), ("ops", b"\x80"), ("status", b"\x81\x64wait"), ("requests", b"\x80")]
        )
        with self.assertRaises(cbor.CborError):
            msg.decode_output(data)

    def test_manifest_rejections(self):
        src = read("manifest-example.cbor-diag")
        for a, b in (('"flatbuffers"', '"Flat-Buffers"'), ('"abi-version": 1', '"abi-version": 2'), ('"wasm"', '"jvm"')):
            with self.assertRaises(cbor.CborError):
                msg.decode_manifest(validate.diagnostic(src.replace(a, b, 1)))


class SharedWithRust(unittest.TestCase):
    """The same messages as pparse-msg/tests/examples.rs; the bytes must be identical."""

    def test_bytes_match_rust(self):
        fx = json.loads(read("vectors", "messages.json"))
        s = lambda o, n: Span(1, o, n)  # noqa: E731
        out = msg.Output(
            state=3,
            ops=[
                msg.SetOp(msg.Local(1), ["a"], None),
                msg.ThunkOp(2, msg.SelfNode(), "zip", msg.FromValue(True), None, Span(1, 2, 3), True, "object"),
                msg.OverlayOp("masks", NodeRef(3, 0), msg.Local(2), None),
                msg.ErrorOp(msg.SelfNode(), msg.StepError("scope", "x")),
                msg.AtOp(3, msg.SelfNode(), 4),
                msg.OpenOp(2),
                msg.CloseOp(msg.Local(3), 5),
            ],
            requests=[
                msg.ChildReq(1, "p", msg.Inherit(), None, s(0, 1), False, True, None),
                msg.DerefReq(7, NodeRef(9, 0), ["a", 2, None], ("keys", 1, 4), True),
                msg.IdentifyReq(10, "a/b.pt", msg.Range(2, 5, 6)),
                msg.DerefReq(8, NodeRef(9, 0), [], "len", False),
                msg.DerefReq(9, NodeRef(9, 0), [], "content", True),
                msg.DeriveReq(2, "deflate", None, [s(0, 9)]),
                msg.NodeValueReq(3, NodeRef(1, 1)),
                msg.SkipReq(4, msg.Range(1, 0, 9)),
                msg.ScanReq(5, b"PK", msg.Range(1, 0, 9)),
                msg.DigestReq(6, "crc32c", msg.Range(1, 0, 9)),
            ],
            status=msg.Failed(msg.StepError("limit", "too big")),
        )
        self.assertEqual(msg.encode_output(out).hex(), fx["output"])
        self.assertEqual(msg.decode_output(bytes.fromhex(fx["output"])), out)
        inp = msg.Input(
            node=NodeRef(1, 2),
            span=s(0, 4),
            fixed=msg.FixedFull(bytes([7]) * 32, None),
            state=None,
            windows=[msg.Window(1, msg.Range(1, 0, 2), b"ab")],
            replies=[
                msg.Reply(1, msg.ScanReply(None)),
                msg.Reply(2, msg.ScanReply(5)),
                msg.Reply(3, msg.DigestReply(bytes([1, 2, 3, 4]))),
                msg.Reply(4, msg.ChildReply(NodeRef(9, 0), None, 48)),
                msg.Reply(5, msg.ChildReply(NodeRef(9, 0), 1, 0)),
                msg.Reply(6, msg.DerefReply(msg.DerefScalar("F32"))),
                msg.Reply(7, msg.DerefReply(msg.DerefObject(2, NodeRef(9, 0), False))),
                msg.Reply(8, msg.DerefReply(msg.DerefArray(0, NodeRef(9, 0), True, "tuple"))),
                msg.Reply(9, msg.DerefReply(msg.DerefUnloaded(NodeRef(5, 0), "array"))),
                msg.Reply(10, msg.DerefReply(msg.DerefLen(12, True))),
                msg.Reply(11, msg.DerefReply(msg.DerefList([msg.DerefScalar("a"), msg.DerefUnloaded(NodeRef(5, 0), "object")]))),
                msg.Reply(12, msg.DerefReply(msg.DerefMissing())),
            ],
            ends=[msg.SourceEnd(1, msg.Pending(4))],
            budget=msg.Budget(1, 2, 3),
            live=True,
            save=True,
        )
        self.assertEqual(msg.encode_input(inp).hex(), fx["input"])
        self.assertEqual(msg.decode_input(bytes.fromhex(fx["input"])), inp)


if __name__ == "__main__":
    unittest.main()
