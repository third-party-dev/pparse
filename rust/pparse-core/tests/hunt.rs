//! The host answers `sweep` in a hunt (spec/hunting.md): `cargo test -p pparse-core --features hunt`.
#![cfg(feature = "hunt")]

use pparse_cbor::{Limits, Value};
use pparse_core::*;
use pparse_msg as msg;
use pparse_msg::{ErrorCode, Identification, Kind, Manifest, Request, Role, Status};
use std::cell::RefCell;
use std::rc::Rc;

/// One hunt plugin: `ask` gives the next request for a reply, or nothing at the end.
struct Hunt {
    table: Rc<Scanner>,
    ask: Rc<RefCell<dyn FnMut(Option<&msg::ReplyResult>) -> Option<Vec<u8>>>>,
}

struct Ctx(Rc<RefCell<dyn FnMut(Option<&msg::ReplyResult>) -> Option<Vec<u8>>>>);

fn output(state: i128, requests: Vec<Request>, status: Status) -> Vec<u8> {
    let mut b = Vec::new();
    msg::Output { live: false, state: Value::Int(state), ops: vec![], requests, status }.encode(&mut b);
    b
}

impl Context for Ctx {
    fn step(&mut self, input: &[u8]) -> std::result::Result<Vec<u8>, Trap> {
        let i = msg::Input::decode(input, &Limits::DEFAULT).unwrap();
        Ok((self.0.borrow_mut())(i.replies.first().map(|r| &r.result)).unwrap_or_else(|| output(0, vec![], Status::Done(0))))
    }
}

impl Plugins for Hunt {
    fn version(&self, _: &str) -> Option<String> {
        Some("1".into())
    }
    fn context(&mut self, _: &str) -> Option<Box<dyn Context>> {
        Some(Box::new(Ctx(self.ask.clone())))
    }
    fn scanner(&self) -> Option<Rc<Scanner>> {
        Some(self.table.clone())
    }
}

struct Mem(Vec<u8>);

impl Sources for Mem {
    fn read(&mut self, r: Extent) -> Option<Vec<u8>> {
        self.0.get(r.offset as usize..(r.offset + r.length) as usize).map(<[u8]>::to_vec)
    }
}

fn table() -> Rc<Scanner> {
    let mut t = Scanner::new();
    for (id, i) in [
        ("zip", Identification { magic: vec![(0, b"PK\x03\x04")], ..Default::default() }),
        ("json", Identification { magic: vec![(0, b"{")], ..Default::default() }),
        ("two", Identification { tags: Some(vec![msg::hunt::Tag::at("a", 2, b"PK\x03\x04"), msg::hunt::Tag::anywhere("b", b"xyz")]), ..Default::default() }),
    ] {
        t.add_manifest(&Manifest {
            id,
            version: "1",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: i,
            profiles: vec![],
            unipath_drivers: vec![],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        });
    }
    Rc::new(t)
}

type Hits = Vec<(String, String, u64)>;

/// What each of the requests gives, in one parse over `span` of `doc`.
fn ask(doc: &[u8], span: (u64, u64), hunt: bool, requests: Vec<Request<'static>>) -> (RunState, Vec<std::result::Result<(Hits, Option<u64>), ErrorCode>>, Option<(String, String)>) {
    let mut store = Store::new();
    store.source_add("file:///t", SourceKind::File, EndState::Final(doc.len() as u64));
    let (mut left, got) = (requests.into_iter(), Rc::new(RefCell::new(vec![])));
    let (out, mut n) = (got.clone(), 0);
    let ask = move |reply: Option<&msg::ReplyResult>| {
        match reply {
            Some(msg::ReplyResult::Sweep { hits, next }) => out.borrow_mut().push(Ok((hits.iter().map(|h| (h.entry.into(), h.tag.into(), h.offset)).collect(), *next))),
            Some(msg::ReplyResult::Error(e)) => out.borrow_mut().push(Err(e.code)),
            _ => {}
        }
        n += 1;
        left.next().map(|r| output(n, vec![r], Status::Wait))
    };
    let config = Config { hunt, ..Config::default() };
    let mut d = Driver::new(store, Hunt { table: table(), ask: Rc::new(RefCell::new(ask)) }, Mem(doc.to_vec()), Unlimited, config);
    let root = d.add_root("hunt", &Value::Null, &Value::Null, Extent { source: 1, offset: span.0, length: span.1 }).unwrap();
    let state = d.load(root).unwrap();
    let error = d.store.errors(root).unwrap().first().map(|(_, e)| (e.code.clone(), e.message.to_string()));
    let got = got.borrow().clone();
    (state, got, error)
}

fn sweep(offset: u64, length: u64, tags: Option<Vec<(&'static str, &'static str)>>, max: u64) -> Request<'static> {
    Request::Sweep { id: 1, range: Extent { source: 1, offset, length }, tags, align: 1, max }
}

fn hits(h: &[(&str, &str, u64)]) -> Hits {
    h.iter().map(|(a, b, n)| (a.to_string(), b.to_string(), *n)).collect()
}

const DOC: &[u8] = b"PK\x03\x04..PK\x03\x04{xyz";

#[test]
fn hits_of_the_whole_table_and_of_some_tags() {
    let some = Some(vec![("zip", "magic-0"), ("rar", "magic-0"), ("two", "c")]);
    let none = Some(vec![("rar", "magic-0")]);
    let requests = vec![sweep(0, 14, None, 65_536), sweep(0, 14, some, 65_536), sweep(0, 14, none, 1), sweep(0, 0, None, 1), sweep(14, 0, None, 1)];
    let (state, got, _) = ask(DOC, (0, 14), true, requests);
    assert_eq!(state, RunState::Done);
    let all = hits(&[("zip", "magic-0", 0), ("two", "a", 6), ("zip", "magic-0", 6), ("two", "b", 11)]);
    assert_eq!(got, [Ok((all, None)), Ok((hits(&[("zip", "magic-0", 0), ("zip", "magic-0", 6)]), None)), Ok((vec![], None)), Ok((vec![], None)), Ok((vec![], None))]);
}

/// Ranges that touch give each hit once, wherever they do, and never half of the hits of an offset.
#[test]
fn in_parts() {
    let all = ask(DOC, (0, 14), true, vec![sweep(0, 14, None, 65_536)]).1.remove(0).unwrap().0;
    for cut in 0..=14 {
        let got = ask(DOC, (0, 14), true, vec![sweep(0, cut, None, 65_536), sweep(cut, 14 - cut, None, 65_536)]).1;
        let both: Hits = got.into_iter().flat_map(|r| r.unwrap().0).collect();
        assert_eq!(both, all, "{cut}");
    }
    let got = ask(DOC, (0, 14), true, vec![sweep(0, 14, None, 2), sweep(7, 7, None, 2)]).1;
    assert_eq!(got, [Ok((all[..3].to_vec(), Some(7))), Ok((all[3..].to_vec(), None))]);
}

/// The space is the node's span: a format can't start before it, and a pattern can't go on behind it.
#[test]
fn the_span_is_the_space() {
    let (state, got, _) = ask(DOC, (5, 8), true, vec![sweep(5, 8, None, 9)]);
    assert_eq!((state, got), (RunState::Done, vec![Ok((hits(&[("zip", "magic-0", 6)]), None))]));
    for range in [(4, 8), (5, 9), (13, 1), (u64::MAX, 1), (6, u64::MAX)] {
        let (state, _, error) = ask(DOC, (5, 8), true, vec![sweep(range.0, range.1, None, 9)]);
        assert_eq!((state, error), (RunState::Failed, Some(("scope".into(), "sweep of a range outside the node's span".into()))), "{range:?}");
    }
    let other = Request::Sweep { id: 1, range: Extent { source: 7, offset: 5, length: 1 }, tags: None, align: 1, max: 1 };
    assert_eq!(ask(DOC, (5, 8), true, vec![other]).0, RunState::Failed);
}

/// The file is shorter than the span says: what is there is searched.
#[test]
fn a_cut_file() {
    let (state, got, _) = ask(DOC, (0, 1 << 40), true, vec![sweep(0, 1 << 40, None, 65_536), sweep(20, 100, None, 1)]);
    assert_eq!(state, RunState::Done);
    assert_eq!(got.iter().map(|r| r.as_ref().map(|(h, n)| (h.len(), *n))).collect::<Vec<_>>(), [Ok((4, None)), Ok((0, None))]);
}

#[test]
fn others_are_no_hunt() {
    assert_eq!(ask(DOC, (0, 14), false, vec![sweep(0, 14, None, 1)]).2, Some(("unsupported".into(), "sweep, judge and stats are only for a hunt".into())));
    let range = Extent { source: 1, offset: 0, length: 14 };
    let judge = Request::Judge { id: 1, range, hits: vec![msg::hunt::JudgeHit { entry: "zip", tag: "magic-0", offset: 0 }] };
    let (state, got, _) = ask(DOC, (0, 14), true, vec![judge, Request::Stats { id: 1, range, block: 256 }]);
    assert_eq!((state, got), (RunState::Done, vec![Err(ErrorCode::Unsupported), Err(ErrorCode::Unsupported)]));
}
