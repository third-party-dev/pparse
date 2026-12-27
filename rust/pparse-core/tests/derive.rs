//! Derived sources with a mock codec (`xor`: every byte xor 0x55): lazy decoding, windows into the
//! derived data, resuming from a checkpoint behind the kept window, holes, and the unipath of the
//! derived source. params: `{"chunk": n, "cp": bool, "hole_at": n or null}`.

use pparse_cbor::{Limits, Value};
use pparse_core::{Config, Context, Driver, EndState as StoreEnd, Extent, Plugins, RunState, SourceKind, Sources, Store, Trap, Unlimited};
use pparse_msg as msg;
use pparse_msg::{ErrorCode, Op, Request, Status, StepError};

const KEY: u8 = 0x55;

struct Xor;

fn param(fixed: &msg::Fixed, name: &str) -> Option<u64> {
    let msg::Fixed::Full { value, .. } = fixed else { return None };
    let Value::Map(m) = value else { return None };
    m.iter().find_map(|(k, v)| match (k, v) {
        (Value::Text(k), Value::Int(i)) if *k == name => Some(*i as u64),
        _ => None,
    })
}

struct XorCtx {
    chunk: u64,
    cp: bool,
    hole_at: Option<u64>,
}

impl Context for XorCtx {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = msg::Input::decode(input, &Limits::DEFAULT).unwrap();
        // The state is the absolute input offset of the next chunk (null at the start of the span).
        let pos = match i.state {
            Value::Int(n) => n as u64,
            _ => i.span.offset,
        };
        let mut ops = vec![];
        let mut requests = vec![];
        let mut state = i.state.clone();
        let status;
        let data: Vec<u8>;
        match i.windows.first() {
            None => {
                requests.push(Request::Bytes { id: 1, ranges: vec![Extent { source: i.span.source, offset: pos, length: self.chunk }] }.into_owned());
                status = Status::Wait;
                data = vec![];
            }
            Some(w) if w.data.is_empty() => {
                status = Status::Done(pos - i.span.offset);
                data = vec![];
            }
            Some(w) => {
                let at = w.range.offset;
                if self.hole_at == Some(at / self.chunk) {
                    ops.push(Op::Hole { length: w.data.len() as u64, error: StepError { code: ErrorCode::Malformed, message: "bad chunk" } });
                    data = vec![];
                } else {
                    data = w.data.iter().map(|b| b ^ KEY).collect();
                }
                let n = pos + w.data.len() as u64;
                if self.cp && data.len() as u64 == self.chunk {
                    ops.push(Op::Emit { data: &data, checkpoint: Some((n, Value::Int(n as i128))) });
                } else if !data.is_empty() {
                    ops.push(Op::Emit { data: &data, checkpoint: None });
                }
                state = Value::Int(n as i128);
                status = Status::Again;
            }
        }
        let out = msg::Output { live: false, state, ops, requests, status };
        let mut b = Vec::new();
        out.encode(&mut b);
        Ok(b)
    }
}

trait Own {
    fn into_owned(self) -> Request<'static>;
}
impl Own for Request<'static> {
    fn into_owned(self) -> Request<'static> {
        self
    }
}

/// Two inputs: each byte of the first xor the byte at the same place in the second. It also asks for what it was not given.
struct Mix;

impl Context for Mix {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = msg::Input::decode(input, &Limits::DEFAULT).unwrap();
        let [other] = i.inputs[..] else { panic!("one more input") };
        let at = if let Value::Int(n) = i.state { n as u64 } else { i.span.offset };
        let mut data = Vec::new();
        let mut out = msg::Output { live: false, state: Value::Int(at.into()), ops: vec![], requests: vec![], status: Status::Wait };
        if let [a, b, stray] = &i.windows[..] {
            assert!(stray.data.is_empty());
            data.extend(a.data.iter().zip(b.data).map(|(x, y)| x ^ y));
            out.state = Value::Int((at + a.data.len() as u64).into());
            out.status = match (a.data.len(), b.data.len()) {
                (0, _) => Status::Done(0),
                (a, b) if a == b => Status::Again,
                _ => Status::Failed(StepError { code: ErrorCode::Truncated, message: "short" }),
            };
            if a.data.is_empty() {
                out.state = Value::Null;
            } else {
                out.ops.push(Op::Emit { data: &data, checkpoint: None });
            }
        } else {
            let ranges = vec![Extent { source: i.span.source, offset: at, length: 7 }, Extent { source: other.source, offset: other.offset + at - i.span.offset, length: 7 }];
            let stray = vec![Extent { source: other.source, offset: other.offset + other.length + 1, length: 5 }];
            out.requests = vec![Request::Bytes { id: 1, ranges }, Request::Bytes { id: 2, ranges: stray }];
        }
        let mut b = Vec::new();
        out.encode(&mut b);
        Ok(b)
    }
}

/// `probe` asks for one derive on its first step and records the answer; `xor` is the codec.
struct Plug {
    derive: std::rc::Rc<std::cell::RefCell<Request<'static>>>,
    answer: std::rc::Rc<std::cell::RefCell<Option<u64>>>,
}

struct Probe {
    derive: std::rc::Rc<std::cell::RefCell<Request<'static>>>,
    answer: std::rc::Rc<std::cell::RefCell<Option<u64>>>,
}

impl Context for Probe {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = msg::Input::decode(input, &Limits::DEFAULT).unwrap();
        let out = match i.replies.first() {
            None => msg::Output { live: false, state: Value::Null, ops: vec![], requests: vec![self.derive.borrow().clone()], status: Status::Wait },
            Some(r) => {
                *self.answer.borrow_mut() = match r.result {
                    msg::ReplyResult::Source(s) => Some(s),
                    msg::ReplyResult::Digest(d) => Some(u32::from_be_bytes(d.try_into().unwrap()).into()),
                    _ => None,
                };
                msg::Output { live: false, state: Value::Null, ops: vec![], requests: vec![], status: Status::Done(0) }
            }
        };
        let mut b = Vec::new();
        out.encode(&mut b);
        Ok(b)
    }
}

/// Asks for ranges that end before a hole, begin in it, and are behind it; it ends after as many bytes as it got.
struct Reader;

impl Context for Reader {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = msg::Input::decode(input, &Limits::DEFAULT).unwrap();
        let ranges = [(8, 16), (16, 4), (24, 4)].map(|(offset, length)| Extent { source: i.span.source, offset, length }).to_vec();
        let (requests, status) = if i.windows.is_empty() { (vec![Request::Bytes { id: 1, ranges }], Status::Wait) } else { (vec![], Status::Done(i.windows.iter().map(|w| w.data.len() as u64).sum())) };
        let mut b = Vec::new();
        msg::Output { live: false, state: Value::Null, ops: vec![], requests, status }.encode(&mut b);
        Ok(b)
    }
}

impl Plugins for Plug {
    fn version(&self, _: &str) -> Option<String> {
        Some("1".into())
    }
    fn inputs(&self, codec: &str) -> u64 {
        if codec == "mix" { 2 } else { 1 }
    }
    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        // The codec's fixed state arrives on its first input; read it lazily.
        match parser {
            "mix" => Some(Box::new(Mix)),
            "reader" => Some(Box::new(Reader)),
            "probe" => Some(Box::new(Probe { derive: self.derive.clone(), answer: self.answer.clone() })),
            _ => Some(Box::new(Lazy { inner: None })),
        }
    }
}

struct Lazy {
    inner: Option<XorCtx>,
}

impl Context for Lazy {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        if self.inner.is_none() {
            let i = msg::Input::decode(input, &Limits::DEFAULT).unwrap();
            self.inner = Some(XorCtx { chunk: param(&i.fixed, "chunk").unwrap_or(4), cp: param(&i.fixed, "cp") == Some(1), hole_at: param(&i.fixed, "hole_at") });
        }
        self.inner.as_mut().unwrap().step(input)
    }
}

struct Doc(Vec<u8>);

impl Sources for Doc {
    fn read(&mut self, r: Extent) -> Option<Vec<u8>> {
        let (s, e) = (r.offset as usize, (r.offset + r.length) as usize);
        (e <= self.0.len()).then(|| self.0[s..e].to_vec())
    }
    fn read_up_to(&mut self, r: Extent) -> Vec<u8> {
        let s = (r.offset as usize).min(self.0.len());
        let e = ((r.offset + r.length) as usize).min(self.0.len());
        self.0[s..e].to_vec()
    }
}

fn input(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 251) as u8).collect()
}

fn decoded(n: usize) -> Vec<u8> {
    input(n).iter().map(|b| b ^ KEY).collect()
}

struct Rig {
    d: Driver<Plug, Doc, Unlimited>,
    derived: u64,
    derive: std::rc::Rc<std::cell::RefCell<Request<'static>>>,
    answer: std::rc::Rc<std::cell::RefCell<Option<u64>>>,
}

impl Rig {
    /// Another one, of a part of the file.
    fn more(&mut self, params: Value<'static>, offset: u64, length: u64) -> u64 {
        self.ask(Request::Derive { id: 1, codec: "xor", params, inputs: vec![Extent { source: 1, offset, length }] }).expect("a source")
    }

    fn crc(&mut self, range: Extent) -> Option<u64> {
        self.ask(Request::Digest { id: 1, algorithm: msg::Algorithm::Crc32, range })
    }

    fn ask(&mut self, r: Request<'static>) -> Option<u64> {
        *self.derive.borrow_mut() = r;
        let root = self.d.add_root("probe", &Value::Null, &Value::Null, Extent { source: self.derived, offset: 0, length: 4 }).unwrap();
        assert_eq!(self.d.load(root).unwrap(), RunState::Done);
        *self.answer.borrow()
    }
}

fn rig(n: usize, params: Value<'static>, config: Config) -> Rig {
    let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
    let derive = Request::Derive { id: 1, codec: "xor", params, inputs: vec![Extent { source: 1, offset: 0, length: n as u64 }] };
    let derive = std::rc::Rc::new(std::cell::RefCell::new(derive));
    let mut store = Store::new();
    store.source_add("file:///in.bin", SourceKind::File, StoreEnd::Final(n as u64));
    let mut d = Driver::new(store, Plug { derive: derive.clone(), answer: answer.clone() }, Doc(input(n)), Unlimited, config);
    let root = d.add_root("probe", &Value::Null, &Value::Null, Extent { source: 1, offset: 0, length: 4 }).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    let derived = answer.borrow().expect("a source");
    Rig { d, derived, derive, answer }
}

fn params(chunk: i128, cp: bool, hole_at: Option<i128>) -> Value<'static> {
    let mut m = vec![(Value::Text("chunk"), Value::Int(chunk)), (Value::Text("cp"), Value::Int(cp as i128))];
    if let Some(h) = hole_at {
        m.push((Value::Text("hole_at"), Value::Int(h)));
    }
    Value::Map(m)
}

fn ext(source: u64, offset: u64, length: u64) -> Extent {
    Extent { source, offset, length }
}

#[test]
fn derived_data_is_the_codec_output_and_the_end_becomes_final() {
    let mut r = rig(100, params(8, false, None), Config::default());
    assert_eq!(r.d.store.source(r.derived).unwrap().end, StoreEnd::Unknown);
    assert_eq!(r.d.read_range(ext(r.derived, 0, 100)), decoded(100));
    assert_eq!(r.d.read_range(ext(r.derived, 90, 50)), decoded(100)[90..].to_vec());
    let end = r.d.derived_finish(r.derived).unwrap();
    assert_eq!((end.length, end.consumed, end.error), (100, Some(100), None));
    assert_eq!(r.d.store.source(r.derived).unwrap().end, StoreEnd::Final(100));
}

#[test]
fn the_derived_source_is_named_after_its_input_and_codec() {
    let r = rig(100, params(8, false, None), Config::default());
    let s = r.d.store.source(r.derived).unwrap();
    assert_eq!(s.unipath, "file:///in.bin#dat+xor:/");
    assert_eq!(s.kind, SourceKind::Derived);
    assert_eq!(s.derivation.as_ref().unwrap().codec, "xor");
}

#[test]
fn decoding_is_lazy() {
    let mut r = rig(10_000, params(16, false, None), Config::default());
    assert_eq!(r.d.read_range(ext(r.derived, 0, 20)), decoded(10_000)[..20].to_vec());
    let st = r.d.derived_stats(r.derived).unwrap();
    assert!(st.decoded <= 48, "{st:?}");
    assert_eq!(r.d.store.source(r.derived).unwrap().end, StoreEnd::Unknown);
}

#[test]
fn a_read_behind_the_window_resumes_from_the_nearest_checkpoint() {
    let n = 4000;
    let cfg = Config { derived_keep: 64, ..Config::default() };
    let mut r = rig(n, params(16, true, None), cfg);
    // First pass to the end: only checkpoints and the last 64 bytes remain.
    assert_eq!(r.d.read_range(ext(r.derived, n as u64 - 32, 32)), decoded(n)[n - 32..].to_vec());
    let first = r.d.derived_stats(r.derived).unwrap();
    assert_eq!(first.decoded, n as u64);
    assert!(r.d.store.source(r.derived).unwrap().checkpoints.len() >= 200);
    // A window in the middle decodes from the checkpoint before it, not from the start.
    assert_eq!(r.d.read_range(ext(r.derived, 2000, 10)), decoded(n)[2000..2010].to_vec());
    let second = r.d.derived_stats(r.derived).unwrap();
    assert_eq!(second.resumes, 1);
    assert!(second.decoded - first.decoded <= 32, "decoded {} more bytes", second.decoded - first.decoded);
    // A window before any checkpoint (offset 0) restarts from the start.
    assert_eq!(r.d.read_range(ext(r.derived, 0, 10)), decoded(n)[..10].to_vec());
    assert_eq!(r.d.derived_stats(r.derived).unwrap().resumes, 2);
}

/// Its length and its CRC-32 take one pass, however much is kept.
#[test]
fn the_crc_is_made_in_the_first_pass() {
    let crc = |a: usize, b: usize| Some(u64::from(pparse_digest::crc32(&decoded(4000)[a..b])));
    let cfg = || Config { derived_keep: 100, ..Config::default() };
    let decodes = |r: &Rig| r.d.derived_stats(r.derived).unwrap().decoded;
    for cp in [false, true] {
        for finish_first in [false, true] {
            let mut r = rig(4000, params(16, cp, None), cfg());
            if finish_first {
                r.d.derived_finish(r.derived);
            }
            assert_eq!(r.crc(ext(r.derived, 0, 4000)), crc(0, 4000));
            assert_eq!(decodes(&r), 4000);
        }
        // After reads here and there, and of a part.
        let mut r = rig(4000, params(16, cp, None), cfg());
        for at in [1000, 8, 2500, 300] {
            r.d.read_range(ext(r.derived, at, 50));
        }
        assert_eq!(r.crc(ext(r.derived, 0, 4000)), crc(0, 4000));
        assert_eq!(r.crc(ext(r.derived, 0, 3999)), crc(0, 3999));
        assert_eq!(r.crc(ext(r.derived, 5, 95)), crc(5, 100));
        assert_eq!(r.crc(ext(r.derived, 0, 4001)), None);
    }
    let mut r = rig(4000, params(16, false, Some(4)), cfg());
    assert_eq!(r.crc(ext(r.derived, 0, 200)), None);
    assert_eq!(r.crc(ext(r.derived, 0, 64)), crc(0, 64));
}

#[test]
fn a_finished_source_keeps_only_its_last_part_and_all_together_not_much_more() {
    let cfg = Config { derived_keep: 100, ..Config::default() };
    let mut r = rig(4000, params(16, false, None), cfg);
    assert_eq!(r.d.derived_finish(r.derived).unwrap().length, 4000);
    assert_eq!(r.d.derived_stats(r.derived).unwrap().resumes, 0);
    assert_eq!(r.d.read_range(ext(r.derived, 3900, 100)), decoded(4000)[3900..].to_vec());
    assert_eq!(r.d.derived_stats(r.derived).unwrap().resumes, 0);
    assert_eq!(r.d.read_range(ext(r.derived, 0, 100)), decoded(4000)[..100].to_vec());
    assert_eq!(r.d.derived_stats(r.derived).unwrap().resumes, 1);

    let all: Vec<u64> = (0..10).map(|k| r.more(params(10, false, None), k * 100, 100)).collect();
    let read = |r: &mut Rig, k: usize| {
        assert_eq!(r.d.read_range(ext(all[k], 0, 100)), decoded(4000)[k * 100..(k + 1) * 100].to_vec());
        r.d.derived_stats(all[k]).unwrap().resumes
    };
    assert_eq!((0..10).map(|k| read(&mut r, k)).sum::<u64>(), 0);
    // Four times 100 bytes are there; the first one takes the place of the seventh.
    assert_eq!([6, 7, 8, 9, 0, 7, 8, 9, 0, 6].map(|k| read(&mut r, k)), [0, 0, 0, 0, 1, 0, 0, 0, 1, 1]);
}

#[test]
fn without_checkpoints_a_read_behind_the_window_decodes_from_the_start() {
    let n = 1000;
    let cfg = Config { derived_keep: 32, ..Config::default() };
    let mut r = rig(n, params(16, false, None), cfg);
    r.d.read_range(ext(r.derived, 900, 100));
    let first = r.d.derived_stats(r.derived).unwrap();
    assert_eq!(r.d.read_range(ext(r.derived, 100, 10)), decoded(n)[100..110].to_vec());
    let second = r.d.derived_stats(r.derived).unwrap();
    assert_eq!(second.resumes, 1);
    assert!(second.decoded - first.decoded >= 100);
}

#[test]
fn a_hole_is_recorded_and_is_not_zero_bytes() {
    let mut r = rig(64, params(8, false, Some(2)), Config::default());
    assert_eq!(r.d.read_range(ext(r.derived, 0, 16)), decoded(64)[..16].to_vec());
    assert_eq!(r.d.read_range(ext(r.derived, 8, 16)), decoded(64)[8..16].to_vec(), "short at the hole");
    assert!(r.d.read_range(ext(r.derived, 16, 8)).is_empty(), "inside the hole");
    assert_eq!(r.d.read_range(ext(r.derived, 24, 8)), decoded(64)[24..32].to_vec(), "later output stays addressable");
    let holes = &r.d.store.source(r.derived).unwrap().holes;
    assert_eq!(holes.len(), 1);
    assert_eq!((holes[0].offset, holes[0].length, holes[0].error.code.as_str()), (16, 8, "malformed"));
}

/// The end of the source is not known yet, and these bytes don't come.
#[test]
fn nobody_waits_for_a_hole() {
    let mut r = rig(64, params(8, false, Some(2)), Config::default());
    let node = r.d.add_root("reader", &Value::Null, &Value::Null, ext(r.derived, 0, 64)).unwrap();
    assert_eq!(r.d.load(node).unwrap(), RunState::Done);
    assert_eq!(r.d.store.node(node).unwrap().span.unwrap().length, 8 + 4);
    assert_eq!(r.d.store.source(r.derived).unwrap().end, StoreEnd::Unknown);
}

/// The codec of the host itself: any range of the spans, one after the other; the twin of `Join` in test_derive.py.
#[test]
fn joined_sources() {
    let spans = [(10, 20), (0, 5), (50, 0), (90, 10)];
    let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
    let inputs = spans.map(|(offset, length)| Extent { source: 1, offset, length }).to_vec();
    let derive = Request::Derive { id: 1, codec: "join", params: Value::Null, inputs };
    let derive = std::rc::Rc::new(std::cell::RefCell::new(derive));
    let mut store = Store::new();
    store.source_add("file:///in.bin", SourceKind::File, StoreEnd::Final(100));
    let mut d = Driver::new(store, Plug { derive, answer: answer.clone() }, Doc(input(100)), Unlimited, Config::default());
    let root = d.add_root("probe", &Value::Null, &Value::Null, Extent { source: 1, offset: 0, length: 4 }).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    let source = answer.borrow().unwrap();
    let want: Vec<u8> = spans.iter().flat_map(|(at, n)| input(100)[*at as usize..(at + n) as usize].to_vec()).collect();
    assert_eq!(d.store.source(source).unwrap().end, StoreEnd::Final(35));
    for at in 0..37 {
        for n in 1..38 {
            let part = &want[at.min(35)..(at + n).min(35)];
            assert_eq!(d.read_range(Extent { source, offset: at as u64, length: n as u64 }), part);
        }
    }
    let e = d.derived_finish(source).unwrap();
    assert_eq!((e.length, e.consumed, e.error), (35, Some(35), None));
}

/// Two derived sources over the same file as the inputs of a third; and the second one shorter than the first.
#[test]
fn a_codec_with_two_inputs() {
    for (second, fails) in [(60, false), (33, true)] {
        let mut r = rig(100, params(8, false, None), Config::default());
        let inputs = [ext(1, 10, 60), ext(r.derived, 20, second)];
        let s = r.d.derive_create("mix", &Value::Null, &inputs).unwrap();
        let want: Vec<u8> = (0..second as usize).map(|i| input(100)[10 + i] ^ decoded(100)[20 + i]).collect();
        assert_eq!(r.d.read_range(ext(s, 0, 100)), want);
        assert_eq!(r.d.derived_finish(s).unwrap().error.is_some(), fails);
        assert_eq!(r.d.store.source(s).unwrap().derivation.as_ref().unwrap().inputs, inputs);
        assert_eq!(r.d.store.source(s).unwrap().unipath, "file:///in.bin#dat+slice:/?offset=10&length=60#dat+mix:/");
        assert!(r.d.derive_create("mix", &Value::Null, &[ext(1, 0, 1); 3]).is_err());
        assert!(r.d.derive_create("xor", &Value::Null, &[ext(1, 0, 1); 2]).is_err());
        assert!(r.d.derive_create("mix", &Value::Null, &[]).is_err());
    }
}

#[test]
fn a_value_over_and_over() {
    let mut r = rig(100, params(8, false, None), Config::default());
    let list = |v: &'static [u8], n: i128| Value::List(vec![Value::Bytes(v), Value::Int(n)]);
    let s = r.d.derive_create("fill", &list(b"abc", 3 << 60), &[]).unwrap();
    assert_eq!(r.d.derive_create("fill", &list(b"abc", 3 << 60), &[]), Ok(s));
    assert_ne!(r.d.derive_create("fill", &list(b"abd", 3 << 60), &[]), Ok(s));
    assert_eq!(r.d.read_range(ext(s, 4, 7)), b"bcabcab");
    assert_eq!(r.d.read_range(ext(s, (3 << 60) - 2, 7)), b"bc");
    assert!(r.d.read_range(ext(s, 5 << 60, 7)).is_empty());
    assert_eq!(r.d.derived_finish(s).unwrap().length, 3 << 60);
    for (bad, inputs) in [(list(b"", 0), vec![]), (list(b"ab", 3), vec![]), (Value::Null, vec![]), (list(b"ab", -2), vec![]), (list(b"a", 1), vec![ext(1, 0, 1)])] {
        assert!(r.d.derive_create("fill", &bad, &inputs).is_err());
    }
    let dump = r.d.store.dump();
    assert_eq!(Store::import(&dump).unwrap().dump(), dump);
}
