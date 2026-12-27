//! Sources that are processes of their own: the frames of RPC plugins over standard input and output (spec/source.md, "Two ways to carry it" and "Time").
//!
//! One thread reads what the source writes and one writes what it reads, so that neither a source that says nothing nor one that doesn't listen can hold the host.

use super::{Fault, Source, Stop};
use crate::rpc::{RpcCommand, read_frame, write_frame};
use pparse_msg::source::*;
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a source has for an answer.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    pub hello: Duration,
    pub open: Duration,
    pub fast: Duration,
    pub network: Duration,
    pub slow: Duration,
    /// After a `cancel`.
    pub cancel: Duration,
    /// After the `close` of everything, before the process is stopped.
    pub close: Duration,
}

impl Default for Times {
    fn default() -> Self {
        let s = Duration::from_secs;
        Times { hello: s(10), open: s(60), fast: s(10), network: s(60), slow: s(300), cancel: s(5), close: s(30) }
    }
}

/// How often the host looks whether the user wants it to stop, while it waits.
const LOOK: Duration = Duration::from_millis(50);

pub struct Process {
    child: Child,
    /// `None` when nothing more is to be sent: the source's input ends then.
    to: Option<Sender<Vec<u8>>>,
    from: Receiver<Option<Vec<u8>>>,
    times: Times,
    id: u64,
    /// The speeds of the handles that `about` was asked for.
    speeds: BTreeMap<u64, Speed>,
    done: bool,
}

enum Waited {
    Frame(Vec<u8>),
    Ended,
    Time,
}

impl Process {
    pub fn start(cmd: &RpcCommand, times: Times) -> io::Result<Process> {
        let mut command = Command::new(&cmd.program);
        command.args(&cmd.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        for (k, v) in &cmd.env {
            command.env(k, v);
        }
        let mut child = command.spawn()?;
        let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else { return Err(io::ErrorKind::BrokenPipe.into()) };
        // One frame is kept that nobody asked for. After that the source has to wait.
        let (say, from) = sync_channel(1);
        std::thread::spawn(move || {
            while let Some(frame) = read_frame(&mut stdout) {
                if say.send(Some(frame)).is_err() {
                    return;
                }
            }
            let _ = say.send(None);
        });
        let (to, asked) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            while let Ok(frame) = asked.recv() {
                if write_frame(&mut stdin, &frame).is_err() {
                    return;
                }
            }
        });
        Ok(Process { child, to: Some(to), from, times, id: 0, speeds: BTreeMap::new(), done: false })
    }

    fn send(&self, id: u64, ask: &Ask) {
        // If it can't be written any more, the source has ended, and reading says so.
        if let Some(to) = &self.to {
            let _ = to.send(ask.encode(id));
        }
    }

    fn time(&self, ask: &Ask) -> Duration {
        let of = |handle: &u64| match self.speeds.get(handle) {
            Some(Speed::Fast) | None => self.times.fast,
            Some(Speed::Network) => self.times.network,
            Some(Speed::Slow) => self.times.slow,
        };
        match ask {
            Ask::Hello => self.times.hello,
            Ask::Open { target: Target::Entry(handle, _), .. } => self.times.open.max(of(handle)),
            // How fast it is isn't known before the first `about`, which is as slow as it is to open.
            Ask::About { handle } if !self.speeds.contains_key(handle) => self.times.open,
            Ask::Open { .. } => self.times.open,
            Ask::About { handle } | Ask::Map { handle, .. } | Ask::Read { handle, .. } | Ask::List { handle, .. } | Ask::Close { handle: Some(handle) } => of(handle),
            Ask::Close { handle: None } => self.times.close,
            Ask::Cancel => self.times.cancel,
        }
    }

    /// The next frame; `stop` ends the waiting like the time does.
    fn wait(&self, by: Instant, stop: Option<&Stop>) -> Waited {
        loop {
            let left = by.saturating_duration_since(Instant::now());
            match self.from.recv_timeout(if stop.is_some() { left.min(LOOK) } else { left }) {
                Ok(Some(f)) => return Waited::Frame(f),
                Ok(None) | Err(RecvTimeoutError::Disconnected) => return Waited::Ended,
                Err(RecvTimeoutError::Timeout) if Instant::now() >= by || stop.is_some_and(Stop::now) => return Waited::Time,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// `close` for everything, whatever else still comes, and then the end of the process.
    fn close(&mut self) {
        if std::mem::replace(&mut self.done, true) {
            return;
        }
        self.id += 1;
        self.send(self.id, &Ask::Close { handle: None });
        self.to = None;
        let by = Instant::now() + self.times.close;
        while let Waited::Frame(f) = self.wait(by, None) {
            if Say::decode(&f).is_ok_and(|(id, _, _)| id == self.id) {
                break;
            }
        }
        while Instant::now() < by {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Source for Process {
    fn answer(&mut self, ask: &Ask, buf: &mut [u8], stop: &Stop) -> Result<Say, Fault> {
        if *ask == (Ask::Close { handle: None }) {
            self.close();
            return Ok(Say::Close);
        }
        if self.done {
            return Err(Fault::Ended);
        }
        self.id += 1;
        self.send(self.id, ask);
        let mut waited = self.wait(Instant::now() + self.time(ask), Some(stop));
        if matches!(waited, Waited::Time) {
            self.send(self.id, &Ask::Cancel);
            waited = self.wait(Instant::now() + self.times.cancel, None);
        }
        let frame = match waited {
            Waited::Frame(f) => f,
            Waited::Ended => return Err(Fault::Ended),
            Waited::Time => return Err(Fault::Time),
        };
        let (id, say, read) = Say::decode(&frame).map_err(|_| Fault::NoMessage)?;
        if id != self.id {
            return Err(Fault::NoMessage);
        }
        // If there are more than fit, `say` has the number, and the host refuses it.
        let n = read.len().min(buf.len());
        buf[..n].copy_from_slice(&read[..n]);
        if let (Ask::About { handle }, Say::About(a)) = (ask, &say) {
            self.speeds.insert(*handle, a.speed);
        }
        Ok(say)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.close();
    }
}

/// What runs, and the last request that was cancelled.
#[derive(Default)]
struct Now {
    running: u64,
    cancelled: Option<u64>,
    ended: bool,
}

/// The other end: answer a host over `input` and `output` until it closes everything, or goes away. Then the source gets the `Close` that the host didn't send.
pub fn serve(source: &mut dyn Source, mut input: impl Read + Send + 'static, mut output: impl Write) -> io::Result<()> {
    let (to, asked) = channel();
    let (stop, now) = (Stop::default(), Arc::new(Mutex::new(Now::default())));
    let (flag, seen) = (stop.clone(), now.clone());
    std::thread::spawn(move || {
        while let Some(frame) = read_frame(&mut input) {
            let ask = Ask::decode(&frame);
            if let Ok((id, Ask::Cancel)) = ask {
                let mut now = seen.lock().unwrap_or_else(|e| e.into_inner());
                now.cancelled = Some(id);
                if now.running == id {
                    flag.set(true);
                }
                continue;
            }
            // A request or a version that isn't known is no fault of the host.
            let known = head(&frame).is_none_or(|(name, _)| !matches!((name, &ask), ("hello", Err(_)) | (_, Err(pparse_msg::Error::Variant))));
            if to.send((head(&frame).map(|(_, id)| id), ask, known)).is_err() {
                return;
            }
        }
        seen.lock().unwrap_or_else(|e| e.into_inner()).ended = true;
        flag.set(true);
    });
    let close = Ask::Close { handle: None };
    let mut buf = Vec::new();
    while let Ok((id, ask, known)) = asked.recv() {
        // Without a number, nobody could tell what an answer is for.
        let Some(id) = id else { break };
        let error = |code, message: &str| Say::Error { code, message: message.into() };
        buf.clear();
        let say = match &ask {
            Ok((_, ask)) => {
                {
                    let mut now = now.lock().unwrap_or_else(|e| e.into_inner());
                    now.running = id;
                    stop.set(now.cancelled == Some(id) || now.ended);
                }
                if let Ask::Read { length, .. } = ask {
                    buf.resize(*length as usize, 0);
                }
                source.answer(ask, &mut buf, &stop).unwrap_or_else(|_| error(Code::Internal, ""))
            }
            Err(_) if !known => error(Code::Unsupported, "no such request or version"),
            Err(_) => error(Code::Invalid, "not a request of the schema"),
        };
        let got = if let Say::Read { got, .. } = say { (got as usize).min(buf.len()) } else { 0 };
        if write_frame(&mut output, &say.encode(id, &buf[..got])).is_err() {
            break;
        }
        if ask.is_ok_and(|(_, a)| a == close) {
            return Ok(());
        }
    }
    let _ = source.answer(&close, &mut [], &Stop::default());
    Ok(())
}
