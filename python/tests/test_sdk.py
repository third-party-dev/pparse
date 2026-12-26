import io
import os
import struct
import subprocess
import sys
import tempfile
import unittest

from thirdparty.pparse import cbor, msg, sdk
from thirdparty.pparse.cbor import NodeRef, Span
from thirdparty.pparse.examples.echo import Echo

HERE = os.path.dirname(os.path.abspath(__file__))
FIXED = None
DIGEST = sdk.fixed_digest(FIXED)


def frame(name, *parts):
    return sdk._frame(name, *parts)


def input_bytes(windows=()):
    i = msg.Input(
        NodeRef(1, 0), Span(1, 0, 8), msg.FixedDigest(DIGEST), None, list(windows), [],
        [msg.SourceEnd(1, msg.Final(8))], msg.Budget(1, 1, 8),
    )
    return msg.encode_input(i)


def pipe(*frames):
    return b"".join(struct.pack(">I", len(f)) + f for f in frames)


def frames_of(data):
    f = io.BytesIO(data)
    out = []
    while (x := sdk.read_frame(f)) is not None:
        out.append(x)
    return out


class SessionTest(unittest.TestCase):
    def run_session(self, *frames, plugin=None):
        out = io.BytesIO()
        status = sdk.serve(plugin or Echo(), io.BytesIO(pipe(*frames)), out)
        return status, frames_of(out.getvalue())

    def test_manifest_fixed_step_shutdown(self):
        win = msg.Window(1, msg.Range(1, 0, 4), b"abcd")
        status, replies = self.run_session(
            frame("manifest"),
            frame("fixed", cbor.encode(DIGEST), cbor.encode(FIXED)),
            frame("step", input_bytes()),
            frame("step", input_bytes([win])),
            frame("shutdown"),
        )
        self.assertEqual(status, 0)
        self.assertEqual(len(replies), 4)  # nothing for shutdown
        r = cbor.Reader(replies[0]); r.array(); self.assertEqual(r.text(), "manifest")
        self.assertEqual(msg.MANIFEST.dec(r).id, "echo")
        self.assertEqual(replies[1], frame("fixed", cbor.encode(DIGEST)))
        r = cbor.Reader(replies[2]); r.array(); r.text()
        first = msg.OUTPUT.dec(r)
        self.assertIsInstance(first.status, msg.Wait)
        self.assertEqual(first.requests[0].ranges, [msg.Range(1, 0, 4)])
        r = cbor.Reader(replies[3]); r.array(); r.text()
        second = msg.OUTPUT.dec(r)
        self.assertEqual(second.status, msg.Done(4))

    def test_unknown_fixed_state_fails_the_step(self):
        status, replies = self.run_session(frame("step", input_bytes()))  # no fixed frame sent
        r = cbor.Reader(replies[0]); r.array(); r.text()
        out = msg.OUTPUT.dec(r)
        self.assertEqual(out.status.error.code, "internal")

    def test_protocol_errors_end_the_session(self):
        for bad in (
            frame("fixed", cbor.encode(b"\0" * 32), cbor.encode(None)),  # digest does not match
            frame("nonsense"),
            b"\xff",
        ):
            status, replies = self.run_session(bad, frame("manifest"))
            self.assertEqual(status, 1)
            self.assertEqual(len(replies), 1)
            r = cbor.Reader(replies[0]); r.array(); self.assertEqual(r.text(), "error")

    def test_frame_cap_is_checked_before_reading(self):
        with self.assertRaises(sdk.FrameError):
            sdk.read_frame(io.BytesIO(struct.pack(">I", 1 << 30)), cap=1 << 20)
        self.assertEqual(sdk.serve(Echo(), io.BytesIO(struct.pack(">I", 1 << 30)), io.BytesIO(), frame_cap=1024), 1)

    def test_plugin_exception_fails_only_the_node(self):
        class Boom(Echo):
            def step(self, input, fixed):
                raise RuntimeError("boom")

        status, replies = self.run_session(
            frame("fixed", cbor.encode(DIGEST), cbor.encode(FIXED)), frame("step", input_bytes()), plugin=Boom()
        )
        self.assertEqual(status, 0)
        r = cbor.Reader(replies[1]); r.array(); r.text()
        self.assertIn("boom", msg.OUTPUT.dec(r).status.error.message)


class ProcessTest(unittest.TestCase):
    def test_runs_as_a_module_and_records_and_replays(self):
        env = dict(os.environ, PYTHONPATH=os.path.join(HERE, ".."))
        with tempfile.TemporaryDirectory() as d:
            log = os.path.join(d, "steps.log")
            code = "from thirdparty.pparse import sdk; from thirdparty.pparse.examples.echo import Echo; raise SystemExit(sdk.serve(Echo(), record=%r))" % log
            win = msg.Window(1, msg.Range(1, 0, 4), b"abcd")
            data = pipe(
                frame("manifest"),
                frame("fixed", cbor.encode(DIGEST), cbor.encode(FIXED)),
                frame("step", input_bytes()),
                frame("step", input_bytes([win])),
                frame("shutdown"),
            )
            p = subprocess.run([sys.executable, "-m", "thirdparty.pparse.examples.echo"], input=data, capture_output=True, env=env)
            self.assertEqual(p.returncode, 0, p.stderr)
            self.assertEqual(len(frames_of(p.stdout)), 4)
            p = subprocess.run([sys.executable, "-c", code], input=data, capture_output=True, env=env)
            self.assertEqual(p.returncode, 0, p.stderr)
            self.assertEqual(sdk.replay(Echo(), log), [])  # same plugin: identical bytes

            class Port(Echo):  # a "port" that gets one thing wrong
                def step(self, input, fixed):
                    out = super().step(input, fixed)
                    if isinstance(out.status, msg.Done):
                        return msg.Output(out.state, out.ops, out.requests, msg.Done(out.status.consumed + 1))
                    return out

            self.assertEqual(sdk.replay(Port(), log), [1])
            p = subprocess.run([sys.executable, "-m", "thirdparty.pparse.sdk", "replay", "thirdparty.pparse.examples.echo:Echo", log], capture_output=True, env=env, text=True)
            self.assertEqual((p.returncode, p.stdout.strip()), (0, "replay: identical"))

            # The host's --record marks each new context with ["context"]; the fixed state is in the recording
            # once, before the first step that uses it, and a new context is told it again (yannt-3x6o).
            with open(log, "rb") as f:
                body = f.read()
            fixed, steps = frames_of(body)[0], frames_of(body)[1:]
            hosted = os.path.join(d, "hosted.steps")
            with open(hosted, "wb") as f:
                for b in [frame("context"), fixed, *steps, frame("context"), *steps]:
                    sdk.write_frame(f, b)
            self.assertEqual([k for k, _, _ in sdk.load_recording(hosted)], ["context", "fixed", "step", "step", "context", "step", "step"])
            self.assertEqual(sdk.replay(Echo(), hosted), [])
            self.assertEqual(sdk.replay(Port(), hosted), [1, 3])


if __name__ == "__main__":
    unittest.main()
