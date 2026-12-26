//! The host primitives: bytes, skip, scan and digest answered from sources, with short windows
//! at the end of a source (host-semantics rules 21 and 22), and the derive stub.

use pparse_cbor::{Limits, Value};
use pparse_core::{
    Answer, Config, Context, Driver, EndState as StoreEnd, Extent, NodeRef, Plugins, RunState, Sources, SourceKind, Store, Trap, Unlimited,
};
use pparse_msg as msg;
use pparse_msg::{Request, Status};
use std::cell::RefCell;
use std::rc::Rc;

/// What the probe plugin saw in its second step.
#[derive(Debug, Default, PartialEq)]
struct Seen {
    windows: Vec<(u64, Extent, Vec<u8>)>,
    replies: Vec<String>,
    ends: Vec<(u64, String)>,
    steps: usize,
}

type Requests = Vec<Request<'static>>;

/// A plugin that asks for `requests` in its first step and records every answer it is given.
struct Probe {
    requests: Rc<RefCell<Requests>>,
    seen: Rc<RefCell<Seen>>,
}

struct ProbeCtx {
    requests: Rc<RefCell<Requests>>,
    seen: Rc<RefCell<Seen>>,
}

impl Context for ProbeCtx {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = msg::Input::decode(input, &Limits::DEFAULT).unwrap();
        let mut seen = self.seen.borrow_mut();
        seen.steps += 1;
        let out = if i.windows.is_empty() && i.replies.is_empty() {
            msg::Output { live: false, state: i.state.clone(), ops: vec![], requests: self.requests.borrow().clone(), status: Status::Wait }
        } else {
            for w in &i.windows {
                seen.windows.push((w.request, w.range, w.data.to_vec()));
            }
            for r in &i.replies {
                seen.replies.push(format!("{}:{:?}", r.id, r.result));
            }
            seen.ends = i.ends.iter().map(|e| (e.source, format!("{:?}", e.end))).collect();
            msg::Output { live: false, state: i.state.clone(), ops: vec![], requests: vec![], status: Status::Done(0) }
        };
        let mut b = Vec::new();
        out.encode(&mut b);
        Ok(b)
    }
}

impl Plugins for Probe {
    fn version(&self, _: &str) -> Option<String> {
        Some("1".into())
    }
    fn context(&mut self, _: &str) -> Option<Box<dyn Context>> {
        Some(Box::new(ProbeCtx { requests: self.requests.clone(), seen: self.seen.clone() }))
    }
}

/// Source 1: `data`, short reads at its end, as a file would be.
struct Doc(Rc<RefCell<Vec<u8>>>);

impl Sources for Doc {
    fn read(&mut self, r: Extent) -> Option<Vec<u8>> {
        let d = self.0.borrow();
        let (s, e) = (r.offset as usize, (r.offset + r.length) as usize);
        (e <= d.len()).then(|| d[s..e].to_vec())
    }
    fn read_up_to(&mut self, r: Extent) -> Vec<u8> {
        let d = self.0.borrow();
        let s = (r.offset as usize).min(d.len());
        let e = ((r.offset + r.length) as usize).min(d.len());
        d[s..e].to_vec()
    }
}

struct Rig {
    d: Driver<Probe, Doc, Unlimited>,
    root: NodeRef,
    seen: Rc<RefCell<Seen>>,
    data: Rc<RefCell<Vec<u8>>>,
}

fn rig(data: Vec<u8>, end: StoreEnd, requests: Requests, config: Config) -> Rig {
    let seen = Rc::new(RefCell::new(Seen::default()));
    let reqs = Rc::new(RefCell::new(requests));
    let data = Rc::new(RefCell::new(data));
    let mut store = Store::new();
    store.source_add("file:///d", SourceKind::File, end);
    let mut d = Driver::new(store, Probe { requests: reqs, seen: seen.clone() }, Doc(data.clone()), Unlimited, config);
    let root = d.add_root("probe", &Value::Null, &Value::Null, Extent { source: 1, offset: 0, length: 4 }).unwrap();
    Rig { d, root, seen, data }
}

fn ext(offset: u64, length: u64) -> Extent {
    Extent { source: 1, offset, length }
}

fn indexed(n: usize) -> Vec<u8> {
    (0..n).map(|i| i as u8).collect()
}

#[test]
fn bytes_batches_ranges_into_one_window_each_tagged_with_the_request() {
    let mut r = rig(indexed(100), StoreEnd::Final(100), vec![Request::Bytes { id: 7, ranges: vec![ext(0, 4), ext(10, 4), ext(90, 10)] }], Config::default());
    assert_eq!(r.d.load(r.root).unwrap(), RunState::Done);
    let seen = r.seen.borrow();
    assert_eq!(
        seen.windows,
        [(7, ext(0, 4), vec![0, 1, 2, 3]), (7, ext(10, 4), vec![10, 11, 12, 13]), (7, ext(90, 10), (90..100).collect::<Vec<u8>>())]
    );
    assert_eq!(seen.ends, [(1, "Final(100)".to_string())]);
    assert_eq!(seen.steps, 2);
    assert!(r.d.store.requests(r.root).unwrap().is_empty(), "answered");
}

#[test]
fn a_final_end_gives_a_short_window() {
    let mut r = rig(indexed(6), StoreEnd::Final(6), vec![Request::Bytes { id: 1, ranges: vec![ext(4, 8)] }], Config::default());
    assert_eq!(r.d.load(r.root).unwrap(), RunState::Done);
    let seen = r.seen.borrow();
    assert_eq!(seen.windows, [(1, ext(4, 8), vec![4, 5])], "the window is shorter than asked; `ends` says why");
    assert_eq!(seen.ends, [(1, "Final(6)".to_string())]);
    assert!(!r.d.store.node(r.root).unwrap().truncated);
}

#[test]
fn a_pending_end_leaves_the_node_waiting_until_the_source_grows() {
    let mut r = rig(indexed(6), StoreEnd::Pending(6), vec![Request::Bytes { id: 1, ranges: vec![ext(4, 6)] }], Config::default());
    assert_eq!(r.d.load(r.root).unwrap(), RunState::Waiting, "bytes 6..10 do not exist yet");
    assert!(!r.d.store.node(r.root).unwrap().truncated, "it may still arrive");
    assert_eq!(r.d.store.requests(r.root).unwrap().len(), 1, "the request stays with the node");
    assert_eq!(r.seen.borrow().steps, 1);

    // The file grows: the request is answered and the node resumes from its last committed state.
    r.data.borrow_mut().extend(6..10u8);
    r.d.store.source_set_end(1, StoreEnd::Pending(10)).unwrap();
    r.d.source_changed(1);
    r.d.resume().unwrap();
    assert_eq!(r.d.run_state(r.root), RunState::Done);
    assert_eq!(r.seen.borrow().windows, [(1, ext(4, 6), vec![4, 5, 6, 7, 8, 9])]);
    assert_eq!(r.seen.borrow().ends, [(1, "Pending(10)".to_string())]);
}

#[test]
fn a_range_beyond_a_final_end_marks_the_node_truncated_and_keeps_its_request() {
    let mut r = rig(indexed(6), StoreEnd::Final(6), vec![Request::Bytes { id: 1, ranges: vec![ext(8, 4)] }], Config::default());
    assert_eq!(r.d.load(r.root).unwrap(), RunState::Waiting);
    let v = r.d.store.node(r.root).unwrap();
    assert!(v.truncated);
    assert_eq!(v.state, Value::Null, "last state kept");
    assert_eq!(r.d.store.requests(r.root).unwrap().len(), 1);
}

#[test]
fn growth_to_a_final_end_resumes_a_truncated_node() {
    let mut r = rig(indexed(6), StoreEnd::Final(6), vec![Request::Bytes { id: 1, ranges: vec![ext(8, 4)] }], Config::default());
    r.d.load(r.root).unwrap();
    assert!(r.d.store.node(r.root).unwrap().truncated);
    r.data.borrow_mut().extend(6..12u8);
    r.d.store.source_set_end(1, StoreEnd::Final(12)).unwrap();
    r.d.source_changed(1);
    r.d.resume().unwrap();
    assert_eq!(r.d.run_state(r.root), RunState::Done);
    assert!(!r.d.store.node(r.root).unwrap().truncated);
    assert_eq!(r.seen.borrow().windows, [(1, ext(8, 4), vec![8, 9, 10, 11])]);
}

#[test]
fn windows_are_cut_to_the_byte_budget() {
    let cfg = Config { budget: msg::Budget { substeps: 1, ops: 10, bytes: 4 }, ..Config::default() };
    let mut r = rig(indexed(20), StoreEnd::Final(20), vec![Request::Bytes { id: 1, ranges: vec![ext(0, 10), ext(10, 2)] }], cfg);
    assert_eq!(r.d.load(r.root).unwrap(), RunState::Done, "a short window is not an error");
    let w: Vec<usize> = r.seen.borrow().windows.iter().map(|w| w.2.len()).collect();
    assert_eq!(w, [4, 0], "four bytes in all; the plugin asks again for the rest");
}

#[test]
fn skip_reports_how_much_of_a_range_exists_now() {
    for (end, want) in [(StoreEnd::Final(6), 6), (StoreEnd::Pending(4), 4), (StoreEnd::Unknown, 6)] {
        let mut r = rig(indexed(6), end, vec![Request::Skip { id: 3, range: ext(0, 10) }], Config::default());
        assert_eq!(r.d.load(r.root).unwrap(), RunState::Done);
        assert_eq!(r.seen.borrow().replies, [format!("3:Skipped({want})")], "{end:?}");
    }
}

#[test]
fn scan_returns_absolute_offsets_across_chunk_boundaries() {
    let mut data = vec![0u8; 200_000];
    data[65_533..65_539].copy_from_slice(b"NEEDLE"); // straddles the 64 KiB chunk edge
    data[10..14].copy_from_slice(b"HEAD");
    let cases: Vec<(Extent, &[u8], &str)> = vec![
        (ext(0, 200_000), b"NEEDLE", "Scan(Some(65533))"),
        (ext(0, 200_000), b"HEAD", "Scan(Some(10))"),
        (ext(5, 100), b"HEAD", "Scan(Some(10))"),
        (ext(11, 200_000), b"HEAD", "Scan(None)"),
        (ext(0, 65_536), b"NEEDLE", "Scan(None)"),
        (ext(0, 65_539), b"NEEDLE", "Scan(Some(65533))"),
        (ext(199_990, 100), b"NEEDLE", "Scan(None)"),
        (ext(20, 10), b"", "Scan(Some(20))"),
    ];
    for (range, pat, want) in cases {
        let mut r = rig(
            data.clone(),
            StoreEnd::Final(200_000),
            vec![Request::Scan { id: 2, pattern: Box::leak(pat.to_vec().into_boxed_slice()), range }],
            Config::default(),
        );
        assert_eq!(r.d.load(r.root).unwrap(), RunState::Done);
        assert_eq!(r.seen.borrow().replies, [format!("2:{want}")], "{range:?} {:?}", String::from_utf8_lossy(pat));
    }
}

#[test]
fn digest_answers_crc32_crc32c_and_sha256() {
    let data = b"123456789abc".to_vec();
    let digest = |algorithm, range| {
        let mut r = rig(data.clone(), StoreEnd::Final(12), vec![Request::Digest { id: 4, algorithm, range }], Config::default());
        r.d.load(r.root).unwrap();
        let s = r.seen.borrow().replies.clone();
        s
    };
    assert_eq!(digest(msg::Algorithm::Crc32, ext(0, 9)), ["4:Digest([203, 244, 57, 38])"], "0xCBF43926");
    assert_eq!(digest(msg::Algorithm::Crc32c, ext(0, 9)), ["4:Digest([227, 6, 146, 131])"], "0xE3069283");
    let sha = digest(msg::Algorithm::Sha256, ext(9, 3));
    let want = pparse_digest::sha256(b"abc");
    assert_eq!(sha, [format!("4:Digest({:?})", &want[..])]);
    assert!(digest(msg::Algorithm::Sha256, ext(9, 4))[0].starts_with("4:Error(StepError { code: Truncated"), "past the end");
}

#[test]
fn digest_of_a_large_range_is_computed_in_chunks() {
    let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 + 3) as u8).collect();
    let mut r = rig(data.clone(), StoreEnd::Final(300_000), vec![Request::Digest { id: 1, algorithm: msg::Algorithm::Crc32, range: ext(0, 300_000) }], Config::default());
    r.d.load(r.root).unwrap();
    let want = pparse_digest::crc32(&data).to_be_bytes();
    assert_eq!(r.seen.borrow().replies, [format!("1:Digest({:?})", &want[..])]);
}

#[test]
fn derive_with_two_inputs_is_unsupported_until_resolvers_exist() {
    let req = Request::Derive { id: 5, codec: "gzip", params: Value::Null, inputs: vec![ext(0, 4), ext(4, 4)] };
    let mut r = rig(indexed(8), StoreEnd::Final(8), vec![req], Config::default());
    assert_eq!(r.d.load(r.root).unwrap(), RunState::Done);
    assert!(r.seen.borrow().replies[0].starts_with("5:Error(StepError { code: Unsupported"));
}

#[test]
fn unsolicited_answers_still_need_an_outstanding_request() {
    let mut r = rig(indexed(8), StoreEnd::Pending(2), vec![Request::Bytes { id: 1, ranges: vec![ext(0, 8)] }], Config::default());
    assert_eq!(r.d.load(r.root).unwrap(), RunState::Waiting);
    assert!(r.d.provide(r.root, Answer::Skipped { request: 99, available: 1 }).is_err());
}
