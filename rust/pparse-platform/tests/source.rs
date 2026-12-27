//! Sources that are a part of the host: the shared sessions (spec/vectors/source.json), and a source that is hostile on purpose.

use pparse_core::{Extent, Sources, Store};
use pparse_msg::source::*;
use pparse_platform::source::*;
use pparse_platform::{ReadAt, RpcCommand, SourceSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|n| u8::from_str_radix(&s[n..n + 2], 16).unwrap()).collect()
}

#[derive(Default, Debug)]
struct Step {
    ask: Vec<u8>,
    say: Vec<u8>,
    cancel: bool,
    /// "ok", "error" or the number of the rule.
    outcome: String,
}

fn sessions() -> Vec<(String, Vec<Step>)> {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/vectors/source.json")).unwrap();
    let mut out: Vec<(String, Vec<Step>)> = Vec::new();
    for line in text.split("\n \"sessions\": [").nth(1).unwrap().lines() {
        let Some((key, value)) = line.trim().trim_end_matches(',').split_once(": ") else { continue };
        let value = value.trim_matches('"');
        if key == "\"name\"" {
            out.push((value.into(), Vec::new()));
            continue;
        }
        let steps = &mut out.last_mut().unwrap().1;
        match key {
            "\"ask_hex\"" => steps.push(Step { ask: unhex(value), ..Step::default() }),
            "\"cancel_hex\"" => steps.last_mut().unwrap().cancel = true,
            "\"say_hex\"" => steps.last_mut().unwrap().say = unhex(value),
            "\"outcome\"" | "\"refused\"" if value != "{" => steps.last_mut().unwrap().outcome = value.into(),
            _ => {}
        }
    }
    out
}

/// It says what the session says, and nothing after that but that it is closed.
struct Script {
    steps: std::vec::IntoIter<Step>,
    closed: Arc<AtomicU32>,
}

impl Source for Script {
    fn answer(&mut self, ask: &Ask, buf: &mut [u8], stop: &Stop) -> Result<Say, Fault> {
        if *ask == (Ask::Close { handle: None }) {
            self.closed.fetch_add(1, Ordering::Relaxed);
        }
        if std::thread::panicking() {
            return Err(Fault::Ended);
        }
        let Some(step) = self.steps.next() else { return Ok(Say::Close) };
        assert_eq!(stop.now(), step.cancel);
        let (id, want) = Ask::decode(&step.ask).unwrap();
        assert_eq!(*ask, want);
        // A source in the same program can't give the number of another request; it is as if there was no answer.
        let (said, say, read) = Say::decode(&step.say).map_err(|_| Fault::NoMessage)?;
        let n = read.len().min(buf.len());
        buf[..n].copy_from_slice(&read[..n]);
        if said == id { Ok(say) } else { Err(Fault::NoMessage) }
    }
}

fn outcome<T>(r: Result<T, Trouble>) -> String {
    match r {
        Ok(_) => "ok".into(),
        Err(Trouble::Error { .. }) => "error".into(),
        Err(Trouble::Refused(n)) => n.to_string(),
        Err(t) => panic!("{t}"),
    }
}

/// python/tests/source_script.py, which says what it can do.
fn script(args: &[&str], times: Times) -> Process {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../python/tests/source_script.py");
    Process::start(&RpcCommand::new("python3", &[&[path], args].concat()), times).unwrap()
}

#[test]
fn the_shared_sessions() {
    play(|_, script| Box::new(script), true);
}

#[test]
fn the_shared_sessions_with_a_process() {
    let times = Times { cancel: Duration::from_secs(20), ..Times::default() };
    play(|name, _| Box::new(script(&["play", name], times)), false);
}

/// `closes`: whether the script here is what answers, and counts how often it is closed.
fn play(source: impl Fn(&str, Script) -> Box<dyn Source>, closes: bool) {
    let all = sessions();
    assert!(all.len() >= 61, "{}", all.len());
    for (name, mut steps) in all {
        let before = steps.len();
        steps.retain(|s| Ask::decode(&s.ask).is_ok());
        // No host can ask for a write.
        assert_eq!(before - steps.len(), usize::from(name == "write-is-refused"), "{name}");
        let asks: Vec<_> = steps.iter().map(|s| (Ask::decode(&s.ask).unwrap().1, s.cancel, s.outcome.clone())).collect();
        let closed = Arc::new(AtomicU32::new(0));
        let mut session = None;
        for (n, (ask, cancel, want)) in asks.iter().enumerate() {
            let got = if n == 0 {
                let r = Session::start(source(&name, Script { steps: std::mem::take(&mut steps).into_iter(), closed: closed.clone() }));
                outcome(r.map(|s| session = Some(s)))
            } else {
                let s: &mut Session = session.as_mut().unwrap();
                let mut buf = vec![0; if let Ask::Read { length, .. } = ask { *length as usize } else { 0 }];
                s.stop.set(*cancel);
                outcome(s.ask(ask, &mut buf))
            };
            assert_eq!(got, *want, "{name}, request {}", n + 1);
            if got.parse::<u8>().is_ok() {
                assert_eq!(closed.load(Ordering::Relaxed), u32::from(closes), "{name}: a source that was refused is closed at once");
                if let Some(s) = &mut session {
                    assert_eq!(s.ask(&Ask::About { handle: 1 }, &mut []), Err(Trouble::Over));
                }
            }
        }
        drop(session);
        assert_eq!(closed.load(Ordering::Relaxed), u32::from(closes), "{name}: it is closed once, however it ends");
    }
}

/// A memory of a few regions. What is wrong with it is chosen by `bad`.
struct Memory {
    regions: Vec<(u64, Vec<u8>, State)>,
    align: u64,
    block: u64,
    speed: Speed,
    bad: &'static str,
    reads: Arc<Mutex<Vec<(u64, u64)>>>,
}

impl Memory {
    fn new(regions: Vec<(u64, Vec<u8>, State)>) -> Memory {
        Memory { regions, align: 1, block: 4096, speed: Speed::Fast, bad: "", reads: Arc::default() }
    }

    fn window(self, from: u64, to: u64) -> Window {
        let mut s = Session::start(Box::new(self)).unwrap();
        let (handle, _) = s.open(Target::Locator("test:".into()), vec![], None).unwrap();
        s.about(handle).unwrap();
        Window { session: Arc::new(Mutex::new(s)), handle, from, to, allowed: false, missed: Arc::default() }
    }
}

impl Source for Memory {
    fn answer(&mut self, ask: &Ask, buf: &mut [u8], _: &Stop) -> Result<Say, Fault> {
        Ok(match ask {
            Ask::Hello => Say::Hello(Hello { name: "memory".into(), release: "1".into(), capabilities: vec![Capability::Read, Capability::Map, Capability::List], schemes: vec!["test".into()], at_exit: AtExit::Untouched }),
            Ask::Open { .. } => Say::Open { handle: 7, kind: Kind::Both },
            Ask::About { .. } => Say::About(About { length: None, stability: Stability::Still, snapshot: Some(vec![1]), block: self.block, align: self.align, speed: self.speed }),
            Ask::Map { start, .. } if self.bad == "endless" => Say::Map { ranges: vec![], next: Some(start + 1) },
            Ask::Map { start, max, .. } if self.bad == "many" => {
                let ranges = (0..*max).map(|n| Mapped { start: start + 2 * n, length: 1, state: State::Readable, label: Some(Label::Bytes(vec![0; 100])) }).collect();
                Say::Map { ranges, next: Some(start + 2 * max) }
            }
            Ask::Map { start, max, .. } => {
                let all = self.regions.iter().filter(|r| r.0 >= *start).take(*max as usize);
                Say::Map { ranges: all.map(|r| Mapped { start: r.0, length: r.1.len() as u64, state: r.2, label: None }).collect(), next: None }
            }
            Ask::List { cursor, .. } => {
                let n = cursor.as_ref().map_or(0, |c| c[0]);
                Say::List { entries: vec![], next: Some(vec![if n == 3 { 1 } else { n + 1 }]) }
            }
            Ask::Read { offset, length, .. } => {
                assert_eq!((offset % self.align, length % self.align), (0, 0));
                self.reads.lock().unwrap().push((*offset, *length));
                if self.bad == "too much" {
                    return Ok(Say::Read { got: length + 1, reason: Reason::Complete, message: None });
                }
                let Some((from, data, _)) = self.regions.iter().find(|r| *offset >= r.0 && offset - r.0 < r.1.len() as u64) else {
                    return Ok(Say::Read { got: 0, reason: Reason::Unreadable, message: None });
                };
                let there = &data[(offset - from) as usize..];
                let n = there.len().min(buf.len());
                buf[..n].copy_from_slice(&there[..n]);
                Say::Read { got: n as u64, reason: if n == buf.len() { Reason::Complete } else { Reason::Unreadable }, message: None }
            }
            Ask::Cancel => return Err(Fault::NoMessage),
            Ask::Close { .. } => Say::Close,
        })
    }
}

fn bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 + 7) as u8).collect()
}

#[test]
fn a_window_reads_like_a_file() {
    let d = bytes(300_000);
    for (align, block, speed) in [(1, 4096, Speed::Fast), (4, 4096, Speed::Slow), (4096, 4096, Speed::Slow), (8, 100_000, Speed::Network), (1, 1, Speed::Slow)] {
        let mut m = Memory::new(vec![(1 << 63, d.clone(), State::Readable)]);
        (m.align, m.block, m.speed) = (align, block, speed);
        let reads = m.reads.clone();
        let w = m.window((1 << 63) + 5, (1 << 63) + 290_005);
        assert_eq!(w.len().unwrap(), 290_000);
        let mut buf = vec![0; 200];
        assert_eq!(w.read_at(4000, &mut buf).unwrap(), 200);
        assert_eq!(buf, d[4005..4205]);
        assert_eq!(w.read_at(289_900, &mut buf).unwrap(), 100);
        assert_eq!(buf[..100], d[289_905..290_005]);
        assert_eq!(w.read_at(290_000, &mut buf).unwrap(), 0);
        assert_eq!(w.read_at(u64::MAX, &mut buf).unwrap(), 0);
        if speed == Speed::Slow {
            assert!(reads.lock().unwrap().iter().all(|r| r.1 <= block), "no more than a block of a slow source");
        }
        let (mut store, mut set) = (Store::new(), SourceSet::new());
        let id = set.add_reader(&mut store, "test:", Box::new(w), false).unwrap();
        assert_eq!(set.read(Extent { source: id, offset: 1000, length: 9000 }).unwrap(), d[1005..10_005]);
    }
}

#[test]
fn a_hole_is_no_end() {
    let w = Memory::new(vec![(100, bytes(50), State::Readable), (200, bytes(50), State::Readable)]).window(100, 250);
    let mut buf = [0; 150];
    assert_eq!(w.read_at(0, &mut buf).unwrap(), 50);
    let e = w.read_at(50, &mut buf).unwrap_err();
    assert_eq!(e.get_ref().unwrap().downcast_ref::<NoByte>(), Some(&NoByte::Reason(Reason::Unreadable)));
    assert_eq!(w.read_at(100, &mut buf).unwrap(), 50);
}

#[test]
fn the_last_bytes_of_an_address_space() {
    for align in [1, 4096] {
        let mut m = Memory::new(vec![(u64::MAX - 8191, bytes(8191), State::Readable)]);
        m.align = align;
        let w = m.window(u64::MAX - 8191, u64::MAX);
        let mut buf = vec![0; 8192];
        // With an alignment, a read of the last page would go beyond what an offset can be.
        let n = w.read_at(0, &mut buf).unwrap();
        assert_eq!((n, &buf[..n]), (if align == 1 { 8191 } else { 4096 }, &bytes(8191)[..n]));
    }
}

#[test]
fn a_hostile_source_has_an_end() {
    let start = |bad| {
        let mut m = Memory::new(vec![(0, bytes(100), State::Readable)]);
        m.bad = bad;
        let mut s = Session::start(Box::new(m)).unwrap();
        s.open(Target::Locator("test:".into()), vec![], None).unwrap();
        s.about(7).unwrap();
        s
    };
    // Each page has the next address, and no range.
    assert_eq!(start("endless").map(7).unwrap(), Found { items: vec![], whole: false });
    let found = start("many").map(7).unwrap();
    assert!(!found.whole);
    assert_eq!(found.items.len(), MOST_NAMES / 100);
    // The third page leads to the first.
    assert_eq!(start("").list(7).unwrap_err(), Trouble::Refused(7));
    let mut s = start("too much");
    assert_eq!(s.read(7, 0, &mut [0; 10], false), Err(Trouble::Refused(5)));
    assert_eq!(s.read(7, 0, &mut [0; 10], false), Err(Trouble::Over));
    assert_eq!(s.about(7), Err(Trouble::Over));
}

#[test]
fn what_a_host_does_not_ask() {
    let mut s = Session::start(Box::new(Memory::new(vec![]))).unwrap();
    for (locator, good) in [("test://me:secret@there/x", false), ("test://me@there/a:b", true), ("test://there/a:b@c", true)] {
        let r = s.open(Target::Locator(locator.into()), vec![], None);
        // The test source gives the same handle each time.
        assert_eq!(matches!(r, Err(Trouble::Host(_))), !good, "{locator}");
        s = Session::start(Box::new(Memory::new(vec![]))).unwrap();
    }
    assert!(matches!(s.about(7), Err(Trouble::Host("the handle isn't open"))));
    s.open(Target::Locator("test:".into()), vec![], None).unwrap();
    s.about(7).unwrap();
    let ask = Ask::Read { handle: 7, snapshot: Some(vec![1]), offset: u64::MAX, length: 1, allowed: false };
    assert!(matches!(s.ask(&ask, &mut [0]), Err(Trouble::Host(_))));
    s.close(7).unwrap();
    assert!(matches!(s.about(7), Err(Trouble::Host("the handle isn't open"))));
}

fn started(args: &[&str], times: Times) -> Session {
    let mut s = Session::start(Box::new(script(args, times))).unwrap();
    let (handle, _) = s.open(Target::Locator("test:".into()), vec![], None).unwrap();
    s.about(handle).unwrap();
    let mut buf = [0; 10];
    assert_eq!(s.read(handle, 0, &mut buf, false), Ok((10, Reason::Complete)));
    assert_eq!(buf[..], bytes(10));
    s
}

#[test]
fn a_process_that_goes_wrong_has_an_end() {
    let ms = Duration::from_millis;
    let times = Times { fast: ms(300), cancel: ms(300), close: ms(1000), ..Times::default() };
    for (mode, want) in [("die", Trouble::Gone(Fault::Ended)), ("hang", Trouble::Gone(Fault::Time)), ("stuck", Trouble::Gone(Fault::Time)), ("huge", Trouble::Gone(Fault::Ended)), ("flood", Trouble::Refused(1))] {
        let mut s = started(&[mode], times);
        let began = Instant::now();
        assert_eq!(s.read(1, 50, &mut [0; 10], false), Err(want), "{mode}");
        assert!(began.elapsed() < ms(5000), "{mode}");
        assert_eq!(s.read(1, 0, &mut [0; 10], false), Err(Trouble::Over), "{mode}");
    }
}

#[test]
fn a_slow_process_is_cancelled_and_goes_on() {
    let mut s = started(&["slow"], Times { fast: Duration::from_millis(300), ..Times::default() });
    assert_eq!(s.read(1, 50, &mut [0; 10], false), Ok((0, Reason::Cancelled)));
    assert_eq!(s.read(1, 0, &mut [0; 10], false), Ok((10, Reason::Complete)));
    // The user stops it, long before the time is up.
    let mut s = started(&["slow"], Times::default());
    let stop = s.stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        stop.set(true);
    });
    let began = Instant::now();
    assert_eq!(s.read(1, 50, &mut [0; 10], false), Ok((0, Reason::Cancelled)));
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_process_leaves_its_target_once() {
    let left = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-left", std::process::id()));
    let _ = std::fs::remove_file(&left);
    drop(started(&["good", left.to_str().unwrap()], Times::default()));
    assert_eq!(std::fs::read_to_string(&left).unwrap(), "left\n");
    std::fs::remove_file(&left).unwrap();
}

/// What `serve` wrote, frame by frame.
#[derive(Clone, Default)]
struct Written(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Written {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_other_end() {
    let serve_all = |asks: &[Vec<u8>]| {
        let mut input = Vec::new();
        for a in asks {
            input.extend((a.len() as u32).to_be_bytes());
            input.extend(a);
        }
        let out = Written::default();
        serve(&mut Memory::new(vec![(0, bytes(100), State::Readable)]), std::io::Cursor::new(input), out.clone()).unwrap();
        let (data, mut at, mut says) = (out.0.lock().unwrap().clone(), 0, Vec::new());
        while at < data.len() {
            let n = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
            let (id, say, read) = Say::decode(&data[at + 4..at + 4 + n]).unwrap();
            says.push((id, say, read.to_vec()));
            at += 4 + n;
        }
        says
    };
    let write = b"\x86\x65write\x03\x01\x41\x01\x00\x41x".to_vec();
    let newer = b"\x83\x65hello\x01\x02".to_vec();
    let short = b"\x83\x64read\x04\x01".to_vec();
    let read = Ask::Read { handle: 7, snapshot: None, offset: 90, length: 20, allowed: false }.encode(5);
    let close = Ask::Close { handle: None }.encode(6);
    let says = serve_all(&[newer, Ask::Hello.encode(2), write, short, read, close, Ask::Hello.encode(7)]);
    let code = |n: usize| if let Say::Error { code, .. } = says[n].1 { Some(code) } else { None };
    assert_eq!(says.iter().map(|s| s.0).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6], "each request has one answer, and nothing comes after the close");
    assert_eq!((code(0), code(1), code(2), code(3)), (Some(Code::Unsupported), None, Some(Code::Unsupported), Some(Code::Invalid)));
    assert_eq!((&says[4].1, &says[4].2), (&Say::Read { got: 10, reason: Reason::Unreadable, message: None }, &bytes(100)[90..].to_vec()));
    // The host is gone, or says what no message is.
    assert_eq!(serve_all(&[Ask::Hello.encode(1)]).len(), 1);
    assert_eq!(serve_all(&[vec![0xff], Ask::Hello.encode(1)]).len(), 0);
}
