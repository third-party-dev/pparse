use pparse_cbor::{Limits, Value};
use pparse_core::{Context, Driver, EndState, Extent, Plugins, RunState, SourceKind, Sources, Store, Trap, Unlimited};
use pparse_msg as msg;
use pparse_platform::{Mmap, ReadAt, SourceSet};
use std::cell::Cell;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::rc::Rc;

fn tmp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{}-{name}", std::process::id()))
}

fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 + 7) as u8).collect()
}

fn ext(source: u64, offset: u64, length: u64) -> Extent {
    Extent { source, offset, length }
}

/// What a read of `length` bytes at `offset` must return from `d`.
fn oracle(d: &[u8], offset: u64, length: u64) -> Vec<u8> {
    let s = (offset as usize).min(d.len());
    let e = ((offset + length) as usize).min(d.len());
    d[s..e].to_vec()
}

const WINDOWS: [(u64, u64); 12] = [
    (0, 0),
    (0, 10),
    (0, 10_000),
    (4090, 12),
    (4096, 4096),
    (8191, 2),
    (9990, 10),
    (9990, 20),
    (9999, 1),
    (10_000, 5),
    (20_000, 5),
    (5, 0),
];

fn check_windows(set: &mut SourceSet, id: u64, d: &[u8]) {
    for (off, len) in WINDOWS {
        let want = oracle(d, off, len);
        assert_eq!(set.read_up_to(ext(id, off, len)), want, "read_up_to({off}, {len})");
        let exact = set.read(ext(id, off, len));
        assert_eq!(exact, (want.len() as u64 == len).then_some(want), "read({off}, {len})");
    }
}

#[test]
fn windows_are_correct_at_source_boundaries_for_bytes_files_and_mappings() {
    let d = data(10_000);
    let path = tmp("boundaries.bin");
    fs::write(&path, &d).unwrap();
    let mut store = Store::new();
    let mut set = SourceSet::new();
    let b = set.add_bytes(&mut store, "mem://x", d.clone()).unwrap();
    let f = set.add_file(&mut store, &path).unwrap();
    let m = set.add_mmap(&mut store, &path).unwrap();
    for id in [b, f, m] {
        check_windows(&mut set, id, &d);
        assert_eq!(store.source(id).unwrap().end, EndState::Final(10_000));
    }
    assert_eq!(set.read_up_to(ext(99, 0, 4)), Vec::<u8>::new(), "no such source");
    assert!(store.source(f).unwrap().unipath.starts_with("file:///"));
    assert_eq!(store.source(f).unwrap().kind, SourceKind::File);
    fs::remove_file(path).unwrap();
}

#[test]
fn an_empty_file_has_a_final_end_of_zero_and_only_empty_windows() {
    let path = tmp("empty.bin");
    fs::write(&path, b"").unwrap();
    let mut store = Store::new();
    let mut set = SourceSet::new();
    for id in [set.add_file(&mut store, &path).unwrap(), set.add_mmap(&mut store, &path).unwrap()] {
        assert_eq!(store.source(id).unwrap().end, EndState::Final(0));
        assert!(set.read_up_to(ext(id, 0, 8)).is_empty());
        assert_eq!(set.read(ext(id, 0, 0)), Some(vec![]));
        assert_eq!(set.read(ext(id, 0, 1)), None);
    }
    fs::remove_file(path).unwrap();
}

#[test]
fn a_missing_file_is_an_error() {
    let mut store = Store::new();
    let mut set = SourceSet::new();
    let missing = tmp("does-not-exist");
    assert_eq!(set.add_file(&mut store, &missing).err().map(|e| e.kind()), Some(io::ErrorKind::NotFound));
    assert_eq!(set.add_mmap(&mut store, &missing).err().map(|e| e.kind()), Some(io::ErrorKind::NotFound));
    assert_eq!(store.sources().count(), 0, "a failed source is not registered");
}

#[test]
fn a_mapping_matches_the_file_it_maps() {
    let path = tmp("map.bin");
    let d = data(3 * 4096 + 17);
    fs::write(&path, &d).unwrap();
    let m = Mmap::map(&fs::File::open(&path).unwrap()).unwrap();
    assert_eq!(m.as_slice(), &d[..]);
    assert_eq!(ReadAt::len(&m).unwrap(), d.len() as u64);
    fs::remove_file(path).unwrap();
}

/// A reader that counts its reads.
struct Counting(Vec<u8>, Rc<Cell<usize>>);

impl ReadAt for Counting {
    fn len(&self) -> io::Result<u64> {
        Ok(self.0.len() as u64)
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.1.set(self.1.get() + 1);
        ReadAt::read_at(&self.0, offset, buf)
    }
}

#[test]
fn prefetch_coalesces_near_ranges_and_serves_reads_from_memory() {
    let d = data(400_000);
    let reads = Rc::new(Cell::new(0));
    let mut store = Store::new();
    let mut set = SourceSet::new();
    let id = set.add_reader(&mut store, "mem://c", Box::new(Counting(d.clone(), reads.clone())), false).unwrap();
    // Three ranges: two within the merge gap of each other, one far away: two reads.
    set.prefetch(&[ext(id, 120, 10), ext(id, 100, 10), ext(id, 100_000, 10)]);
    assert_eq!(reads.get(), 2);
    let before = reads.get();
    assert_eq!(set.read_up_to(ext(id, 100, 10)), d[100..110]);
    assert_eq!(set.read_up_to(ext(id, 120, 10)), d[120..130]);
    assert_eq!(set.read_up_to(ext(id, 105, 20)), d[105..125], "inside the merged range, across the gap");
    assert_eq!(set.read_up_to(ext(id, 100_000, 10)), d[100_000..100_010]);
    assert_eq!(reads.get(), before, "served from the prefetched data");
    // Outside what was prefetched, and the blocks it was read in, is read directly.
    assert_eq!(set.read_up_to(ext(id, 180_000, 4)), d[180_000..180_004]);
    assert_eq!(reads.get(), before + 1);
    // A new prefetch replaces the old one.
    set.prefetch(&[ext(id, 0, 4)]);
    assert_eq!(set.read_up_to(ext(id, 0, 4)), d[..4]);
}

/// Offsets and lengths come from files, so any of them can be asked for (the Python twin: tests/test_sources.py).
#[test]
fn reads_that_no_file_can_have_give_what_is_there() {
    let path = tmp("far.bin");
    let d = data(100);
    fs::write(&path, &d).unwrap();
    let mut store = Store::new();
    let mut set = SourceSet::new();
    let ids = [
        set.add_bytes(&mut store, "mem://far", d.clone()).unwrap(),
        set.add_file(&mut store, &path).unwrap(),
        set.add_mmap(&mut store, &path).unwrap(),
        set.add_growing_file(&mut store, &path).unwrap(),
    ];
    const TOP: u64 = 1 << 63;
    for id in ids {
        for _ in 0..2 {
            for offset in [100, 101, TOP - 1, TOP, TOP + 1, u64::MAX - 1, u64::MAX] {
                for length in [1, 8, 1 << 20, TOP, u64::MAX] {
                    assert!(set.read_up_to(ext(id, offset, length)).is_empty(), "{offset} {length}");
                    assert_eq!(set.read(ext(id, offset, length)), None, "{offset} {length}");
                }
            }
            for length in [90, 1 << 20, 1 << 40, TOP, u64::MAX] {
                assert_eq!(set.read_up_to(ext(id, 10, length)), d[10..], "{length}");
                assert_eq!(set.read(ext(id, 10, length)).is_some(), length == 90, "{length}");
            }
            // Once more with something read ahead.
            set.prefetch(&[ext(id, 0, 20), ext(id, u64::MAX, 20), ext(id, TOP, TOP)]);
        }
    }
    fs::remove_file(path).unwrap();
}

// ---------- a growing file under the driver ----------

struct Probe(Rc<Cell<usize>>);

struct ProbeCtx(Rc<Cell<usize>>);

impl Context for ProbeCtx {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = msg::Input::decode(input, &Limits::DEFAULT).unwrap();
        let out = if i.windows.is_empty() {
            let r = Extent { source: 1, offset: 4, length: 6 };
            msg::Output { live: false, state: i.state.clone(), ops: vec![], requests: vec![msg::Request::Bytes { id: 1, ranges: vec![r] }], status: msg::Status::Wait }
        } else {
            self.0.set(i.windows[0].data.len());
            msg::Output { live: false, state: i.state.clone(), ops: vec![], requests: vec![], status: msg::Status::Done(0) }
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
        Some(Box::new(ProbeCtx(self.0.clone())))
    }
}

#[test]
fn a_growing_file_switches_from_pending_to_final() {
    let path = tmp("growing.bin");
    fs::write(&path, [0, 1, 2, 3, 4, 5]).unwrap();
    let mut store = Store::new();
    let mut set = SourceSet::new();
    let id = set.add_growing_file(&mut store, &path).unwrap();
    assert_eq!(id, 1);
    assert_eq!(store.source(id).unwrap().end, EndState::Pending(6));
    let got = Rc::new(Cell::new(usize::MAX));
    let mut d = Driver::new(store, Probe(got.clone()), set, Unlimited, Default::default());
    let root = d.add_root("p", &Value::Null, &Value::Null, ext(1, 0, 6)).unwrap();

    // The plugin wants bytes 4..10; only 6 exist and the file may grow: the node waits.
    assert_eq!(d.load(root).unwrap(), RunState::Waiting);
    assert!(!d.store.node(root).unwrap().truncated);

    // The file grows to 10 bytes: pending moves, the request is answered, the node finishes.
    let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
    f.write_all(&[6, 7, 8, 9]).unwrap();
    f.flush().unwrap();
    {
        let (store, sources) = d.parts_mut();
        assert_eq!(sources.refresh(store, id).unwrap(), EndState::Pending(10));
    }
    d.source_changed(id);
    d.resume().unwrap();
    assert_eq!(d.run_state(root), RunState::Done);
    assert_eq!(got.get(), 6);

    // Sealing makes the end final.
    {
        let (store, sources) = d.parts_mut();
        assert_eq!(sources.seal(store, id).unwrap(), EndState::Final(10));
    }
    assert_eq!(d.store.source(id).unwrap().end, EndState::Final(10));
    fs::remove_file(path).unwrap();
}

#[test]
fn a_growing_file_sealed_at_its_current_length_ends_the_wait_with_a_short_window() {
    let path = tmp("sealed.bin");
    fs::write(&path, [0, 1, 2, 3, 4, 5]).unwrap();
    let mut store = Store::new();
    let mut set = SourceSet::new();
    let id = set.add_growing_file(&mut store, &path).unwrap();
    let got = Rc::new(Cell::new(usize::MAX));
    let mut d = Driver::new(store, Probe(got.clone()), set, Unlimited, Default::default());
    let root = d.add_root("p", &Value::Null, &Value::Null, ext(1, 0, 6)).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Waiting);
    {
        let (store, sources) = d.parts_mut();
        sources.seal(store, id).unwrap();
    }
    d.source_changed(id);
    d.resume().unwrap();
    assert_eq!(d.run_state(root), RunState::Done);
    assert_eq!(got.get(), 2, "bytes 4 and 5: the window is short because the end is now final");
    fs::remove_file(path).unwrap();
}
