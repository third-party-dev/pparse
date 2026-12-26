//! RPC plugins: a child process speaking length-prefixed CBOR frames over its stdio
//! (spec/abi-v1.md, "RPC plugins").
//!
//! One context is one process. The session is strictly sequential: the host writes a frame and
//! waits for the reply. A reader thread owns the child's stdout so a step can time out; on a
//! timeout, a broken frame or a crash the process is killed and the step traps, and the driver's
//! retry then asks for a fresh context, which starts a fresh process. The fixed state is sent once
//! per session, before the first step that uses it.

use pparse_cbor::{Decoder, Limits, encode_value, write_bytes, write_head, write_text};
use pparse_core::{Context, Plugins, Trap};
use pparse_msg::{Fixed, Input, Manifest};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// Largest frame either side accepts; checked before allocating.
pub const FRAME_CAP: usize = 1 << 26;

/// How to start a plugin process.
#[derive(Clone, Debug)]
pub struct RpcCommand {
    pub program: String,
    pub args: Vec<String>,
    /// Extra environment variables for the child.
    pub env: Vec<(String, String)>,
}

impl RpcCommand {
    pub fn new(program: &str, args: &[&str]) -> Self {
        RpcCommand { program: program.to_string(), args: args.iter().map(|s| s.to_string()).collect(), env: Vec::new() }
    }

    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.to_string(), value.to_string()));
        self
    }
}

/// Why an RPC plugin could not be started.
#[derive(Debug)]
pub enum RpcError {
    /// The process could not be started.
    Spawn(std::io::Error),
    /// The plugin sent no valid manifest in time (it exited, timed out, or broke the framing).
    NoManifest,
    /// The manifest names another plugin id or ABI version.
    ManifestMismatch,
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RpcError::Spawn(e) => write!(f, "cannot start the plugin process: {e}"),
            RpcError::NoManifest => write!(f, "the plugin process did not answer the manifest request with a valid manifest"),
            RpcError::ManifestMismatch => write!(f, "the manifest does not match the plugin id or ABI version"),
        }
    }
}

impl std::error::Error for RpcError {}

/// One session with a plugin process.
pub struct RpcContext {
    child: Child,
    stdin: Option<ChildStdin>,
    frames: Receiver<Option<Vec<u8>>>,
    timeout: Duration,
    sent_fixed: BTreeSet<Vec<u8>>,
    dead: bool,
}

impl RpcContext {
    fn spawn(cmd: &RpcCommand, timeout: Duration) -> Result<RpcContext, RpcError> {
        let mut command = Command::new(&cmd.program);
        command.args(&cmd.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        for (k, v) in &cmd.env {
            command.env(k, v);
        }
        let mut child = command.spawn().map_err(RpcError::Spawn)?;
        let stdin = child.stdin.take();
        let mut stdout = child.stdout.take().expect("piped stdout");
        let (tx, frames) = channel();
        std::thread::spawn(move || {
            // Every exit path sends `None`, so a waiting host learns that the stream ended.
            while let Some(frame) = read_frame(&mut stdout) {
                if tx.send(Some(frame)).is_err() {
                    return;
                }
            }
            let _ = tx.send(None);
        });
        Ok(RpcContext { child, stdin, frames, timeout, sent_fixed: BTreeSet::new(), dead: false })
    }

    /// Send one frame, wait for the reply. Any failure ends the session.
    fn exchange(&mut self, body: &[u8]) -> Option<Vec<u8>> {
        if self.dead {
            return None;
        }
        let ok = match self.stdin.as_mut() {
            Some(w) => write_frame(w, body).is_ok(),
            None => false,
        };
        let reply = if ok {
            match self.frames.recv_timeout(self.timeout) {
                Ok(Some(f)) => Some(f),
                Ok(None) | Err(RecvTimeoutError::Disconnected) | Err(RecvTimeoutError::Timeout) => None,
            }
        } else {
            None
        };
        if reply.is_none() {
            self.kill();
        }
        reply
    }

    fn kill(&mut self) {
        self.dead = true;
        self.stdin = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// The manifest, the first frame of a session.
    fn manifest(&mut self) -> Option<Vec<u8>> {
        let reply = self.exchange(&[0x81, 0x68, b'm', b'a', b'n', b'i', b'f', b'e', b's', b't'][..])?;
        let rest = self.expect(&reply, "manifest", 2);
        if rest.is_none() {
            self.kill();
        }
        rest.map(|r| r.to_vec())
    }

    /// Check a reply is `[name, ...]` with `n` items; the rest after the name. An `error` frame
    /// or anything else is `None`.
    fn expect<'a>(&self, reply: &'a [u8], name: &str, n: usize) -> Option<&'a [u8]> {
        let mut d = Decoder::new(reply, Limits::DEFAULT).ok()?;
        if d.array_len().ok()? != n || d.text().ok()? != name {
            return None;
        }
        Some(&reply[d.position()..])
    }
}

impl Context for RpcContext {
    fn step(&mut self, input: &[u8]) -> Result<Vec<u8>, Trap> {
        if self.dead {
            return Err(Trap);
        }
        let parsed = Input::decode(input, &Limits::DEFAULT).map_err(|_| Trap)?;
        let digest = match &parsed.fixed {
            Fixed::Full { digest, value } => {
                if !self.sent_fixed.contains(*digest) {
                    let mut frame = Vec::new();
                    write_head(&mut frame, 4, 3);
                    write_text(&mut frame, "fixed");
                    write_bytes(&mut frame, digest);
                    encode_value(&mut frame, value);
                    let reply = self.exchange(&frame).ok_or(Trap)?;
                    let rest = self.expect(&reply, "fixed", 2).ok_or_else(|| {
                        self.kill();
                        Trap
                    })?;
                    let mut d = Decoder::new(rest, Limits::DEFAULT).map_err(|_| Trap)?;
                    if d.bytes().ok() != Some(*digest) {
                        self.kill();
                        return Err(Trap);
                    }
                    self.sent_fixed.insert(digest.to_vec());
                }
                digest.to_vec()
            }
            Fixed::Digest(d) => d.to_vec(),
        };
        if !self.sent_fixed.contains(&digest) {
            // The plugin has not been given this fixed state in this session and the host did not
            // send it: nothing sensible to do.
            return Err(Trap);
        }
        // An RPC step always names its fixed state by digest.
        let mut body = Vec::with_capacity(input.len() + 8);
        write_head(&mut body, 4, 2);
        write_text(&mut body, "step");
        let by_digest = Input { fixed: Fixed::Digest(&digest), ..parsed };
        by_digest.encode(&mut body);
        let reply = self.exchange(&body).ok_or(Trap)?;
        match self.expect(&reply, "step", 2) {
            Some(output) => Ok(output.to_vec()),
            None => {
                self.kill();
                Err(Trap)
            }
        }
    }
}

impl Drop for RpcContext {
    fn drop(&mut self) {
        if !self.dead {
            if let Some(w) = self.stdin.as_mut() {
                let _ = write_frame(w, &[0x81, 0x68, b's', b'h', b'u', b't', b'd', b'o', b'w', b'n']);
            }
            self.stdin = None;
            // Give the process a moment to exit on its own, then stop it.
            let deadline = Instant::now() + Duration::from_millis(200);
            while Instant::now() < deadline {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Write one frame: a four-byte big-endian length, then the body.
pub fn write_frame(w: &mut impl Write, body: &[u8]) -> std::io::Result<()> {
    let n = u32::try_from(body.len()).map_err(|_| std::io::ErrorKind::InvalidInput)?;
    let mut buf = Vec::with_capacity(body.len() + 4);
    buf.extend_from_slice(&n.to_be_bytes());
    buf.extend_from_slice(body);
    w.write_all(&buf)?;
    w.flush()
}

/// The next frame, or `None` at the end of the stream, a short read or an over-cap length.
pub fn read_frame(r: &mut impl Read) -> Option<Vec<u8>> {
    let mut head = [0u8; 4];
    r.read_exact(&mut head).ok()?;
    let n = u32::from_be_bytes(head) as usize;
    if n > FRAME_CAP {
        return None;
    }
    let mut body = vec![0u8; n];
    r.read_exact(&mut body).ok()?;
    Some(body)
}

struct Entry {
    command: RpcCommand,
    version: String,
}

/// The RPC plugins of a host, by plugin id. Parsers are named by plugin id.
pub struct RpcPlugins {
    entries: BTreeMap<String, Entry>,
    timeout: Duration,
}

impl Default for RpcPlugins {
    fn default() -> Self {
        RpcPlugins { entries: BTreeMap::new(), timeout: Duration::from_secs(60) }
    }
}

impl RpcPlugins {
    pub fn new() -> Self {
        Self::default()
    }

    /// How long one frame exchange may take before the process is killed (default 60 s).
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Start the process once and return its manifest message (discovery).
    pub fn read_manifest(&self, command: &RpcCommand) -> Result<Vec<u8>, RpcError> {
        let mut ctx = RpcContext::spawn(command, self.timeout)?;
        ctx.manifest().ok_or(RpcError::NoManifest)
    }

    /// Register a plugin whose manifest was already read (and cached) by discovery.
    pub fn register(&mut self, id: &str, version: &str, command: RpcCommand) {
        self.entries.insert(id.to_string(), Entry { command, version: version.to_string() });
    }

    /// Start the plugin once to read its manifest, and register it under `id`.
    pub fn add(&mut self, id: &str, command: RpcCommand) -> Result<(), RpcError> {
        let mut ctx = RpcContext::spawn(&command, self.timeout)?;
        let raw = ctx.manifest().ok_or(RpcError::NoManifest)?;
        let m = Manifest::decode(&raw, &Limits::DEFAULT).map_err(|_| RpcError::NoManifest)?;
        if m.id != id || m.abi_version != 1 {
            return Err(RpcError::ManifestMismatch);
        }
        self.entries.insert(id.to_string(), Entry { command, version: m.version.to_string() });
        Ok(())
    }
}

impl Plugins for RpcPlugins {
    fn version(&self, parser: &str) -> Option<String> {
        self.entries.get(parser).map(|e| e.version.clone())
    }

    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        let entry = self.entries.get(parser)?;
        let mut ctx = RpcContext::spawn(&entry.command, self.timeout).ok()?;
        ctx.manifest()?;
        Some(Box::new(ctx))
    }
}
