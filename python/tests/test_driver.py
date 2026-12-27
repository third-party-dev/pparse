"""One test per numbered rule of spec/host-semantics.md part 1 (rules 1 to 20), over an in-process mock
plugin that speaks the real encoded messages (a port of pparse-core/tests/driver.rs)."""

import unittest
from dataclasses import dataclass, replace

from thirdparty.pparse import cbor, msg, xmlproj
from thirdparty.pparse.cbor import NodeRef, PairMap, Span
from thirdparty.pparse.driver import (
    ACTIVE, DONE, FAILED, IDLE, WAITING, Config, Driver, DriverError, MaxDepth, Plugins, Policy, Sources, Trap, Unlimited,
    WindowAnswer, SkippedAnswer,
)
from thirdparty.pparse.store import ParserIdentity, Store, StoreError, null_digest, final, pending, fixed_digest

# ---------- mock plugins ----------


@dataclass
class Call:
    node: int
    offset: int
    full: bool
    budget: msg.Budget
    input: bytes


class Mock(Plugins):
    def __init__(self):
        self.defs = {}
        self.log = []

    def parser(self, name, step):
        self.defs[name] = {"step": step, "contexts": 0}
        return self

    def calls(self):
        return list(self.log)

    def visits(self):
        return [c.offset for c in self.log]

    def contexts(self, name):
        return self.defs[name]["contexts"]

    def version(self, parser):
        return "1" if parser in self.defs else None

    def context(self, parser):
        d = self.defs.get(parser)
        if d is None:
            return None
        d["contexts"] += 1
        mock = self

        class Ctx:
            def step(self, data):
                i = msg.decode_input(data)
                mock.log.append(Call(i.node.id, i.span.offset, isinstance(i.fixed, msg.FixedFull), i.budget, bytes(data)))
                out = d["step"](i)
                if out is None:
                    raise Trap()
                return out

        return Ctx()


class Mem(Sources):
    def __init__(self, data):
        self.data = bytes(data)

    def read(self, r):
        e = r.offset + r.length
        return self.data[r.offset:e] if r.source == 1 and e <= len(self.data) else None


def start_with(mock, policy, config, parser, fixed, init, doc):
    store = Store()
    assert store.source_add("file:///t", "file", final(len(doc))) == 1
    d = Driver(store, mock, Mem(doc), policy, config)
    root = d.add_root(parser, fixed, init, Span(1, 0, len(doc)))
    return d, root


def start(mock, parser, init):
    return start_with(mock, Unlimited(), Config(), parser, None, init, bytes(100))


# ---------- output builders ----------


def out(state, ops, requests, status):
    return msg.encode_output(msg.Output(state, ops, requests, status))


def done(state):
    return out(state, [], [], msg.Done(0))


def add(local, parent, kind, value):
    return msg.AddOp(local, parent, kind, None, value)


S = msg.SelfNode()


def child(id, parser, init, required, want_value):
    return msg.ChildReq(id, parser, msg.Empty(), init, Span(1, id, 10), required, want_value)


def skip(id):
    return msg.SkipReq(id, msg.Range(1, 0, 4))


def error_codes(d, n):
    return [e.code for _, e in d.store.errors(n)]


class Base(unittest.TestCase):
    def failed_with(self, d, n, code):
        self.assertEqual(d.run_state(n), FAILED)
        self.assertEqual(error_codes(d, n), [code])
        self.assertTrue(d.store.node(n).failed)


# ---------- rule 1: atomic commit ----------


class Rule01(Base):
    def test_invalid_output_commits_nothing(self):
        mock = Mock()
        # Valid operations, then one that targets a node outside the step's scope.
        mock.parser("p", lambda _: out(5, [add(0, S, "ok", 1), add(1, NodeRef(999, 0), "bad", 2)], [skip(1)], msg.Done(0)))
        d, root = start(mock, "p", 7)
        before = d.store.node_count()
        self.assertEqual(d.load(root), FAILED)
        self.failed_with(d, root, "scope")
        self.assertEqual(d.store.node_count(), before, "no node of the output exists")
        v = d.store.node(root)
        self.assertEqual(v.state, 7, "state was not committed")
        self.assertFalse(v.loaded)
        self.assertEqual(d.store.requests(root), [], "no request of the output exists")

    def test_a_trap_retries_the_same_input_on_a_fresh_context(self):
        mock = Mock()
        n = [0]

        def step(_):
            n[0] += 1
            return None if n[0] == 1 else done(1)

        mock.parser("p", step)
        d, root = start(mock, "p", None)
        self.assertEqual(d.load(root), DONE)
        calls = mock.calls()
        self.assertEqual(len(calls), 2)
        self.assertEqual(calls[0].input, calls[1].input, "the same input, so the fresh context gets the full fixed state again")
        self.assertTrue(calls[1].full)
        self.assertEqual(mock.contexts("p"), 2)
        self.assertEqual(d.store.node(root).state, 1)

    def test_two_traps_fail_the_node_and_commit_nothing(self):
        mock = Mock()
        mock.parser("p", lambda _: None)
        d, root = start(mock, "p", None)
        self.assertEqual(d.load(root), FAILED)
        self.failed_with(d, root, "internal")
        self.assertEqual(len(mock.calls()), 2)


# ---------- rule 2: wait ----------


class Rule02(Base):
    def test_a_wait_needs_an_outstanding_request(self):
        mock = Mock()
        mock.parser("p", lambda _: out(1, [], [], msg.Wait()))
        d, root = start(mock, "p", 1)
        self.assertEqual(d.load(root), FAILED)
        self.failed_with(d, root, "internal")

    def test_a_wait_commits_its_ops_and_state(self):
        mock = Mock()
        mock.parser("p", lambda i: out(2, [add(0, S, "x", 1)], [skip(1)], msg.Wait()) if i.state == 1 else done(i.state))
        d, root = start(mock, "p", 1)
        self.assertEqual(d.load(root), DONE)
        self.assertEqual(d.store.node(root).state, 2)
        self.assertEqual(len(d.store.children(root)), 1)

    def test_a_valid_wait_parks_until_the_answer_arrives(self):
        mock = Mock()
        seen = []

        def step(inp):
            seen.append(len(inp.windows))
            if not inp.windows:
                return out(1, [], [msg.BytesReq(1, [msg.Range(1, 0, 4)])], msg.Wait())
            return done(1)

        mock.parser("p", step)
        d, root = start(mock, "p", 1)
        # The source end is pending, so the host cannot answer the bytes yet.
        d.store.source_set_end(1, pending(0))
        self.assertEqual(d.load(root), WAITING)
        self.assertEqual(len(d.store.requests(root)), 1, "the request is stored with the node")
        # Loading again without an answer does nothing: the plugin is not called to repeat itself.
        self.assertEqual(d.load(root), WAITING)
        self.assertEqual(len(d.store.requests(root)), 1)
        with self.assertRaises(DriverError) as cm:
            d.provide(root, SkippedAnswer(9, 1))
        self.assertEqual(cm.exception.code, DriverError.NO_SUCH_REQUEST)
        d.provide(root, WindowAnswer(1, Span(1, 0, 4), bytes([1, 2, 3, 4])))
        self.assertEqual(d.load(root), DONE)
        self.assertEqual(seen, [0, 1])
        self.assertEqual(d.store.requests(root), [], "answered")


# ---------- rule 3: ownership ----------


def two_roots(mock, init_first):
    d, a = start(mock, "p", init_first)
    b = d.add_root("q", None, None, Span(1, 0, 10))
    return d, a, b


class Rule03(Base):
    def test_a_step_changes_only_its_own_subtree(self):
        other = NodeRef(2, 0)
        attempts = [
            ("add under another node", out(None, [add(0, other, "x", 1)], [], msg.Done(0))),
            ("set another node", out(None, [msg.SetOp(other, [], 1)], [], msg.Done(0))),
            ("error on another node", out(None, [msg.ErrorOp(other, msg.StepError("malformed", "x"))], [], msg.Done(0))),
            ("overlay target not given", out(None, [msg.OverlayOp("masks", other, S, None)], [], msg.Done(0))),
            ("node_value not given", out(None, [], [msg.NodeValueReq(1, other)], msg.Done(0))),
            (
                "fixed state node not given",
                out(None, [], [msg.ChildReq(1, "q", msg.FromNode(other), None, Span(1, 0, 1), False, False)], msg.Done(0)),
            ),
            ("forged reference in state", out(other, [], [], msg.Done(0))),
            ("forged reference in a value", out(None, [add(0, S, "x", [other])], [], msg.Done(0))),
        ]
        for name, output in attempts:
            mock = Mock()
            mock.parser("p", lambda _, output=output: output).parser("q", lambda _: done(None))
            d, a, _b = two_roots(mock, None)
            self.assertEqual(d.load(a), FAILED, name)
            self.failed_with(d, a, "scope")
            self.assertEqual(d.store.node_count(), 2, name + ": nothing was added")

    def test_a_reference_given_in_the_initial_state_may_be_used(self):
        mock = Mock()

        def p(inp):
            given = inp.state
            return out(inp.state, [msg.OverlayOp("supersedes", given, S, None)], [msg.NodeValueReq(1, given)], msg.Done(0))

        mock.parser("p", p).parser("q", lambda _: done(None))
        d, a, _b = two_roots(mock, NodeRef(2, 0))
        self.assertEqual(d.load(a), DONE)
        self.assertEqual(len(d.store.overlay_rows()), 1)

    def test_descendants_learned_from_replies_are_in_scope(self):
        mock = Mock()

        def p(inp):
            if not inp.replies:
                return out(None, [], [child(1, "c", None, True, False)], msg.Again())
            return out(None, [msg.SetOp(inp.replies[0].result.node, [], 9)], [], msg.Done(0))

        mock.parser("p", p).parser("c", lambda _: done(None))
        d, root = start(mock, "p", None)
        self.assertEqual(d.load(root), DONE)
        kid = d.store.children(root)[0]
        self.assertEqual(d.store.node(kid).value, 9)


# ---------- rule 4: no nested loads ----------


class Rule04(Base):
    def test_a_node_value_request_does_not_load_the_node(self):
        mock = Mock()

        def p(inp):
            if not inp.replies:
                return out(inp.state, [], [msg.NodeValueReq(1, inp.state)], msg.Wait())
            return done(None)

        mock.parser("p", p)
        mock.parser("q", lambda _: out(None, [msg.SetOp(S, [], 42)], [], msg.Done(0)))
        d, a, b = two_roots(mock, NodeRef(2, 0))
        self.assertEqual(d.load(a), WAITING)
        self.assertEqual(d.run_state(b), IDLE, "the host, not the plugin, decides when b loads")
        self.assertEqual(len(mock.calls()), 1)
        # When the host loads b, a's request is answered and a goes on in the same call.
        self.assertEqual(d.load(b), DONE)
        self.assertEqual(d.run_state(a), DONE)
        self.assertEqual(len(mock.calls()), 3)

    def test_a_node_asks_for_its_own_value_without_deadlock(self):
        mock = Mock()

        def p(inp):
            if inp.state is None:
                return out(1, [msg.SetOp(S, [], 7)], [], msg.Again())
            if not inp.replies:
                return out(inp.state, [], [msg.NodeValueReq(1, inp.node)], msg.Wait())
            op = msg.AddOp(0, S, "seen", None, inp.replies[0].result.value)
            return out(inp.state, [op], [], msg.Done(0))

        mock.parser("p", p)
        d, root = start(mock, "p", None)
        self.assertEqual(d.load(root), DONE)
        kid = d.store.children(root)[0]
        self.assertEqual(d.store.node(kid).value, 7)


# ---------- rules 5 to 7: order ----------


def shape(mock):
    """A list state is a node with one child per item; an int is a leaf."""

    def step(inp):
        if isinstance(inp.state, list):
            reqs = [child(n + 1, "shape", it, False, False) for n, it in enumerate(inp.state)]
            return out(inp.state, [], reqs, msg.Done(0))
        return done(inp.state)

    mock.parser("shape", step)


TREE = [[1, 2], [3, [4, 5]], 6]


def visit_states(mock, d):
    names = []
    for c in mock.calls():
        init = d.store.thunk(d.store.node_ref(c.node)).init_state
        names.append("L%d" % len(init) if isinstance(init, list) else str(init) if isinstance(init, int) else "?")
    return names


class Rules05to07(Base):
    def test_a_step_commits_before_any_child_it_requested_runs(self):
        mock = Mock()
        seen = []
        mock.parser(
            "p",
            lambda _: out(
                None,
                [msg.SetOp(S, [], 7)],
                [msg.ChildReq(1, "c", msg.FromNode(NodeRef(1, 0)), None, Span(1, 5, 1), False, False)],
                msg.Done(0),
            ),
        )

        def c(inp):
            if isinstance(inp.fixed, msg.FixedFull):
                seen.append(cbor.encode(inp.fixed.value))
            return done(None)

        mock.parser("c", c)
        d, root = start(mock, "p", None)
        self.assertEqual(d.load(root), DONE)
        self.assertEqual(seen, [cbor.encode(7)], "the child sees what the parent's step committed")
        self.assertEqual([c.node for c in mock.calls()], [1, 2])

    def test_children_load_depth_first_in_request_order(self):
        mock = Mock()
        shape(mock)
        d, root = start(mock, "shape", TREE)
        self.assertEqual(d.load(root), DONE)
        self.assertEqual(visit_states(mock, d), ["L3", "L2", "1", "2", "L2", "3", "L2", "4", "5", "6"])

    def test_children_requested_in_a_done_output_still_load(self):
        mock = Mock()
        shape(mock)
        d, root = start(mock, "shape", [1, 2])
        self.assertEqual(d.load(root), DONE)
        self.assertTrue(d.store.node(root).loaded)
        for k in d.store.children(root):
            self.assertEqual(d.run_state(k), DONE)
        self.assertEqual(len(mock.calls()), 3)


# ---------- rules 8 to 10: thunks, limits, deferral ----------


class Rec(Policy):
    def __init__(self, limit):
        self.told, self.limit = [], limit

    def load_child(self, depth, node):
        self.told.append((depth, node.required))
        return depth <= self.limit


class Rules08to10(Base):
    def test_a_thunk_op_makes_an_unloaded_node_nothing_loads(self):
        mock = Mock()
        mock.parser("p", lambda _: out(None, [msg.ThunkOp(0, S, "p", msg.Inherit(), 1, Span(1, 3, 4), False)], [], msg.Done(0)))
        d, root = start(mock, "p", None)
        self.assertEqual(d.load(root), DONE)
        kid = d.store.children(root)[0]
        self.assertEqual(d.run_state(kid), IDLE)
        self.assertFalse(d.store.node(kid).loaded)
        self.assertEqual(d.store.thunk(kid).init_state, 1)
        self.assertEqual(len(mock.calls()), 1, "the creating step does not load it")

    def test_a_required_child_loads_whatever_the_policy_says(self):
        mock = Mock()
        mock.parser("p", lambda _: out(None, [], [child(1, "c", 1, False, False), child(2, "c", 2, True, False), child(3, "c", 3, False, False)], msg.Done(0)))

        def c(inp):
            # A required child's own children are judged by their own flags.
            return out(None, [], [child(1, "c", 20, False, False)], msg.Done(0)) if inp.state == 2 else done(None)

        mock.parser("c", c)
        rec = Rec(0)
        d, root = start_with(mock, rec, Config(), "p", None, None, bytes(100))
        self.assertEqual(d.load(root), DONE)
        kids = d.store.children(root)
        self.assertEqual([d.run_state(k) for k in kids], [IDLE, DONE, IDLE])
        # The callback is asked when a child's turn comes (depth first): the required child is loaded,
        # and its optional child is judged, before the third child is considered.
        self.assertEqual(rec.told, [(1, False), (1, True), (2, False), (1, False)])
        grand = d.store.children(kids[1])[0]
        self.assertEqual(d.run_state(grand), IDLE, "its depth is counted: 2 is over the limit")

    def test_a_skipped_child_loads_later_without_replaying_ancestors_and_answers_want_value(self):
        mock = Mock()

        def p(inp):
            if not inp.replies:
                return out(None, [], [child(1, "c", None, False, True)], msg.Wait())
            assert inp.replies[0].result.value == 42
            return done(1)

        mock.parser("p", p)
        mock.parser("c", lambda _: out(None, [msg.SetOp(S, [], 42)], [], msg.Done(0)))
        d, root = start_with(mock, MaxDepth(0), Config(), "p", None, None, bytes(100))
        self.assertEqual(d.load(root), WAITING, "the skipped child cannot answer yet")
        kid = d.store.children(root)[0]
        self.assertEqual(d.run_state(kid), IDLE)
        self.assertEqual(d.load(kid), DONE)
        self.assertEqual(d.run_state(root), DONE, "the answer woke the waiting parent")
        self.assertEqual([c.node for c in mock.calls()], [1, 2, 1], "the parent ran twice, the child once: nothing replayed")


# ---------- rules 11 to 13: budget and determinism ----------


def generator(mock, n):
    """A plugin that adds ``n`` leaves ``substeps`` at a time."""

    def step(inp):
        at = inp.state if isinstance(inp.state, int) else 0
        take = min(inp.budget.substeps, n - at)
        ops = [add(k, S, "leaf", at + k) for k in range(take)]
        return out(at + take, ops, [], msg.Done(0) if at + take >= n else msg.Again())

    mock.parser("gen", step)


class Rules11to13(Base):
    def test_more_ops_than_the_budget_is_invalid_and_commits_nothing(self):
        mock = Mock()
        mock.parser("p", lambda _: out(None, [add(n, S, "x", n) for n in range(3)], [], msg.Done(0)))
        cfg = Config(budget=msg.Budget(1, 2, 100))
        d, root = start_with(mock, Unlimited(), cfg, "p", None, None, bytes(10))
        self.assertEqual(d.load(root), FAILED)
        self.failed_with(d, root, "limit")
        self.assertEqual(d.store.node_count(), 1)
        self.assertEqual(mock.calls()[0].budget, cfg.budget, "the step is told its budget")

    def test_windows_over_the_byte_budget_fail_the_node(self):
        def plugin(mock):
            def step(inp):
                if not inp.windows:
                    return out(None, [], [msg.BytesReq(1, [msg.Range(1, 0, 8)])], msg.Wait())
                return done(None)

            mock.parser("p", step)

        cfg = Config(budget=msg.Budget(1, 10, 4))
        # The host cuts the windows it delivers itself to the budget: a short window is a valid step.
        mock = Mock()
        plugin(mock)
        d, root = start_with(mock, Unlimited(), cfg, "p", None, None, bytes(10))
        self.assertEqual(d.load(root), DONE)
        self.assertEqual(len(msg.decode_input(mock.calls()[1].input).windows[0].data), 4)

        # A window handed over by hand (the end is pending, so the host does not answer) that is over
        # the budget makes the step invalid: nothing commits and the node fails with `limit`.
        mock = Mock()
        plugin(mock)
        d, root = start_with(mock, Unlimited(), cfg, "p", None, None, bytes(10))
        d.store.source_set_end(1, pending(2))
        self.assertEqual(d.load(root), WAITING)
        d.provide(root, WindowAnswer(1, Span(1, 0, 8), bytes(8)))
        self.assertEqual(d.load(root), FAILED)
        self.failed_with(d, root, "limit")

    def test_a_step_given_the_same_that_adds_nothing_fails(self):
        # Rule 11a. Asks for the same bytes again and again, adding nothing: stopped at its third step, the second
        # time it is given the same, with nothing of that step committed.
        mock = Mock()
        mock.parser("p", lambda _: out(None, [], [msg.BytesReq(1, [msg.Range(1, 0, 8)])], msg.Wait()))
        d, root = start_with(mock, Unlimited(), Config(), "p", None, None, bytes(10))
        self.assertEqual(d.load(root), FAILED)
        self.failed_with(d, root, "limit")
        self.assertEqual(len(mock.calls()), 3)

        # Given the same each time but adding a node each time: that is progress, and it ends when the plugin does.
        mock, n = Mock(), [0]

        def step(_):
            n[0] += 1
            return out(None, [add(0, S, "x", n[0])], [], msg.Done(0) if n[0] == 5 else msg.Again())

        mock.parser("q", step)
        d, root = start_with(mock, Unlimited(), Config(), "q", None, None, bytes(10))
        self.assertEqual(d.load(root), DONE)
        self.assertEqual(len(mock.calls()), 5)

    def test_budget_one_and_large_budgets_give_the_same_store(self):
        def run(substeps):
            mock = Mock()
            generator(mock, 20)
            cfg = Config(budget=msg.Budget(substeps, 100, 100))
            d, root = start_with(mock, Unlimited(), cfg, "gen", None, None, bytes(10))
            self.assertEqual(d.load(root), DONE)
            return len(mock.calls()), d.store.dump()

        steps_one, one = run(1)
        steps_big, big = run(1000)
        self.assertEqual((steps_one, steps_big), (20, 1))
        self.assertEqual(one, big, "intermediate step boundaries differ, the facts do not")

    def test_equal_fixed_state_and_input_give_identical_runs(self):
        def run():
            mock = Mock()
            shape(mock)
            d, root = start(mock, "shape", TREE)
            d.load(root)
            return d.store.dump(), [c.input for c in mock.calls()]

        self.assertEqual(run(), run())


# ---------- rules 14 to 17: fixed state ----------


class Rules14to17(Base):
    def test_parser_identity_is_plugin_version_and_fixed_digest(self):
        mock = Mock()
        mock.parser("p", lambda _: done(None))
        fixed = PairMap([("order", "le")])
        d, root = start_with(mock, Unlimited(), Config(), "p", fixed, None, bytes(10))
        d.load(root)
        ident = d.store.node(root).parser
        self.assertEqual((ident.id, ident.version), ("p", "1"))
        self.assertEqual(ident.fixed, fixed_digest(fixed))
        self.assertEqual(d.store.fixed_get(ident.fixed), fixed)

    def test_full_fixed_state_first_then_digest_and_contexts_are_reused_per_digest(self):
        mock = Mock()

        def p(inp):
            reqs = []
            if inp.state == 0:
                # Two children with the same fixed state, one with another.
                for id, v in [(1, 1), (2, 1), (3, 2)]:
                    reqs.append(msg.ChildReq(id, "q", msg.FromValue(v), None, Span(1, id, 1), False, False))
            return out(1, [], reqs, msg.Again() if inp.state == 0 else msg.Done(0))

        mock.parser("p", p).parser("q", lambda _: done(None))
        d, root = start(mock, "p", 0)
        self.assertEqual(d.load(root), DONE)
        fulls = [(c.node, c.full) for c in mock.calls()]
        # root: full then digest; q with fixed 1: full then (second node, same digest) digest; q with fixed 2: full.
        self.assertEqual(fulls, [(1, True), (2, True), (3, False), (4, True), (1, False)])
        self.assertEqual(mock.contexts("q"), 2)
        second = msg.decode_input(mock.calls()[1].input)
        self.assertEqual(second.fixed.digest, fixed_digest(second.fixed.value), "the delivered digest is the digest of the delivered value")

    def test_child_fixed_state_sources(self):
        mock = Mock()
        seen = []
        doc = bytes(range(20))

        def mk(id, fixed):
            return msg.ChildReq(id, "q", fixed, None, Span(1, id, 1), False, False)

        def p(inp):
            if inp.state == 0:
                return out(
                    1, [],
                    [mk(1, msg.Empty()), mk(2, msg.FromValue("v")), mk(3, msg.FromSpan(Span(1, 4, 3))), mk(4, msg.FromNode(NodeRef(1, 0))), mk(5, msg.FromValue("v"))],
                    msg.Done(0),
                )
            return done(inp.state)

        def q(inp):
            if isinstance(inp.fixed, msg.FixedFull):
                seen.append(cbor.encode(inp.fixed.value))
            return done(None)

        mock.parser("p", p).parser("q", q)
        d, root = start_with(mock, Unlimited(), Config(), "p", None, 0, doc)
        d.store.set_value(root, [], 77)  # `["node", root]` delivers the root's value
        self.assertEqual(d.load(root), DONE)
        # First steps in order: null, "v", the span's bytes as a byte string, the node's value. The fifth
        # child has the same fixed state as the second, so its context is reused: no full delivery.
        self.assertEqual(seen, [cbor.encode(v) for v in (None, "v", b"\x04\x05\x06", 77)])
        rows = [v for _, v in d.store.fixed_states()]
        self.assertEqual(rows.count("v"), 1, "each delivered fixed state is stored once")
        self.assertEqual(len(rows), 3, "v, the span bytes and the node value; null is implicit")

    def test_inherit_is_only_for_the_same_parser(self):
        mock = Mock()

        def inherit(parser, init):
            return out(None, [], [msg.ChildReq(1, parser, msg.Inherit(), init, Span(1, 0, 1), False, False)], msg.Done(0))

        def p(inp):
            return inherit("q", 0) if inp.state == 1 else inherit("p", 3) if inp.state == 2 else done(None)

        mock.parser("p", p).parser("q", lambda _: done(None))
        d, bad = start_with(mock, Unlimited(), Config(), "p", "shared", 1, bytes(10))
        self.assertEqual(d.load(bad), FAILED)
        self.failed_with(d, bad, "scope")
        d, ok = start_with(mock, Unlimited(), Config(), "p", "shared", 2, bytes(10))
        self.assertEqual(d.load(ok), DONE)
        kid = d.store.children(ok)[0]
        self.assertEqual(d.store.node(kid).parser, d.store.node(ok).parser, "the child has the parent's fixed state")

    def test_context_reuse_does_not_change_the_result(self):
        def run(reuse):
            mock = Mock()
            shape(mock)
            d, root = start_with(mock, Unlimited(), Config(reuse_contexts=reuse), "shape", None, TREE, bytes(100))
            d.load(root)
            return d.store.dump(), sum(1 for c in mock.calls() if c.full)

        reused, reused_full = run(True)
        fresh, fresh_full = run(False)
        self.assertEqual(reused, fresh)
        self.assertEqual(reused_full, 1)
        self.assertEqual(fresh_full, 10, "a fresh context every step")


# ---------- rules 18 and 19: status ----------


class Rules18and19(Base):
    def test_again_wait_done_and_failed(self):
        # again: commit and run again.
        mock = Mock()

        def p(inp):
            n = inp.state if isinstance(inp.state, int) else 0
            return out(n + 1, [add(n, S, "x", n)], [], msg.Again()) if n < 3 else done(n)

        mock.parser("p", p)
        d, root = start(mock, "p", 0)
        self.assertEqual(d.load(root), DONE)
        self.assertEqual(len(mock.calls()), 4)
        self.assertEqual(len(d.store.children(root)), 3)

        # done(consumed) shortens the span and marks the node loaded.
        mock = Mock()
        mock.parser("p", lambda _: out(None, [], [], msg.Done(30)))
        d, root = start(mock, "p", None)
        d.load(root)
        v = d.store.node(root)
        self.assertEqual((v.span.length, v.loaded), (30, True))

        # consumed beyond the span is invalid.
        mock = Mock()
        mock.parser("p", lambda _: out(None, [], [], msg.Done(101)))
        d, root = start(mock, "p", None)
        self.assertEqual(d.load(root), FAILED)
        self.failed_with(d, root, "internal")

        # failed: ops and state are committed, the error is recorded, the node is marked failed,
        # non-child requests are dropped and a requested child is stored as a thunk, not loaded.
        mock = Mock()
        mock.parser(
            "p",
            lambda _: out(5, [add(0, S, "partial", 1)], [skip(1), child(2, "p", None, True, False)], msg.Failed(msg.StepError("malformed", "bad header"))),
        )
        d, root = start(mock, "p", None)
        self.assertEqual(d.load(root), FAILED)
        v = d.store.node(root)
        self.assertEqual((v.state, v.failed, v.loaded), (5, True, False))
        self.assertEqual(d.store.errors(root)[0][1].message, "bad header")
        kids = d.store.children(root)
        self.assertEqual(len(kids), 2, "the added node and the child thunk")
        self.assertEqual(d.run_state(kids[1]), IDLE)
        self.assertEqual([rid for rid, _ in d.store.requests(root)], [2], "only the child request remains")
        self.assertEqual(len(mock.calls()), 1)

    def test_a_failed_child_does_not_fail_the_parent(self):
        mock = Mock()
        replies = []

        def p(inp):
            if not inp.replies and inp.state is None:
                return out(1, [], [child(1, "bad", None, True, True), child(2, "bad", None, True, False), child(3, "good", None, True, True)], msg.Again())
            for rep in inp.replies:
                r = rep.result
                if isinstance(r, msg.ErrorReply):
                    replies.append("%d:error:%s" % (rep.id, r.error.code))
                elif isinstance(r, msg.ChildReply):
                    replies.append("%d:child:%r" % (rep.id, r.value))
                else:
                    replies.append("other")
            return done(None)

        mock.parser("p", p)
        mock.parser("bad", lambda _: out(None, [], [], msg.Failed(msg.StepError("unsupported", "no"))))
        mock.parser("good", lambda _: out(None, [msg.SetOp(S, [], 5)], [], msg.Done(0)))
        d, root = start(mock, "p", None)
        self.assertEqual(d.load(root), DONE, "required or not, a failed child leaves the parent alone")
        # Child 1 asked for the value: it gets the error. Child 2 did not: the parent is not told.
        self.assertEqual(replies, ["1:error:unsupported", "3:child:5"])
        kids = d.store.children(root)
        self.assertEqual([d.run_state(k) for k in kids], [FAILED, FAILED, DONE])
        self.assertEqual(d.store.requests(root), [])


    def test_the_requests_of_a_hunt_are_refused(self):
        """spec/hunting.md: only a hunt may ask for these, and this host has none."""
        r = msg.Range(1, 0, 9)
        for request in (msg.SweepReq(1, r, None, 1, 1), msg.JudgeReq(1, r, [msg.JudgeHit("zip", "end", 0)]), msg.StatsReq(1, r, 256)):
            mock = Mock()
            mock.parser("p", lambda _, q=request: out(None, [], [q], msg.Wait()))
            d, root = start(mock, "p", None)
            self.assertEqual(d.load(root), FAILED)
            self.assertEqual([(e.code, e.message) for _, e in d.store.errors(root)], [("unsupported", "sweep, judge, stats and contents are only for a hunt")])

    def test_siblings_may_overlap(self):
        """Candidates of a hunt: ranges that cross, lie inside another, or are the same. Each is a node of its own that loads alone,
        a failed one leaves the others alone, and the dump and the XML keep them all."""
        spans = [(0, 60), (30, 60), (40, 10), (30, 60), (90, 30)]  # the last claims more than is there
        mock = Mock()
        mock.parser("hunt", lambda _: out(None, [msg.ThunkOp(n, S, "part", msg.Empty(), n, Span(1, o, l), False, "candidate") for n, (o, l) in enumerate(spans)], [], msg.Done(100)))

        def part(inp):
            if inp.state == 1:
                return out(None, [], [], msg.Failed(msg.StepError("malformed", "no")))
            if inp.replies or inp.windows:
                return out(None, [msg.SetOp(S, [], bytes(inp.windows[0].data))], [], msg.Done(4))
            return out(inp.state, [], [msg.BytesReq(1, [msg.Range(1, inp.span.offset, 4)])], msg.Wait())

        mock.parser("part", part)
        doc = bytes(range(100))
        d, root = start_with(mock, Unlimited(), Config(), "hunt", None, None, doc)
        self.assertEqual(d.load(root), DONE)
        kids = d.store.children(root)
        self.assertEqual([d.store.node(k).truncated for k in kids], [False] * 4 + [True])
        for k in reversed(kids):  # in any order
            d.load(k)
        self.assertEqual([d.run_state(k) for k in kids], [DONE, FAILED, DONE, DONE, DONE])
        self.assertEqual([d.store.node(k).value for k in kids], [doc[:4], None, doc[40:44], doc[30:34], doc[90:94]])
        self.assertFalse(d.store.node(kids[4]).truncated, "it said that it ends earlier")
        self.assertEqual((d.run_state(root), d.store.node(root).failed), (DONE, False))
        dump = d.store.dump()
        self.assertEqual(Store.import_dump(dump).dump(), dump)
        self.assertEqual(xmlproj.read_dump(xmlproj.write_dump(dump)), dump)


# ---------- rule 20: the pparse-1 load-order oracle ----------


def script(mock, doc):
    """The toy script parser of pparse-1's tests as a v1 plugin. ``(..)`` queues a child, ``{..}`` a
    required child, ``[..]`` leaves an unloaded child (a thunk op), ``;`` is ``again``, ``^`` and ``.``
    are ``done``, ``!`` is ``done`` with the queue left as thunks, ``#`` fails with "unsupported" and
    ``?`` returns output the host must reject."""

    def step(inp):
        end = inp.span.offset + inp.span.length
        pos = inp.state if isinstance(inp.state, int) else inp.span.offset
        start_offset = inp.span.offset

        def consumed(p):
            return p - start_offset

        requests, ops = [], []

        def thunk(local, span, required):
            return msg.ThunkOp(local, S, "script", msg.Empty(), None, span, required)

        while True:
            if pos >= end:
                return out(None, ops, [r for _, r in requests], msg.Done(consumed(pos)))
            c = chr(doc[pos])
            if c in "({[":
                depth, k = 0, pos
                while True:
                    ch = chr(doc[k])
                    if ch in "({[":
                        depth += 1
                    elif ch in ")}]":
                        depth -= 1
                        if depth == 0:
                            break
                    k += 1
                close = k
                span = Span(1, pos + 1, close - pos - 1)
                if c == "[":
                    ops.append(thunk(pos, span, False))
                else:
                    requests.append((pos, msg.ChildReq(pos + 1, "script", msg.Empty(), None, span, c == "{", False)))
                pos = close + 1
            elif c == ";":
                return out(pos + 1, ops, [r for _, r in requests], msg.Again())
            elif c in "^.":
                return out(None, ops, [r for _, r in requests], msg.Done(consumed(pos + 1)))
            elif c == "!":
                # The queue stays unloaded: each queued child becomes a thunk.
                for at, r in requests:
                    ops.append(thunk(at, r.span, r.required))
                return out(None, ops, [], msg.Done(consumed(pos + 1)))
            elif c == "#":
                return out(None, [], [], msg.Failed(msg.StepError("unsupported", "script said so")))
            elif c == "?":
                return b"\xff"
            else:
                pos += 1

    mock.parser("script", step)


def run_script(doc, policy=None):
    mock = Mock()
    script(mock, doc)
    d, root = start_with(mock, policy or Unlimited(), Config(), "script", None, None, doc)
    d.load(root)
    return mock, d, root


class Rule20(Base):
    def test_a_step_finishes_before_any_child_it_queued_runs(self):
        mock, d, root = run_script(b"ab(c)(d)(e);f.")
        self.assertEqual(mock.visits(), [0, 3, 6, 9, 0])
        self.assertEqual(d.run_state(root), DONE)

    def test_a_child_and_all_under_it_finish_before_its_next_sibling(self):
        mock, _, _ = run_script(b"a(b(c)(d(e);f)g)(h);i(j(k));l.")
        self.assertEqual(mock.visits(), [0, 2, 4, 7, 9, 7, 17, 0, 22, 24, 0])

    def test_children_queued_by_the_last_step_still_load(self):
        mock, _, _ = run_script(b"a(b(c;d)e)^(f).")
        self.assertEqual(mock.visits(), [0, 2, 4, 4])
        mock, _, _ = run_script(b"a(b(c)^d(e))f.")
        self.assertEqual(mock.visits(), [0, 2, 4])

    def test_end_of_node_leaves_queued_children_unloaded(self):
        mock, d, root = run_script(b"a(b;c)!d.")
        self.assertEqual(mock.visits(), [0])
        self.assertEqual(d.run_state(root), DONE)
        kid = d.store.children(root)[0]
        self.assertEqual(d.run_state(kid), IDLE)
        self.assertEqual(d.store.thunk(kid).span.offset, 2)

    def test_unqueued_children_stay_unloaded(self):
        mock, d, root = run_script(b"a[b(c)]d(e[f]);g[h].")
        self.assertEqual(mock.visits(), [0, 9, 0])
        self.assertEqual([d.store.node(k).span.offset for k in d.store.children(root)], [2, 9, 17])

    def test_a_limit_skips_optional_children_but_not_required_ones(self):
        mock, d, root = run_script(b"a{b}(c).", MaxDepth(0))
        self.assertEqual(mock.visits(), [0, 2])
        kids = d.store.children(root)
        self.assertEqual(d.run_state(kids[0]), DONE)
        self.assertEqual(d.run_state(kids[1]), IDLE)
        # Loading what was skipped afterwards gives the tree an unlimited load gives.
        _, full, froot = run_script(b"a{b}(c).")
        self.assertEqual(len(full.store.children(froot)), 2)

    def test_a_failing_or_invalid_child_leaves_its_parent_alone(self):
        mock, d, root = run_script(b"a(b#c)d.")
        self.assertEqual(mock.visits(), [0, 2])
        self.assertEqual(d.run_state(root), DONE)
        self.failed_with(d, d.store.children(root)[0], "unsupported")
        _, d, root = run_script(b"a(b?c)d.")
        self.assertEqual(d.run_state(root), DONE)
        self.failed_with(d, d.store.children(root)[0], "internal")



# ---------- rules 45 to 50: live state and open nodes ----------


def live(ops, requests, status):
    return msg.encode_output(msg.Output(None, ops, requests, status, live=True))


def counter(mock, special=lambda n, i: False):
    """A parser that keeps a count in its context, adds a node per step and ends at 5. ``special`` may
    answer a step instead (False: it does not)."""
    held = {}

    def step(i):
        n = held.pop(i.node.id) if i.live else i.state
        if i.save:
            assert i.live and i.state is None and not i.windows and not i.replies
            return out(n, [], [], msg.Again())
        o = special(n, i)
        if o is not False:
            if o is not None and msg.decode_output(o).live:
                held[i.node.id] = n + 1
            return o
        if n == 5:
            return done(None)
        held[i.node.id] = n + 1
        return live([add(0, S, "n", n)], [], msg.Again())

    mock.parser("count", step)


def boxed(local, parent):
    return msg.AddOp(local, parent, "box", Span(1, 10, 50), None)


class LiveState(Base):
    def counted(self, d, root):
        return [d.store.node(c).value for c in d.store.children(root)]

    def saves(self, mock):
        return sum(msg.decode_input(c.input).save for c in mock.calls())

    def test_rule_45_live_state_stays_in_the_context(self):
        dumps = []
        for reuse, saves, contexts in [(True, 0, 1), (False, 5, 6)]:
            mock = Mock()
            counter(mock)
            d, root = start_with(mock, Unlimited(), Config(reuse_contexts=reuse), "count", None, 0, bytes(100))
            self.assertEqual(d.load(root), DONE)
            self.assertEqual(self.counted(d, root), [0, 1, 2, 3, 4])
            self.assertEqual((self.saves(mock), mock.contexts("count")), (saves, contexts))
            dumps.append(d.store.dump())
        self.assertEqual(dumps[0], dumps[1])

    def test_rule_11a_a_live_parser_is_not_given_the_same_for_ever(self):
        """With a live state, which may change unseen: many such steps, but not many with much in them."""
        for most, steps in ((80, 14), (87, 14), (88, 15)):
            mock = Mock()
            counter(mock, lambda n, i: live([], [msg.BytesReq(1, [msg.Range(1, 0, 8)])], msg.Wait()))
            d, root = start_with(mock, Unlimited(), Config(stuck_bytes=most), "count", None, 0, bytes(10))
            self.assertEqual(d.load(root), FAILED)
            self.failed_with(d, root, "limit")
            self.assertEqual(len(mock.calls()), steps, most)
        self.assertEqual(Config().stuck_bytes, 1 << 32)

    def test_rule_45_a_live_output_has_no_state_and_no_end(self):
        for state, status in [(1, msg.Again()), (None, msg.Done(0))]:
            mock = Mock()
            bad = msg.encode_output(msg.Output(state, [], [], status, live=True))
            mock.parser("p", lambda i, bad=bad: out(None, [], [], msg.Again()) if i.save else bad)
            d, root = start(mock, "p", None)
            self.assertEqual(d.load(root), FAILED)
            self.failed_with(d, root, "internal")
            self.assertEqual(self.saves(mock), 1, "the plugin is told to forget the state")

    def test_rule_46_a_node_that_waits_is_saved_and_goes_on_from_there(self):
        mock = Mock()
        ask = msg.BytesReq(1, [msg.Range(1, 0, 4)])
        counter(mock, lambda n, i: live([add(0, S, "n", 2)], [ask], msg.Wait()) if n == 2 and not i.windows else False)
        d, root = start(mock, "count", 0)
        d.store.source_set_end(1, pending(0))
        self.assertEqual(d.load(root), WAITING)
        self.assertEqual(self.saves(mock), 1)
        self.assertEqual(d.store.node(root).state, 3, "the state is in the store while the node waits")
        d.store.source_set_end(1, final(100))
        d.source_changed(1)
        d.resume()
        self.assertEqual(d.run_state(root), DONE)
        self.assertEqual(self.counted(d, root), [0, 1, 2, 3, 4])
        self.assertEqual([msg.decode_input(c.input).live for c in mock.calls()], [False, True, True, True, False, True, True])

    def test_rule_47_a_trap_with_live_state_starts_the_node_again_once(self):
        for traps, end in [(1, DONE), (2, FAILED)]:
            mock = Mock()
            left = [traps]

            def trap(n, i, left=left):
                if n == 3 and left[0]:
                    left[0] -= 1
                    return None
                return False

            counter(mock, trap)
            d, root = start(mock, "count", 0)
            self.assertEqual(d.load(root), end)
            self.assertEqual(mock.contexts("count"), 2)
            if end == DONE:
                self.assertEqual(self.counted(d, root), [0, 1, 2, 3, 4], "nothing twice")
            else:
                self.failed_with(d, root, "internal")
                self.assertEqual(self.counted(d, root), [0, 1, 2], "what was read stays")

    def test_rule_48_references_stay_given_while_the_state_is_live(self):
        mock = Mock()
        seen = {"step": 0}

        def step(i):
            if i.save:
                return out(None, [], [], msg.Again())
            seen["step"] += 1
            if seen["step"] == 1:
                return live([], [msg.NodeValueReq(1, NodeRef(1, 0))], msg.Wait())
            if seen["step"] == 2:
                seen["target"] = i.replies[0].result.value
                return live([], [], msg.Again())
            if seen["step"] == 3:
                return live([], [msg.NodeValueReq(2, seen["target"])], msg.Wait())
            return done(None)

        mock.parser("p", step)
        store = Store()
        store.source_add("file:///t", "file", final(100))
        who = ParserIdentity("x", "1", null_digest())
        other = NodeRef(2, 0)
        holder = store.node_add(None, "holder", None, who, None)
        self.assertEqual(store.node_add(None, "other", None, who, 7), other)
        store.set_value(holder, [], other)
        d = Driver(store, mock, Mem(bytes(100)), Unlimited(), Config())
        root = d.add_root("p", None, holder, Span(1, 0, 100))
        self.assertEqual(d.load(root), DONE)

    def test_rule_49_later_steps_fill_and_close_an_open_node(self):
        L = msg.Local

        def step(i):
            if i.state == 0:
                return out(1, [boxed(0, S), msg.OpenOp(0), boxed(1, L(0)), msg.OpenOp(1)], [], msg.Again())
            if i.state == 1:
                return out(2, [msg.AtOp(5, S, 0), msg.AtOp(6, L(5), 0), add(7, L(6), "leaf", 1), msg.CloseOp(L(6), 20)], [], msg.Again())
            return out(3, [msg.AtOp(0, S, 0), add(1, L(0), "leaf", 2), msg.CloseOp(L(0), 30)], [], msg.Done(100))

        mock = Mock().parser("p", step)
        d, root = start(mock, "p", 0)
        self.assertEqual(d.load(root), DONE)
        for path, length in [([0], 30), ([0, 0], 20)]:
            v = d.store.node(d.store.lookup(root, path))
            self.assertTrue(v.loaded and not v.failed)
            self.assertEqual(v.span, Span(1, 10, length))
        self.assertEqual([d.store.node(d.store.lookup(root, p)).value for p in ([0, 0, 0], [0, 1])], [1, 2])

    def test_rule_49_invalid_open_close_and_at(self):
        L, again = msg.Local, msg.Again()
        at = msg.AtOp(0, S, 0)
        for name, ops, status, code in [
            ("no such child", [msg.AtOp(0, S, 1)], again, "scope"),
            ("at under a new node", [boxed(0, S), msg.AtOp(1, L(0), 0)], again, "internal"),
            ("open without a span", [add(0, S, "x", 1), msg.OpenOp(0)], again, "internal"),
            ("open of an old node", [at, msg.OpenOp(0)], again, "internal"),
            ("close of a node that is not open", [boxed(0, S), msg.CloseOp(L(0), 1)], again, "internal"),
            ("closed twice", [at, msg.CloseOp(L(0), 1), msg.CloseOp(L(0), 1)], again, "internal"),
            ("longer", [at, msg.CloseOp(L(0), 51)], again, "internal"),
            ("done while open", [], msg.Done(0), "internal"),
        ]:
            with self.subTest(name):
                first = out(1, [boxed(0, S), msg.OpenOp(0)], [], again)
                mock = Mock().parser("p", lambda i, o=out(2, ops, [], status): first if i.state == 0 else o)
                d, root = start(mock, "p", 0)
                self.assertEqual(d.load(root), FAILED)
                self.failed_with(d, root, code)
                self.assertEqual(len(d.store.children(root)), 1, "commits nothing")

    def test_rule_50_nodes_left_open_are_cut_with_the_node(self):
        far = msg.Range(1, 200, 4)
        first = out(1, [boxed(0, S), msg.OpenOp(0)], [msg.BytesReq(1, [far])], msg.Wait())
        cut = out(2, [], [], msg.Failed(msg.StepError("truncated", "cut")))
        mock = Mock().parser("p", lambda i: first if i.state == 0 else cut)
        d, root = start(mock, "p", 0)
        # The bytes are past the final end: the node waits for good and is truncated.
        self.assertEqual(d.load(root), WAITING)
        n = d.store.lookup(root, [0])
        v = d.store.node(n)
        self.assertTrue(v.truncated and not v.loaded and not v.failed)
        self.assertEqual(d.load(n), IDLE, "an open node has no steps of its own")
        d.provide(root, WindowAnswer(1, Span(1, 200, 4), b""))
        self.assertEqual(d.load(root), FAILED)
        v = d.store.node(n)
        self.assertTrue(v.failed and not v.loaded)
        self.assertEqual(v.span, Span(1, 10, 50))


# ---------- load_all ----------


class Counting(Policy):
    """Loads everything, and counts how often it is asked."""

    def __init__(self):
        self.asked = 0

    def load_child(self, depth, child):
        self.asked += 1
        return True


class LoadAll(Base):
    DOC = b"a[b[c]d[e]][f[g[h]]][i]."

    def visits(self, order):
        mock = Mock()
        script(mock, self.DOC)
        d, root = start_with(mock, Unlimited(), Config(order=order), "script", None, None, self.DOC)
        self.assertEqual(d.load(root), DONE)
        self.assertEqual(mock.visits(), [0], "thunks wait")
        self.assertEqual(d.load_all(root), DONE)
        return mock.visits()

    def test_the_order_is_by_level_or_by_branch(self):
        self.assertEqual(self.visits("breadth"), [0, 2, 12, 21, 4, 8, 14, 16])
        self.assertEqual(self.visits("depth"), [0, 2, 4, 8, 12, 14, 16, 21])

    def test_a_load_that_leaves_the_node_idle_ends_the_walk(self):
        mock = Mock()
        doc = b"[a][b]."
        script(mock, doc)
        d, root = start_with(mock, Unlimited(), Config(), "script", None, None, doc)
        d.load(root)
        tried, real = [], d.load
        d.load = lambda n: real(n) if n == root else tried.append(n)
        d.load_all(root)
        self.assertEqual(tried, d.store.children(root)[:1])

    def test_every_node_is_considered_a_fixed_number_of_times(self):
        doc = b"[a]" * 2000 + b"."
        for order in ("breadth", "depth"):
            mock, policy = Mock(), Counting()
            script(mock, doc)
            d, root = start_with(mock, policy, Config(order=order), "script", None, None, doc)
            self.assertEqual(d.load_all(root), DONE)
            self.assertEqual(len(mock.visits()), 2001)
            self.assertLessEqual(policy.asked, 2 * 2000)



# ---------- rule 23 (part 2, here for its mock) ----------


class Rule23(Base):
    def test_a_span_past_a_final_end_is_marked_truncated(self):
        # The file has 10 bytes: a node over 0+10 is fine, one over 4+100 crosses the end, and so does a child
        # requested over 8+10 (marked when it is made, before it loads).
        mock = Mock()
        mock.parser("p", lambda _: out(None, [msg.AddOp(0, S, "in", Span(1, 0, 10), None), msg.AddOp(1, S, "far", Span(1, 4, 100), None)],
                                       [msg.ChildReq(1, "c", msg.Empty(), None, Span(1, 8, 10), False, False)], msg.Done(10)))
        mock.parser("c", lambda _: done(None))
        d, root = start_with(mock, MaxDepth(0), Config(), "p", None, None, bytes(10))
        self.assertEqual(d.load(root), DONE)
        kids = {d.store.node(c).kind: d.store.node(c) for c in d.store.children(root)}
        self.assertEqual({k: v.truncated for k, v in kids.items()}, {"in": False, "far": True, "node": True})
        self.assertEqual(kids["far"].span, Span(1, 4, 100), "the requested extent is kept")
        self.assertFalse(d.store.node(root).truncated)

if __name__ == "__main__":
    unittest.main()
