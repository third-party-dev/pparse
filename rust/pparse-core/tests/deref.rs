//! Deref, kind, consumed and background load order (host-semantics rules 30 to 44), over the
//! same in-process mock plugin as driver.rs.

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


use msg::{DerefItem, DerefOp, DerefResult, PathStep};
#[allow(unused_imports)]
use msg::DerefItem as Item;

// ---------- a tree-building plugin and an asking plugin ----------

fn key(s: &'static str) -> Value<'static> {
    t(s)
}

fn thunk_op(local: u64, parent: NodeTarget, parser: &'static str, kind: &'static str, off: u64) -> Op<'static> {
    Op::Thunk {
        local,
        parent,
        parser,
        fixed: msg::FixedSource::Empty,
        init_state: Value::Null,
        span: Extent { source: 1, offset: off, length: 4 },
        required: false,
        kind: Some(kind),
    }
}

/// `tree`: an object {a: 1, arr: [10, 20], s: "héllo", big: <unloaded string>} in one step. It adds
/// the container shape with `add` ops: a "member" per key whose single child is the value.
fn tree(mock: &Mock) {
    mock.parser("tree", |_| {
        let me = NodeTarget::SelfNode;
        let l = NodeTarget::Local;
        let ops = vec![
            add(0, me, "member", key("a")),
            add(1, l(0), "int", i(1)),
            add(2, me, "member", key("arr")),
            add(3, l(2), "array", Value::Null),
            add(4, l(3), "int", i(10)),
            add(5, l(3), "int", i(20)),
            add(6, me, "member", key("s")),
            add(7, l(6), "string", t("h\u{e9}llo")),
            add(8, me, "member", key("big")),
            thunk_op(9, l(8), "leaf", "string", 9),
        ];
        out(Value::Null, ops, vec![], Status::Done(0))
    });
    // `leaf` sets its own value when it loads.
    mock.parser("leaf", |_| {
        out(Value::Null, vec![Op::Set { node: NodeTarget::SelfNode, path: vec![], value: t("BIG") }], vec![], Status::Done(4))
    });
}

type Ask = (NodeRef, Vec<PathStep<'static>>, DerefOp, bool);
type Phase = Box<dyn Fn(NodeRef, &[String], &[DerefResult]) -> Vec<Ask>>;

/// `ask`: starts `tree` as a required child of kind "object", then runs each phase: a phase
/// returns derefs; the next step records their answers (as text) and decoded results.
fn ask(mock: &Mock, phases: Vec<Phase>, log: Rc<RefCell<Vec<String>>>) {
    let phases = Rc::new(phases);
    mock.parser("ask", move |inp| {
        let step = match &inp.state {
            Value::Int(n) => *n as usize,
            Value::List(v) => match v.get(1) {
                Some(Value::Int(n)) => *n as usize,
                _ => 0,
            },
            _ => 0,
        };
        if step == 0 {
            let req = Request::Child {
                id: 1,
                parser: "tree",
                fixed: msg::FixedSource::Empty,
                init_state: Value::Null,
                span: Extent { source: 1, offset: 0, length: 8 },
                required: true,
                want_value: false,
                kind: Some("object"),
            };
            return out(i(1), vec![], vec![req], Status::Again);
        }
        let mut root = None;
        let mut results = Vec::new();
        let mut texts = Vec::new();
        for r in &inp.replies {
            match &r.result {
                msg::ReplyResult::Child { node, consumed, .. } => {
                    root = Some(*node);
                    texts.push(format!("child consumed={consumed}"));
                }
                msg::ReplyResult::Deref(d) => {
                    texts.push(format!("{}:{:?}", r.id, d));
                    results.push(d.clone());
                }
                msg::ReplyResult::Error(e) => texts.push(format!("{}:error:{}", r.id, e.code.name())),
                _ => {}
            }
        }
        log.borrow_mut().extend(texts.iter().cloned());
        // The root is the child reply of step 1; later steps find it in the state.
        let root = root.or_else(|| match &inp.state {
            Value::List(v) => match v.first() {
                Some(Value::NodeRef { id, generation }) => Some(NodeRef { id: *id, generation: *generation }),
                _ => None,
            },
            _ => None,
        });
        let Some(root) = root else { return out(inp.state.clone(), vec![], vec![], Status::Failed(msg::StepError { code: ErrorCode::Internal, message: "no root" })) };
        let k = step - 1;
        let Some(phase) = phases.get(k) else { return out(inp.state.clone(), vec![], vec![], Status::Done(0)) };
        let asks = phase(root, &texts, &results);
        let reqs = asks
            .into_iter()
            .enumerate()
            .map(|(n, (node, path, op, load))| Request::Deref { id: 100 * (k as u64 + 1) + n as u64, node, path, op, load })
            .collect();
        out(Value::List(vec![node_ref_value(root), i(step as i128 + 1)]), vec![], reqs, Status::Again)
    });
}

fn run(phases: Vec<Phase>) -> (Vec<String>, TestDriver<Unlimited>, NodeRef) {
    let mock = Mock::default();
    tree(&mock);
    run_with(&mock, phases)
}

fn run_with(mock: &Mock, phases: Vec<Phase>) -> (Vec<String>, TestDriver<Unlimited>, NodeRef) {
    let log = Rc::new(RefCell::new(Vec::new()));
    ask(mock, phases, log.clone());
    let (mut d, root) = start(mock, "ask", &Value::Null);
    d.load(root).unwrap();
    let l = log.borrow().clone();
    (l, d, root)
}

/// Phase asking `(path, op, load)` on the tree root.
fn on_root(asks: Vec<(Vec<PathStep<'static>>, DerefOp, bool)>) -> Phase {
    Box::new(move |root, _, _| asks.iter().map(|(p, o, l)| (root, p.clone(), *o, *l)).collect())
}

fn s(x: &'static str) -> PathStep<'static> {
    PathStep::Key(x)
}

fn find<'a>(log: &'a [String], id: u64) -> &'a str {
    let p = format!("{id}:");
    log.iter().find(|l| l.starts_with(&p)).unwrap_or_else(|| panic!("no answer {id} in {log:?}"))
}

#[test]
fn child_kind_and_consumed_reach_the_asker() {
    let (log, d, root) = run(vec![on_root(vec![])]);
    assert_eq!(log[0], "child consumed=0");
    let kid = d.store.children(root).unwrap().next().unwrap();
    assert_eq!(d.store.node(kid).unwrap().kind, "object");
}

#[test]
fn rule_30_to_32_scalars_containers_and_paths() {
    let (log, d, root) = run(vec![on_root(vec![
        (vec![s("a")], DerefOp::Value, false),                               // 100
        (vec![], DerefOp::Value, false),                                     // 101
        (vec![s("arr")], DerefOp::Value, false),                             // 102
        (vec![s("arr"), PathStep::Index(1)], DerefOp::Value, false),         // 103
        (vec![s("arr")], DerefOp::Values { from: 0, count: 5 }, false),      // 104
        (vec![s("s")], DerefOp::Len, false),                                 // 105
        (vec![], DerefOp::Keys { from: 1, count: 2 }, false),                // 106
        (vec![s("zzz")], DerefOp::Value, false),                             // 107
        (vec![s("arr"), PathStep::Index(9)], DerefOp::Value, false),         // 108
        (vec![s("arr"), s("x")], DerefOp::Value, false),                     // 109 text step on an array
        (vec![s("a")], DerefOp::Keys { from: 0, count: 1 }, false),          // 110 keys of a leaf
        (vec![s("arr")], DerefOp::Len, false),                               // 111
        (vec![PathStep::Index(0)], DerefOp::Value, false),                   // 112 integer step on an object
    ])]);
    assert_eq!(find(&log, 100), "100:Item(Scalar(Int(1)))");
    assert!(find(&log, 101).contains("Object { len: 4,") && find(&log, 101).contains("complete: true"), "{}", find(&log, 101));
    assert!(find(&log, 102).contains("Array { len: 2,"), "{}", find(&log, 102));
    assert_eq!(find(&log, 103), "103:Item(Scalar(Int(20)))");
    assert_eq!(find(&log, 104), "104:List([Scalar(Int(10)), Scalar(Int(20))])");
    assert_eq!(find(&log, 105), "105:Len { len: 5, complete: true }");
    assert_eq!(find(&log, 106), "106:List([Scalar(Text(\"arr\")), Scalar(Text(\"s\"))])");
    assert_eq!(find(&log, 107), "107:Missing");
    assert_eq!(find(&log, 108), "108:Missing");
    assert_eq!(find(&log, 109), "109:error:unsupported");
    assert_eq!(find(&log, 110), "110:error:unsupported");
    assert_eq!(find(&log, 111), "111:Len { len: 2, complete: true }");
    assert_eq!(find(&log, 112), "112:error:unsupported");
    let _ = (d, root);
}

fn node_of(r: &DerefResult) -> NodeRef {
    match r {
        DerefResult::Item(DerefItem::Array { node, .. } | DerefItem::Object { node, .. } | DerefItem::Unloaded { node, .. }) => *node,
        other => panic!("no node in {other:?}"),
    }
}

#[test]
fn rule_31_up_steps_walk_the_tree_and_members_are_transparent() {
    // Phase 1 asks for the array's ref; phase 2 starts there: up lands on the object (the member
    // is skipped), then down to a sibling key; two ups from an item reach the object too.
    let p2: Phase = Box::new(|_, _, results| {
        let arr = node_of(&results[0]);
        vec![
            (arr, vec![PathStep::Up, s("s")], DerefOp::Value, false),                  // 200
            (arr, vec![PathStep::Index(0), PathStep::Up, PathStep::Up, s("a")], DerefOp::Value, false), // 201
            (arr, vec![PathStep::Up, PathStep::Up], DerefOp::Value, false),            // 202 up into the asker
            (arr, vec![PathStep::Up, PathStep::Up, PathStep::Up, PathStep::Up, PathStep::Up], DerefOp::Value, false), // 203 past the top
        ]
    });
    let (log, _, _) = run(vec![on_root(vec![(vec![s("arr")], DerefOp::Value, false)]), p2]);
    assert_eq!(find(&log, 200), "200:Item(Scalar(Text(\"h\u{e9}llo\")))");
    assert_eq!(find(&log, 201), "201:Item(Scalar(Int(1)))");
    // the asker itself is a plain node, so it reads as a leaf
    assert_eq!(find(&log, 202), "202:Item(Scalar(Null))");
    // arr -> object (tree) -> ask -> (no parent): the fifth up is past the top
    assert_eq!(find(&log, 203), "203:Missing");
}

#[test]
fn rule_33_unloaded_and_rule_37_load_on_access() {
    let (log, d, _) = run(vec![
        on_root(vec![(vec![s("big")], DerefOp::Value, false), (vec![s("big")], DerefOp::Len, false)]),
        on_root(vec![(vec![s("big")], DerefOp::Value, true)]),
        // already asked with load: the node is open now and reads as loaded
        on_root(vec![(vec![s("big")], DerefOp::Value, false)]),
    ]);
    assert!(find(&log, 100).contains("Unloaded") && find(&log, 100).contains("kind: \"string\""), "{}", find(&log, 100));
    assert!(find(&log, 101).contains("Unloaded"), "len of an unloaded node: {}", find(&log, 101));
    assert_eq!(find(&log, 200), "200:Item(Scalar(Text(\"BIG\")))");
    assert_eq!(find(&log, 300), "300:Item(Scalar(Text(\"BIG\")))");
    let tree_root = d.store.children(d.store.roots()[0]).unwrap().next().unwrap();
    assert_eq!(d.store.node(tree_root).unwrap().kind, "object");
}

#[test]
fn rule_36_a_thunk_loaded_in_the_background_still_reads_unloaded() {
    // The host loads every thunk (breadth, then depth) before the asker's second phase, yet a
    // deref without load still reports `unloaded`: the answer must not depend on the load order.
    for order in [Order::Breadth, Order::Depth] {
        let mock = Mock::default();
        tree(&mock);
        let log = Rc::new(RefCell::new(Vec::new()));
        ask(&mock, vec![on_root(vec![(vec![s("big")], DerefOp::Value, false)])], log.clone());
        let cfg = Config { order, ..Config::default() };
        let (mut d, root) = start_with(&mock, Unlimited, cfg, "ask", &Value::Null, &Value::Null, &[0; 100]);
        d.load_all(root).unwrap();
        let mut big = Vec::new();
        d.store.walk(root, |n, _| {
            if d.store.node(n).unwrap().kind == "string" && d.store.thunk(n).unwrap().is_some() {
                big.push(n);
            }
            true
        })
        .unwrap();
        assert!(big.iter().any(|n| d.run_state(*n) == RunState::Done), "the background load ran ({order:?})");
        assert!(log.borrow().iter().any(|l| l.contains("Unloaded")), "{:?}", log.borrow());
    }
}

#[test]
fn rule_31_scope_errors_and_rule_3_given_refs() {
    // A second tree. The asker is given a ref to a node deep in it through its initial state and
    // walks up out of the ref's subtree: not in its own tree either, so it is a scope error.
    let mock = Mock::default();
    tree(&mock);
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    mock.parser("ask2", move |inp| {
        if inp.replies.is_empty() {
            let Value::NodeRef { id, generation } = inp.state else { panic!("state") };
            let r = NodeRef { id, generation };
            let reqs = vec![
                Request::Deref { id: 1, node: r, path: vec![PathStep::Up], op: DerefOp::Value, load: false },
                Request::Deref { id: 2, node: r, path: vec![], op: DerefOp::Value, load: false },
                // not given: the whole output is invalid
            ];
            return out(inp.state.clone(), vec![], reqs, Status::Again);
        }
        for r in &inp.replies {
            seen.borrow_mut().push(format!("{}:{:?}", r.id, r.result));
        }
        out(inp.state.clone(), vec![], vec![], Status::Done(0))
    });
    let mut store = Store::new();
    store.source_add("file:///t", SourceKind::File, EndState::Final(100));
    let mut d = Driver::new(store, mock.clone(), Mem(vec![0; 100]), Unlimited, Config::default());
    let span = Extent { source: 1, offset: 0, length: 8 };
    let other = d.add_root("tree", &Value::Null, &Value::Null, span).unwrap();
    d.load(other).unwrap();
    let arr = d.store.children(other).unwrap().nth(1).unwrap(); // member "arr"
    let arr_value = d.store.children(arr).unwrap().next().unwrap();
    let asker = d.add_root("ask2", &Value::Null, &node_ref_value(arr_value), span).unwrap();
    d.load(asker).unwrap();
    let l = log.borrow().clone();
    // up from the array's value goes to the member's parent (the object), which is outside the
    // ref's subtree and outside the asker's tree
    assert!(l[0].starts_with("1:Error") && l[0].contains("Scope"), "{l:?}");
    assert!(l[1].contains("Array"), "{l:?}");
}

#[test]
fn rule_3_a_deref_of_a_reference_not_given_fails_the_step() {
    let mock = Mock::default();
    tree(&mock);
    mock.parser("nosy", |inp| {
        let reqs = vec![Request::Deref { id: 1, node: nref(99, 0), path: vec![], op: DerefOp::Value, load: false }];
        out(inp.state.clone(), vec![], reqs, Status::Again)
    });
    let (mut d, root) = start(&mock, "nosy", &Value::Null);
    d.load(root).unwrap();
    failed_with(&d, root, "scope");
}

#[test]
fn rule_34_an_incomplete_container_answers_what_is_committed() {
    // `slow` adds one member and then waits for bytes past the end of a pending source.
    let mock = Mock::default();
    mock.parser("slow", |inp| match &inp.state {
        Value::Null => {
            let ops = vec![add(0, NodeTarget::SelfNode, "member", key("a")), add(1, NodeTarget::Local(0), "int", i(1))];
            out(i(1), ops, vec![], Status::Again)
        }
        _ => out(
            inp.state.clone(),
            vec![],
            vec![Request::Bytes { id: 1, ranges: vec![Extent { source: 1, offset: 50, length: 10 }] }],
            Status::Wait,
        ),
    });
    let mut store = Store::new();
    store.source_add("file:///t", SourceKind::File, EndState::Pending(20));
    let mut d = Driver::new(store, mock.clone(), Mem(vec![0; 100]), Unlimited, Config::default());
    let root = d.add_root("slow", &Value::Null, &Value::Null, Extent { source: 1, offset: 0, length: 100 }).unwrap();
    d.store.set_kind(root, "object").unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Waiting);
    let read = |d: &mut TestDriver<Unlimited>, path: &[PathStep], op| {
        let b = d.read(root, path, op, false).unwrap();
        format!("{:?}", DerefResult::decode(&b, &Limits::DEFAULT).unwrap())
    };
    let v = read(&mut d, &[], DerefOp::Value);
    assert!(v.contains("len: 1") && v.contains("complete: false"), "{v}");
    assert_eq!(read(&mut d, &[PathStep::Key("a")], DerefOp::Value), "Item(Scalar(Int(1)))");
    assert_eq!(read(&mut d, &[PathStep::Key("b")], DerefOp::Value), "Missing");
    assert_eq!(read(&mut d, &[], DerefOp::Len), "Len { len: 1, complete: false }");
}

#[test]
fn rule_35_a_superseded_member_is_hidden_and_the_last_duplicate_wins() {
    let mut store = Store::new();
    store.source_add("file:///t", SourceKind::File, EndState::Final(10));
    let id = ParserIdentity { id: "x", version: "1", fixed: null_digest() };
    let obj = store.node_add(None, "object", None, &id, &Value::Null).unwrap();
    let member = |s: &mut Store, k: &'static str, v: i128| {
        let m = s.node_add(Some(obj), "member", None, &id, &t(k)).unwrap();
        let n = s.node_add(Some(m), "int", None, &id, &i(v)).unwrap();
        (m, n)
    };
    let (m1, _) = member(&mut store, "k", 1);
    let (_, _) = member(&mut store, "other", 5);
    let (_, v3) = member(&mut store, "k", 3);
    let (_m4, _v4) = member(&mut store, "z", 9);
    // a supersedes overlay hides the first "k"; the plain duplicate rule picks the last without it
    store.overlay_add(OverlayKind::Supersedes, m1, v3, &Value::Null, 1, None).unwrap();
    let mut d = Driver::new(store, Mock::default(), Mem(vec![0; 10]), Unlimited, Config::default());
    let get = |d: &mut TestDriver<Unlimited>, path: &[PathStep], op| {
        let b = d.read(obj, path, op, false).unwrap();
        format!("{:?}", DerefResult::decode(&b, &Limits::DEFAULT).unwrap())
    };
    assert_eq!(get(&mut d, &[PathStep::Key("k")], DerefOp::Value), "Item(Scalar(Int(3)))");
    assert_eq!(get(&mut d, &[], DerefOp::Keys { from: 0, count: 10 }), "List([Scalar(Text(\"other\")), Scalar(Text(\"k\")), Scalar(Text(\"z\"))])");
    assert_eq!(get(&mut d, &[], DerefOp::Len), "Len { len: 3, complete: true }");
}

#[test]
fn rule_43_host_reads_load_on_access_and_peek_does_not() {
    let mock = Mock::default();
    tree(&mock);
    let (mut d, root) = start_with(&mock, Unlimited, Config::default(), "tree", &Value::Null, &Value::Null, &[0; 100]);
    d.store.set_kind(root, "object").unwrap();
    // Nothing is loaded: the root reads as unloaded.
    let peek = d.read(root, &[], DerefOp::Value, false).unwrap();
    assert!(format!("{:?}", DerefResult::decode(&peek, &Limits::DEFAULT).unwrap()).contains("Unloaded"));
    // Loading on access loads the root, then the unloaded leaf the path reaches.
    let b = d.read(root, &[PathStep::Key("big")], DerefOp::Value, true).unwrap();
    assert_eq!(format!("{:?}", DerefResult::decode(&b, &Limits::DEFAULT).unwrap()), "Item(Scalar(Text(\"BIG\")))");
}

#[test]
fn rule_41_and_42_breadth_and_depth_load_the_same_rows_in_a_different_order() {
    // root -> a (thunk) -> a1 (thunk), b (thunk): breadth loads a, b, then a1; depth a, a1, b.
    let order_of = |order: Order| {
        let mock = Mock::default();
        let seq = Rc::new(RefCell::new(Vec::new()));
        let s = seq.clone();
        mock.parser("n", move |inp| {
            let tag: &'static str = match &inp.state {
                Value::Text("a") => "a",
                Value::Text("b") => "b",
                Value::Text("a1") => "a1",
                _ => "root",
            };
            s.borrow_mut().push(tag);
            let ops = match tag {
                "root" => vec![thunk_named(0, "a"), thunk_named(1, "b")],
                "a" => vec![thunk_named(2, "a1")],
                _ => vec![],
            };
            out(inp.state.clone(), ops, vec![], Status::Done(0))
        });
        let cfg = Config { order, ..Config::default() };
        let (mut d, root) = start_with(&mock, Unlimited, cfg, "n", &Value::Null, &Value::Null, &[0; 100]);
        d.load_all(root).unwrap();
        let rows = tree_rows(&d.store, root);
        let v = seq.borrow().clone();
        (v, rows)
    };
    let (b, brows) = order_of(Order::Breadth);
    let (dp, drows) = order_of(Order::Depth);
    assert_eq!(b, ["root", "a", "b", "a1"]);
    assert_eq!(dp, ["root", "a", "a1", "b"]);
    // Node ids differ between the orders; the rows by tree position do not (rule 42).
    assert_eq!(brows, drows);
    assert_eq!(brows.len(), 4);
}

/// Every node of the tree as `(ordinal path, kind, value, state, loaded)`, the order-independent view.
fn tree_rows(store: &Store, root: NodeRef) -> Vec<String> {
    let mut rows = Vec::new();
    let mut path: Vec<(usize, u64)> = Vec::new();
    store
        .walk(root, |n, depth| {
            let v = store.node(n).unwrap();
            path.truncate(depth);
            path.push((depth, v.ordinal));
            let p: Vec<String> = path.iter().map(|(_, o)| o.to_string()).collect();
            rows.push(format!("{} {} {:?} {:?} {}", p.join("."), v.kind, v.value, v.state, v.loaded));
            true
        })
        .unwrap();
    rows.sort();
    rows
}

fn thunk_named(local: u64, name: &'static str) -> Op<'static> {
    Op::Thunk {
        local,
        parent: NodeTarget::SelfNode,
        parser: "n",
        fixed: msg::FixedSource::Empty,
        init_state: t(name),
        span: Extent { source: 1, offset: 0, length: 4 },
        required: false,
        kind: None,
    }
}

#[test]
fn rule_38_a_step_causes_a_load_only_through_a_child_request_or_a_load_deref() {
    // A deref without `load` leaves the deferred leaf idle, and `load` (not `load_all`) never loads it.
    let (log, d, root) = run(vec![on_root(vec![(vec![s("big")], DerefOp::Value, false)])]);
    assert!(find(&log, 100).contains("Unloaded"));
    let mut idle_leaf = false;
    d.store
        .walk(root, |n, _| {
            if d.store.node(n).unwrap().kind == "string" && d.store.thunk(n).unwrap().is_some() {
                idle_leaf = d.run_state(n) == RunState::Idle;
            }
            true
        })
        .unwrap();
    assert!(idle_leaf, "nothing loaded the deferred leaf");
}

#[test]
fn rule_44_a_background_node_that_waits_is_parked_and_the_next_one_loads() {
    let mock = Mock::default();
    let seq = Rc::new(RefCell::new(Vec::new()));
    let s = seq.clone();
    mock.parser("w", move |inp| {
        let tag: &'static str = match &inp.state {
            Value::Text("slow") => "slow",
            Value::Text("fast") => "fast",
            _ => "root",
        };
        s.borrow_mut().push(tag);
        match tag {
            "root" => out(Value::Null, vec![thunk_w(0, "slow"), thunk_w(1, "fast")], vec![], Status::Done(0)),
            "slow" => out(
                inp.state.clone(),
                vec![],
                vec![Request::Bytes { id: 1, ranges: vec![Extent { source: 1, offset: 50, length: 10 }] }],
                Status::Wait,
            ),
            _ => out(inp.state.clone(), vec![], vec![], Status::Done(0)),
        }
    });
    let mut store = Store::new();
    store.source_add("file:///t", SourceKind::File, EndState::Pending(20));
    let mut d = Driver::new(store, mock.clone(), Mem(vec![0; 100]), Unlimited, Config::default());
    let root = d.add_root("w", &Value::Null, &Value::Null, Extent { source: 1, offset: 0, length: 100 }).unwrap();
    d.load_all(root).unwrap();
    assert_eq!(*seq.borrow(), ["root", "slow", "fast"]);
    let kids: Vec<NodeRef> = d.store.children(root).unwrap().collect();
    assert_eq!(d.run_state(kids[0]), RunState::Waiting);
    assert_eq!(d.run_state(kids[1]), RunState::Done);
}

fn thunk_w(local: u64, name: &'static str) -> Op<'static> {
    Op::Thunk {
        local,
        parent: NodeTarget::SelfNode,
        parser: "w",
        fixed: msg::FixedSource::Empty,
        init_state: t(name),
        span: Extent { source: 1, offset: 0, length: 4 },
        required: false,
        kind: None,
    }
}

#[test]
fn rule_32_a_path_goes_through_an_entry_to_its_content() {
    let asks = |load| {
        let x = PathStep::Index;
        vec![
            (vec![s("z"), x(0)], DerefOp::Value, load),           // 100 the entry itself
            (vec![s("z"), x(0)], DerefOp::Content, load),         // 101
            (vec![s("z"), x(0), s("k")], DerefOp::Value, load),   // 102
            (vec![s("z"), x(1)], DerefOp::Content, load),         // 103 only raw data
            (vec![s("z"), x(1), s("k")], DerefOp::Value, load),   // 104
            (vec![s("z"), x(2)], DerefOp::Content, load),         // 105 a parser that fails
            (vec![s("z"), x(3)], DerefOp::Content, load),         // 106 a scalar document
            (vec![s("z")], DerefOp::Content, load),               // 107 a container
            (vec![s("z"), x(0), s("k")], DerefOp::Content, load), // 108 a value in a document
            (vec![s("z"), x(0)], DerefOp::Keys { from: 0, count: 9 }, load), // 109
            (vec![s("z"), x(1)], DerefOp::Keys { from: 0, count: 9 }, load), // 110
        ]
    };
    for load in [false, true] {
        let mock = Mock::default();
        tree(&mock);
        let l = NodeTarget::Local;
        mock.parser("tree", move |_| {
            let mut ops = vec![add(1, NodeTarget::SelfNode, "member", t("z")), add(0, l(1), "array", Value::Null)];
            for (n, parser) in [Some("doc"), None, Some("bad"), Some("leaf")].into_iter().enumerate() {
                let e = 10 * (n as u64 + 1);
                ops.push(add(e, l(0), "entry", i(n as i128)));
                ops.push(add(e + 1, l(e), "data", Value::Null));
                if let Some(p) = parser {
                    ops.push(thunk_op(e + 2, l(e + 1), p, "node", 0));
                }
            }
            out(Value::Null, ops, vec![], Status::Done(0))
        });
        mock.parser("doc", move |_| {
            let ops = vec![add(0, NodeTarget::SelfNode, "object", Value::Null), add(1, l(0), "member", t("k")), add(2, l(1), "int", i(7))];
            out(Value::Null, ops, vec![], Status::Done(4))
        });
        mock.parser("bad", |_| out(Value::Null, vec![], vec![], Status::Failed(msg::StepError { code: ErrorCode::Malformed, message: "no" })));
        let (log, _, _) = run_with(&mock, vec![on_root(asks(load))]);
        let all: Vec<String> = (100..111).map(|n| find(&log, n)[4..].to_string()).collect();
        assert_eq!(all[0], "Item(Scalar(Int(0)))");
        assert_eq!(all[3], "Missing");
        assert_eq!(all[4], "error:unsupported");
        assert!(all[7].contains("Array { len: 4,"), "{}", all[7]);
        if load {
            assert!(all[1].contains("Object { len: 1,"), "{}", all[1]);
            assert_eq!(all[2], "Item(Scalar(Int(7)))");
            assert_eq!(all[5], "error:malformed");
            assert_eq!(all[6], "Item(Scalar(Text(\"BIG\")))");
            assert_eq!(all[8], "Missing");
            assert_eq!(all[9], "List([Scalar(Text(\"k\"))])");
            assert_eq!(all[10], "error:unsupported");
        } else {
            for n in [1, 2, 5, 6, 8, 9] {
                assert!(all[n].contains("Unloaded"), "{n}: {}", all[n]);
            }
        }
    }
}
