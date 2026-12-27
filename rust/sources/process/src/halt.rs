//! Halting a program, every thread of it, so that it goes on whatever becomes of this one.
//!
//! `PTRACE_SEIZE` sends no signal, and Linux lets go of a program that was seized when the thread that did it is gone: at a crash and at SIGKILL, too. All requests for a program
//! have to come from that thread. So each halt has a thread of its own, which does nothing else and lets go when the `Halt` is dropped.

use pparse_msg::source::Code;
use pparse_platform::source::Stop;
use std::collections::BTreeMap;
use std::ffi::{c_int, c_long, c_void};
use std::io::Error;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const SEIZE: c_int = 0x4206;
const INTERRUPT: c_int = 0x4207;
const DETACH: c_int = 17;
/// The event of a stop that no signal is the reason of.
const EVENT_STOP: c_int = 128;
const WNOHANG: c_int = 1;
/// Threads that were cloned, too.
const WALL: c_int = 0x4000_0000;
const EPERM: i32 = 1;
const ESRCH: i32 = 3;
const EINTR: i32 = 4;
/// How long the threads may take. One that waits for a disk or a driver can't stop before that is done.
const PATIENCE: Duration = Duration::from_secs(5);

unsafe extern "C" {
    fn ptrace(request: c_int, ...) -> c_long;
    fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
}

type Why = (Code, String);

fn request(what: c_int, tid: i32, data: usize) -> Result<(), i32> {
    // SAFETY: none of the three requests reads or writes memory of this program; address and data are numbers.
    match unsafe { ptrace(what, tid, std::ptr::null_mut::<c_void>(), data as *mut c_void) } {
        -1 => Err(Error::last_os_error().raw_os_error().unwrap_or(0)),
        _ => Ok(()),
    }
}

/// A number in `/proc/PID/status`.
pub fn status(pid: i32, name: &str) -> Option<i32> {
    let text = std::fs::read(format!("/proc/{pid}/status")).ok()?;
    let line = text.split(|b| *b == b'\n').find_map(|l| l.strip_prefix(name.as_bytes()))?;
    std::str::from_utf8(line).ok()?.trim().parse().ok()
}

/// The letter of a thread that has ended is Z or X.
fn ended(pid: i32, tid: i32) -> bool {
    let Ok(text) = std::fs::read(format!("/proc/{pid}/task/{tid}/stat")) else { return true };
    // The name before it can have anything in it.
    let after = text.iter().rposition(|b| *b == b')').map_or(0, |n| n + 1);
    matches!(text[after..].trim_ascii_start().first(), None | Some(b'Z' | b'X' | b'x'))
}

pub struct Halt {
    pid: i32,
    /// Dropping it is what lets the program go on.
    until: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Halt {
    pub fn new(pid: i32, stop: Stop) -> Result<Halt, Why> {
        let (until, wait) = channel::<()>();
        let (say, said) = channel();
        let thread = std::thread::Builder::new().name("halt".into()).spawn(move || {
            let mut threads = BTreeMap::new();
            let good = halt(pid, &stop, &mut threads);
            let halted = good.is_ok();
            // Nobody waits any more: let go, too.
            if say.send(good).is_ok() && halted {
                let _ = wait.recv();
            }
            for (tid, stopped) in threads {
                // One that isn't stopped can't be let go of, but the end of this thread does that.
                if let Some(signal) = stopped {
                    let _ = request(DETACH, tid, signal as usize);
                }
            }
        });
        let thread = thread.map_err(|e| (Code::Unavailable, e.to_string()))?;
        let good = said.recv().unwrap_or_else(|_| Err((Code::Internal, String::new())));
        let halt = Halt { pid, until: Some(until), thread: Some(thread) };
        good.map(|()| halt)
    }

    /// Whether the program is still there.
    pub fn holds(&self) -> bool {
        !ended(self.pid, self.pid) || std::fs::read_dir(format!("/proc/{}/task", self.pid)).is_ok_and(|d| d.flatten().filter_map(|t| t.file_name().to_str()?.parse().ok()).any(|t| !ended(self.pid, t)))
    }
}

impl Drop for Halt {
    fn drop(&mut self) {
        self.until = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// `threads` has those that were seized, and once they are stopped the signal that each was about to get: 0 if none. It gets that when it goes on.
fn halt(pid: i32, stop: &Stop, threads: &mut BTreeMap<i32, Option<c_int>>) -> Result<(), Why> {
    let until = Instant::now() + PATIENCE;
    loop {
        // A thread that isn't stopped yet can begin others. When there is none that is new, all are stopped.
        let mut new = false;
        let list = std::fs::read_dir(format!("/proc/{pid}/task")).map_err(|_| (Code::NotFound, "the process has ended".to_string()))?;
        for tid in list.flatten().filter_map(|t| t.file_name().to_str()?.parse::<i32>().ok()) {
            if threads.contains_key(&tid) || ended(pid, tid) {
                continue;
            }
            match request(SEIZE, tid, 0) {
                Ok(()) => {}
                Err(ESRCH) => continue,
                Err(EPERM) if ended(pid, tid) => continue,
                Err(EPERM) if status(pid, "TracerPid:").is_some_and(|t| t > 0) => return Err((Code::Denied, "a debugger has that program already".into())),
                Err(EPERM) => return Err((Code::Denied, super::denied())),
                Err(e) => return Err((Code::Unavailable, Error::from_raw_os_error(e).to_string())),
            }
            threads.insert(tid, None);
            new = true;
            // ESRCH: it has ended, which the wait says, too.
            let _ = request(INTERRUPT, tid, 0);
        }
        if !new {
            break;
        }
        let waiting: Vec<i32> = threads.iter().filter(|t| t.1.is_none()).map(|t| *t.0).collect();
        for tid in waiting {
            match stopped(tid, stop, until)? {
                Some(signal) => _ = threads.insert(tid, Some(signal)),
                None => _ = threads.remove(&tid),
            }
        }
    }
    if threads.is_empty() { Err((Code::NotFound, "the process has ended".into())) } else { Ok(()) }
}

/// Wait until a thread is stopped: the signal it was about to get, or `None` if it has ended.
fn stopped(tid: i32, stop: &Stop, until: Instant) -> Result<Option<c_int>, Why> {
    let mut pause = Duration::from_micros(50);
    loop {
        let mut s: c_int = 0;
        // SAFETY: `s` is there for as long as the call.
        match unsafe { waitpid(tid, &mut s, WNOHANG | WALL) } {
            0 => {}
            -1 if Error::last_os_error().raw_os_error() == Some(EINTR) => continue,
            -1 => return Ok(None),
            _ if s & 0xff == 0x7f => return Ok(Some(if s >> 16 == EVENT_STOP { 0 } else { s >> 8 & 0xff })),
            _ => return Ok(None),
        }
        if stop.now() || Instant::now() >= until {
            return Err((Code::Unavailable, "the program could not be halted in time: a thread of it waits for the system".into()));
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(5));
    }
}
