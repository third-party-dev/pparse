//! Codecs whose state stays in the plugin (host-semantics rules 45 to 47): several streams at once, more than the host keeps
//! live, reading backwards, a fresh context for each step, and a context that is lost.

use pparse_cbor::{Limits, Value};
use pparse_core::{Config, Context, Driver, Extent, Plugins, RunState, SourceKind, Sources, Store, Trap, Unlimited};
use pparse_msg as msg;
use pparse_msg::{Op, Request, Status};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

const FILES: u64 = 7;
const LENGTH: u64 = 1000;

fn byte(source: u64, at: u64) -> u8 {
    (source * 31 + at * 7) as u8
}

#[derive(Default)]
struct Seen {
    steps: u64,
    saves: u64,
    most_live: usize,
    /// Trap at these steps.
    traps: Vec<u64>,
    no_save: bool,
}

/// Adds up the bytes so far, so a wrong state shows. Emits 10 sums a step.
struct Sum {
    live: BTreeMap<(u64, u64), (u64, u8)>,
    seen: Rc<RefCell<Seen>>,
}

impl Context for Sum {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = msg::Input::decode(input, &Limits::DEFAULT).unwrap();
        let mut seen = self.seen.borrow_mut();
        seen.steps += 1;
        if seen.traps.contains(&seen.steps) {
            return Err(Trap);
        }
        let key = (i.node.id, i.node.generation);
        let (at, sum) = match (&i.state, i.live) {
            (Value::Null, true) => self.live.remove(&key).expect("a live state"),
            (Value::Null, false) => (i.span.offset, 0),
            (Value::Int(n), false) => ((n >> 8) as u64, *n as u8),
            _ => panic!("state"),
        };
        let mut out = msg::Output { live: false, state: Value::Null, ops: vec![], requests: vec![], status: Status::Again };
        let mut data = vec![];
        if i.save {
            seen.saves += 1;
            assert!(i.windows.is_empty());
            out.state = if seen.no_save { Value::Null } else { Value::Int(i128::from(at) << 8 | i128::from(sum)) };
            out.live = seen.no_save;
        } else if let Some(w) = i.windows.first() {
            assert_eq!(w.range.offset, at);
            let mut sum = sum;
            for b in w.data {
                sum = sum.wrapping_add(*b);
                data.push(sum);
            }
            if data.is_empty() {
                out.status = Status::Done(at - i.span.offset);
            } else {
                out.live = true;
                self.live.insert(key, (at + data.len() as u64, sum));
                out.ops.push(Op::Emit { data: &data, checkpoint: None });
            }
        } else {
            out.live = true;
            out.status = Status::Wait;
            out.requests.push(Request::Bytes { id: 1, ranges: vec![Extent { source: i.span.source, offset: at, length: 10 }] });
            self.live.insert(key, (at, sum));
        }
        seen.most_live = seen.most_live.max(self.live.len());
        let mut b = Vec::new();
        out.encode(&mut b);
        Ok(b)
    }
}

struct Asks;

impl Context for Asks {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = msg::Input::decode(input, &Limits::DEFAULT).unwrap();
        let mut out = msg::Output { live: false, state: Value::Null, ops: vec![], requests: vec![], status: Status::Done(0) };
        if i.replies.is_empty() {
            out.status = Status::Wait;
            out.requests = (1..=FILES).map(|s| Request::Derive { id: s, codec: "sum", params: Value::Null, inputs: vec![Extent { source: s, offset: 0, length: LENGTH }] }).collect();
        }
        let mut b = Vec::new();
        out.encode(&mut b);
        Ok(b)
    }
}

struct Plug(Rc<RefCell<Seen>>);

impl Plugins for Plug {
    fn version(&self, _: &str) -> Option<String> {
        Some("1".into())
    }
    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        if parser == "asks" { Some(Box::new(Asks)) } else { Some(Box::new(Sum { live: BTreeMap::new(), seen: self.0.clone() })) }
    }
}

struct Docs;

impl Sources for Docs {
    fn read(&mut self, r: Extent) -> Option<Vec<u8>> {
        (r.offset + r.length <= LENGTH).then(|| self.read_up_to(r))
    }
    fn read_up_to(&mut self, r: Extent) -> Vec<u8> {
        (r.offset..(r.offset + r.length).min(LENGTH)).map(|at| byte(r.source, at)).collect()
    }
}

/// A driver with a derived source for each file: (derived source, its file).
fn driver(config: Config, seen: &Rc<RefCell<Seen>>) -> (Driver<Plug, Docs, Unlimited>, Vec<(u64, u64)>) {
    let mut store = Store::new();
    for s in 1..=FILES {
        store.source_add(&format!("file:///{s}"), SourceKind::File, pparse_core::EndState::Final(LENGTH));
    }
    let mut d = Driver::new(store, Plug(seen.clone()), Docs, Unlimited, config);
    let root = d.add_root("asks", &Value::Null, &Value::Null, Extent { source: 1, offset: 0, length: LENGTH }).unwrap();
    assert_eq!(d.load(root), Ok(RunState::Done));
    let derived: Vec<(u64, u64)> = d.store.sources().filter(|s| s.kind == SourceKind::Derived).map(|s| (s.id, s.derivation.as_ref().unwrap().inputs[0].source)).collect();
    assert_eq!(derived.len() as u64, FILES);
    (d, derived)
}

fn check(config: Config, seen: Seen) -> (Rc<RefCell<Seen>>, Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let seen = Rc::new(RefCell::new(seen));
    let (mut d, derived) = driver(config, &seen);
    let (mut got, mut want) = (vec![], vec![]);
    // Forwards in turns, and now and then back to the start.
    for round in 0..40u64 {
        let (id, source) = derived[(round * 5 % FILES) as usize];
        let at = if round % 11 == 10 { 3 } else { round * 24 };
        got.push(d.read_range(Extent { source: id, offset: at, length: 40 }));
        let mut sum = 0u8;
        let all: Vec<u8> = (0..LENGTH)
            .map(|i| {
                sum = sum.wrapping_add(byte(source, i));
                sum
            })
            .collect();
        want.push(all[at as usize..(at + 40).min(LENGTH) as usize].to_vec());
    }
    (seen, got, want)
}

fn small() -> Config {
    Config { derived_keep: 50, ..Config::default() }
}

#[test]
fn streams_do_not_mix_and_few_are_live() {
    let (seen, got, want) = check(small(), Seen::default());
    assert_eq!(got, want);
    let seen = seen.borrow();
    assert!(seen.saves > 0);
    // The fifth one is there while the oldest is saved.
    assert_eq!(seen.most_live, 5);
}

#[test]
fn a_fresh_context_for_each_step() {
    let (seen, got, want) = check(Config { reuse_contexts: false, ..small() }, Seen::default());
    assert_eq!(got, want);
    assert_eq!(seen.borrow().most_live, 1);
}

#[test]
fn a_state_that_cannot_be_saved_starts_again() {
    let (_, got, want) = check(small(), Seen { no_save: true, ..Seen::default() });
    assert_eq!(got, want);
}

#[test]
fn a_lost_context_starts_again() {
    for at in [1, 2, 9, 60, 200] {
        let (_, got, want) = check(small(), Seen { traps: vec![at], ..Seen::default() });
        assert_eq!(got, want, "{at}");
    }
}

/// To ask for the end first, as a parser does to know how long a stream is, keeps what was decoded if it is not much.
#[test]
fn the_end_first_is_decoded_once() {
    let seen = Rc::new(RefCell::new(Seen::default()));
    #[cfg(feature = "hunt")]
    let configs = [Config::default(), Config { hunt: true, ..Config::default() }];
    #[cfg(not(feature = "hunt"))]
    let configs = [Config::default()];
    for config in configs {
        let (mut d, derived) = driver(config, &seen);
        for (id, _) in &derived {
            assert_eq!(d.derived_finish(*id).unwrap().length, LENGTH);
        }
        let steps = seen.borrow().steps;
        for (id, _) in &derived {
            assert_eq!(d.read_range(Extent { source: *id, offset: 0, length: LENGTH }).len() as u64, LENGTH);
        }
        assert_eq!(seen.borrow().steps, steps);
    }
}
