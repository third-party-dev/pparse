//! One test per numbered rule of spec/host-semantics.md part 1 (rules 1 to 20), over an
//! in-process mock plugin that speaks the real encoded messages.

use pparse_cbor::{Limits, Value};
use pparse_core::*;
use pparse_msg as msg;
use pparse_msg::{ErrorCode, NodeTarget, Op, Request, Status};
use std::cell::RefCell;
use std::result::Result;
use std::collections::BTreeMap;
use std::rc::Rc;

// ---------- mock plugins ----------

type Step = Box<dyn FnMut(&msg::Input) -> Option<Vec<u8>>>;

#[derive(Clone, Debug)]
struct Call {
    node: u64,
    offset: u64,
    full: bool,
    budget: msg::Budget,
    input: Vec<u8>,
}

struct ParserDef {
    version: String,
    step: Step,
    contexts: usize,
}

#[derive(Clone, Default)]
struct Mock {
    parsers: Rc<RefCell<BTreeMap<String, Rc<RefCell<ParserDef>>>>>,
    log: Rc<RefCell<Vec<Call>>>,
}

impl Mock {
    fn parser(&self, name: &str, step: impl FnMut(&msg::Input) -> Option<Vec<u8>> + 'static) -> &Self {
        let def = ParserDef { version: "1".into(), step: Box::new(step), contexts: 0 };
        self.parsers.borrow_mut().insert(name.into(), Rc::new(RefCell::new(def)));
        self
    }
    fn calls(&self) -> Vec<Call> {
        self.log.borrow().clone()
    }
    fn visits(&self) -> Vec<u64> {
        self.calls().iter().map(|c| c.offset).collect()
    }
    fn contexts(&self, name: &str) -> usize {
        self.parsers.borrow()[name].borrow().contexts
    }
}

struct MockCtx {
    def: Rc<RefCell<ParserDef>>,
    log: Rc<RefCell<Vec<Call>>>,
}

impl Context for MockCtx {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = msg::Input::decode(input, &Limits::DEFAULT).expect("the driver sends valid input");
        let full = matches!(i.fixed, msg::Fixed::Full { .. });
        self.log.borrow_mut().push(Call { node: i.node.id, offset: i.span.offset, full, budget: i.budget, input: input.to_vec() });
        let out = (self.def.borrow_mut().step)(&i);
        out.ok_or(Trap)
    }
}

impl Plugins for Mock {
    fn version(&self, parser: &str) -> Option<String> {
        self.parsers.borrow().get(parser).map(|d| d.borrow().version.clone())
    }
    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        let def = self.parsers.borrow().get(parser)?.clone();
        def.borrow_mut().contexts += 1;
        Some(Box::new(MockCtx { def, log: self.log.clone() }))
    }
}

struct Mem(Vec<u8>);

impl Sources for Mem {
    fn read(&mut self, r: Extent) -> Option<Vec<u8>> {
        let (s, e) = (r.offset as usize, (r.offset + r.length) as usize);
        (r.source == 1 && e <= self.0.len()).then(|| self.0[s..e].to_vec())
    }
}

type TestDriver<P> = Driver<Mock, Mem, P>;

fn start_with<P: Policy>(
    mock: &Mock,
    policy: P,
    config: Config,
    parser: &str,
    fixed: &Value,
    init: &Value,
    doc: &[u8],
) -> (TestDriver<P>, NodeRef) {
    let mut store = Store::new();
    let src = store.source_add("file:///t", SourceKind::File, EndState::Final(doc.len() as u64));
    assert_eq!(src, 1);
    let mut d = Driver::new(store, mock.clone(), Mem(doc.to_vec()), policy, config);
    let root = d.add_root(parser, fixed, init, Extent { source: 1, offset: 0, length: doc.len() as u64 }).unwrap();
    (d, root)
}

fn start(mock: &Mock, parser: &str, init: &Value) -> (TestDriver<Unlimited>, NodeRef) {
    start_with(mock, Unlimited, Config::default(), parser, &Value::Null, init, &[0; 100])
}

// ---------- output builders ----------

fn out<'a>(state: Value<'a>, ops: Vec<Op<'a>>, requests: Vec<Request<'a>>, status: Status<'a>) -> Option<Vec<u8>> {
    let o = msg::Output { live: false, state, ops, requests, status };
    let mut b = Vec::new();
    o.encode(&mut b);
    Some(b)
}

fn done(state: Value<'_>) -> Option<Vec<u8>> {
    out(state, vec![], vec![], Status::Done(0))
}

fn encoded(v: &Value) -> Vec<u8> {
    let mut b = Vec::new();
    pparse_cbor::encode_value(&mut b, v);
    b
}

fn i(n: i128) -> Value<'static> {
    Value::Int(n)
}

fn t(s: &'static str) -> Value<'static> {
    Value::Text(s)
}

fn add(local: u64, parent: NodeTarget, kind: &'static str, value: Value<'static>) -> Op<'static> {
    Op::Add { local, parent, kind, span: None, value }
}

fn child<'a>(id: u64, parser: &'static str, init: Value<'a>, required: bool, want_value: bool) -> Request<'a> {
    Request::Child {
        id,
        parser,
        fixed: msg::FixedSource::Empty,
        init_state: init,
        span: Extent { source: 1, offset: id, length: 10 },
        required,
        want_value,
        kind: None,
    }
}

fn skip(id: u64) -> Request<'static> {
    Request::Skip { id, range: Extent { source: 1, offset: 0, length: 4 } }
}

fn nref(id: u64, generation: u64) -> NodeRef {
    NodeRef { id, generation }
}

fn node_ref_value(r: NodeRef) -> Value<'static> {
    Value::NodeRef { id: r.id, generation: r.generation }
}

fn error_codes(d: &TestDriver<impl Policy>, n: NodeRef) -> Vec<String> {
    d.store.errors(n).unwrap().iter().map(|(_, e)| e.code.clone()).collect()
}

fn failed_with(d: &TestDriver<impl Policy>, n: NodeRef, code: &str) {
    assert_eq!(d.run_state(n), RunState::Failed);
    assert_eq!(error_codes(d, n), [code]);
    assert!(d.store.node(n).unwrap().failed);
}

// ---------- rule 1: atomic commit ----------

#[test]
fn rule_01_invalid_output_commits_nothing() {
    let mock = Mock::default();
    // Valid operations, then one that targets a node outside the step's scope.
    mock.parser("p", |_| {
        out(
            i(5),
            vec![add(0, NodeTarget::SelfNode, "ok", i(1)), add(1, NodeTarget::Node(nref(999, 0)), "bad", i(2))],
            vec![skip(1)],
            Status::Done(0),
        )
    });
    let (mut d, root) = start(&mock, "p", &i(7));
    let before = d.store.node_count();
    assert_eq!(d.load(root).unwrap(), RunState::Failed);
    failed_with(&d, root, "scope");
    assert_eq!(d.store.node_count(), before, "no node of the output exists");
    let v = d.store.node(root).unwrap();
    assert_eq!(v.state, i(7), "state was not committed");
    assert!(!v.loaded);
    assert!(d.store.requests(root).unwrap().is_empty(), "no request of the output exists");
}

#[test]
fn rule_01_a_trap_retries_the_same_input_on_a_fresh_context() {
    let mock = Mock::default();
    let n = Rc::new(RefCell::new(0));
    let k = n.clone();
    mock.parser("p", move |_| {
        *k.borrow_mut() += 1;
        if *k.borrow() == 1 { None } else { done(i(1)) }
    });
    let (mut d, root) = start(&mock, "p", &Value::Null);
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    let calls = mock.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].input, calls[1].input, "the same input, so the fresh context gets the full fixed state again");
    assert!(calls[1].full);
    assert_eq!(mock.contexts("p"), 2);
    assert_eq!(d.store.node(root).unwrap().state, i(1));
}

#[test]
fn rule_01_two_traps_fail_the_node_and_commit_nothing() {
    let mock = Mock::default();
    mock.parser("p", |_| None);
    let (mut d, root) = start(&mock, "p", &Value::Null);
    assert_eq!(d.load(root).unwrap(), RunState::Failed);
    failed_with(&d, root, "internal");
    assert_eq!(mock.calls().len(), 2);
}

// ---------- rule 2: wait ----------

#[test]
fn rule_02_a_wait_needs_an_outstanding_request() {
    let mock = Mock::default();
    mock.parser("p", |_| out(i(1), vec![], vec![], Status::Wait));
    let (mut d, root) = start(&mock, "p", &i(1));
    assert_eq!(d.load(root).unwrap(), RunState::Failed);
    failed_with(&d, root, "internal");
}

#[test]
fn rule_02_a_wait_commits_its_ops_and_state() {
    let mock = Mock::default();
    mock.parser("p", |inp| {
        if inp.state == i(1) { out(i(2), vec![add(0, NodeTarget::SelfNode, "x", i(1))], vec![skip(1)], Status::Wait) } else { done(inp.state.clone()) }
    });
    let (mut d, root) = start(&mock, "p", &i(1));
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    assert_eq!(d.store.node(root).unwrap().state, i(2));
    assert_eq!(d.store.children(root).unwrap().count(), 1);
}

#[test]
fn rule_02_a_valid_wait_parks_until_the_answer_arrives() {
    let mock = Mock::default();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    mock.parser("p", move |inp| {
        s.borrow_mut().push(inp.windows.len());
        if inp.windows.is_empty() {
            let r = Extent { source: 1, offset: 0, length: 4 };
            out(i(1), vec![], vec![Request::Bytes { id: 1, ranges: vec![r] }], Status::Wait)
        } else {
            done(i(1))
        }
    });
    let (mut d, root) = start(&mock, "p", &i(1));
    // The source end is pending, so the host cannot answer the bytes yet.
    d.store.source_set_end(1, EndState::Pending(0)).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Waiting);
    assert_eq!(d.store.requests(root).unwrap().len(), 1, "the request is stored with the node");
    // Loading again without an answer does nothing: the plugin is not called to repeat itself.
    assert_eq!(d.load(root).unwrap(), RunState::Waiting);
    assert_eq!(d.store.requests(root).unwrap().len(), 1);
    assert_eq!(d.provide(root, Answer::Skipped { request: 9, available: 1 }), Err(DriverError::NoSuchRequest));
    d.provide(root, Answer::Window { request: 1, range: Extent { source: 1, offset: 0, length: 4 }, data: vec![1, 2, 3, 4] }).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    assert_eq!(*seen.borrow(), [0, 1]);
    assert!(d.store.requests(root).unwrap().is_empty(), "answered");
}

// ---------- rule 3: ownership ----------

fn two_roots(mock: &Mock, init_first: &Value) -> (TestDriver<Unlimited>, NodeRef, NodeRef) {
    let (mut d, a) = start(mock, "p", init_first);
    let b = d.add_root("q", &Value::Null, &Value::Null, Extent { source: 1, offset: 0, length: 10 }).unwrap();
    (d, a, b)
}

#[test]
fn rule_03_a_step_changes_only_its_own_subtree() {
    let other = nref(2, 0);
    let attempts: Vec<(&str, Option<Vec<u8>>)> = vec![
        ("add under another node", out(Value::Null, vec![add(0, NodeTarget::Node(other), "x", i(1))], vec![], Status::Done(0))),
        (
            "set another node",
            out(Value::Null, vec![Op::Set { node: NodeTarget::Node(other), path: vec![], value: i(1) }], vec![], Status::Done(0)),
        ),
        (
            "error on another node",
            out(
                Value::Null,
                vec![Op::Error { node: NodeTarget::Node(other), error: msg::StepError { code: ErrorCode::Malformed, message: "x" } }],
                vec![],
                Status::Done(0),
            ),
        ),
        (
            "overlay target not given",
            out(
                Value::Null,
                vec![Op::Overlay { kind: msg::OverlayKind::Masks, target: NodeTarget::Node(other), by: NodeTarget::SelfNode, detail: Value::Null }],
                vec![],
                Status::Done(0),
            ),
        ),
        ("node_value not given", out(Value::Null, vec![], vec![Request::NodeValue { id: 1, node: other }], Status::Done(0))),
        (
            "fixed state node not given",
            out(
                Value::Null,
                vec![],
                vec![Request::Child {
                    id: 1,
                    parser: "q",
                    fixed: msg::FixedSource::Node(other),
                    init_state: Value::Null,
                    span: Extent { source: 1, offset: 0, length: 1 },
                    required: false,
                    want_value: false,
                    kind: None,
                }],
                Status::Done(0),
            ),
        ),
        ("forged reference in state", out(node_ref_value(other), vec![], vec![], Status::Done(0))),
        (
            "forged reference in a value",
            out(Value::Null, vec![add(0, NodeTarget::SelfNode, "x", Value::List(vec![node_ref_value(other)]))], vec![], Status::Done(0)),
        ),
    ];
    for (name, output) in attempts {
        let mock = Mock::default();
        mock.parser("p", move |_| output.clone()).parser("q", |_| done(Value::Null));
        let (mut d, a, _b) = two_roots(&mock, &Value::Null);
        assert_eq!(d.load(a).unwrap(), RunState::Failed, "{name}");
        failed_with(&d, a, "scope");
        assert_eq!(d.store.node_count(), 2, "{name}: nothing was added");
    }
}

#[test]
fn rule_03_a_reference_given_in_the_initial_state_may_be_used() {
    let mock = Mock::default();
    mock.parser("p", |inp| {
        let given = match &inp.state {
            Value::NodeRef { id, generation } => NodeRef { id: *id, generation: *generation },
            _ => panic!("state"),
        };
        out(
            inp.state.clone(),
            vec![Op::Overlay { kind: msg::OverlayKind::Supersedes, target: NodeTarget::Node(given), by: NodeTarget::SelfNode, detail: Value::Null }],
            vec![Request::NodeValue { id: 1, node: given }],
            Status::Done(0),
        )
    });
    mock.parser("q", |_| done(Value::Null));
    let other = nref(2, 0);
    let (mut d, a, _b) = two_roots(&mock, &node_ref_value(other));
    assert_eq!(d.load(a).unwrap(), RunState::Done);
    assert_eq!(d.store.overlays().count(), 1);
}

#[test]
fn rule_03_descendants_learned_from_replies_are_in_scope() {
    let mock = Mock::default();
    mock.parser("p", |inp| match inp.replies.first() {
        None => out(Value::Null, vec![], vec![child(1, "c", Value::Null, true, false)], Status::Again),
        Some(r) => {
            let msg::ReplyResult::Child { node, .. } = &r.result else { panic!("reply") };
            out(
                Value::Null,
                vec![Op::Set { node: NodeTarget::Node(*node), path: vec![], value: i(9) }],
                vec![],
                Status::Done(0),
            )
        }
    });
    mock.parser("c", |_| done(Value::Null));
    let (mut d, root) = start(&mock, "p", &Value::Null);
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    let kid = d.store.children(root).unwrap().next().unwrap();
    assert_eq!(d.store.node(kid).unwrap().value, i(9));
}

// ---------- rule 4: no nested loads ----------

#[test]
fn rule_04_a_node_value_request_does_not_load_the_node() {
    let mock = Mock::default();
    mock.parser("p", |inp| {
        if inp.replies.is_empty() {
            let Value::NodeRef { id, generation } = inp.state else { panic!() };
            out(inp.state.clone(), vec![], vec![Request::NodeValue { id: 1, node: NodeRef { id, generation } }], Status::Wait)
        } else {
            done(Value::Null)
        }
    });
    mock.parser("q", |_| out(Value::Null, vec![Op::Set { node: NodeTarget::SelfNode, path: vec![], value: i(42) }], vec![], Status::Done(0)));
    let (mut d, a, b) = two_roots(&mock, &node_ref_value(nref(2, 0)));
    assert_eq!(d.load(a).unwrap(), RunState::Waiting);
    assert_eq!(d.run_state(b), RunState::Idle, "the host, not the plugin, decides when b loads");
    assert_eq!(mock.calls().len(), 1);
    // When the host loads b, a's request is answered and a goes on in the same call.
    assert_eq!(d.load(b).unwrap(), RunState::Done);
    assert_eq!(d.run_state(a), RunState::Done);
    assert_eq!(mock.calls().len(), 3);
}

#[test]
fn rule_04_a_node_asks_for_its_own_and_its_parents_value_without_deadlock() {
    let mock = Mock::default();
    // p: set own value to 7, then ask for its own value, then record the answer as a child.
    mock.parser("p", |inp| match &inp.state {
        Value::Null => out(i(1), vec![Op::Set { node: NodeTarget::SelfNode, path: vec![], value: i(7) }], vec![], Status::Again),
        _ if inp.replies.is_empty() => out(inp.state.clone(), vec![], vec![Request::NodeValue { id: 1, node: inp.node }], Status::Wait),
        _ => {
            let msg::ReplyResult::Value(v) = &inp.replies[0].result else { panic!("not a value") };
            let op = Op::Add { local: 0, parent: NodeTarget::SelfNode, kind: "seen", span: None, value: v.clone() };
            out(inp.state.clone(), vec![op], vec![], Status::Done(0))
        }
    });
    let (mut d, root) = start(&mock, "p", &Value::Null);
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    let kid = d.store.children(root).unwrap().next().unwrap();
    assert_eq!(d.store.node(kid).unwrap().value, i(7));
}

// ---------- rules 5 to 7: order ----------

/// Plugin "shape": a list state is a node with one child per item; an int is a leaf.
fn shape(mock: &Mock) {
    mock.parser("shape", |inp| match &inp.state {
        Value::List(items) => {
            let reqs = items.iter().enumerate().map(|(n, it)| child(n as u64 + 1, "shape", it.clone(), false, false)).collect();
            out(inp.state.clone(), vec![], reqs, Status::Done(0))
        }
        _ => done(inp.state.clone()),
    });
}

fn ints(v: &[i128]) -> Value<'static> {
    Value::List(v.iter().map(|n| i(*n)).collect())
}

fn tree() -> Value<'static> {
    // [[1, 2], [3, [4, 5]], 6]
    Value::List(vec![ints(&[1, 2]), Value::List(vec![i(3), ints(&[4, 5])]), i(6)])
}

fn visit_states(mock: &Mock, d: &TestDriver<impl Policy>) -> Vec<String> {
    mock.calls()
        .iter()
        .map(|c| {
            let r = d.store.node_ref(c.node).unwrap();
            match d.store.thunk(r).unwrap().map(|t| t.init_state) {
                Some(Value::Int(n)) => format!("{n}"),
                Some(Value::List(l)) => format!("L{}", l.len()),
                _ => "?".into(),
            }
        })
        .collect()
}

#[test]
fn rule_05_a_step_commits_before_any_child_it_requested_runs() {
    let mock = Mock::default();
    let seen: Rc<RefCell<Option<Vec<u8>>>> = Rc::default();
    let s = seen.clone();
    mock.parser("p", |_| {
        out(
            Value::Null,
            vec![Op::Set { node: NodeTarget::SelfNode, path: vec![], value: i(7) }],
            vec![Request::Child {
                id: 1,
                parser: "c",
                fixed: msg::FixedSource::Node(nref(1, 0)),
                init_state: Value::Null,
                span: Extent { source: 1, offset: 5, length: 1 },
                required: false,
                want_value: false,
                kind: None,
            }],
            Status::Done(0),
        )
    });
    mock.parser("c", move |inp| {
        if let msg::Fixed::Full { value, .. } = &inp.fixed {
            *s.borrow_mut() = Some(encoded(value));
        }
        done(Value::Null)
    });
    let (mut d, root) = start(&mock, "p", &Value::Null);
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    assert_eq!(*seen.borrow(), Some(encoded(&i(7))), "the child sees what the parent's step committed");
    assert_eq!(mock.calls().iter().map(|c| c.node).collect::<Vec<_>>(), [1, 2]);
}

#[test]
fn rule_06_children_load_depth_first_in_request_order() {
    let mock = Mock::default();
    shape(&mock);
    let (mut d, root) = start(&mock, "shape", &tree());
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    assert_eq!(visit_states(&mock, &d), ["L3", "L2", "1", "2", "L2", "3", "L2", "4", "5", "6"]);
}

#[test]
fn rule_07_children_requested_in_a_done_output_still_load() {
    let mock = Mock::default();
    shape(&mock);
    let (mut d, root) = start(&mock, "shape", &ints(&[1, 2]));
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    assert!(d.store.node(root).unwrap().loaded);
    for k in d.store.children(root).unwrap().collect::<Vec<_>>() {
        assert_eq!(d.run_state(k), RunState::Done);
    }
    assert_eq!(mock.calls().len(), 3);
}

// ---------- rules 8 to 10: thunks, limits, deferral ----------

#[test]
fn rule_08_a_thunk_op_makes_an_unloaded_node_nothing_loads() {
    let mock = Mock::default();
    mock.parser("p", |_| {
        out(
            Value::Null,
            vec![Op::Thunk {
                local: 0,
                parent: NodeTarget::SelfNode,
                parser: "p",
                fixed: msg::FixedSource::Inherit,
                init_state: i(1),
                span: Extent { source: 1, offset: 3, length: 4 },
                required: false,
                kind: None,
            }],
            vec![],
            Status::Done(0),
        )
    });
    let (mut d, root) = start(&mock, "p", &Value::Null);
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    let kid = d.store.children(root).unwrap().next().unwrap();
    assert_eq!(d.run_state(kid), RunState::Idle);
    assert!(!d.store.node(kid).unwrap().loaded);
    assert_eq!(d.store.thunk(kid).unwrap().unwrap().init_state, i(1));
    assert_eq!(mock.calls().len(), 1, "the creating step does not load it");
}

struct Rec(Rc<RefCell<Vec<(usize, bool)>>>, usize);

impl Policy for Rec {
    fn load_child(&mut self, depth: usize, node: &NodeView) -> bool {
        self.0.borrow_mut().push((depth, node.required));
        depth <= self.1
    }
}

#[test]
fn rule_09_a_required_child_loads_whatever_the_policy_says() {
    let mock = Mock::default();
    mock.parser("p", |_| {
        out(
            Value::Null,
            vec![],
            vec![child(1, "c", i(1), false, false), child(2, "c", i(2), true, false), child(3, "c", i(3), false, false)],
            Status::Done(0),
        )
    });
    mock.parser("c", |inp| {
        // A required child's own children are judged by their own flags.
        if inp.state == i(2) { out(Value::Null, vec![], vec![child(1, "c", i(20), false, false)], Status::Done(0)) } else { done(Value::Null) }
    });
    let told = Rc::new(RefCell::new(Vec::new()));
    let (mut d, root) = start_with(&mock, Rec(told.clone(), 0), Config::default(), "p", &Value::Null, &Value::Null, &[0; 100]);
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    let kids: Vec<_> = d.store.children(root).unwrap().collect();
    let states: Vec<_> = kids.iter().map(|k| d.run_state(*k)).collect();
    assert_eq!(states, [RunState::Idle, RunState::Done, RunState::Idle]);
    // The callback is asked when a child's turn comes (depth first): the required child is
    // loaded, and its optional child is judged, before the third child is considered.
    assert_eq!(*told.borrow(), [(1, false), (1, true), (2, false), (1, false)]);
    let grand = d.store.children(kids[1]).unwrap().next().unwrap();
    assert_eq!(d.run_state(grand), RunState::Idle, "its depth is counted: 2 is over the limit");
}

#[test]
fn rule_10_a_skipped_child_loads_later_without_replaying_ancestors_and_answers_want_value() {
    let mock = Mock::default();
    mock.parser("p", |inp| match inp.replies.first() {
        None => out(Value::Null, vec![], vec![child(1, "c", Value::Null, false, true)], Status::Wait),
        Some(r) => {
            let msg::ReplyResult::Child { value, .. } = &r.result else { panic!("reply") };
            assert_eq!(*value, Some(i(42)));
            done(i(1))
        }
    });
    mock.parser("c", |_| out(Value::Null, vec![Op::Set { node: NodeTarget::SelfNode, path: vec![], value: i(42) }], vec![], Status::Done(0)));
    let (mut d, root) = start_with(&mock, MaxDepth(0), Config::default(), "p", &Value::Null, &Value::Null, &[0; 100]);
    assert_eq!(d.load(root).unwrap(), RunState::Waiting, "the skipped child cannot answer yet");
    let kid = d.store.children(root).unwrap().next().unwrap();
    assert_eq!(d.run_state(kid), RunState::Idle);
    assert_eq!(d.load(kid).unwrap(), RunState::Done);
    assert_eq!(d.run_state(root), RunState::Done, "the answer woke the waiting parent");
    let per_node: Vec<_> = mock.calls().iter().map(|c| c.node).collect();
    assert_eq!(per_node, [1, 2, 1], "the parent ran twice, the child once: nothing replayed");
}

// ---------- rules 11 to 13: budget and determinism ----------

#[test]
fn rule_11_more_ops_than_the_budget_is_invalid_and_commits_nothing() {
    let mock = Mock::default();
    mock.parser("p", |_| {
        out(Value::Null, (0..3).map(|n| add(n, NodeTarget::SelfNode, "x", i(n as i128))).collect(), vec![], Status::Done(0))
    });
    let cfg = Config { budget: msg::Budget { substeps: 1, ops: 2, bytes: 100 }, ..Config::default() };
    let (mut d, root) = start_with(&mock, Unlimited, cfg, "p", &Value::Null, &Value::Null, &[0; 10]);
    assert_eq!(d.load(root).unwrap(), RunState::Failed);
    failed_with(&d, root, "limit");
    assert_eq!(d.store.node_count(), 1);
    assert_eq!(mock.calls()[0].budget, cfg.budget, "the step is told its budget");
}

#[test]
fn rule_11_windows_over_the_byte_budget_fail_the_node() {
    let plugin = |mock: &Mock| {
        mock.parser("p", |inp| {
            if inp.windows.is_empty() {
                out(Value::Null, vec![], vec![Request::Bytes { id: 1, ranges: vec![Extent { source: 1, offset: 0, length: 8 }] }], Status::Wait)
            } else {
                done(Value::Null)
            }
        });
    };
    let cfg = Config { budget: msg::Budget { substeps: 1, ops: 10, bytes: 4 }, ..Config::default() };
    // The host cuts the windows it delivers itself to the budget: a short window is a valid step.
    let mock = Mock::default();
    plugin(&mock);
    let (mut d, root) = start_with(&mock, Unlimited, cfg, "p", &Value::Null, &Value::Null, &[0; 10]);
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    assert_eq!(msg::Input::decode(&mock.calls()[1].input, &Limits::DEFAULT).unwrap().windows[0].data.len(), 4);

    // A window handed over by hand (the end is pending, so the host does not answer) that is
    // over the budget makes the step invalid: nothing commits and the node fails with `limit`.
    let mock = Mock::default();
    plugin(&mock);
    let (mut d, root) = start_with(&mock, Unlimited, cfg, "p", &Value::Null, &Value::Null, &[0; 10]);
    d.store.source_set_end(1, EndState::Pending(2)).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Waiting);
    d.provide(root, Answer::Window { request: 1, range: Extent { source: 1, offset: 0, length: 8 }, data: vec![0; 8] }).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Failed);
    failed_with(&d, root, "limit");
}

#[test]
fn rule_11a_a_step_given_the_same_that_adds_nothing_fails() {
    // Asks for the same bytes again and again, adding nothing: stopped at its third step, the second time it is given the
    // same, with nothing of that step committed.
    let mock = Mock::default();
    mock.parser("p", |_| out(Value::Null, vec![], vec![Request::Bytes { id: 1, ranges: vec![Extent { source: 1, offset: 0, length: 8 }] }], Status::Wait));
    let (mut d, root) = start_with(&mock, Unlimited, Config::default(), "p", &Value::Null, &Value::Null, &[0; 10]);
    assert_eq!(d.load(root).unwrap(), RunState::Failed);
    failed_with(&d, root, "limit");
    assert_eq!(mock.calls().len(), 3);

    // Given the same each time but adding a node each time: that is progress, and it ends when the plugin does.
    let mock = Mock::default();
    let mut n = 0;
    mock.parser("q", move |_| {
        n += 1;
        let status = if n == 5 { Status::Done(0) } else { Status::Again };
        out(Value::Null, vec![add(0, NodeTarget::SelfNode, "x", i(n))], vec![], status)
    });
    let (mut d, root) = start_with(&mock, Unlimited, Config::default(), "q", &Value::Null, &Value::Null, &[0; 10]);
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    assert_eq!(mock.calls().len(), 5);
}

/// With a live state, which may change unseen: many such steps, but not many with much in them.
#[test]
fn rule_11a_a_live_parser_is_not_given_the_same_for_ever() {
    // Three calls are not counted: the first is given nothing, the second is the first with these bytes, and the last saves the state.
    for (stuck_bytes, steps) in [(80, 14), (87, 14), (88, 15), (u64::MAX, 100_003)] {
        let mock = Mock::default();
        let ask = || vec![Request::Bytes { id: 1, ranges: vec![Extent { source: 1, offset: 0, length: 8 }] }];
        counter(&mock, move |_, _| Some(live(vec![], ask(), Status::Wait)));
        let (mut d, root) = start_with(&mock, Unlimited, Config { stuck_bytes, ..Config::default() }, "count", &Value::Null, &i(0), &[0; 10]);
        assert_eq!(d.load(root).unwrap(), RunState::Failed);
        failed_with(&d, root, "limit");
        assert_eq!(mock.calls().len(), steps, "{stuck_bytes}");
    }
    assert_eq!(Config::default().stuck_bytes, 1 << 32);
}

/// A plugin that adds `n` leaves `substeps` at a time.
fn generator(mock: &Mock, n: i128) {
    mock.parser("gen", move |inp| {
        let at = match inp.state {
            Value::Int(k) => k,
            _ => 0,
        };
        let take = (inp.budget.substeps as i128).min(n - at);
        let ops = (0..take).map(|k| add(k as u64, NodeTarget::SelfNode, "leaf", i(at + k))).collect();
        let status = if at + take >= n { Status::Done(0) } else { Status::Again };
        out(i(at + take), ops, vec![], status)
    });
}

#[test]
fn rule_12_budget_one_and_large_budgets_give_the_same_store() {
    let run = |substeps| {
        let mock = Mock::default();
        generator(&mock, 20);
        let cfg = Config { budget: msg::Budget { substeps, ops: 100, bytes: 100 }, ..Config::default() };
        let (mut d, root) = start_with(&mock, Unlimited, cfg, "gen", &Value::Null, &Value::Null, &[0; 10]);
        assert_eq!(d.load(root).unwrap(), RunState::Done);
        (mock.calls().len(), d.store.dump())
    };
    let (steps_one, one) = run(1);
    let (steps_big, big) = run(1000);
    assert_eq!(steps_one, 20);
    assert_eq!(steps_big, 1);
    assert_eq!(one, big, "intermediate step boundaries differ, the facts do not");
}

#[test]
fn rule_13_equal_fixed_state_and_input_give_identical_runs() {
    let run = || {
        let mock = Mock::default();
        shape(&mock);
        let (mut d, root) = start(&mock, "shape", &tree());
        d.load(root).unwrap();
        (d.store.dump(), mock.calls().into_iter().map(|c| c.input).collect::<Vec<_>>())
    };
    assert_eq!(run(), run());
}

// ---------- rules 14 to 17: fixed state ----------

#[test]
fn rule_14_parser_identity_is_plugin_version_and_fixed_digest() {
    let mock = Mock::default();
    mock.parser("p", |_| done(Value::Null));
    let fixed = Value::Map(vec![(t("order"), t("le"))]);
    let (mut d, root) = start_with(&mock, Unlimited, Config::default(), "p", &fixed, &Value::Null, &[0; 10]);
    d.load(root).unwrap();
    let id = d.store.node(root).unwrap().parser;
    assert_eq!((id.id, id.version), ("p", "1"));
    assert_eq!(id.fixed, fixed_digest(&fixed));
    assert_eq!(d.store.fixed_get(&id.fixed), Some(fixed));
}

#[test]
fn rule_15_full_fixed_state_first_then_digest_and_contexts_are_reused_per_digest() {
    let mock = Mock::default();
    mock.parser("p", |inp| {
        let mut reqs = vec![];
        if let Value::Int(0) = inp.state {
            // Two children with the same fixed state, one with another.
            for (id, v) in [(1, 1), (2, 1), (3, 2)] {
                reqs.push(Request::Child {
                    id,
                    parser: "q",
                    fixed: msg::FixedSource::Value(i(v)),
                    init_state: Value::Null,
                    span: Extent { source: 1, offset: id, length: 1 },
                    required: false,
                    want_value: false,
                    kind: None,
                });
            }
        }
        out(i(1), vec![], reqs, if matches!(inp.state, Value::Int(0)) { Status::Again } else { Status::Done(0) })
    });
    mock.parser("q", |_| done(Value::Null));
    let (mut d, root) = start(&mock, "p", &i(0));
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    let fulls: Vec<(u64, bool)> = mock.calls().iter().map(|c| (c.node, c.full)).collect();
    // root: full then digest; q with fixed 1: full then (second node, same digest) digest; q with fixed 2: full.
    assert_eq!(fulls, [(1, true), (2, true), (3, false), (4, true), (1, false)]);
    assert_eq!(mock.contexts("q"), 2);
    let calls = mock.calls();
    let second = msg::Input::decode(&calls[1].input, &Limits::DEFAULT).unwrap();
    let msg::Fixed::Full { digest, value } = &second.fixed else { panic!() };
    assert_eq!(*digest, &fixed_digest(value)[..], "the delivered digest is the digest of the delivered value");
}

#[test]
fn rule_16_child_fixed_state_sources() {
    let mock = Mock::default();
    let seen: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let s = seen.clone();
    let doc: Vec<u8> = (0u8..20).collect();
    mock.parser("p", |inp| {
        if matches!(inp.state, Value::Int(0)) {
            let mk = |id: u64, fixed: msg::FixedSource<'static>| Request::Child {
                id,
                parser: "q",
                fixed,
                init_state: Value::Null,
                span: Extent { source: 1, offset: id, length: 1 },
                required: false,
                want_value: false,
                kind: None,
            };
            out(
                i(1),
                vec![],
                vec![
                    mk(1, msg::FixedSource::Empty),
                    mk(2, msg::FixedSource::Value(t("v"))),
                    mk(3, msg::FixedSource::Span(Extent { source: 1, offset: 4, length: 3 })),
                    mk(4, msg::FixedSource::Node(NodeRef { id: 1, generation: 0 })),
                    mk(5, msg::FixedSource::Value(t("v"))),
                ],
                Status::Done(0),
            )
        } else {
            done(inp.state.clone())
        }
    });
    mock.parser("q", move |inp| {
        if let msg::Fixed::Full { value, .. } = &inp.fixed {
            s.borrow_mut().push(encoded(value));
        }
        done(Value::Null)
    });
    let (mut d, root) = start_with(&mock, Unlimited, Config::default(), "p", &Value::Null, &i(0), &doc);
    // `["node", root]` delivers the root's value.
    d.store.set_value(root, &[], &i(77)).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    // First steps in order: null, "v", the span's bytes as a byte string, the node's value. The
    // fifth child has the same fixed state as the second, so its context is reused: no full delivery.
    let want: Vec<Vec<u8>> = [Value::Null, t("v"), Value::Bytes(&[4, 5, 6]), i(77)].iter().map(encoded).collect();
    assert_eq!(*seen.borrow(), want);
    // Each delivered fixed state is stored once: "v" twice gives one row.
    let rows: Vec<_> = d.store.fixed_states().map(|(_, v)| v).collect();
    assert_eq!(rows.iter().filter(|v| **v == t("v")).count(), 1);
    assert_eq!(rows.len(), 3, "v, the span bytes and the node value; null is implicit");
}

#[test]
fn rule_16_inherit_is_only_for_the_same_parser() {
    let mock = Mock::default();
    let inherit = |parser: &'static str, init: i128| {
        out(
            Value::Null,
            vec![],
            vec![Request::Child {
                id: 1,
                parser,
                fixed: msg::FixedSource::Inherit,
                init_state: i(init),
                span: Extent { source: 1, offset: 0, length: 1 },
                required: false,
                want_value: false,
                kind: None,
            }],
            Status::Done(0),
        )
    };
    mock.parser("p", move |inp| match inp.state {
        Value::Int(1) => inherit("q", 0),
        Value::Int(2) => inherit("p", 3),
        _ => done(Value::Null),
    });
    mock.parser("q", |_| done(Value::Null));
    let fixed = t("shared");
    let (mut d, bad) = start_with(&mock, Unlimited, Config::default(), "p", &fixed, &i(1), &[0; 10]);
    assert_eq!(d.load(bad).unwrap(), RunState::Failed);
    failed_with(&d, bad, "scope");
    let (mut d, ok) = start_with(&mock, Unlimited, Config::default(), "p", &fixed, &i(2), &[0; 10]);
    assert_eq!(d.load(ok).unwrap(), RunState::Done);
    let kid = d.store.children(ok).unwrap().next().unwrap();
    assert_eq!(d.store.node(kid).unwrap().parser, d.store.node(ok).unwrap().parser, "the child has the parent's fixed state");
}

#[test]
fn rule_17_context_reuse_does_not_change_the_result() {
    let run = |reuse| {
        let mock = Mock::default();
        shape(&mock);
        let cfg = Config { reuse_contexts: reuse, ..Config::default() };
        let (mut d, root) = start_with(&mock, Unlimited, cfg, "shape", &Value::Null, &tree(), &[0; 100]);
        d.load(root).unwrap();
        let fresh = mock.calls().iter().filter(|c| c.full).count();
        (d.store.dump(), fresh)
    };
    let (reused, reused_full) = run(true);
    let (fresh, fresh_full) = run(false);
    assert_eq!(reused, fresh);
    assert_eq!(reused_full, 1);
    assert_eq!(fresh_full, 10, "a fresh context every step");
}

// ---------- rules 18 and 19: status ----------

#[test]
fn rule_18_again_wait_done_and_failed() {
    // again: commit and run again.
    let mock = Mock::default();
    mock.parser("p", |inp| {
        let n = if let Value::Int(n) = inp.state { n } else { 0 };
        if n < 3 { out(i(n + 1), vec![add(n as u64, NodeTarget::SelfNode, "x", i(n))], vec![], Status::Again) } else { done(i(n)) }
    });
    let (mut d, root) = start(&mock, "p", &i(0));
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    assert_eq!(mock.calls().len(), 4);
    assert_eq!(d.store.children(root).unwrap().count(), 3);

    // done(consumed) shortens the span and marks the node loaded.
    let mock = Mock::default();
    mock.parser("p", |_| out(Value::Null, vec![], vec![], Status::Done(30)));
    let (mut d, root) = start(&mock, "p", &Value::Null);
    d.load(root).unwrap();
    let v = d.store.node(root).unwrap();
    assert_eq!((v.span.unwrap().length, v.loaded), (30, true));

    // consumed beyond the span is invalid.
    let mock = Mock::default();
    mock.parser("p", |_| out(Value::Null, vec![], vec![], Status::Done(101)));
    let (mut d, root) = start(&mock, "p", &Value::Null);
    assert_eq!(d.load(root).unwrap(), RunState::Failed);
    failed_with(&d, root, "internal");

    // failed: ops and state are committed, the error is recorded, the node is marked failed,
    // non-child requests are dropped and a requested child is stored as a thunk, not loaded.
    let mock = Mock::default();
    mock.parser("p", |_| {
        out(
            i(5),
            vec![add(0, NodeTarget::SelfNode, "partial", i(1))],
            vec![skip(1), child(2, "p", Value::Null, true, false)],
            Status::Failed(msg::StepError { code: ErrorCode::Malformed, message: "bad header" }),
        )
    });
    let (mut d, root) = start(&mock, "p", &Value::Null);
    assert_eq!(d.load(root).unwrap(), RunState::Failed);
    let v = d.store.node(root).unwrap();
    assert_eq!((v.state, v.failed, v.loaded), (i(5), true, false));
    assert_eq!(d.store.errors(root).unwrap()[0].1.message, "bad header");
    let kids: Vec<_> = d.store.children(root).unwrap().collect();
    assert_eq!(kids.len(), 2, "the added node and the child thunk");
    assert_eq!(d.run_state(kids[1]), RunState::Idle);
    let req_names: Vec<_> = d.store.requests(root).unwrap().iter().map(|(id, _)| *id).collect();
    assert_eq!(req_names, [2], "only the child request remains");
    assert_eq!(mock.calls().len(), 1);
}

#[test]
fn rule_19_a_failed_child_does_not_fail_the_parent() {
    let mock = Mock::default();
    let replies: Rc<RefCell<Vec<String>>> = Rc::default();
    let r = replies.clone();
    mock.parser("p", move |inp| {
        if inp.replies.is_empty() && matches!(inp.state, Value::Null) {
            out(i(1), vec![], vec![child(1, "bad", Value::Null, true, true), child(2, "bad", Value::Null, true, false), child(3, "good", Value::Null, true, true)], Status::Again)
        } else {
            for rep in &inp.replies {
                r.borrow_mut().push(match &rep.result {
                    msg::ReplyResult::Error(e) => format!("{}:error:{}", rep.id, e.code.name()),
                    msg::ReplyResult::Child { value, .. } => format!("{}:child:{:?}", rep.id, value),
                    _ => "other".into(),
                });
            }
            done(Value::Null)
        }
    });
    mock.parser("bad", |_| out(Value::Null, vec![], vec![], Status::Failed(msg::StepError { code: ErrorCode::Unsupported, message: "no" })));
    mock.parser("good", |_| out(Value::Null, vec![Op::Set { node: NodeTarget::SelfNode, path: vec![], value: i(5) }], vec![], Status::Done(0)));
    let (mut d, root) = start(&mock, "p", &Value::Null);
    assert_eq!(d.load(root).unwrap(), RunState::Done, "required or not, a failed child leaves the parent alone");
    // Child 1 asked for the value: it gets the error. Child 2 did not: the parent is not told.
    assert_eq!(*replies.borrow(), ["1:error:unsupported", "3:child:Some(Int(5))"]);
    let kids: Vec<_> = d.store.children(root).unwrap().collect();
    assert_eq!(kids.iter().map(|k| d.run_state(*k)).collect::<Vec<_>>(), [RunState::Failed, RunState::Failed, RunState::Done]);
    assert!(d.store.requests(root).unwrap().is_empty());
}

/// Candidates of a hunt: ranges that cross, lie inside another, or are the same. Each is a node of its own that loads alone, a
/// failed one leaves the others alone, and the dump keeps them all.
#[test]
fn siblings_may_overlap() {
    const SPANS: [(u64, u64); 5] = [(0, 60), (30, 60), (40, 10), (30, 60), (90, 30)]; // the last claims more than is there
    let mock = Mock::default();
    mock.parser("hunt", |_| {
        let ops = SPANS.iter().enumerate().map(|(n, &(offset, length))| Op::Thunk {
            local: n as u64,
            parent: NodeTarget::SelfNode,
            parser: "part",
            fixed: msg::FixedSource::Empty,
            init_state: i(n as i128),
            span: Extent { source: 1, offset, length },
            required: false,
            kind: Some("candidate"),
        });
        out(Value::Null, ops.collect(), vec![], Status::Done(100))
    });
    mock.parser("part", |inp| {
        if inp.state == Value::Int(1) {
            return out(Value::Null, vec![], vec![], Status::Failed(msg::StepError { code: ErrorCode::Malformed, message: "no" }));
        }
        match inp.windows.first() {
            Some(w) => out(Value::Null, vec![Op::Set { node: NodeTarget::SelfNode, path: vec![], value: Value::Bytes(w.data) }], vec![], Status::Done(4)),
            None => {
                let first = Extent { source: 1, offset: inp.span.offset, length: 4 };
                out(inp.state.clone(), vec![], vec![Request::Bytes { id: 1, ranges: vec![first] }], Status::Wait)
            }
        }
    });
    let doc: Vec<u8> = (0..100).collect();
    let (mut d, root) = start_with(&mock, Unlimited, Config::default(), "hunt", &Value::Null, &Value::Null, &doc);
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    let kids: Vec<_> = d.store.children(root).unwrap().collect();
    let cut = |d: &TestDriver<Unlimited>| kids.iter().map(|k| d.store.node(*k).unwrap().truncated).collect::<Vec<_>>();
    assert_eq!(cut(&d), [false, false, false, false, true]);
    for k in kids.iter().rev() {
        d.load(*k).unwrap();
    }
    let states: Vec<_> = kids.iter().map(|k| d.run_state(*k)).collect();
    assert_eq!(states, [RunState::Done, RunState::Failed, RunState::Done, RunState::Done, RunState::Done]);
    for (n, k) in kids.iter().enumerate() {
        let v = d.store.node(*k).unwrap();
        let at = SPANS[n].0 as usize;
        assert_eq!(v.value, if n == 1 { Value::Null } else { Value::Bytes(&doc[at..at + 4]) });
    }
    assert!(!cut(&d)[4], "it said that it ends earlier");
    assert!(!d.store.node(root).unwrap().failed);
    let dump = d.store.dump();
    assert_eq!(Store::import(&dump).unwrap().dump(), dump);
}

// ---------- rule 20: the pparse-1 load-order oracle ----------

/// The toy script parser of pparse-1's tests (toy_script_parser.py) as a v1 plugin. `(..)` queues
/// a child, `{..}` a required child, `[..]` leaves an unloaded child (a thunk op), `;` is
/// `again`, `^` and `.` are `done`, `!` is `done` with the queue left as thunks, `#` fails with
/// "unsupported" and `?` returns output the host must reject.
fn script(mock: &Mock, doc: &'static [u8]) {
    mock.parser("script", move |inp| {
        let end = (inp.span.offset + inp.span.length) as usize;
        let mut pos = match inp.state {
            Value::Int(n) => n as usize,
            _ => inp.span.offset as usize,
        };
        let consumed = |pos: usize| (pos - inp.span.offset as usize) as u64;
        let mut requests: Vec<(u64, Request<'static>)> = Vec::new();
        let mut ops: Vec<Op<'static>> = Vec::new();
        let sub = |at: usize, close: usize| Extent { source: 1, offset: at as u64 + 1, length: (close - at - 1) as u64 };
        let thunk = |local: u64, span: Extent, required: bool| Op::Thunk {
            local,
            parent: NodeTarget::SelfNode,
            parser: "script",
            fixed: msg::FixedSource::Empty,
            init_state: Value::Null,
            span,
            required,
            kind: None,
        };
        loop {
            if pos >= end {
                return out(Value::Null, ops, requests.into_iter().map(|r| r.1).collect(), Status::Done(consumed(pos)));
            }
            let c = doc[pos];
            match c {
                b'(' | b'{' | b'[' => {
                    let close = {
                        let mut depth = 0;
                        let mut k = pos;
                        loop {
                            match doc[k] {
                                b'(' | b'{' | b'[' => depth += 1,
                                b')' | b'}' | b']' => {
                                    depth -= 1;
                                    if depth == 0 {
                                        break k;
                                    }
                                }
                                _ => {}
                            }
                            k += 1;
                        }
                    };
                    let span = sub(pos, close);
                    if c == b'[' {
                        ops.push(thunk(pos as u64, span, false));
                    } else {
                        requests.push((
                            pos as u64,
                            Request::Child { id: pos as u64 + 1, parser: "script", fixed: msg::FixedSource::Empty, init_state: Value::Null, span, required: c == b'{', want_value: false, kind: None },
                        ));
                    }
                    pos = close + 1;
                }
                b';' => {
                    return out(i(pos as i128 + 1), ops, requests.into_iter().map(|r| r.1).collect(), Status::Again);
                }
                b'^' | b'.' => return out(Value::Null, ops, requests.into_iter().map(|r| r.1).collect(), Status::Done(consumed(pos + 1))),
                b'!' => {
                    // The queue stays unloaded: each queued child becomes a thunk.
                    for (at, r) in requests.drain(..) {
                        let Request::Child { span, required, .. } = r else { unreachable!() };
                        ops.push(thunk(at, span, required));
                    }
                    return out(Value::Null, ops, vec![], Status::Done(consumed(pos + 1)));
                }
                b'#' => {
                    return out(Value::Null, vec![], vec![], Status::Failed(msg::StepError { code: ErrorCode::Unsupported, message: "script said so" }));
                }
                b'?' => return Some(vec![0xff]),
                _ => pos += 1,
            }
        }
    });
}

fn run_script(doc: &'static [u8], policy: impl Policy) -> (Mock, TestDriver<impl Policy>, NodeRef) {
    let mock = Mock::default();
    script(&mock, doc);
    let (mut d, root) = start_with(&mock, policy, Config::default(), "script", &Value::Null, &Value::Null, doc);
    d.load(root).unwrap();
    (mock, d, root)
}

#[test]
fn rule_20_a_step_finishes_before_any_child_it_queued_runs() {
    let (mock, d, root) = run_script(b"ab(c)(d)(e);f.", Unlimited);
    assert_eq!(mock.visits(), [0, 3, 6, 9, 0]);
    assert_eq!(d.run_state(root), RunState::Done);
}

#[test]
fn rule_20_a_child_and_all_under_it_finish_before_its_next_sibling() {
    let (mock, _, _) = run_script(b"a(b(c)(d(e);f)g)(h);i(j(k));l.", Unlimited);
    assert_eq!(mock.visits(), [0, 2, 4, 7, 9, 7, 17, 0, 22, 24, 0]);
}

#[test]
fn rule_20_children_queued_by_the_last_step_still_load() {
    let (mock, _, _) = run_script(b"a(b(c;d)e)^(f).", Unlimited);
    assert_eq!(mock.visits(), [0, 2, 4, 4]);
    let (mock, _, _) = run_script(b"a(b(c)^d(e))f.", Unlimited);
    assert_eq!(mock.visits(), [0, 2, 4]);
}

#[test]
fn rule_20_end_of_node_leaves_queued_children_unloaded() {
    let (mock, d, root) = run_script(b"a(b;c)!d.", Unlimited);
    assert_eq!(mock.visits(), [0]);
    assert_eq!(d.run_state(root), RunState::Done);
    let kid = d.store.children(root).unwrap().next().unwrap();
    assert_eq!(d.run_state(kid), RunState::Idle);
    assert_eq!(d.store.thunk(kid).unwrap().unwrap().span.offset, 2);
}

#[test]
fn rule_20_unqueued_children_stay_unloaded() {
    let (mock, d, root) = run_script(b"a[b(c)]d(e[f]);g[h].", Unlimited);
    assert_eq!(mock.visits(), [0, 9, 0]);
    let spans: Vec<u64> = d.store.children(root).unwrap().map(|k| d.store.node(k).unwrap().span.unwrap().offset).collect();
    assert_eq!(spans, [2, 9, 17]);
}

#[test]
fn rule_20_a_limit_skips_optional_children_but_not_required_ones() {
    let (mock, d, root) = run_script(b"a{b}(c).", MaxDepth(0));
    assert_eq!(mock.visits(), [0, 2]);
    let kids: Vec<_> = d.store.children(root).unwrap().collect();
    assert_eq!(d.run_state(kids[0]), RunState::Done);
    assert_eq!(d.run_state(kids[1]), RunState::Idle);
    // Loading what was skipped afterwards gives the tree an unlimited load gives.
    let (_, full, froot) = run_script(b"a{b}(c).", Unlimited);
    assert_eq!(full.store.children(froot).unwrap().count(), 2);
}

#[test]
fn rule_20_a_failing_or_invalid_child_leaves_its_parent_alone() {
    let (mock, d, root) = run_script(b"a(b#c)d.", Unlimited);
    assert_eq!(mock.visits(), [0, 2]);
    assert_eq!(d.run_state(root), RunState::Done);
    let kid = d.store.children(root).unwrap().next().unwrap();
    failed_with(&d, kid, "unsupported");
    let (_, d, root) = run_script(b"a(b?c)d.", Unlimited);
    assert_eq!(d.run_state(root), RunState::Done);
    let kid = d.store.children(root).unwrap().next().unwrap();
    failed_with(&d, kid, "internal");
}

// ---------- rules 45 to 50: live state and open nodes ----------

fn live(ops: Vec<Op>, requests: Vec<Request>, status: Status) -> Option<Vec<u8>> {
    let mut b = Vec::new();
    msg::Output { live: true, state: Value::Null, ops, requests, status }.encode(&mut b);
    Some(b)
}

/// A parser that keeps a count in its context, adds a node per step and ends at 5. `special` may
/// answer a step instead, given the count.
fn counter(mock: &Mock, mut special: impl FnMut(i128, &msg::Input) -> Option<Option<Vec<u8>>> + 'static) {
    let mut held: BTreeMap<u64, i128> = BTreeMap::new();
    mock.parser("count", move |inp| {
        let n = if inp.live {
            assert_eq!(inp.state, Value::Null, "a live input has no state");
            held.remove(&inp.node.id).expect("the state the last step kept")
        } else {
            match inp.state {
                Value::Int(n) => n,
                _ => panic!("state"),
            }
        };
        if inp.save {
            assert!(inp.live && inp.windows.is_empty() && inp.replies.is_empty());
            return out(i(n), vec![], vec![], Status::Again);
        }
        if let Some(o) = special(n, inp) {
            if o.as_ref().is_some_and(|b| msg::Output::decode(b, &Limits::DEFAULT).unwrap().live) {
                held.insert(inp.node.id, n + 1);
            }
            return o;
        }
        if n == 5 {
            return done(Value::Null);
        }
        held.insert(inp.node.id, n + 1);
        live(vec![add(0, NodeTarget::SelfNode, "n", i(n))], vec![], Status::Again)
    });
}

fn counted(d: &TestDriver<Unlimited>, root: NodeRef) -> Vec<Value<'_>> {
    d.store.children(root).unwrap().map(|c| d.store.node(c).unwrap().value).collect()
}

fn saves(mock: &Mock) -> usize {
    mock.calls().iter().filter(|c| msg::Input::decode(&c.input, &Limits::DEFAULT).unwrap().save).count()
}

#[test]
fn rule_45_live_state_stays_in_the_context() {
    let run = |reuse| {
        let mock = Mock::default();
        counter(&mock, |_, _| None);
        let cfg = Config { reuse_contexts: reuse, ..Config::default() };
        let (mut d, root) = start_with(&mock, Unlimited, cfg, "count", &Value::Null, &i(0), &[0; 100]);
        assert_eq!(d.load(root).unwrap(), RunState::Done);
        assert_eq!(counted(&d, root), [i(0), i(1), i(2), i(3), i(4)]);
        (d.store.dump(), saves(&mock), mock.contexts("count"))
    };
    let (dump, saved, contexts) = run(true);
    assert_eq!((saved, contexts), (0, 1), "nothing is saved between steps");
    let (fresh, saved, contexts) = run(false);
    assert_eq!((saved, contexts), (5, 6), "a host with fresh contexts saves after every live step");
    assert_eq!(dump, fresh);
}

#[test]
fn rule_45_a_live_output_has_no_state_and_no_end() {
    for (name, state, status) in [("state", i(1), Status::Again), ("done", Value::Null, Status::Done(0))] {
        let mock = Mock::default();
        mock.parser("p", move |inp| {
            if inp.save {
                return out(Value::Null, vec![], vec![], Status::Again);
            }
            let mut b = Vec::new();
            msg::Output { live: true, state: state.clone(), ops: vec![], requests: vec![], status: status.clone() }.encode(&mut b);
            Some(b)
        });
        let (mut d, root) = start(&mock, "p", &Value::Null);
        assert_eq!(d.load(root).unwrap(), RunState::Failed, "{name}");
        failed_with(&d, root, "internal");
        assert_eq!(saves(&mock), 1, "{name}: the plugin is told to forget the state");
    }
}

#[test]
fn rule_46_a_node_that_waits_is_saved_and_goes_on_from_there() {
    let mock = Mock::default();
    counter(&mock, |n, inp| {
        let ask = Request::Bytes { id: 1, ranges: vec![Extent { source: 1, offset: 0, length: 4 }] };
        (n == 2 && inp.windows.is_empty()).then(|| live(vec![add(0, NodeTarget::SelfNode, "n", i(2))], vec![ask], Status::Wait))
    });
    let (mut d, root) = start(&mock, "count", &i(0));
    d.store.source_set_end(1, EndState::Pending(0)).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Waiting);
    assert_eq!(saves(&mock), 1);
    assert_eq!(d.store.node(root).unwrap().state, i(3), "the state is in the store while the node waits");
    d.store.source_set_end(1, EndState::Final(100)).unwrap();
    d.source_changed(1);
    d.resume().unwrap();
    assert_eq!(d.run_state(root), RunState::Done);
    assert_eq!(counted(&d, root), [i(0), i(1), i(2), i(3), i(4)]);
    let resumed = mock.calls().iter().map(|c| msg::Input::decode(&c.input, &Limits::DEFAULT).unwrap().live).collect::<Vec<_>>();
    assert_eq!(resumed, [false, true, true, true, false, true, true]);
}

#[test]
fn rule_47_a_trap_with_live_state_starts_the_node_again_once() {
    for (traps, end) in [(1, RunState::Done), (2, RunState::Failed)] {
        let mock = Mock::default();
        let mut left = traps;
        counter(&mock, move |n, _| {
            (n == 3 && left > 0).then(|| {
                left -= 1;
                None
            })
        });
        let (mut d, root) = start(&mock, "count", &i(0));
        assert_eq!(d.load(root).unwrap(), end);
        assert_eq!(mock.contexts("count"), 2);
        if end == RunState::Done {
            assert_eq!(counted(&d, root), [i(0), i(1), i(2), i(3), i(4)], "nothing twice");
        } else {
            failed_with(&d, root, "internal");
            assert_eq!(counted(&d, root), [i(0), i(1), i(2)], "what was read stays");
        }
    }
}

#[test]
fn rule_48_references_stay_given_while_the_state_is_live() {
    let mock = Mock::default();
    // The node's initial state names the other root; a step without live state could not use it later.
    let mut target = None;
    let mut step = 0;
    mock.parser("p", move |inp| {
        if inp.save {
            return out(Value::Null, vec![], vec![], Status::Again);
        }
        step += 1;
        match step {
            1 => live(vec![], vec![Request::NodeValue { id: 1, node: nref(1, 0) }], Status::Wait),
            2 => {
                let msg::ReplyResult::Value(Value::NodeRef { id, generation }) = inp.replies[0].result else { panic!("reply") };
                target = Some(nref(id, generation));
                live(vec![], vec![], Status::Again)
            }
            3 => live(vec![], vec![Request::NodeValue { id: 2, node: target.unwrap() }], Status::Wait),
            _ => done(Value::Null),
        }
    });
    let mut store = Store::new();
    store.source_add("file:///t", SourceKind::File, EndState::Final(100));
    let who = ParserIdentity { id: "x", version: "1", fixed: null_digest() };
    let holder = store.node_add(None, "holder", None, &who, &Value::Null).unwrap();
    let other = store.node_add(None, "other", None, &who, &i(7)).unwrap();
    store.set_value(holder, &[], &node_ref_value(other)).unwrap();
    let mut d = Driver::new(store, mock.clone(), Mem(vec![0; 100]), Unlimited, Config::default());
    let root = d.add_root("p", &Value::Null, &node_ref_value(holder), Extent { source: 1, offset: 0, length: 100 }).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Done, "{:?}", d.store.errors(root));
}

fn boxed(local: u64, parent: NodeTarget) -> Op<'static> {
    Op::Add { local, parent, kind: "box", span: Some(Extent { source: 1, offset: 10, length: 50 }), value: Value::Null }
}

#[test]
fn rule_49_later_steps_fill_and_close_an_open_node() {
    let me = NodeTarget::SelfNode;
    let l = NodeTarget::Local;
    let mock = Mock::default();
    mock.parser("p", move |inp| match inp.state {
        Value::Int(0) => out(i(1), vec![boxed(0, me), Op::Open { local: 0 }, boxed(1, l(0)), Op::Open { local: 1 }], vec![], Status::Again),
        Value::Int(1) => {
            let ops = vec![Op::At { local: 5, parent: me, ordinal: 0 }, Op::At { local: 6, parent: l(5), ordinal: 0 }, add(7, l(6), "leaf", i(1)), Op::Close { node: l(6), length: 20 }];
            out(i(2), ops, vec![], Status::Again)
        }
        _ => out(i(3), vec![Op::At { local: 0, parent: me, ordinal: 0 }, add(1, l(0), "leaf", i(2)), Op::Close { node: l(0), length: 30 }], vec![], Status::Done(100)),
    });
    let (mut d, root) = start(&mock, "p", &i(0));
    assert_eq!(d.load(root).unwrap(), RunState::Done, "{:?}", d.store.errors(root));
    let outer = d.store.lookup(root, &[0]).unwrap().unwrap();
    let inner = d.store.lookup(root, &[0, 0]).unwrap().unwrap();
    for (n, length) in [(outer, 30), (inner, 20)] {
        let v = d.store.node(n).unwrap();
        assert!(v.loaded && !v.failed);
        assert_eq!(v.span, Some(Extent { source: 1, offset: 10, length }));
    }
    assert_eq!(d.store.node(d.store.lookup(root, &[0, 0, 0]).unwrap().unwrap()).unwrap().value, i(1));
    assert_eq!(d.store.node(d.store.lookup(root, &[0, 1]).unwrap().unwrap()).unwrap().value, i(2));
}

#[test]
fn rule_49_invalid_open_close_and_at() {
    let me = NodeTarget::SelfNode;
    let l = NodeTarget::Local;
    let at = Op::At { local: 0, parent: me, ordinal: 0 };
    let cases: Vec<(&str, Vec<Op<'static>>, Status, &str)> = vec![
        ("no such child", vec![Op::At { local: 0, parent: me, ordinal: 1 }], Status::Again, "scope"),
        ("at under a new node", vec![boxed(0, me), Op::At { local: 1, parent: l(0), ordinal: 0 }], Status::Again, "internal"),
        ("open without a span", vec![add(0, me, "x", i(1)), Op::Open { local: 0 }], Status::Again, "internal"),
        ("open of an old node", vec![at.clone(), Op::Open { local: 0 }], Status::Again, "internal"),
        ("close of a node that is not open", vec![boxed(0, me), Op::Close { node: l(0), length: 1 }], Status::Again, "internal"),
        ("closed twice", vec![at.clone(), Op::Close { node: l(0), length: 1 }, Op::Close { node: l(0), length: 1 }], Status::Again, "internal"),
        ("longer", vec![at, Op::Close { node: l(0), length: 51 }], Status::Again, "internal"),
        ("done while open", vec![], Status::Done(0), "internal"),
    ];
    for (name, ops, status, code) in cases {
        let mock = Mock::default();
        mock.parser("p", move |inp| match inp.state {
            Value::Int(0) => out(i(1), vec![boxed(0, me), Op::Open { local: 0 }], vec![], Status::Again),
            _ => out(i(2), ops.clone(), vec![], status.clone()),
        });
        let (mut d, root) = start(&mock, "p", &i(0));
        assert_eq!(d.load(root).unwrap(), RunState::Failed, "{name}");
        failed_with(&d, root, code);
        assert_eq!(d.store.children(root).unwrap().count(), 1, "{name}: commits nothing");
    }
}

#[test]
fn rule_50_nodes_left_open_are_cut_with_the_node() {
    let me = NodeTarget::SelfNode;
    let mock = Mock::default();
    mock.parser("p", move |inp| match inp.state {
        Value::Int(0) => out(i(1), vec![boxed(0, me), Op::Open { local: 0 }], vec![Request::Bytes { id: 1, ranges: vec![Extent { source: 1, offset: 200, length: 4 }] }], Status::Wait),
        _ => out(i(2), vec![], vec![], Status::Failed(msg::StepError { code: ErrorCode::Truncated, message: "cut" })),
    });
    let (mut d, root) = start(&mock, "p", &i(0));
    // The bytes are past the final end: the node waits for good and is truncated.
    assert_eq!(d.load(root).unwrap(), RunState::Waiting);
    let open = d.store.lookup(root, &[0]).unwrap().unwrap();
    let v = d.store.node(open).unwrap();
    assert!(v.truncated && !v.loaded && !v.failed);
    assert_eq!(d.load(open).unwrap(), RunState::Idle, "an open node has no steps of its own");
    d.provide(root, Answer::Window { request: 1, range: Extent { source: 1, offset: 200, length: 4 }, data: vec![] }).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Failed);
    let v = d.store.node(open).unwrap();
    assert!(v.failed && !v.loaded);
    assert_eq!(v.span, Some(Extent { source: 1, offset: 10, length: 50 }));
}

// ---------- load_all ----------

fn load_all_visits(order: Order) -> Vec<u64> {
    let doc = b"a[b[c]d[e]][f[g[h]]][i].";
    let mock = Mock::default();
    script(&mock, doc);
    let (mut d, root) = start_with(&mock, Unlimited, Config { order, ..Config::default() }, "script", &Value::Null, &Value::Null, doc);
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    assert_eq!(mock.visits(), [0], "thunks wait");
    assert_eq!(d.load_all(root).unwrap(), RunState::Done);
    mock.visits()
}

#[test]
fn load_all_goes_by_level_or_by_branch() {
    assert_eq!(load_all_visits(Order::Breadth), [0, 2, 12, 21, 4, 8, 14, 16]);
    assert_eq!(load_all_visits(Order::Depth), [0, 2, 4, 8, 12, 14, 16, 21]);
}

struct Counting(std::rc::Rc<std::cell::Cell<usize>>);

impl Policy for Counting {
    fn load_child(&mut self, _: usize, _: &NodeView) -> bool {
        self.0.set(self.0.get() + 1);
        true
    }
}

#[test]
fn load_all_considers_every_node_a_fixed_number_of_times() {
    let mut doc = b"[a]".repeat(2000);
    doc.push(b'.');
    let doc: &'static [u8] = doc.leak();
    for order in [Order::Breadth, Order::Depth] {
        let mock = Mock::default();
        script(&mock, doc);
        let asked = std::rc::Rc::new(std::cell::Cell::new(0));
        let (mut d, root) = start_with(&mock, Counting(asked.clone()), Config { order, ..Config::default() }, "script", &Value::Null, &Value::Null, doc);
        assert_eq!(d.load_all(root).unwrap(), RunState::Done);
        assert_eq!(mock.visits().len(), 2001);
        assert!(asked.get() <= 2 * 2000, "asked {} times", asked.get());
    }
}

// ---------- rule 23 (part 2, here for its mock) ----------

#[test]
fn rule_23_a_span_past_a_final_end_is_marked_truncated() {
    // The file has 10 bytes: a node over 0+10 is fine, one over 4+100 crosses the end, and so does a child requested
    // over 8+10 (marked when it is made, before it loads).
    let mock = Mock::default();
    mock.parser("p", |_| {
        let span = |offset, length| Some(Extent { source: 1, offset, length });
        out(
            Value::Null,
            vec![
                Op::Add { local: 0, parent: NodeTarget::SelfNode, kind: "in", span: span(0, 10), value: Value::Null },
                Op::Add { local: 1, parent: NodeTarget::SelfNode, kind: "far", span: span(4, 100), value: Value::Null },
            ],
            vec![Request::Child {
                id: 1,
                parser: "c",
                fixed: msg::FixedSource::Empty,
                init_state: Value::Null,
                span: Extent { source: 1, offset: 8, length: 10 },
                required: false,
                want_value: false,
                kind: None,
            }],
            Status::Done(10),
        )
    });
    mock.parser("c", |_| done(Value::Null));
    let (mut d, root) = start_with(&mock, MaxDepth(0), Config::default(), "p", &Value::Null, &Value::Null, &[0; 10]);
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    let mut kids: Vec<(String, bool, Option<Extent>)> = d
        .store
        .children(root)
        .unwrap()
        .map(|c| {
            let v = d.store.node(c).unwrap();
            (v.kind.to_string(), v.truncated, v.span)
        })
        .collect();
    kids.sort();
    assert_eq!(
        kids.iter().map(|(k, t, _)| (k.as_str(), *t)).collect::<Vec<_>>(),
        vec![("far", true), ("in", false), ("node", true)]
    );
    assert_eq!(kids[0].2, Some(Extent { source: 1, offset: 4, length: 100 }), "the requested extent is kept");
    assert!(!d.store.node(root).unwrap().truncated);
}

/// spec/hunting.md: only a hunt may ask for these. The first such output ends the parse, like any other invalid one.
#[test]
fn the_requests_of_a_hunt_are_refused() {
    let range = Extent { source: 1, offset: 0, length: 9 };
    for n in 0..3 {
        let mock = Mock::default();
        mock.parser("p", move |_| {
            let request = match n {
                0 => Request::Sweep { id: 1, range, tags: None, align: 1, max: 1 },
                1 => Request::Judge { id: 1, range, hits: vec![msg::hunt::JudgeHit { entry: "zip", tag: "end", offset: 0 }] },
                _ => Request::Stats { id: 1, range, block: 256 },
            };
            out(Value::Null, vec![], vec![request], Status::Wait)
        });
        let (mut d, root) = start(&mock, "p", &Value::Null);
        assert_eq!(d.load(root).unwrap(), RunState::Failed);
        let e = d.store.errors(root).unwrap().first().map(|(_, e)| (e.code.clone(), e.message.to_string()));
        assert_eq!(e, Some(("unsupported".to_string(), "sweep, judge, stats and contents are only for a hunt".to_string())));
    }
}
