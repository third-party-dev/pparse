//! The source `dump:`: the memory of a program as a file has it. Read-only.
//!
//! `dump:/dir/name` is a core file of Linux (ELF, 32 or 64 bits, either byte order), or a plain dump: bytes, with the list `/dir/name.regions` beside them that says
//! which addresses they are from. A list wins over what the file looks like. In a locator, `%XX` is a byte.
//!
//! A list has a line for each region, with spaces between the fields; `#` begins a comment line:
//!
//! ```text
//! # address         length   offset in the dump   label
//! 0x7f1200000000    0x2000   0                    /usr/lib/libfoo.so
//! 0x7f1200002000    4096     -                    [stack]
//! ```
//!
//! A region with `-` was there and isn't in the dump. No region may overlap another.

mod core;

use pparse_msg::source::*;
use pparse_platform::ReadAt;
use pparse_platform::source::{Fault, Source, Stop};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The most regions of a dump, and the longest list of them.
const MOST_REGIONS: usize = 1_000_000;
const LONGEST_LIST: u64 = 256 << 20;
/// Labels in one answer.
const LABELS: usize = 1 << 20;

/// Addresses, and where their bytes are in the file: `None` for those that the dump doesn't have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub start: u64,
    pub length: u64,
    pub at: Option<u64>,
    pub label: Name,
}

/// What a program may do in a region, if that is known, and the file that is there. Regions share the name: a small file could else take much memory with a long one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Name {
    pub rights: Option<[u8; 3]>,
    pub file: Option<Arc<[u8]>>,
}

impl Name {
    fn bytes(&self) -> Vec<u8> {
        let mut out = self.rights.map_or(Vec::new(), |r| r.to_vec());
        if let Some(f) = &self.file {
            if !out.is_empty() {
                out.push(b' ');
            }
            out.extend_from_slice(&f[..f.len().min(LONGEST - out.len())]);
        }
        out
    }
}

/// Why a file is no dump that can be read.
type Bad = String;

struct Open {
    file: File,
    snapshot: Vec<u8>,
    regions: Vec<Region>,
}

#[derive(Default)]
pub struct Dump {
    /// By the number of the handle, from 1. Numbers aren't used again.
    open: std::collections::BTreeMap<u64, Open>,
    last: u64,
}

fn error(code: Code, message: impl Into<String>) -> Say {
    let mut message = message.into();
    while message.len() > LONGEST {
        message.pop();
    }
    Say::Error { code, message }
}

/// The path in `dump:/dir/name`; `//` and an empty host may be before it, as in `file:`.
fn path(locator: &str) -> Option<PathBuf> {
    let rest = locator.strip_prefix("dump:")?;
    let rest = if rest.starts_with("///") { &rest[2..] } else { rest };
    let (b, mut out, mut n) = (rest.as_bytes(), Vec::new(), 0);
    while n < b.len() {
        if b[n] == b'%' {
            out.push(u8::from_str_radix(std::str::from_utf8(b.get(n + 1..n + 3)?).ok().filter(|h| !h.starts_with('+'))?, 16).ok()?);
            n += 3;
        } else {
            out.push(b[n]);
            n += 1;
        }
    }
    if out.is_empty() || out.contains(&0) {
        return None;
    }
    #[cfg(unix)]
    return Some(PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(out)));
    #[cfg(not(unix))]
    String::from_utf8(out).ok().map(PathBuf::from)
}

/// What changes when somebody writes to the file.
fn snapshot(file: &File) -> std::io::Result<Vec<u8>> {
    let m = file.metadata()?;
    let time = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
    Ok([&m.len().to_be_bytes()[..], &time.as_nanos().to_be_bytes()].concat())
}

fn number(text: &str) -> Option<u64> {
    match text.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok().filter(|_| !hex.starts_with('+')),
        None => text.parse().ok().filter(|_| !text.starts_with('+')),
    }
}

/// The list beside a plain dump.
fn listed(list: &[u8]) -> Result<Vec<Region>, Bad> {
    let mut out = Vec::new();
    for (n, line) in list.split(|b| *b == b'\n').enumerate() {
        let line = line.trim_ascii();
        if line.is_empty() || line[0] == b'#' {
            continue;
        }
        let bad = || format!("line {} of the list is not: address, length, offset, label", n + 1);
        let mut rest = line;
        let mut field = || {
            let end = rest.iter().position(u8::is_ascii_whitespace).unwrap_or(rest.len());
            let (word, after) = rest.split_at(end);
            rest = after.trim_ascii_start();
            std::str::from_utf8(word).ok()
        };
        let (start, length, at) = (field().and_then(number).ok_or_else(bad)?, field().and_then(number).ok_or_else(bad)?, field().ok_or_else(bad)?);
        let at = if at == "-" { None } else { Some(number(at).ok_or_else(bad)?) };
        if out.len() == MOST_REGIONS {
            return Err(format!("it has more than {MOST_REGIONS} regions"));
        }
        out.push(Region { start, length, at, label: Name { rights: None, file: (!rest.is_empty()).then(|| rest.into()) } });
    }
    Ok(out)
}

/// In order, without overlap and without empty ones; what is behind the end of the file is not there. A core that was cut is still good for the rest.
fn ordered(mut regions: Vec<Region>, size: u64) -> Result<Vec<Region>, Bad> {
    regions.retain(|r| r.length > 0);
    regions.sort_by_key(|r| r.start);
    let (mut out, mut before) = (Vec::with_capacity(regions.len()), 0);
    for r in regions {
        let end = r.start.checked_add(r.length).ok_or_else(|| format!("the region at {:#x} goes beyond the addresses there are", r.start))?;
        if r.start < before {
            return Err(format!("the region at {:#x} overlaps the one before it", r.start));
        }
        before = end;
        let there = r.at.map_or(0, |at| size.saturating_sub(at).min(r.length));
        if there > 0 && there < r.length {
            out.push(Region { length: there, ..r.clone() });
            out.push(Region { start: r.start + there, length: r.length - there, at: None, label: r.label });
        } else {
            out.push(Region { at: r.at.filter(|_| there > 0), ..r });
        }
    }
    Ok(out)
}

/// The regions of a file.
pub fn regions(file: &File, path: &Path) -> Result<Vec<Region>, Bad> {
    let words = |e: std::io::Error| e.to_string();
    let size = ReadAt::len(file).map_err(words)?;
    let mut name = path.as_os_str().to_owned();
    name.push(".regions");
    let found = match File::open(&name) {
        Ok(list) => {
            let n = ReadAt::len(&list).map_err(words)?;
            if n > LONGEST_LIST {
                return Err("the list of regions is too long".into());
            }
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut std::io::Read::take(&list, LONGEST_LIST), &mut data).map_err(words)?;
            listed(&data)?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => core::regions(file, size)?,
        Err(e) => return Err(format!("the list of regions can't be read: {e}")),
    };
    ordered(found, size)
}

impl Dump {
    fn open(&mut self, target: &Target, options: &[(String, String)]) -> Say {
        let Target::Locator(locator) = target else { return error(Code::NotFound, "a dump has no names in it") };
        if let Some((name, _)) = options.first() {
            return error(Code::Unsupported, format!("there is no option {name}"));
        }
        let Some(path) = path(locator) else { return error(Code::Invalid, "a locator is dump:/dir/name") };
        let file = match File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return error(Code::NotFound, "there is no such file"),
            Err(e) => return error(Code::Denied, e.to_string()),
        };
        // Before the regions are read, so that a change while they are is noticed.
        let snapshot = match file.metadata().and_then(|m| if m.is_file() { snapshot(&file) } else { Err(std::io::Error::other("it is no file")) }) {
            Ok(s) => s,
            Err(e) => return error(Code::Invalid, e.to_string()),
        };
        match regions(&file, &path) {
            Ok(regions) => {
                self.last += 1;
                self.open.insert(self.last, Open { file, snapshot, regions });
                Say::Open { handle: self.last, kind: Kind::Bytes }
            }
            Err(why) => error(Code::Invalid, why),
        }
    }
}

impl Open {
    fn map(&self, start: u64, max: u64) -> Say {
        let from = self.regions.partition_point(|r| r.start < start);
        let some = &self.regions[from..];
        let (mut ranges, mut labels) = (Vec::new(), 0);
        for r in some.iter().take(max as usize) {
            if labels >= LABELS {
                break;
            }
            let label = r.label.bytes();
            labels += label.len();
            let label = (!label.is_empty()).then(|| String::from_utf8(label).map_or_else(|e| Label::Bytes(e.into_bytes()), Label::Text));
            ranges.push(Mapped { start: r.start, length: r.length, state: if r.at.is_some() { State::Readable } else { State::Unreadable }, label });
        }
        let next = some.get(ranges.len()).map(|r| r.start);
        Say::Map { ranges, next }
    }

    fn read(&self, offset: u64, buf: &mut [u8], stop: &Stop) -> Say {
        let mut got = 0;
        let say = |got: usize, reason| Say::Read { got: got as u64, reason, message: None };
        // Regions that touch are read as one.
        let mut n = self.regions.partition_point(|r| r.start + r.length <= offset);
        while got < buf.len() {
            if stop.now() {
                return say(got, Reason::Cancelled);
            }
            let at = offset + got as u64;
            let Some((r, from)) = self.regions.get(n).filter(|r| r.start <= at).and_then(|r| Some((r, r.at?))) else { return say(got, Reason::Unreadable) };
            let inside = at - r.start;
            let want = usize::try_from(r.length - inside).unwrap_or(usize::MAX).min(buf.len() - got).min(1 << 20);
            match self.file.read_at(from + inside, &mut buf[got..got + want]) {
                Ok(0) => return say(got, Reason::Unreadable),
                Ok(k) => got += k,
                Err(e) => return Say::Read { got: got as u64, reason: Reason::Failed, message: Some(e.to_string().chars().take(1000).collect()) },
            }
            if offset + got as u64 == r.start + r.length {
                n += 1;
            }
        }
        say(got, Reason::Complete)
    }
}

impl Source for Dump {
    fn answer(&mut self, ask: &Ask, buf: &mut [u8], stop: &Stop) -> Result<Say, Fault> {
        let handle = match ask {
            Ask::Hello => {
                return Ok(Say::Hello(Hello {
                    name: "dump".into(),
                    release: VERSION.into(),
                    capabilities: vec![Capability::Read, Capability::Map],
                    schemes: vec!["dump".into()],
                    at_exit: AtExit::Untouched,
                }));
            }
            Ask::Open { target, options, .. } => return Ok(self.open(target, options)),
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
        let Some(open) = self.open.get_mut(handle) else { return Ok(error(Code::Invalid, "the handle isn't open")) };
        let now = match snapshot(&open.file) {
            Ok(s) => s,
            Err(e) => return Ok(error(Code::Unavailable, e.to_string())),
        };
        Ok(match ask {
            Ask::About { .. } => {
                // The regions are those of the snapshot that the map belongs to.
                if now != open.snapshot {
                    return Ok(error(Code::Unavailable, "somebody writes to the file: open it again"));
                }
                Say::About(About { length: None, stability: Stability::Watched, snapshot: Some(now), block: 1 << 20, align: 1, speed: Speed::Fast })
            }
            Ask::Map { snapshot, start, max, .. } if *snapshot == Some(now.clone()) && now == open.snapshot => open.map(*start, *max),
            Ask::Map { .. } => error(Code::Changed, "somebody writes to the file"),
            Ask::Read { snapshot, offset, .. } if *snapshot == Some(now.clone()) && now == open.snapshot => {
                let say = open.read(*offset, buf, stop);
                // It can have changed while it was read.
                match crate::snapshot(&open.file) {
                    Ok(after) if after == now => say,
                    _ => Say::Read { got: 0, reason: Reason::Changed, message: None },
                }
            }
            _ => Say::Read { got: 0, reason: Reason::Changed, message: None },
        })
    }
}
