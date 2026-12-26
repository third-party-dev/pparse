//! The deflate codec plugin under the Rust host core (in process, through the plugin SDK): data,
//! budgets, truncation, checkpoints and resume.

use pparse_cbor::{Limits, Value};
use pparse_core::*;
use pparse_msg as msg;
use pparse_msg::{Request, Status};
use pparse_plugin_deflate::Deflate;
use std::cell::RefCell;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::result::Result;
use std::sync::OnceLock;

struct Sdk {
    ctx: pparse_sdk::Context<Deflate>,
}

impl Context for Sdk {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let off = self.ctx.alloc(input.len() as u32);
        if off == 0 {
            return Err(Trap);
        }
        self.ctx.input_mut(off, input.len() as u32).ok_or(Trap)?.copy_from_slice(input);
        let packed = self.ctx.step(off, input.len() as u32);
        if packed == 0 {
            return Err(Trap);
        }
        let (o, l) = ((packed >> 32) as u32, (packed & 0xffff_ffff) as u32);
        self.ctx.arena().slice(o, l).map(|s| s.to_vec()).ok_or(Trap)
    }
}

struct Probe {
    derive: Request<'static>,
}

impl Context for Probe {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let i = msg::Input::decode(input, &Limits::DEFAULT).unwrap();
        let out = if i.replies.is_empty() {
            msg::Output { live: false, state: Value::Null, ops: vec![], requests: vec![self.derive.clone()], status: Status::Wait }
        } else {
            msg::Output { live: false, state: Value::Null, ops: vec![], requests: vec![], status: Status::Done(0) }
        };
        let mut b = Vec::new();
        out.encode(&mut b);
        Ok(b)
    }
}

struct Plug {
    derive: Request<'static>,
}

impl Plugins for Plug {
    fn version(&self, _: &str) -> Option<String> {
        Some("1".into())
    }
    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        match parser {
            "probe" => Some(Box::new(Probe { derive: self.derive.clone() })),
            "deflate" => Some(Box::new(Sdk { ctx: pparse_sdk::Context::new() })),
            _ => None,
        }
    }
}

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

fn params(format: &'static str, checkpoint: Option<i128>) -> Value<'static> {
    let mut m = vec![(Value::Text("format"), Value::Text(format))];
    if let Some(c) = checkpoint {
        m.push((Value::Text("checkpoint"), Value::Int(c)));
    }
    Value::Map(m)
}

struct Rig {
    d: Driver<Plug, Doc, Unlimited>,
    derived: u64,
}

fn rig(z: Vec<u8>, params: Value<'static>, config: Config) -> Rig {
    let n = z.len() as u64;
    let derive = Request::Derive { id: 1, codec: "deflate", params, inputs: vec![Extent { source: 1, offset: 0, length: n }] };
    let mut store = Store::new();
    store.source_add("file:///in.z", SourceKind::File, EndState::Final(n));
    let mut d = Driver::new(store, Plug { derive }, Doc(Rc::new(RefCell::new(z))), Unlimited, config);
    let root = d.add_root("probe", &Value::Null, &Value::Null, Extent { source: 1, offset: 0, length: 1 }).unwrap();
    assert_eq!(d.load(root).unwrap(), RunState::Done);
    let derived = d.store.sources().find(|s| s.kind == SourceKind::Derived).expect("derived source").id;
    Rig { d, derived }
}

fn scratch() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("deflate-plugin");
    std::fs::create_dir_all(&d).unwrap();
    d
}

type Corpus = Vec<(String, &'static str, Vec<u8>, Vec<u8>)>;

/// (original, compressed) pairs from python's zlib: a few shapes, raw and zlib. They are made once: the tests run at the same time, and one must not read a file that another is writing.
fn corpus() -> Corpus {
    static ONCE: OnceLock<Corpus> = OnceLock::new();
    ONCE.get_or_init(make_corpus).clone()
}

fn make_corpus() -> Corpus {
    let dir = scratch().join(format!("corpus-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("corpus.py");
    std::fs::write(
        &script,
        r#"
import random, sys, zlib, os
out = sys.argv[1]
rnd = random.Random(5)
words = [b"tensor", b"layer", b"weights", b"\n", b"0123456789", b"zzzzzzzzzz", b"model"]
text = b" ".join(rnd.choice(words) for _ in range(40000))
inputs = {"empty": b"", "tiny": b"abc", "text": text, "random": rnd.randbytes(70000), "mixed": text[:30000] + rnd.randbytes(30000) + bytes(40000) + text[:30000], "zeros": bytes(300000)}
for name, data in inputs.items():
    for level in (1, 6):
        for wbits, kind in ((-15, "raw"), (15, "zlib")):
            c = zlib.compressobj(level, zlib.DEFLATED, wbits)
            z = c.compress(data) + c.flush()
            base = f"{name}-{level}-{kind}"
            open(os.path.join(out, base + ".orig"), "wb").write(data)
            open(os.path.join(out, base + ".z"), "wb").write(z)
"#,
    )
    .unwrap();
    assert!(Command::new("python3").arg(&script).arg(&dir).status().unwrap().success());
    let mut v = Vec::new();
    let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "z")).collect();
    names.sort();
    for p in names {
        let name = p.file_stem().unwrap().to_string_lossy().into_owned();
        let fmt = if name.ends_with("zlib") { "zlib" } else { "raw" };
        v.push((name, fmt, std::fs::read(p.with_extension("orig")).unwrap(), std::fs::read(&p).unwrap()));
    }
    std::fs::remove_dir_all(dir).unwrap();
    v
}

#[test]
fn decodes_the_corpus_whatever_the_budget() {
    for (name, fmt, orig, z) in corpus() {
        for bytes in [1 << 24, 4096, 7] {
            if bytes == 7 && z.len() > 3000 {
                continue;
            }
            let cfg = Config { budget: msg::Budget { substeps: u64::MAX, ops: 1 << 20, bytes }, reuse_contexts: bytes != 7, ..Config::default() };
            let mut r = rig(z.clone(), params(fmt, None), cfg);
            let got = r.d.read_range(Extent { source: r.derived, offset: 0, length: orig.len() as u64 + 10 });
            assert!(got == orig, "{name} budget {bytes}: {} vs {} bytes", got.len(), orig.len());
            let end = r.d.derived_finish(r.derived).unwrap();
            assert_eq!((end.length, end.consumed, end.error), (orig.len() as u64, Some(z.len() as u64), None), "{name}");
        }
    }
}

#[test]
fn trailing_bytes_after_the_stream_are_not_consumed() {
    let (_, _, orig, mut z) = corpus().into_iter().find(|c| c.0 == "text-6-raw").unwrap();
    let n = z.len() as u64;
    z.extend_from_slice(b"GZIP-TRAILER");
    let mut r = rig(z, params("raw", None), Config::default());
    assert_eq!(r.d.read_range(Extent { source: r.derived, offset: 0, length: u64::MAX / 2 }), orig);
    assert_eq!(r.d.derived_finish(r.derived).unwrap().consumed, Some(n));
}

/// Every prefix of the stream gives exactly a prefix of the output, ends with `truncated` (never
/// panics), and the output never shrinks as the prefix grows.
#[test]
fn every_prefix_of_the_input_gives_a_prefix_of_the_output() {
    for (name, fmt, orig, z) in corpus().into_iter().filter(|c| c.3.len() < 40000 && c.0.contains("-6-")) {
        let step = (z.len() / 150).max(1);
        let mut last_len = 0;
        let mut cuts: Vec<usize> = (0..z.len()).step_by(step).collect();
        cuts.push(z.len().saturating_sub(1));
        for cut in cuts {
            let mut r = rig(z[..cut].to_vec(), params(fmt, None), Config::default());
            let got = r.d.read_range(Extent { source: r.derived, offset: 0, length: u64::MAX / 2 });
            assert!(orig.starts_with(&got), "{name} cut {cut}: not a prefix");
            assert!(got.len() >= last_len, "{name} cut {cut}: output shrank");
            last_len = got.len();
            let end = r.d.derived_finish(r.derived).unwrap();
            assert_eq!(end.length, got.len() as u64);
            let e = end.error.unwrap_or_else(|| panic!("{name} cut {cut}: no error"));
            assert_eq!(e.0, msg::ErrorCode::Truncated, "{name} cut {cut}: {e:?}");
            assert_eq!(end.consumed, None);
        }
    }
}

#[test]
fn an_invalid_block_is_malformed_and_keeps_the_output_before_it() {
    // Two blocks: a stored block "hello", then a block of type 3 (reserved).
    let z = vec![0x00, 0x05, 0x00, 0xfa, 0xff, b'h', b'e', b'l', b'l', b'o', 0x07];
    let mut r = rig(z, params("raw", None), Config::default());
    let got = r.d.read_range(Extent { source: r.derived, offset: 0, length: 100 });
    assert_eq!(got, b"hello");
    let end = r.d.derived_finish(r.derived).unwrap();
    assert_eq!((end.length, end.consumed), (5, None));
    assert_eq!(end.error.unwrap().0, msg::ErrorCode::Malformed);
}

#[test]
fn checkpointed_first_pass_makes_a_late_window_decode_from_the_nearest_checkpoint() {
    let dir = scratch();
    let (raw, zf) = (dir.join("big.raw"), dir.join("big.z"));
    let mb = 100;
    if !raw.exists() || std::fs::metadata(&raw).unwrap().len() != mb << 20 {
        let s = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/big.py");
        assert!(Command::new("python3").arg(&s).arg(&raw).arg(&zf).arg(mb.to_string()).status().unwrap().success());
    }
    let orig = std::fs::read(&raw).unwrap();
    let z = std::fs::read(&zf).unwrap();
    assert_eq!(orig.len() as u64, mb << 20);
    let cfg = Config { derived_keep: 1 << 20, budget: msg::Budget { substeps: u64::MAX, ops: 1 << 20, bytes: 1 << 22 }, ..Config::default() };
    let mut r = rig(z, params("raw", Some(4 << 20)), cfg);
    let end_off = orig.len() as u64;
    // First pass: read the last 100 bytes (decodes everything, keeps checkpoints and the last MiB).
    let tail = r.d.read_range(Extent { source: r.derived, offset: end_off - 100, length: 100 });
    assert_eq!(tail, orig[orig.len() - 100..]);
    let first = r.d.derived_stats(r.derived).unwrap();
    assert_eq!(first.decoded, end_off);
    let cps = r.d.store.source(r.derived).unwrap().checkpoints.len();
    assert!(cps >= 15, "{cps} checkpoints");
    // A window 90% in: decoded only from the nearest checkpoint.
    let at = end_off * 9 / 10;
    let w = r.d.read_range(Extent { source: r.derived, offset: at, length: 4096 });
    assert!(w == orig[at as usize..at as usize + 4096]);
    let second = r.d.derived_stats(r.derived).unwrap();
    let extra = second.decoded - first.decoded;
    println!("window at {at}: decoded {extra} bytes from the nearest of {cps} checkpoints (a full pass is {end_off})");
    assert_eq!(second.resumes, 1);
    assert!(extra < 12 << 20, "decoded {extra} bytes");
    // And a window right at the start still works (from the start, no earlier checkpoint).
    let w = r.d.read_range(Extent { source: r.derived, offset: 5, length: 100 });
    assert_eq!(w, orig[5..105]);
    // A read far ahead of where decoding now is starts from the checkpoint nearest to it, not from here (yannt-85k7).
    let before = r.d.derived_stats(r.derived).unwrap();
    let at = end_off * 8 / 10;
    let w = r.d.read_range(Extent { source: r.derived, offset: at, length: 100 });
    assert!(w == orig[at as usize..at as usize + 100]);
    let after = r.d.derived_stats(r.derived).unwrap();
    assert_eq!(after.resumes - before.resumes, 1);
    assert!(after.decoded - before.decoded < 12 << 20, "decoded {} bytes", after.decoded - before.decoded);
}
