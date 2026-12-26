"""Deref, kind, consumed, background load order and the node handle (host-semantics rules 30 to 44), the
Python twin of pparse-core/tests/deref.rs over the same in-process mock plugin as test_driver.py."""

import unittest

from tests.test_driver import Mem, Mock, S, add, done, out, start, start_with  # noqa: F401
from thirdparty.pparse import msg
from thirdparty.pparse.cbor import NodeRef, Span
from thirdparty.pparse.driver import BREADTH, DEPTH, DONE, FAILED, IDLE, WAITING, Config, Driver, Unlimited
from thirdparty.pparse.handle import Missing, Unloaded
from thirdparty.pparse.deref import DerefFailed
from thirdparty.pparse.store import Store, ParserIdentity, final, null_digest, pending

L = msg.Local


def thunk_op(local, parent, parser, kind, off):
    return msg.ThunkOp(local, parent, parser, msg.Empty(), None, Span(1, off, 4), False, kind)


def tree(mock):
    """`tree`: an object {a: 1, arr: [10, 20], s: "héllo", big: <unloaded string>} in one step."""

    def step(_):
        ops = [
            add(0, S, "member", "a"), add(1, L(0), "int", 1),
            add(2, S, "member", "arr"), add(3, L(2), "array", None), add(4, L(3), "int", 10), add(5, L(3), "int", 20),
            add(6, S, "member", "s"), add(7, L(6), "string", "héllo"),
            add(8, S, "member", "big"), thunk_op(9, L(8), "leaf", "string", 9),
        ]
        return out(None, ops, [], msg.Done(0))

    mock.parser("tree", step)
    mock.parser("leaf", lambda _: out(None, [msg.SetOp(S, [], "BIG")], [], msg.Done(4)))


def ask(mock, phases, log):
    """`ask`: starts `tree` as a required child of kind "object", then runs each phase: a phase returns
    derefs (node, path, op, load); the next step records their answers."""

    def step(inp):
        st = inp.state
        n = 0 if st is None else (st if isinstance(st, int) else st[1])
        if n == 0:
            req = msg.ChildReq(1, "tree", msg.Empty(), None, Span(1, 0, 8), True, False, "object")
            return out(1, [], [req], msg.Again())
        root, results = None, []
        for r in inp.replies:
            x = r.result
            if isinstance(x, msg.ChildReply):
                root = x.node
                log.append("child consumed=%d" % x.consumed)
            elif isinstance(x, msg.DerefReply):
                log.append((r.id, x.result))
                results.append(x.result)
            elif isinstance(x, msg.ErrorReply):
                log.append((r.id, "error:" + x.error.code))
        root = root or (st[0] if isinstance(st, list) else None)
        k = n - 1
        if k >= len(phases):
            return out(st, [], [], msg.Done(0))
        asks = phases[k](root, results)
        reqs = [msg.DerefReq(100 * (k + 1) + i, node, path, op, load) for i, (node, path, op, load) in enumerate(asks)]
        return out([root, n + 1], [], reqs, msg.Again())

    mock.parser("ask", step)


def on_root(asks):
    return lambda root, _results: [(root, p, o, l) for p, o, l in asks]


def run(phases, config=None):
    mock = Mock()
    tree(mock)
    log = []
    ask(mock, phases, log)
    d, root = start_with(mock, Unlimited(), config or Config(), "ask", None, None, bytes(100))
    d.load(root)
    return log, d, root


def find(log, rid):
    for e in log:
        if isinstance(e, tuple) and e[0] == rid:
            return e[1]
    raise AssertionError("no answer %d in %r" % (rid, log))


class Deref(unittest.TestCase):
    def test_child_kind_and_consumed_reach_the_asker(self):
        log, d, root = run([on_root([])])
        self.assertEqual(log[0], "child consumed=0")
        kid = d.store.children(root)[0]
        self.assertEqual(d.store.node(kid).kind, "object")

    def test_rule_30_to_32_scalars_containers_and_paths(self):
        asks = [
            (["a"], "value", False), ([], "value", False), (["arr"], "value", False),
            (["arr", 1], "value", False), (["arr"], ("values", 0, 5), False), (["s"], "len", False),
            ([], ("keys", 1, 2), False), (["zzz"], "value", False), (["arr", 9], "value", False),
            (["arr", "x"], "value", False), (["a"], ("keys", 0, 1), False), (["arr"], "len", False), ([0], "value", False),
        ]
        log, _, _ = run([on_root(asks)])
        self.assertEqual(find(log, 100), msg.DerefScalar(1))
        self.assertIsInstance(find(log, 101), msg.DerefObject)
        self.assertEqual((find(log, 101).len, find(log, 101).complete), (4, True))
        self.assertEqual(find(log, 102).len, 2)
        self.assertEqual(find(log, 103), msg.DerefScalar(20))
        self.assertEqual(find(log, 104), msg.DerefList([msg.DerefScalar(10), msg.DerefScalar(20)]))
        self.assertEqual(find(log, 105), msg.DerefLen(5, True))
        self.assertEqual(find(log, 106), msg.DerefList([msg.DerefScalar("arr"), msg.DerefScalar("s")]))
        self.assertEqual(find(log, 107), msg.DerefMissing())
        self.assertEqual(find(log, 108), msg.DerefMissing())
        for rid in (109, 110, 112):
            self.assertEqual(find(log, rid), "error:unsupported")
        self.assertEqual(find(log, 111), msg.DerefLen(2, True))

    def test_rule_31_up_steps_walk_the_tree_and_members_are_transparent(self):
        def p2(_root, results):
            arr = results[0].node
            return [
                (arr, [None, "s"], "value", False),
                (arr, [0, None, None, "a"], "value", False),
                (arr, [None, None], "value", False),
                (arr, [None] * 5, "value", False),
            ]

        log, _, _ = run([on_root([(["arr"], "value", False)]), p2])
        self.assertEqual(find(log, 200), msg.DerefScalar("héllo"))
        self.assertEqual(find(log, 201), msg.DerefScalar(1))
        self.assertEqual(find(log, 202), msg.DerefScalar(None))  # the asker is a plain node: a leaf
        self.assertEqual(find(log, 203), msg.DerefMissing())

    def test_rule_33_unloaded_and_rule_37_load_on_access(self):
        log, _, _ = run([
            on_root([(["big"], "value", False), (["big"], "len", False)]),
            on_root([(["big"], "value", True)]),
            on_root([(["big"], "value", False)]),
        ])
        self.assertEqual(find(log, 100), msg.DerefUnloaded(find(log, 100).node, "string"))
        self.assertIsInstance(find(log, 101), msg.DerefUnloaded)
        self.assertEqual(find(log, 200), msg.DerefScalar("BIG"))
        self.assertEqual(find(log, 300), msg.DerefScalar("BIG"))

    def test_rule_36_a_thunk_loaded_in_the_background_still_reads_unloaded(self):
        for order in (BREADTH, DEPTH):
            mock = Mock()
            tree(mock)
            log = []
            ask(mock, [on_root([(["big"], "value", False)])], log)
            d, root = start_with(mock, Unlimited(), Config(order=order), "ask", None, None, bytes(100))
            d.load_all(root)
            bigs = []
            d.store.walk(root, lambda n, _d: bigs.append(n) or True)
            leaves = [n for n in bigs if d.store.node(n).kind == "string" and d.store.thunk(n) is not None]
            self.assertTrue(any(d.run_state(n) == DONE for n in leaves), "the background load ran (%s)" % order)
            self.assertIsInstance(find(log, 100), msg.DerefUnloaded)

    def test_rule_31_scope_errors(self):
        mock = Mock()
        tree(mock)
        seen = []

        def ask2(inp):
            if not inp.replies:
                r = inp.state
                reqs = [msg.DerefReq(1, r, [None], "value", False), msg.DerefReq(2, r, [], "value", False)]
                return out(r, [], reqs, msg.Again())
            seen.extend((x.id, x.result) for x in inp.replies)
            return out(inp.state, [], [], msg.Done(0))

        mock.parser("ask2", ask2)
        store = Store()
        store.source_add("file:///t", "file", final(100))
        d = Driver(store, mock, Mem(bytes(100)), Unlimited(), Config())
        span = Span(1, 0, 8)
        other = d.add_root("tree", None, None, span)
        d.load(other)
        arr = d.store.children(other)[1]
        arr_value = d.store.children(arr)[0]
        asker = d.add_root("ask2", None, arr_value, span)
        d.load(asker)
        by_id = dict(seen)
        self.assertEqual(by_id[1].error.code, "scope")
        self.assertIsInstance(by_id[2].result, msg.DerefArray)

    def test_rule_3_a_deref_of_a_reference_not_given_fails_the_step(self):
        mock = Mock()
        mock.parser("nosy", lambda inp: out(inp.state, [], [msg.DerefReq(1, NodeRef(99, 0), [], "value", False)], msg.Again()))
        d, root = start(mock, "nosy", None)
        d.load(root)
        self.assertEqual(d.run_state(root), FAILED)
        self.assertEqual([e.code for _, e in d.store.errors(root)], ["scope"])

    def test_rule_34_an_incomplete_container_answers_what_is_committed(self):
        mock = Mock()

        def slow(inp):
            if inp.state is None:
                return out(1, [add(0, S, "member", "a"), add(1, L(0), "int", 1)], [], msg.Again())
            return out(inp.state, [], [msg.BytesReq(1, [msg.Range(1, 50, 10)])], msg.Wait())

        mock.parser("slow", slow)
        store = Store()
        store.source_add("file:///t", "file", pending(20))
        d = Driver(store, mock, Mem(bytes(100)), Unlimited(), Config())
        root = d.add_root("slow", None, None, Span(1, 0, 100))
        d.store.set_kind(root, "object")
        self.assertEqual(d.load(root), WAITING)
        v = d.read(root, [], "value")
        self.assertEqual((v.len, v.complete), (1, False))
        self.assertEqual(d.read(root, ["a"], "value"), msg.DerefScalar(1))
        self.assertEqual(d.read(root, ["b"], "value"), msg.DerefMissing())
        self.assertEqual(d.read(root, [], "len"), msg.DerefLen(1, False))
        # the handle reports the same, and never blocks
        h = d.handle(root)
        self.assertEqual((h.len(), h.complete()), (1, False))
        self.assertEqual(h.value("a"), 1)
        with self.assertRaises(Missing):
            h.value("b")

    def test_rule_35_a_superseded_member_is_hidden_and_the_last_duplicate_wins(self):
        store = Store()
        store.source_add("file:///t", "file", final(10))
        ident = ParserIdentity("x", "1", null_digest())
        obj = store.node_add(None, "object", None, ident, None)

        def member(k, v):
            m = store.node_add(obj, "member", None, ident, k)
            return m, store.node_add(m, "int", None, ident, v)

        m1, _ = member("k", 1)
        member("other", 5)
        _, v3 = member("k", 3)
        member("z", 9)
        store.overlay_add("supersedes", m1, v3, None, 1, None)
        d = Driver(store, Mock(), Mem(bytes(10)), Unlimited(), Config())
        self.assertEqual(d.read(obj, ["k"], "value"), msg.DerefScalar(3))
        keys = d.read(obj, [], ("keys", 0, 10))
        self.assertEqual([i.value for i in keys.items], ["other", "k", "z"])
        self.assertEqual(d.read(obj, [], "len"), msg.DerefLen(3, True))

    def test_rule_43_host_reads_load_on_access_and_peek_does_not(self):
        mock = Mock()
        tree(mock)
        d, root = start_with(mock, Unlimited(), Config(), "tree", None, None, bytes(100))
        d.store.set_kind(root, "object")
        self.assertIsInstance(d.read(root, [], "value"), msg.DerefUnloaded)
        self.assertEqual(d.run_state(root), IDLE, "a read without load never loads")
        h = d.handle(root)
        self.assertEqual(h.value("big"), "BIG")  # loads the root, then the unloaded leaf
        self.assertEqual(h.value("s"), "héllo")
        self.assertEqual(h.len(), 4)
        self.assertEqual(h.keys(), ["a", "arr", "s", "big"])
        self.assertEqual(h.path("arr").values(), [10, 20])
        self.assertEqual(h.len("s"), 5)

    def test_peek_never_loads_a_deferred_leaf(self):
        mock = Mock()
        tree(mock)
        d, root = start_with(mock, Unlimited(), Config(), "tree", None, None, bytes(100))
        d.store.set_kind(root, "object")
        d.load(root)
        peek = d.handle(root, load=False)
        big = peek.value("big")
        self.assertIsInstance(big, Unloaded)
        self.assertEqual(big.kind, "string")
        self.assertEqual(d.run_state(big.ref), IDLE)
        self.assertEqual(d.handle(root).value("big"), "BIG")

    def test_rule_41_and_42_breadth_and_depth_load_the_same_rows_in_a_different_order(self):
        def order_of(order):
            mock = Mock()
            seq = []

            def step(inp):
                tag = inp.state if inp.state in ("a", "b", "a1") else "root"
                seq.append(tag)

                def th(local, name):
                    return msg.ThunkOp(local, S, "n", msg.Empty(), name, Span(1, 0, 4), False)

                ops = {"root": [th(0, "a"), th(1, "b")], "a": [th(2, "a1")]}.get(tag, [])
                return out(inp.state, ops, [], msg.Done(0))

            mock.parser("n", step)
            d, root = start_with(mock, Unlimited(), Config(order=order), "n", None, None, bytes(100))
            d.load_all(root)
            rows = []

            def visit(n, depth):
                v = d.store.node(n)
                path[depth:] = [v.ordinal]
                rows.append("%s %s %r %r %s" % (".".join(map(str, path)), v.kind, v.value, v.state, v.loaded))
                return True

            path = []
            d.store.walk(root, visit)
            return seq, sorted(rows)

        b, brows = order_of(BREADTH)
        dp, drows = order_of(DEPTH)
        self.assertEqual(b, ["root", "a", "b", "a1"])
        self.assertEqual(dp, ["root", "a", "a1", "b"])
        # Node ids differ between the orders; the rows by tree position do not (rule 42).
        self.assertEqual(brows, drows)
        self.assertEqual(len(brows), 4)

    def test_rule_32_a_path_goes_through_an_entry_to_its_content(self):
        L = msg.Local

        def th(local, parent, parser):
            return msg.ThunkOp(local, parent, parser, msg.Empty(), None, Span(1, 0, 4), False)

        def archive(_):
            ops = [msg.AddOp(1, S, "member", None, "z"), msg.AddOp(0, L(1), "array", None, None)]
            for i, parser in enumerate(["doc", None, "bad", "leaf"]):
                e = 10 * (i + 1)
                ops += [msg.AddOp(e, L(0), "entry", None, "e%d" % i), msg.AddOp(e + 1, L(e), "data", None, None)]
                if parser:
                    ops.append(th(e + 2, L(e + 1), parser))
            return out(None, ops, [], msg.Done(0))

        def doc(_):
            ops = [msg.AddOp(0, S, "object", None, None), msg.AddOp(1, L(0), "member", None, "k"), msg.AddOp(2, L(1), "int", None, 7)]
            return out(None, ops, [], msg.Done(4))

        asks = [
            (["z", 0], "value"), (["z", 0], "content"), (["z", 0, "k"], "value"), (["z", 1], "content"), (["z", 1, "k"], "value"),
            (["z", 2], "content"), (["z", 3], "content"), (["z"], "content"), (["z", 0, "k"], "content"),
            (["z", 0], ("keys", 0, 9)), (["z", 1], ("keys", 0, 9)), (["z", 0], ("values", 0, 9)),
        ]
        for load in (False, True):
            mock, log = Mock(), []
            tree(mock)
            mock.parser("tree", archive)
            mock.parser("doc", doc)
            mock.parser("bad", lambda _: out(None, [], [], msg.Failed(msg.StepError("malformed", "no"))))
            ask(mock, [lambda root, _r: [(root, p, o, load) for p, o in asks]], log)
            d, root = start_with(mock, Unlimited(), Config(), "ask", None, None, bytes(100))
            self.assertEqual(d.load(root), DONE)
            got = [find(log, 100 + i) for i in range(len(asks))]
            self.assertEqual(got[0], msg.DerefScalar("e0"), "the entry itself is a leaf")
            self.assertEqual((got[3], got[4]), (msg.DerefMissing(), "error:unsupported"), "only raw data")
            self.assertIsInstance(got[7], msg.DerefArray, "a container is its own content")
            if not load:
                self.assertTrue(all(isinstance(got[i], msg.DerefUnloaded) for i in (1, 2, 5, 6, 8, 9, 11)))
                h = d.handle(d.store.children(root)[0]).path("z")
                self.assertEqual((h.value(0, "k"), h.content(0).value("k"), h.content(3)), (7, 7, "BIG"))
                with self.assertRaises(Missing):
                    h.content(1)
                continue
            self.assertIsInstance(got[1], msg.DerefObject)
            self.assertEqual(got[2], msg.DerefScalar(7))
            self.assertEqual(got[5], "error:malformed")
            self.assertEqual(got[6], msg.DerefScalar("BIG"))
            self.assertEqual(got[8], msg.DerefMissing(), "a value inside a document has nothing parsed from it")
            self.assertEqual(got[9:], [msg.DerefList([msg.DerefScalar("k")]), "error:unsupported", msg.DerefList([msg.DerefScalar(7)])])

    def test_rule_38_a_step_causes_a_load_only_through_a_child_request_or_a_load_deref(self):
        log, d, root = run([on_root([(["big"], "value", False)])])
        self.assertIsInstance(find(log, 100), msg.DerefUnloaded)
        leaves = []
        d.store.walk(root, lambda n, _d: leaves.append(n) or True)
        leaf = [n for n in leaves if d.store.node(n).kind == "string" and d.store.thunk(n) is not None]
        self.assertTrue(leaf and all(d.run_state(n) == IDLE for n in leaf), "nothing loaded the deferred leaf")

    def test_rule_44_a_background_node_that_waits_is_parked_and_the_next_one_loads(self):
        mock = Mock()
        seq = []

        def step(inp):
            tag = inp.state if inp.state in ("slow", "fast") else "root"
            seq.append(tag)
            th = lambda local, name: msg.ThunkOp(local, S, "w", msg.Empty(), name, Span(1, 0, 4), False)  # noqa: E731
            if tag == "root":
                return out(None, [th(0, "slow"), th(1, "fast")], [], msg.Done(0))
            if tag == "slow":
                return out(inp.state, [], [msg.BytesReq(1, [msg.Range(1, 50, 10)])], msg.Wait())
            return out(inp.state, [], [], msg.Done(0))

        mock.parser("w", step)
        store = Store()
        store.source_add("file:///t", "file", pending(20))
        d = Driver(store, mock, Mem(bytes(100)), Unlimited(), Config())
        root = d.add_root("w", None, None, Span(1, 0, 100))
        d.load_all(root)
        self.assertEqual(seq, ["root", "slow", "fast"])
        kids = d.store.children(root)
        self.assertEqual([d.run_state(k) for k in kids], [WAITING, DONE])


if __name__ == "__main__":
    unittest.main()
