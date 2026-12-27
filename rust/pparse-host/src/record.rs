//! Recording and replaying plugin steps.
//!
//! A recording is a file of frames (four-byte length, then CBOR) in the format the Python SDK's
//! `serve(record=...)` writes: `["fixed", digest, value]` before the first step that uses a fixed
//! state, and `["step", input, output]` with both messages as byte strings, the input naming its
//! fixed state by digest. The host also writes `["context"]` where a new plugin context starts, so
//! a replay can start fresh contexts at the same places. Replay feeds the recorded inputs to a
//! plugin and compares every output byte for byte. A plugin that keeps the state of its nodes is asked for it after each step.

use pparse_cbor::{Decoder, Limits, Value, encode_value, write_bytes, write_head, write_text};
use pparse_core::{Context, Plugins, Scanner, Trap};
use pparse_msg::{Fixed, Input, Output};
use pparse_platform::{read_frame, write_frame};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// One recording file: the fixed states it already holds.
struct Recording {
    out: BufWriter<File>,
    fixed: Vec<Vec<u8>>,
}

impl Recording {
    fn frame(&mut self, body: &[u8]) {
        // A recording that cannot be written is a lost debugging aid, not a reason to stop the parse.
        let _ = write_frame(&mut self.out, body);
        let _ = std::io::Write::flush(&mut self.out);
    }
}

type Shared = Rc<RefCell<Recording>>;

/// Wraps `Plugins` so every context step is recorded in `dir/<plugin>.steps`.
pub struct RecordingPlugins<P: Plugins> {
    inner: P,
    dir: PathBuf,
    files: BTreeMap<String, Shared>,
}

impl<P: Plugins> RecordingPlugins<P> {
    pub fn new(inner: P, dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        Ok(RecordingPlugins { inner, dir: dir.to_path_buf(), files: BTreeMap::new() })
    }
}

impl<P: Plugins> Plugins for RecordingPlugins<P> {
    fn version(&self, parser: &str) -> Option<String> {
        self.inner.version(parser)
    }

    fn probe_context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        self.inner.probe_context(parser)
    }

    fn scanner(&self) -> Option<Rc<Scanner>> {
        self.inner.scanner()
    }

    fn inputs(&self, codec: &str) -> u64 {
        self.inner.inputs(codec)
    }

    fn takes(&self, parser: &str) -> Vec<String> {
        self.inner.takes(parser)
    }

    fn fields(&self, parser: &str) -> bool {
        self.inner.fields(parser)
    }

    fn bundle_file(&self, profile: &str) -> Option<Vec<u8>> {
        self.inner.bundle_file(profile)
    }

    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        let ctx = self.inner.context(parser)?;
        self.record(parser, ctx)
    }

    /// Each judge is in a context of its own, so a replay begins one there, too.
    #[cfg(feature = "hunt")]
    fn judge_context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        let ctx = self.inner.judge_context(parser)?;
        self.record(parser, ctx)
    }
}

impl<P: Plugins> RecordingPlugins<P> {
    fn record(&mut self, parser: &str, ctx: Box<dyn Context>) -> Option<Box<dyn Context>> {
        let file = match self.files.get(parser) {
            Some(f) => f.clone(),
            None => {
                let out = BufWriter::new(File::create(self.dir.join(format!("{parser}.steps"))).ok()?);
                let f = Rc::new(RefCell::new(Recording { out, fixed: Vec::new() }));
                self.files.insert(parser.to_string(), f.clone());
                f
            }
        };
        let mut marker = Vec::new();
        write_head(&mut marker, 4, 1);
        write_text(&mut marker, "context");
        file.borrow_mut().frame(&marker);
        Some(Box::new(Recorder { ctx, file }))
    }
}

struct Recorder {
    ctx: Box<dyn Context>,
    file: Shared,
}

impl Context for Recorder {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        let output = self.ctx.step(input)?;
        // Only committed work is recorded: a trap leaves nothing behind.
        let Ok(parsed) = Input::decode(input, &Limits::DEFAULT) else { return Ok(output) };
        let mut file = self.file.borrow_mut();
        let digest = match &parsed.fixed {
            Fixed::Full { digest, value } => {
                if !file.fixed.iter().any(|d| d == digest) {
                    let mut f = Vec::new();
                    write_head(&mut f, 4, 3);
                    write_text(&mut f, "fixed");
                    write_bytes(&mut f, digest);
                    encode_value(&mut f, value);
                    file.frame(&f);
                    file.fixed.push(digest.to_vec());
                }
                digest.to_vec()
            }
            Fixed::Digest(d) => d.to_vec(),
        };
        let mut by_digest = Vec::new();
        Input { fixed: Fixed::Digest(&digest), ..parsed }.encode(&mut by_digest);
        let mut f = Vec::new();
        write_head(&mut f, 4, 3);
        write_text(&mut f, "step");
        write_bytes(&mut f, &by_digest);
        write_bytes(&mut f, &output);
        file.frame(&f);
        Ok(output)
    }
}

/// What a replay found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReplayReport {
    pub steps: usize,
    pub contexts: usize,
    /// One line per problem.
    pub problems: Vec<String>,
}

/// A plugin that keeps the state of a node is asked for it, so that it can be compared with a recording of one that does not.
fn with_state(ctx: &mut dyn Context, input: &[u8], got: Vec<u8>, want: &[u8]) -> Result<Vec<u8>, Trap> {
    let limits = &Limits::DEFAULT;
    let (Ok(mut out), Ok(recorded), Ok(input)) = (Output::decode(&got, limits), Output::decode(want, limits), Input::decode(input, limits)) else { return Ok(got) };
    let saved;
    if out.live && !recorded.live {
        let mut ask = Vec::new();
        Input { live: true, save: true, state: Value::Null, windows: Vec::new(), replies: Vec::new(), ..input }.encode(&mut ask);
        saved = ctx.step(&ask)?;
        let Ok(saved) = Output::decode(&saved, limits) else { return Ok(got) };
        (out.live, out.state) = (false, saved.state);
    }
    let mut full = Vec::new();
    out.encode(&mut full);
    Ok(full)
}

/// Replay a recording against `plugin`'s contexts.
pub fn replay(file: &Path, plugin: &str, plugins: &mut dyn Plugins) -> Result<ReplayReport, String> {
    let mut r = std::io::BufReader::new(File::open(file).map_err(|e| format!("{}: {e}", file.display()))?);
    let mut report = ReplayReport::default();
    let mut fixed: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    // The host has one context for each fixed state, and goes back to it.
    let mut contexts: BTreeMap<Vec<u8>, Box<dyn Context>> = BTreeMap::new();
    let mut restart = false;
    let mut frame_no = 0usize;
    while let Some(frame) = read_frame(&mut r) {
        frame_no += 1;
        let mut d = Decoder::new(&frame, Limits::DEFAULT).map_err(|_| format!("frame {frame_no}: not CBOR"))?;
        let n = d.array_len().map_err(|_| format!("frame {frame_no}: not an array"))?;
        let name = d.text().map_err(|_| format!("frame {frame_no}: no name"))?;
        match (name, n) {
            ("context", 1) => {
                restart = true;
            }
            ("fixed", 3) => {
                let digest = d.bytes().map_err(|_| format!("frame {frame_no}: bad digest"))?.to_vec();
                fixed.insert(digest, frame[d.position()..].to_vec());
            }
            ("step", 3) => {
                let input = d.bytes().map_err(|_| format!("frame {frame_no}: bad input"))?;
                let want = d.bytes().map_err(|_| format!("frame {frame_no}: bad output"))?;
                let parsed = Input::decode(input, &Limits::DEFAULT).map_err(|_| format!("frame {frame_no}: input does not decode"))?;
                let Fixed::Digest(digest) = &parsed.fixed else { return Err(format!("frame {frame_no}: recorded input is not by digest")) };
                let key = digest.to_vec();
                let mut sent = input.to_vec();
                if restart || !contexts.contains_key(&key) {
                    restart = false;
                    contexts.insert(key.clone(), plugins.context(plugin).ok_or_else(|| format!("no context for plugin {plugin}"))?);
                    report.contexts += 1;
                    // A fresh context is given the fixed state in full.
                    let enc = fixed.get(*digest).ok_or_else(|| format!("frame {frame_no}: fixed state was never recorded"))?;
                    let value = pparse_cbor::decode_value(enc, &Limits::DEFAULT).map_err(|_| format!("frame {frame_no}: fixed state does not decode"))?;
                    sent.clear();
                    Input { fixed: Fixed::Full { digest, value }, ..parsed }.encode(&mut sent);
                }
                report.steps += 1;
                let ctx = contexts.get_mut(&key).expect("context");
                match ctx.step(&sent).and_then(|got| if got == want { Ok(got) } else { with_state(ctx.as_mut(), input, got, want) }) {
                    Ok(got) if got == want => {}
                    Ok(_) => report.problems.push(format!("step {}: the output differs from the recording", report.steps)),
                    Err(Trap) => report.problems.push(format!("step {}: the plugin trapped", report.steps)),
                }
            }
            _ => return Err(format!("frame {frame_no}: unknown frame {name:?}")),
        }
    }
    Ok(report)
}
