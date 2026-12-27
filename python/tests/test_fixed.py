"""Fixed state (plan 4.4) with the real Python plugin SDK: contexts run an ``sdk.Session`` under the
driver, so digest checking is the SDK's own (port of pparse-core/tests/fixed.rs)."""

import unittest

from thirdparty.pparse import cbor, msg, sdk
from thirdparty.pparse.cbor import NodeRef, Span
from thirdparty.pparse.driver import DONE, FAILED, Config, Driver, DriverError, Plugins, Sources, Trap, Unlimited
from thirdparty.pparse.scanner import Entry, FixedChoice, Scanner
from thirdparty.pparse.store import Store, StoreError, final, fixed_digest

DOC = bytes(range(100))
S = msg.SelfNode()


class Schema(sdk.Plugin):
    """A plugin generic over a "schema": its fixed state. Every node records the schema it was given as
    a ``schema`` child; the state says whether to also request three children."""

    def manifest(self):  # pragma: no cover - not asked for here
        raise NotImplementedError

    def step(self, input, fixed):
        if fixed is None:
            schema = b""
        elif isinstance(fixed, str):
            schema = fixed.encode()
        elif isinstance(fixed, bytes):
            schema = fixed
        else:
            return msg.Output(input.state, [], [], msg.Failed(msg.StepError("malformed", "unexpected schema")))
        ops = [msg.AddOp(0, S, "schema", None, schema)]
        requests = []
        if input.state == 1:

            def mk(id, fixed):
                return msg.ChildReq(id, "schema", fixed, 0, Span(1, id * 10, 5), True, False)

            requests = [mk(1, msg.Inherit()), mk(2, msg.FromValue("B")), mk(3, msg.FromSpan(Span(1, 4, 3)))]
        if input.state == 2:
            # A profile by its name, one with a fixed state besides, and a name that nothing has.
            requests = [msg.ChildReq(1, "painted", msg.Empty(), 0, Span(1, 10, 5), True, False), msg.ChildReq(2, "painted", msg.Inherit(), 0, Span(1, 20, 5), False, False), msg.ChildReq(3, "other", msg.Empty(), 0, Span(1, 30, 5), False, False)]
        return msg.Output(0, ops, requests, msg.Done(input.span.length))


class SessionContext:
    """A context over an SDK session, as an RPC loader would drive it."""

    def __init__(self, plugin, corrupt=False):
        self.session, self.corrupt, self.calls = sdk.Session(plugin), corrupt, 0

    def step(self, data):
        self.calls += 1
        i = msg.decode_input(data)
        if isinstance(i.fixed, msg.FixedFull):
            reply = self.session.handle(sdk._frame("fixed", cbor.encode(i.fixed.digest), cbor.encode(i.fixed.value)))
            if _name(reply) != "fixed":
                raise Trap()
            i = msg.Input(i.node, i.span, msg.FixedDigest(i.fixed.digest), i.state, i.windows, i.replies, i.ends, i.budget)
        if self.corrupt and self.calls > 1:
            wrong = bytes([i.fixed.digest[0] ^ 1]) + i.fixed.digest[1:]
            i = msg.Input(i.node, i.span, msg.FixedDigest(wrong), i.state, i.windows, i.replies, i.ends, i.budget)
        reply = self.session.handle(sdk._frame("step", msg.encode_input(i)))
        r = cbor.Reader(reply)
        r.array()
        if r.text() != "step":
            raise Trap()
        return bytes(reply[r.pos:])


def _name(frame):
    r = cbor.Reader(frame)
    r.array()
    return r.text()


class SdkPlugins(Plugins):
    def __init__(self, corrupt=False):
        self.corrupt = corrupt

    def version(self, parser):
        return "1" if parser == "schema" else None

    def scanner(self):
        table, i = Scanner(), msg.Identification([], [], "extension", [], "identify", [], None)
        table.entries += [Entry.of("schema", "schema", FixedChoice.none(), i), Entry.of("painted", "schema", FixedChoice.value(cbor.encode("C")), i)]
        return table

    def context(self, parser):
        return SessionContext(Schema(), self.corrupt) if parser == "schema" else None


class Mem(Sources):
    def read(self, r):
        e = r.offset + r.length
        return DOC[r.offset:e] if r.source == 1 and e <= len(DOC) else None


def driver(plugins=None, config=Config()):
    store = Store()
    store.source_add("file:///doc", "file", final(100))
    return Driver(store, plugins or SdkPlugins(), Mem(), Unlimited(), config)


ROOT_SPAN = Span(1, 0, 100)


def schemas(d, root):
    """The schema each node recorded, in tree order."""
    found = []

    def visit(n, _depth):
        v = d.store.node(n)
        if v.kind == "schema":
            found.append(v.value)
        return True

    d.store.walk(root, visit)
    return found


def non_schema_kids(d, root):
    return [k for k in d.store.children(root) if d.store.node(k).kind != "schema"]


class Fixed(unittest.TestCase):
    def test_children_inherit_override_or_read_the_schema_from_the_data(self):
        d = driver()
        root = d.add_root("schema", "A", 1, ROOT_SPAN)
        self.assertEqual(d.load(root), DONE)
        # root, then its three children in request order: inherit, override, schema read from bytes 4..7.
        self.assertEqual(schemas(d, root), [b"A", b"A", b"B", bytes([4, 5, 6])])
        # Each fixed state is stored once, by digest; the inherited one is the root's.
        ids = [d.store.node(k).parser.fixed for k in non_schema_kids(d, root)]
        self.assertEqual(ids[0], d.store.node(root).parser.fixed)
        self.assertNotEqual(ids[1], ids[0])
        self.assertEqual(len(d.store.fixed_states()), 3, "A, B and the span's bytes")

    def test_a_child_can_name_a_profile(self):
        d = driver()
        root = d.add_root("schema", "A", 2, ROOT_SPAN)
        self.assertEqual(d.load(root), DONE)
        self.assertEqual(schemas(d, root), [b"A", b"C"])
        (child,) = non_schema_kids(d, root)
        self.assertEqual(d.store.node(child).parser.id, "schema")

    def test_fresh_and_reused_contexts_give_identical_stores(self):
        def run(reuse):
            d = driver(config=Config(reuse_contexts=reuse))
            root = d.add_root("schema", "A", 1, ROOT_SPAN)
            self.assertEqual(d.load(root), DONE)
            return d.store.dump()

        self.assertEqual(run(True), run(False))

    def test_a_step_whose_digest_does_not_match_is_refused_by_the_plugin(self):
        # Every step after the first on a context carries a wrong digest; the SDK refuses it and the node
        # fails with `internal`, committing nothing of that step.
        d = driver(SdkPlugins(corrupt=True))
        root = d.add_root("schema", "A", 1, ROOT_SPAN)
        # The root's single step carries the full state and succeeds; its first child reuses the context
        # (same digest) and so gets the corrupted digest.
        self.assertEqual(d.load(root), DONE)
        kids = non_schema_kids(d, root)
        self.assertEqual(d.run_state(kids[0]), FAILED, "inherited fixed state: same context, wrong digest")
        errs = d.store.errors(kids[0])
        self.assertEqual(errs[0][1].code, "internal")
        self.assertIn("digest", errs[0][1].message)
        self.assertEqual(d.store.children(kids[0]), [], "nothing of the refused step was committed")
        # The children with other fixed states run on fresh contexts and are fine.
        self.assertEqual(d.run_state(kids[1]), DONE)
        self.assertEqual(d.run_state(kids[2]), DONE)

    def test_a_full_delivery_with_the_wrong_digest_is_refused(self):
        session = sdk.Session(Schema())
        reply = session.handle(sdk._frame("fixed", cbor.encode(b"\x09" * 32), cbor.encode("A")))
        self.assertEqual(_name(reply), "error")

    def test_an_import_with_a_fixed_row_that_does_not_match_its_digest_is_rejected(self):
        d = driver()
        root = d.add_root("schema", "A", 1, ROOT_SPAN)
        d.load(root)
        good = d.store.dump()
        Store.import_dump(good)
        # The fixed row holds the digest directly followed by the text "A" (61 41): change the text.
        digest = fixed_digest("A")
        at = good.find(digest + b"\x61\x41")
        self.assertGreater(at, 0)
        bad = bytearray(good)
        bad[at + 33] = ord("Z")
        with self.assertRaises(StoreError):
            Store.import_dump(bytes(bad))

    def test_the_host_caps_the_size_of_fixed_state(self):
        cfg = Config(max_fixed_bytes=8)
        d = driver(config=cfg)
        with self.assertRaises(DriverError) as cm:
            d.add_root("schema", bytes(20), 0, ROOT_SPAN)
        self.assertEqual(cm.exception.code, DriverError.FIXED_TOO_LARGE)
        # "A", "B" and the 3-byte span are under the cap of 8: all fine.
        root = d.add_root("schema", "A", 1, ROOT_SPAN)
        d.load(root)
        self.assertTrue(all(d.run_state(k) == DONE for k in non_schema_kids(d, root)))

        class Big(Plugins):
            def version(self, _):
                return "1"

            def context(self, _):
                class C:
                    def step(self, _):
                        req = msg.ChildReq(1, "p", msg.FromSpan(Span(1, 0, 50)), None, Span(1, 0, 1), True, False)
                        return msg.encode_output(msg.Output(None, [], [req], msg.Done(0)))

                return C()

        store = Store()
        store.source_add("file:///doc", "file", final(100))
        d = Driver(store, Big(), Mem(), Unlimited(), cfg)
        root = d.add_root("p", None, None, ROOT_SPAN)
        self.assertEqual(d.load(root), FAILED)
        self.assertEqual(d.store.errors(root)[0][1].code, "limit")
        self.assertEqual(d.store.node_count(), 1, "the oversized child was not created")


if __name__ == "__main__":
    unittest.main()
