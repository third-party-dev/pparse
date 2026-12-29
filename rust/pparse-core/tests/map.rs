//! Mapped sources (spec/step-contract.md, "Maps"): the shared vectors (spec/vectors/map.json), and what a large disk costs. The Python twin is test_mapped.py.
#![cfg(feature = "hunt")]

use pparse_cbor::{Limits, Value};
use pparse_core::{Config, Context, Driver, EndState, Extent, Plugins, SourceKind, Sources, Store, Trap, Unlimited};
use pparse_hunt::{Matcher, OwnTag};
use pparse_msg::map::{self, From, Piece};
use pparse_msg::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct Xor;

impl Context for Xor {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = Input::decode(input, &Limits::DEFAULT).unwrap();
        let data: Vec<u8> = i.windows.iter().flat_map(|w| w.data.iter().map(|b| b ^ 0x55)).collect();
        let (ops, requests, status) = if i.windows.is_empty() {
            (vec![], vec![Request::Bytes { id: 1, ranges: vec![i.span] }], Status::Wait)
        } else {
            (vec![Op::Emit { data: &data, checkpoint: None }], vec![], Status::Done(i.span.length))
        };
        let mut out = Vec::new();
        Output { live: false, state: Value::Null, ops, requests, status }.encode(&mut out);
        Ok(out)
    }
}

#[derive(Clone, Default)]
struct Scripted {
    outputs: Rc<RefCell<Vec<Option<Vec<u8>>>>>,
    asked: Rc<RefCell<Vec<String>>>,
}

impl Plugins for Scripted {
    fn version(&self, parser: &str) -> Option<String> {
        ["m", "xor"].contains(&parser).then(|| "1".into())
    }
    fn inputs(&self, _: &str) -> u64 {
        2
    }
    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        Some(if parser == "m" { Box::new(self.clone()) } else { Box::new(Xor) })
    }
}

impl Context for Scripted {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = Input::decode(input, &Limits::DEFAULT).unwrap();
        assert_eq!((i.span, &i.inputs[..], i.live, i.save), (e(1, 100, 1000), &[e(1, 2000, 500)][..], false, false));
        if i.windows.is_empty() {
            let (offset, length, _) = map::question(&i.state).unwrap();
            self.asked.borrow_mut().push(format!("{offset},{length}"));
        }
        let mut o = self.outputs.borrow_mut();
        let out = if o.len() > 1 { o.remove(0) } else { o[0].clone() };
        out.ok_or(Trap)
    }
}

struct File;

impl Sources for File {
    fn read(&mut self, r: Extent) -> Option<Vec<u8>> {
        Some((r.offset..(r.offset + r.length).min(4096)).map(|i| (i * i * 31 >> 5) as u8).collect())
    }
}

fn e(source: u64, offset: u64, length: u64) -> Extent {
    Extent { source, offset, length }
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn params(length: u64) -> Value<'static> {
    Value::Map(vec![(Value::Text("name"), Value::Text("disk")), (Value::Text("map"), Value::Int(length.into()))])
}

fn one(pattern: Vec<u8>) -> Matcher {
    Matcher::new(vec![("e".into(), OwnTag { name: "t".into(), bytes: pattern, mask: vec![], at: None, align: 1, checks: vec![], shape: None, before: false })])
}

/// What a parser asks of the host is not public, so it is asked by one.
fn ask(d: &mut Driver<Asking, File, Unlimited>, r: Request<'static>) -> String {
    *d.plugins_mut().request.borrow_mut() = Some(r);
    let root = d.add_root("asks", &Value::Null, &Value::Null, e(1, 0, 1)).unwrap();
    d.load(root).unwrap();
    d.plugins_mut().answer.take()
}

#[derive(Clone, Default)]
struct Asking {
    scripted: Scripted,
    request: Rc<RefCell<Option<Request<'static>>>>,
    answer: Rc<RefCell<String>>,
}

impl Plugins for Asking {
    fn version(&self, parser: &str) -> Option<String> {
        if parser == "asks" { Some("1".into()) } else { self.scripted.version(parser) }
    }
    fn inputs(&self, _: &str) -> u64 {
        2
    }
    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        if parser == "asks" { Some(Box::new(self.clone())) } else { self.scripted.context(parser) }
    }
}

impl Context for Asking {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = Input::decode(input, &Limits::DEFAULT).unwrap();
        let (requests, status) = match i.replies.first() {
            None => (self.request.take().into_iter().collect(), Status::Wait),
            Some(r) => {
                *self.answer.borrow_mut() = match r.result {
                    ReplyResult::Skipped(n) => n.to_string(),
                    ReplyResult::Scan(at) => at.map_or("null".into(), |n| n.to_string()),
                    _ => panic!(),
                };
                (vec![], Status::Done(0))
            }
        };
        let mut out = Vec::new();
        Output { live: false, state: Value::Null, ops: vec![], requests, status }.encode(&mut out);
        Ok(out)
    }
}

fn said(d: &mut Driver<Asking, File, Unlimited>, source: u64, length: u64, words: &str) -> String {
    let w: Vec<&str> = words.split(' ').collect();
    let n = |i: usize| w[i].parse::<u64>().unwrap();
    match w[0] {
        "asked" => d.plugins_mut().scripted.asked.take().join(" "),
        "sweep" => {
            let (hits, next) = d.sweep_with(&one(bytes(w[1])), e(source, 0, length), e(source, n(2), n(3) - n(2)), 1, n(4));
            let at: Vec<String> = hits.iter().map(|h| h.offset.to_string()).collect();
            format!("{} {}", at.join(","), next.map_or("null".into(), |n| n.to_string()))
        }
        "scan" => ask(d, Request::Scan { id: 1, pattern: bytes(w[1]).leak(), range: e(source, n(2), n(3)) }),
        "skip" => ask(d, Request::Skip { id: 1, range: e(source, n(1), n(2)) }),
        _ => {
            let data = d.read_range(e(source, n(1), n(2)));
            let got = data.len() as u64;
            let mut out: String = data.iter().map(|b| format!("{b:02x}")).collect();
            if got < n(2) {
                if let Some((code, message)) = d.why_short(e(source, n(1) + got, n(2) - got)) {
                    out += &format!(" {}: {message}", code.name());
                }
            }
            out
        }
    }
}

#[test]
fn vectors() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/vectors/map.json")).unwrap();
    let cases: Vec<Vec<&str>> = text.lines().filter(|l| l.len() > 2).map(|l| l.split('"').skip(1).step_by(2).collect()).collect();
    assert_eq!(cases.len(), 52);
    for c in cases {
        let length = c[1].strip_prefix("length ").unwrap().parse().unwrap();
        let (outs, does): (Vec<&str>, Vec<&str>) = c[2..].iter().partition(|t| t.starts_with("out "));
        let p = Asking::default();
        *p.scripted.outputs.borrow_mut() = outs.iter().map(|t| (t[4..] != *"trap").then(|| bytes(&t[4..]))).collect();
        let mut store = Store::new();
        store.source_add("x", SourceKind::File, EndState::Final(4096));
        let mut d = Driver::new(store, p, File, Unlimited, Config::default());
        let source = d.derive_create("m", &params(length), &[e(1, 100, 1000), e(1, 2000, 500)]).unwrap();
        let row = d.store.source(source).unwrap();
        assert_eq!((row.end, row.unipath.as_str()), (EndState::Final(length), "x#dat+slice:/?offset=100&length=1000#dat+disk:/"));
        for pair in does.chunks(2) {
            assert_eq!(format!("= {}", said(&mut d, source, length, pair[0])), pair[1], "{}: {}", c[0], pair[0]);
        }
        assert_eq!(d.store.sources().count(), 2);
    }
}

/// A disk of blocks of 64 KiB. The image has a table with the place of each, as u32 (0 is nothing), and then the blocks.
#[derive(Clone)]
struct Disk {
    blocks: u64,
    /// The only block that is there, or all are the first one.
    there: Option<u64>,
    questions: Rc<Cell<u64>>,
    read: Rc<Cell<u64>>,
}

impl Plugins for Disk {
    fn version(&self, _: &str) -> Option<String> {
        Some("1".into())
    }
    fn context(&mut self, _: &str) -> Option<Box<dyn Context>> {
        Some(Box::new(self.clone()))
    }
}

impl Sources for Disk {
    fn read(&mut self, r: Extent) -> Option<Vec<u8>> {
        self.read.set(self.read.get() + r.length);
        let one = |i: u64| match self.there {
            _ if i >= 4 * self.blocks => (i >> 8) as u8,
            Some(b) => u8::from(i == 4 * b),
            None => u8::from(i % 4 == 0),
        };
        Some((r.offset..r.offset + r.length).map(one).collect())
    }
}

impl Context for Disk {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = Input::decode(input, &Limits::DEFAULT).unwrap();
        let (offset, _, _) = map::question(&i.state).unwrap();
        let first = offset >> 16;
        let mut pieces: Vec<Piece> = Vec::new();
        for (n, v) in i.windows.iter().flat_map(|w| w.data.chunks_exact(4)).enumerate() {
            let size = 65536 - if n == 0 { offset & 65535 } else { 0 };
            let v = u64::from(u32::from_le_bytes(v.try_into().unwrap()));
            let full = pieces.len() == 4096;
            match pieces.last_mut() {
                Some(Piece { length, from: From::Fill(0) }) if v == 0 => *length += size,
                _ if full => break,
                _ if v == 0 => pieces.push(Piece { length: size, from: From::Fill(0) }),
                _ => pieces.push(Piece { length: size, from: From::Span(e(1, 4 * self.blocks + v * 65536 - size, size)) }),
            }
        }
        let out = if pieces.is_empty() {
            self.questions.set(self.questions.get() + 1);
            let range = e(1, 4 * first, (4 * (self.blocks - first)).min(1 << 18));
            Output { live: false, state: i.state.clone(), ops: vec![], requests: vec![Request::Bytes { id: 1, ranges: vec![range] }], status: Status::Wait }
        } else {
            Output { live: false, state: Value::List(pieces.into_iter().map(Piece::value).collect()), ops: vec![], requests: vec![], status: Status::Done(0) }
        };
        let mut b = Vec::new();
        out.encode(&mut b);
        Ok(b)
    }
}

fn disk(blocks: u64, there: Option<u64>, config: Config) -> (Driver<Disk, Disk, Unlimited>, Disk, u64) {
    let p = Disk { blocks, there, questions: Default::default(), read: Default::default() };
    let mut store = Store::new();
    store.source_add("x", SourceKind::File, EndState::Final(4 * blocks + 65536));
    let mut d = Driver::new(store, p.clone(), p.clone(), Unlimited, config);
    let source = d.derive_create("m", &params(blocks << 16), &[e(1, 0, 4 * blocks + 65536)]).unwrap();
    (d, p, source)
}

#[test]
fn a_read_near_the_end_of_a_terabyte() {
    let (blocks, there) = (1 << 24, (1 << 24) - 3);
    let (mut d, p, source) = disk(blocks, Some(there), Config::default());
    assert_eq!(d.read_range(e(source, (there << 16) - 2, 4)), [0, 0, 0, 0]);
    assert_eq!(d.read_range(e(source, (there << 16) + 255, 2)), [0, 1]);
    assert_eq!(p.questions.get(), 1);
    assert!(p.read.get() < 1 << 19);
    // All of it is looked through, and nothing is read but the tables.
    let (hits, next) = d.sweep_with(&one(vec![0, 1, 1]), e(source, 0, blocks << 16), e(source, 0, blocks << 16), 1, 9);
    assert_eq!((hits.iter().map(|h| h.offset).collect::<Vec<_>>(), next), (vec![(there << 16) + 255], None));
    assert!(p.questions.get() < 300 && p.read.get() < 80 << 20);
}

/// An image of 5 MB with a disk of 64 GiB in it, in which each block is the same: a hunt gives up after a while.
#[test]
fn a_block_a_million_times() {
    let (mut d, _, source) = disk(1 << 20, None, Config { hunt: true, hunt_decoded: Some(1 << 24), ..Config::default() });
    assert_eq!(d.sweep_with(&one(b"none".to_vec()), e(source, 0, 1 << 36), e(source, 0, 1 << 36), 1, 9).1, None);
    let (mut d, _, source) = disk(1 << 20, None, Config::default());
    assert_eq!(d.sweep_with(&one(b"none".to_vec()), e(source, 0, 1 << 36), e(source, 0, 1 << 36), 1, 9).1, Some(1 << 26));
}
