"""Identification with the plugins' own probe steps (spec/identification.md): every kind of file is given to
the parser that knows it, no parser is named, and both hosts pick the same one. Also what a host does with a
probe that breaks the rules."""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest

from tests import PYPATH, TARGET, fixture_path, has_plugins
from tests.cases import FIXTURE_PARSERS, made
from tests.test_truncation import registry
from tests.test_two_host import rust_binary
from thirdparty.pparse import cbor, msg
from thirdparty.pparse.discovery import Discovery
from thirdparty.pparse.driver import NoSources, Plugins, Trap
from thirdparty.pparse.probe import PROBE_BYTES, PROBE_STEPS, PluginProber
from thirdparty.pparse.scanner import Entry, FixedChoice, Sample
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store


@unittest.skipUnless(os.path.exists(os.path.join(TARGET, "release", "libpparse_plugin_zip.so")), "needs the release plugins")
class Identify(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="pparse-probe-")
        registry()
        from tests.test_truncation import _REG

        cls.plugins = os.path.join(cls.tmp, "plugins")
        shutil.copytree(_REG["d"], cls.plugins)
        if has_plugins("safetensors_index"):
            shutil.copy(os.path.join(TARGET, "release", "libpparse_plugin_safetensors_index.so"), os.path.join(cls.plugins, "safetensors_index.so"))
        files = os.path.join(cls.tmp, "files")
        os.mkdir(files)
        cls.files = {os.path.join(files, n): p for n, p in made(files).items()}
        cls.files.update({fixture_path(n): p for n, p in FIXTURE_PARSERS.items()})

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def picked(self, cmd, path):
        env = dict(os.environ, PYTHONPATH=PYPATH)
        r = subprocess.run(cmd + ["parse", path, "--plugins", self.plugins, "--depth", "0", "-v"], capture_output=True, env=env)
        for line in r.stderr.decode(errors="replace").splitlines():
            if line.startswith("parser "):
                return line.split()[1]
        self.assertIn(b"no plugin identifies", r.stderr)
        return None

    def test_the_python_host(self):
        reg = Discovery().add_directory(self.plugins).scan()
        plugins, failed = reg.plugin_set()
        self.assertFalse(failed)
        scanner = reg.scanner()

        def bundle_file(entry):
            with open(reg.profile(entry.name).data_file, "rb") as f:
                return f.read()

        for path, parser in self.files.items():
            store, sources = Store(), SourceSet()
            sid = sources.add_file(store, path)
            span = cbor.Span(sid, 0, sources.length(sid))
            sample = Sample(os.path.basename(path), sources.read_up_to(cbor.Span(sid, 0, max(512, scanner.sample_len()))))
            with self.subTest(sample.name):
                winners = scanner.identify(sample, PluginProber(plugins, sources.read_up_to, span, bundle_file))
                self.assertEqual([m.name for m in winners], [parser] if parser else [])
            sources.close()

    def test_the_python_command_line(self):
        for name, parser in {"stored.zip": "zip", "tiny.tflite": "tflite", **({"torch-v3.pt": "pytorch"} if has_plugins("pytorch") else {})}.items():
            self.assertEqual(self.picked([sys.executable, "-m", "thirdparty.pparse"], fixture_path(name)), parser)

    def test_the_rust_host(self):
        rust = rust_binary()
        if rust is None:
            self.skipTest("the Rust host cannot be built here")
        for path, parser in self.files.items():
            with self.subTest(os.path.basename(path)):
                self.assertEqual(self.picked([rust], path), parser)


class Scripted(Plugins):
    """A plugin whose every step gives the next of some outputs (or calls it with the input)."""

    def __init__(self, *outputs):
        self.outputs, self.inputs = list(outputs), []

    def context(self, parser):
        return self

    def step(self, data):
        self.inputs.append(msg.INPUT.decode(data, cbor.DEFAULT_LIMITS))
        out = self.outputs.pop(0) if len(self.outputs) > 1 else self.outputs[0]
        if out is None:
            raise Trap()
        return msg.encode_output(out)


class Bytes(NoSources):
    def read_up_to(self, r):
        return bytes(i % 251 for i in range(r.offset, r.offset + r.length))


class Rules(unittest.TestCase):
    LENGTH = 1 << 30

    def ask(self, *outputs):
        self.plugin = Scripted(*outputs)
        entry = Entry("p", "p", FixedChoice.none(), (), (), "structure", (), msg.Full())
        prober = PluginProber(self.plugin, Bytes().read_up_to, cbor.Span(1, 0, self.LENGTH), lambda _: None)
        return prober.probe(entry, Sample("name.x", b""))

    @staticmethod
    def read(offset, length, source=1):
        return msg.Output(["probe", "name.x"], [], [msg.BytesReq(7, [msg.Range(source, offset, length)])], msg.Wait())

    @staticmethod
    def done(state, ops=(), live=False):
        return msg.Output(state, list(ops), [], msg.Done(0), live)

    def test_verdicts(self):
        for state, verdict in ((True, True), (False, False), (None, None), (1, None), ("yes", None)):
            self.assertIs(self.ask(self.done(state)), verdict)
        first = self.plugin.inputs[0]
        self.assertEqual((first.state, first.span.length, first.windows, first.replies), (["probe", "name.x"], self.LENGTH, [], []))

    def test_a_read_is_answered_in_the_next_step_only(self):
        self.assertIs(self.ask(self.read(10, 4), self.read(20, 2), self.done(True)), True)
        got = [[(w.request, w.range.offset, bytes(w.data)) for w in i.windows] for i in self.plugin.inputs]
        self.assertEqual(got, [[], [(7, 10, bytes([10, 11, 12, 13]))], [(7, 20, bytes([20, 21]))]])

    def test_anything_else_is_no_answer(self):
        op = msg.SetOp(msg.SelfNode(), [], 1)
        scan = msg.Output(None, [], [msg.ScanReq(1, b"x", msg.Range(1, 0, 9))], msg.Wait())
        for name, out in {
            "trap": None,
            "failed": msg.Output(None, [], [], msg.Failed(msg.StepError("internal", "unknown state"))),
            "again": msg.Output(None, [], [], msg.Again()),
            "ops": self.done(True, [op]),
            "live": self.done(None, live=True),
            "another request": scan,
            "another source": self.read(0, 1, source=2),
            "past the end": self.read(self.LENGTH - 1, 2),
            "too much": self.read(0, PROBE_BYTES + 1),
            "forever": self.read(0, 1),
        }.items():
            with self.subTest(name):
                self.assertIsNone(self.ask(out, self.done(True)) if name != "forever" else self.ask(out))
        self.assertEqual(len(self.plugin.inputs), PROBE_STEPS)

    def test_the_byte_limit_is_for_the_whole_probe(self):
        half = PROBE_BYTES // 2
        self.assertIs(self.ask(self.read(0, half), self.read(0, half), self.done(True)), True)
        self.assertIsNone(self.ask(self.read(0, half), self.read(0, half + 1), self.done(True)))


if __name__ == "__main__":
    unittest.main()
