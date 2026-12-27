//! What the host does with a plugin's probe step (spec/identification.md); the Python twin is test_probe.py.

use pparse_cbor::{Limits, Value};
use pparse_core::{Context, Entry, Extent, FixedChoice, PROBE_BYTES, PROBE_STEPS, PluginProber, Plugins, Prober, Sample, Sources, Trap};
use pparse_msg::*;
use std::cell::RefCell;
use std::rc::Rc;

type Reply = Option<Vec<u8>>;

#[derive(Clone, Default)]
struct Scripted {
    outputs: Rc<RefCell<Vec<Reply>>>,
    /// The windows of each step: (request, offset, data).
    seen: Rc<RefCell<Vec<Vec<(u64, u64, Vec<u8>)>>>>,
}

impl Plugins for Scripted {
    fn version(&self, _: &str) -> Option<String> {
        Some("1".into())
    }
    fn context(&mut self, _: &str) -> Option<Box<dyn Context>> {
        Some(Box::new(self.clone()))
    }
}

impl Context for Scripted {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = Input::decode(input, &Limits::DEFAULT).unwrap();
        assert_eq!(i.state, Value::List(vec![Value::Text("probe"), Value::Text("name.x")]));
        self.seen.borrow_mut().push(i.windows.iter().map(|w| (w.request, w.range.offset, w.data.to_vec())).collect());
        let mut o = self.outputs.borrow_mut();
        let out = if o.len() > 1 { o.remove(0) } else { o[0].clone() };
        out.ok_or(Trap)
    }
}

struct Bytes;

impl Sources for Bytes {
    fn read(&mut self, r: Extent) -> Option<Vec<u8>> {
        Some((r.offset..r.offset + r.length).map(|i| (i % 251) as u8).collect())
    }
}

const LENGTH: u64 = 1 << 30;

fn enc(state: Value, ops: Vec<Op>, requests: Vec<Request>, status: Status, live: bool) -> Reply {
    let mut out = Vec::new();
    Output { live, state, ops, requests, status }.encode(&mut out);
    Some(out)
}

fn read(source: u64, offset: u64, length: u64) -> Reply {
    let state = Value::List(vec![Value::Text("probe"), Value::Text("name.x")]);
    enc(state, vec![], vec![Request::Bytes { id: 7, ranges: vec![Range { source, offset, length }] }], Status::Wait, false)
}

fn done(state: Value) -> Reply {
    enc(state, vec![], vec![], Status::Done(0), false)
}

fn ask(outputs: Vec<Reply>) -> (Option<bool>, Scripted) {
    let plugin = Scripted::default();
    *plugin.outputs.borrow_mut() = outputs;
    let entry = Entry {
        name: "p".into(),
        plugin: "p".into(),
        fixed: FixedChoice::None,
        extensions: vec![],
        magic: vec![],
        rank: Rank::Structure,
        supersedes: vec![],
        load_policy: LoadPolicy::Full,
        companions: vec![],
        drivers: vec![],
        aliases: vec![],
        #[cfg(feature = "hunt")]
        claims: vec![],
        #[cfg(feature = "hunt")]
        tags: vec![],
        #[cfg(feature = "hunt")]
        judge: None,
        parts: None,
        tree: None,
    };
    let mut plugins = plugin.clone();
    let mut none = |_: &Entry| None;
    let mut prober = PluginProber { plugins: &mut plugins, sources: &mut Bytes, span: Extent { source: 1, offset: 0, length: LENGTH }, bundle_file: &mut none };
    (prober.probe(&entry, &Sample { name: "name.x", head: b"" }), plugin)
}

#[test]
fn verdicts() {
    for (state, verdict) in [(Value::Bool(true), Some(true)), (Value::Bool(false), Some(false)), (Value::Null, None), (Value::Int(1), None)] {
        assert_eq!(ask(vec![done(state)]).0, verdict);
    }
}

#[test]
fn a_read_is_answered_in_the_next_step_only() {
    let (v, p) = ask(vec![read(1, 10, 4), read(1, 20, 2), done(Value::Bool(true))]);
    assert_eq!(v, Some(true));
    assert_eq!(*p.seen.borrow(), vec![vec![], vec![(7, 10, vec![10, 11, 12, 13])], vec![(7, 20, vec![20, 21])]]);
}

#[test]
fn anything_else_is_no_answer() {
    let yes = || done(Value::Bool(true));
    let set = Op::Set { node: NodeTarget::SelfNode, path: vec![], value: Value::Int(1) };
    let scan = Request::Scan { id: 1, pattern: b"x", range: Range { source: 1, offset: 0, length: 9 } };
    let failed = Status::Failed(StepError { code: ErrorCode::Internal, message: "unknown state" });
    for (name, out) in [
        ("trap", None),
        ("failed", enc(Value::Null, vec![], vec![], failed, false)),
        ("again", enc(Value::Null, vec![], vec![], Status::Again, false)),
        ("ops", enc(Value::Bool(true), vec![set], vec![], Status::Done(0), false)),
        ("live", enc(Value::Null, vec![], vec![], Status::Done(0), true)),
        ("another request", enc(Value::Null, vec![], vec![scan], Status::Wait, false)),
        ("another source", read(2, 0, 1)),
        ("past the end", read(1, LENGTH - 1, 2)),
        ("too much", read(1, 0, PROBE_BYTES + 1)),
    ] {
        assert_eq!(ask(vec![out, yes()]).0, None, "{name}");
    }
    let (v, p) = ask(vec![read(1, 0, 1)]);
    assert_eq!((v, p.seen.borrow().len()), (None, PROBE_STEPS));
}

#[test]
fn the_byte_limit_is_for_the_whole_probe() {
    let half = PROBE_BYTES / 2;
    assert_eq!(ask(vec![read(1, 0, half), read(1, 0, half), done(Value::Bool(true))]).0, Some(true));
    assert_eq!(ask(vec![read(1, 0, half), read(1, 0, half + 1), done(Value::Bool(true))]).0, None);
}
