//! The source `process:`: the memory of a program that runs on this Linux, as `process:1234`. The program is halted from `open` to `close`. Read-only: nothing is
//! written into it, and its registers aren't looked at.
#![cfg(target_os = "linux")]

mod halt;

use halt::Halt;
use pparse_msg::source::*;
use pparse_platform::source::{Fault, Source, Stop};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::ErrorKind;
use std::os::unix::fs::FileExt;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Labels in one answer.
const LABELS: usize = 1 << 20;

/// Addresses that the program has.
struct Region {
    start: u64,
    end: u64,
    state: State,
    label: Vec<u8>,
}

struct Open {
    memory: File,
    regions: Vec<Region>,
    halt: Halt,
    snapshot: Vec<u8>,
}

#[derive(Default)]
pub struct Processes {
    /// By the number of the handle, from 1. Numbers aren't used again, and each is a halt of its own.
    open: BTreeMap<u64, Open>,
    last: u64,
}

fn error(code: Code, message: impl Into<String>) -> Say {
    Say::Error { code, message: message.into() }
}

/// A line of `/proc/PID/maps`: from-to, rights, offset, device, inode, name.
fn region(line: &[u8]) -> Option<Region> {
    let mut rest = line;
    let mut field = || {
        rest = rest.trim_ascii_start();
        let (word, after) = rest.split_at(rest.iter().position(|b| *b == b' ').unwrap_or(rest.len()));
        rest = after;
        std::str::from_utf8(word).ok()
    };
    let (from, to) = field()?.split_once('-')?;
    let (start, end) = (u64::from_str_radix(from, 16).ok()?, u64::from_str_radix(to, 16).ok()?);
    let rights = field()?.get(..3)?;
    (field()?, field()?, field()?);
    let name = rest.trim_ascii_start();
    let state = if !rights.starts_with('r') || name.starts_with(b"[vvar") || name == b"[vsyscall]" {
        State::Unreadable
    } else if name.starts_with(b"/dev/") && !name.starts_with(b"/dev/shm/") && !name.starts_with(b"/dev/zero") && !name.starts_with(b"/dev/hugepages/") {
        // The memory of a device: reading can change what it does.
        State::Unsafe
    } else {
        State::Readable
    };
    let mut label = rights.as_bytes().to_vec();
    if !name.is_empty() {
        label.push(b' ');
        label.extend(&name[..name.len().min(LONGEST - 4)]);
    }
    (start < end).then_some(Region { start, end, state, label })
}

/// Whether a program waits for this one, which could then never end: itself, or one that started it.
fn above(pid: i32) -> bool {
    let (mut p, mut steps) = (std::process::id() as i32, 0);
    while p > 1 && steps < 1000 {
        if p == pid {
            return true;
        }
        p = halt::status(p, "PPid:").unwrap_or(0);
        steps += 1;
    }
    false
}

impl Processes {
    fn open(&mut self, target: &Target, options: &[(String, String)], stop: &Stop) -> Say {
        let Target::Locator(locator) = target else { return error(Code::NotFound, "a program has no names in it") };
        if let Some((name, _)) = options.first() {
            return error(Code::Unsupported, format!("there is no option {name}"));
        }
        let number = locator.strip_prefix("process:").filter(|n| n.bytes().all(|b| b.is_ascii_digit())).and_then(|n| n.parse::<i32>().ok()).filter(|n| *n > 0);
        let Some(pid) = number else { return error(Code::Invalid, "a locator is process:PID") };
        let Some(tgid) = halt::status(pid, "Tgid:") else { return error(Code::NotFound, "there is no such process") };
        if tgid != pid {
            return error(Code::Invalid, format!("that is a thread of process {tgid}"));
        }
        if above(pid) {
            return error(Code::Denied, "that program started this one, and would wait for itself");
        }
        // What this program can't do anyway should not halt the other one first.
        let memory = match File::open(format!("/proc/{pid}/mem")) {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::PermissionDenied => return error(Code::Denied, denied()),
            Err(e) => return error(Code::Unavailable, e.to_string()),
        };
        let halt = match Halt::new(pid, stop.clone()) {
            Ok(h) => h,
            Err((code, why)) => return error(code, why),
        };
        let maps = match std::fs::read(format!("/proc/{pid}/maps")) {
            Ok(m) => m,
            Err(e) => return error(Code::Unavailable, e.to_string()),
        };
        // Its name can be on another program by now, or it began another one (exec) before it was halted. That one's memory is another file.
        let regions: Vec<Region> = maps.split(|b| *b == b'\n').filter_map(region).collect();
        if regions.is_empty() {
            return error(Code::NotFound, "the process has no memory: it has ended, or is a part of the system");
        }
        let memory = File::open(format!("/proc/{pid}/mem")).unwrap_or(memory);
        self.last += 1;
        self.open.insert(self.last, Open { memory, regions, halt, snapshot: self.last.to_be_bytes().to_vec() });
        Say::Open { handle: self.last, kind: Kind::Bytes }
    }
}

/// Why the system says no, as far as it can be known.
fn denied() -> String {
    let scope = std::fs::read_to_string("/proc/sys/kernel/yama/ptrace_scope").unwrap_or_default();
    match scope.trim() {
        "" | "0" => "the system doesn't let this user read that program".into(),
        n => format!("the system doesn't let this user read that program (kernel.yama.ptrace_scope is {n}: only a debugger that started it, one that it allows, or root may)"),
    }
}

impl Open {
    fn map(&self, start: u64, max: u64) -> Say {
        let some = &self.regions[self.regions.partition_point(|r| r.start < start)..];
        let (mut ranges, mut labels) = (Vec::new(), 0);
        for r in some.iter().take(max as usize) {
            if labels >= LABELS {
                break;
            }
            labels += r.label.len();
            let label = String::from_utf8(r.label.clone()).map_or_else(|e| Label::Bytes(e.into_bytes()), Label::Text);
            ranges.push(Mapped { start: r.start, length: r.end - r.start, state: r.state, label: Some(label) });
        }
        let next = some.get(ranges.len()).map(|r| r.start);
        Say::Map { ranges, next }
    }

    fn read(&self, offset: u64, allowed: bool, buf: &mut [u8], stop: &Stop) -> Say {
        let mut got = 0;
        let say = |got: usize, reason| Say::Read { got: got as u64, reason, message: None };
        let mut n = self.regions.partition_point(|r| r.end <= offset);
        while got < buf.len() {
            if stop.now() {
                return say(got, Reason::Cancelled);
            }
            let at = offset + got as u64;
            let Some(r) = self.regions.get(n).filter(|r| r.start <= at) else { return say(got, Reason::Unreadable) };
            match r.state {
                State::Readable => {}
                State::Unsafe if allowed => {}
                State::Unsafe => return say(got, Reason::Unsafe),
                _ => return say(got, Reason::Unreadable),
            }
            let want = usize::try_from(r.end - at).unwrap_or(usize::MAX).min(buf.len() - got).min(1 << 20);
            match self.memory.read_at(&mut buf[got..got + want], at) {
                Ok(k) if k > 0 => got += k,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                // Such as a page behind the end of a mapped file.
                _ => return say(got, Reason::Unreadable),
            }
            if offset + got as u64 == r.end {
                n += 1;
            }
        }
        say(got, Reason::Complete)
    }
}

impl Source for Processes {
    fn answer(&mut self, ask: &Ask, buf: &mut [u8], stop: &Stop) -> Result<Say, Fault> {
        let handle = match ask {
            Ask::Hello => {
                return Ok(Say::Hello(Hello {
                    name: "process".into(),
                    release: VERSION.into(),
                    capabilities: vec![Capability::Read, Capability::Map],
                    schemes: vec!["process".into()],
                    at_exit: AtExit::Resumed,
                }));
            }
            Ask::Open { target, options, .. } => return Ok(self.open(target, options, stop)),
            Ask::Close { handle } => {
                match handle {
                    Some(h) => _ = self.open.remove(h),
                    None => self.open.clear(),
                }
                return Ok(Say::Close);
            }
            Ask::About { handle } | Ask::Map { handle, .. } | Ask::Read { handle, .. } => handle,
            _ => return Ok(error(Code::Unsupported, "")),
        };
        let Some(open) = self.open.get(handle) else { return Ok(error(Code::Invalid, "the handle isn't open")) };
        // Nothing but SIGKILL ends a halted program, and then there is no memory.
        let halted = open.halt.holds();
        Ok(match ask {
            Ask::About { .. } if !halted => error(Code::Unavailable, "the program was ended while it was halted"),
            Ask::About { .. } => Say::About(About { length: None, stability: Stability::Still, snapshot: Some(open.snapshot.clone()), block: 1 << 16, align: 1, speed: Speed::Fast }),
            Ask::Map { snapshot, start, max, .. } if halted && *snapshot == Some(open.snapshot.clone()) => open.map(*start, *max),
            Ask::Map { .. } => error(Code::Changed, "the program isn't halted any more"),
            Ask::Read { snapshot, offset, allowed, .. } if halted && *snapshot == Some(open.snapshot.clone()) => {
                let say = open.read(*offset, *allowed, buf, stop);
                if open.halt.holds() { say } else { Say::Read { got: 0, reason: Reason::Changed, message: None } }
            }
            _ => Say::Read { got: 0, reason: Reason::Changed, message: None },
        })
    }
}
