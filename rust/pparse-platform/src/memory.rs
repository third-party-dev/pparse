//! What a source gives as ranges of addresses (spec/source.md): regions that can be read, and what is between them. A read never goes over a gap.

use crate::ReadAt;
use crate::source::{Found, NoByte, Session, Source, Trouble, Window};
use pparse_core::{parse_part, slice_of};
use pparse_msg::source::{About, AtExit, Credentials, Entry, Mapped, Reason, Speed, Stability, State, Target};
use std::fs::File;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

/// Addresses without a gap, `to` not included. Ranges of the map that touch are one region: a model can lie across two of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub from: u64,
    pub to: u64,
    /// The ranges of the map that it is made of, with their labels.
    pub parts: Vec<Mapped>,
}

pub struct Memory {
    pub session: Arc<Mutex<Session>>,
    pub handle: u64,
    pub about: About,
    /// In order.
    pub regions: Vec<Region>,
    /// What the map says of memory that isn't read: unreadable, or unsafe.
    pub closed: Vec<Mapped>,
    /// False if the map has more than the host takes.
    pub whole: bool,
    /// What is in it, if it holds names and no bytes.
    pub names: Option<Vec<Entry>>,
    /// How often the source has changed since it was opened.
    state: AtomicU64,
}

/// A piece of the map for a hunt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// To be read. `allowed`: the map calls it unsafe, and the user named it.
    Region { region: Region, allowed: bool },
    /// Not to be read, and why: `unreadable`, `unsafe`, or `range` if the user asked for others.
    Not { from: u64, to: u64, label: Option<pparse_msg::source::Label>, why: &'static str },
}

impl Piece {
    fn from(&self) -> u64 {
        match self {
            Piece::Region { region, .. } => region.from,
            Piece::Not { from, .. } => *from,
        }
    }
}

/// Addresses, `to` not included.
pub type Addresses = (u64, u64);

/// `FROM-TO` or `FROM+LENGTH`, each decimal or hexadecimal with `0x`.
pub fn addresses(text: &str) -> Option<Addresses> {
    let number = |t: &str| t.strip_prefix("0x").map_or_else(|| t.parse().ok(), |h| u64::from_str_radix(h, 16).ok()).filter(|_| !t.contains('+'));
    let (from, to) = if let Some((a, b)) = text.split_once('-') { (number(a)?, number(b)?) } else { let (a, b) = text.split_once('+')?; (number(a)?, number(a)?.checked_add(number(b)?)?) };
    (from < to).then_some((from, to))
}

/// What of `from..to` is in one of the ranges, in order.
fn within(from: u64, to: u64, ranges: &[Addresses]) -> Vec<Addresses> {
    let mut all: Vec<Addresses> = ranges.iter().map(|r| (r.0.max(from), r.1.min(to))).filter(|r| r.0 < r.1).collect();
    all.sort_unstable();
    let mut out: Vec<Addresses> = Vec::new();
    for r in all {
        match out.last_mut().filter(|l| l.1 >= r.0) {
            Some(l) => l.1 = l.1.max(r.1),
            None => out.push(r),
        }
    }
    out
}

/// What of `from..to` is between those that `within` gave.
fn between(from: u64, to: u64, inside: &[Addresses]) -> Vec<Addresses> {
    let (mut at, mut out) = (from, Vec::new());
    for r in inside.iter().copied().chain([(to, to)]) {
        if at < r.0 {
            out.push((at, r.0));
        }
        at = r.1;
    }
    out
}

/// A copy in memory, or if it is large, in a file without a name.
enum Kept {
    Memory(Vec<u8>),
    File(File),
}

const IN_MEMORY: u64 = 64 << 20;
/// Bytes that are copied at once.
const STEP: u64 = 1 << 20;
/// Reads that may fail one after the other before the host goes on in steps of a block (spec/source.md).
const NEAR: u32 = 16;
/// Reads that may fail in one region, and the most that is copied of one.
const FAILED: u32 = 65_536;
const LONGEST_COPY: u64 = 16 << 30;

/// Bytes that were copied, without a hole.
pub struct Copied {
    pub from: u64,
    pub to: u64,
    kept: Arc<Kept>,
    at: u64,
}

impl ReadAt for Copied {
    fn len(&self) -> io::Result<u64> {
        Ok(self.to - self.from)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let left = (self.to - self.from).saturating_sub(offset);
        let n = usize::try_from(left).unwrap_or(usize::MAX).min(buf.len());
        match &*self.kept {
            Kept::Memory(v) => v.read_at(self.at + offset, &mut buf[..n]),
            Kept::File(f) => f.read_at(self.at + offset, &mut buf[..n]),
        }
    }
}

/// What a copy doesn't have, and why. `None`: the time was up.
#[derive(Debug, PartialEq, Eq)]
pub struct Hole {
    pub from: u64,
    pub to: u64,
    pub why: Option<String>,
}

/// A file that nobody else can open, and that is gone when it is closed.
fn nameless() -> io::Result<File> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("pparse-{}-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed), pparse_core::identity::Uuid::to_string(&crate::new_uuid())));
    let mut how = std::fs::OpenOptions::new();
    how.read(true).write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut how, 0o600);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut how, 0x0400_0000); // FILE_FLAG_DELETE_ON_CLOSE
    let file = how.open(&path)?;
    #[cfg(unix)]
    std::fs::remove_file(&path)?;
    Ok(file)
}

/// The scheme of a locator.
pub fn scheme(locator: &str) -> &str {
    locator.split(':').next().unwrap_or(locator)
}

/// The locator of what has a name in a namespace (spec/source.md, "list").
pub fn inside(locator: &str, name: &[u8]) -> String {
    let mut out = format!("{locator}{}", if locator.ends_with('/') { "" } else { "/" });
    let own = name.strip_suffix(b"/");
    pparse_core::identity::quote(&mut out, own.unwrap_or(name), b"/");
    if own.is_some() {
        out += "%2F";
    }
    out
}

/// What the user has for a source: the lines NAME=VALUE of the file that PPARSE_CREDENTIALS_SCHEME names.
pub fn credentials(locator: &str) -> Result<Option<Credentials>, String> {
    let scheme: String = scheme(locator).chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect();
    let Some(path) = std::env::var_os(format!("PPARSE_CREDENTIALS_{scheme}")).filter(|p| !p.is_empty()) else { return Ok(None) };
    let mut text = Vec::new();
    File::open(path).and_then(|f| f.take(1 << 20).read_to_end(&mut text)).map_err(|_| "the file with its credentials can't be read")?;
    let trim = |b: &[u8]| -> Vec<u8> {
        let blank = |c: &u8| b" \t\r".contains(c);
        let from = b.iter().position(|c| !blank(c)).unwrap_or(b.len());
        b[from..b.iter().rposition(|c| !blank(c)).map_or(from, |n| n + 1)].to_vec()
    };
    let mut out = Vec::new();
    for (n, line) in text.split(|c| *c == b'\n').enumerate() {
        let line = trim(line);
        if line.is_empty() || line[0] == b'#' {
            continue;
        }
        let pair = line.iter().position(|c| *c == b'=').map(|i| (trim(&line[..i]), trim(&line[i + 1..])));
        // The line itself could be a password.
        let (name, value) = pair.filter(|(name, _)| !name.is_empty() && name.is_ascii()).ok_or_else(|| format!("line {} of its credentials is not NAME=VALUE", n + 1))?;
        out.push((String::from_utf8(name).unwrap_or_default(), value));
    }
    Ok(Some(Credentials(out)).filter(|c| !c.0.is_empty()))
}

/// What a host says that has no source for a scheme.
pub fn unknown(locator: &str) -> String {
    format!("pparse opens file:, dat+CODEC: and ns+FORMAT: parts, not {}:", scheme(locator))
}

/// Ranges that touch, joined. All of them have the same state.
pub fn joined(parts: Vec<Mapped>) -> Vec<Region> {
    let mut out: Vec<Region> = Vec::new();
    for p in parts {
        let to = p.start + p.length;
        match out.last_mut().filter(|r| r.to == p.start) {
            Some(r) => {
                r.to = to;
                r.parts.push(p);
            }
            None => out.push(Region { from: p.start, to, parts: vec![p] }),
        }
    }
    out
}

impl Memory {
    pub fn open(source: Box<dyn Source>, locator: &str, options: Vec<(String, String)>, credentials: Option<Credentials>) -> Result<Memory, String> {
        let say = |t: Trouble| t.to_string();
        let mut s = Session::start(source).map_err(say)?;
        if !s.hello.schemes.iter().any(|n| n == scheme(locator)) {
            return Err(format!("the source {} does not open {}:", s.hello.name, scheme(locator)));
        }
        let (handle, kind) = s.open(Target::Locator(locator.into()), options, credentials).map_err(say)?;
        let about = s.about(handle).map_err(say)?;
        let (names, map) = if kind.has_bytes() {
            (None, s.map(handle).map_err(say)?)
        } else {
            let names = s.list(handle).map_err(say)?;
            (Some(names.items), Found { items: Vec::new(), whole: names.whole })
        };
        Ok(Self::has(Arc::new(Mutex::new(s)), handle, about, map, names))
    }

    fn has(session: Arc<Mutex<Session>>, handle: u64, about: About, map: Found<Mapped>, names: Option<Vec<Entry>>) -> Memory {
        let (open, closed) = map.items.into_iter().partition(|m| m.state == State::Readable);
        Memory { session, handle, about, regions: joined(open), closed, whole: map.whole, names, state: AtomicU64::new(0) }
    }

    /// What has this name in it, in the same session. `finish` it.
    fn entry(&self, name: &[u8]) -> Result<Memory, String> {
        let mut s = self.session();
        let (handle, kind) = s.open(Target::Entry(self.handle, name.to_vec()), Vec::new(), None).map_err(|t| t.to_string())?;
        let mut asked = || {
            let about = s.about(handle).map_err(|t| t.to_string())?;
            if !kind.has_bytes() {
                return Err(NAMES.into());
            }
            Ok((about, s.map(handle).map_err(|t| t.to_string())?))
        };
        match asked() {
            Ok((about, map)) => Ok(Self::has(self.session.clone(), handle, about, map, None)),
            Err(e) => {
                // Whoever asks next hears of it.
                let _ = s.close(handle);
                Err(e)
            }
        }
    }

    /// A copy of all that has this name. A file with a hole would not be that file.
    pub fn object(&self, name: &[u8], until: Option<Instant>) -> Result<Copied, String> {
        for _ in 0..=AGAIN {
            let m = self.entry(name)?;
            let got = match (m.about.length, &m.regions[..]) {
                (Some(0), _) => Ok((vec![Copied { from: 0, to: 0, kept: Arc::new(Kept::Memory(Vec::new())), at: 0 }], Vec::new())),
                (Some(length), [r]) if (r.from, r.to) == (0, length) => m.copy(0, length, false, until),
                _ => Ok((Vec::new(), vec![Hole { from: 0, to: 0, why: Some("not all of its bytes are there".into()) }])),
            };
            let _ = self.session().close(m.handle);
            if let Ok((mut copies, holes)) = got {
                return match holes.into_iter().next() {
                    Some(h) => Err(h.why.unwrap_or_else(|| "the time was up".into())),
                    None => copies.pop().ok_or_else(|| "not all of its bytes are there".into()),
                };
            }
        }
        Err(format!("it changed {} times while it was read", AGAIN + 1))
    }

    fn session(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Nothing is read after this.
    pub fn until(&self, time: Option<Instant>) {
        self.session().stop.by = time;
    }

    pub fn state(&self) -> u64 {
        self.state.load(Ordering::Relaxed)
    }

    /// A read said that the source changed since it was in state `seen`: ask what it is now, unless another job did.
    pub fn renew(&self, seen: u64) -> Result<(), String> {
        let mut s = self.session();
        if self.state() == seen {
            s.about(self.handle).map_err(|t| t.to_string())?;
            self.state.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Whether a hunt has to copy it first: it moves, or each read takes long.
    pub fn copied(&self) -> bool {
        self.about.stability == Stability::Moving || self.about.speed != Speed::Fast
    }

    /// The map in the order of its addresses, cut to `ranges` if there are any. Of what is unsafe only what `allowed` names is read.
    pub fn pieces(&self, ranges: &[Addresses], allowed: &[Addresses]) -> Vec<Piece> {
        let everything = [(0, u64::MAX)];
        let ranges = if ranges.is_empty() { &everything[..] } else { ranges };
        let mut out = Vec::new();
        for r in &self.regions {
            let inside = within(r.from, r.to, ranges);
            for (from, to) in &inside {
                let parts = r.parts.iter().map(|p| (p, p.start.max(*from), (p.start + p.length).min(*to))).filter(|(_, a, b)| a < b);
                let parts = parts.map(|(p, a, b)| Mapped { start: a, length: b - a, ..p.clone() }).collect();
                out.push(Piece::Region { region: Region { from: *from, to: *to, parts }, allowed: false });
            }
            let label = r.parts.first().and_then(|p| p.label.clone());
            out.extend(between(r.from, r.to, &inside).into_iter().map(|(from, to)| Piece::Not { from, to, label: label.clone(), why: "range" }));
        }
        for m in &self.closed {
            let (from, to) = (m.start, m.start + m.length);
            let mut inside = Vec::new();
            if m.state == State::Unsafe {
                for (a, b) in within(from, to, allowed) {
                    inside.extend(within(a, b, ranges));
                }
            }
            for (a, b) in &inside {
                let part = Mapped { start: *a, length: b - a, ..m.clone() };
                out.push(Piece::Region { region: Region { from: *a, to: *b, parts: vec![part] }, allowed: true });
            }
            let why = if m.state == State::Unsafe { "unsafe" } else { "unreadable" };
            out.extend(between(from, to, &inside).into_iter().map(|(from, to)| Piece::Not { from, to, label: m.label.clone(), why }));
        }
        out.sort_by_key(Piece::from);
        out
    }

    /// Copy what can be read of a range until the time is up. The error is that the source changed.
    pub fn copy(&self, from: u64, to: u64, allowed: bool, until: Option<Instant>) -> Result<(Vec<Copied>, Vec<Hole>), ()> {
        let window = Window { allowed, ..self.window(from, to) };
        let (mut kept, mut length) = (Kept::Memory(Vec::new()), 0u64);
        let mut there: Vec<(u64, u64, u64)> = Vec::new();
        let mut holes: Vec<Hole> = Vec::new();
        let (mut at, mut failed) = (from, 0);
        let mut buf = vec![0; (to - from).min(STEP) as usize];
        if to - from > IN_MEMORY {
            match nameless() {
                Ok(f) => kept = Kept::File(f),
                Err(e) => return Ok((Vec::new(), vec![Hole { from, to, why: Some(format!("there is no room for a copy: {e}")) }])),
            }
        }
        let mut all = 0;
        while at < to {
            if length >= LONGEST_COPY || all == FAILED {
                let why = if all == FAILED { format!("{FAILED} reads before it failed") } else { "a copy has at most 16 GiB: choose addresses with --range".into() };
                holes.push(Hole { from: at, to, why: Some(why) });
                break;
            }
            if until.is_some_and(|t| Instant::now() >= t) {
                holes.push(Hole { from: at, to, why: None });
                break;
            }
            let n = (to - at).min(STEP) as usize;
            let why = match window.bytes(at - from, &mut buf[..n]) {
                Ok(n) => {
                    let written = match &mut kept {
                        Kept::Memory(v) => v.write_all(&buf[..n]),
                        Kept::File(f) => f.write_all(&buf[..n]),
                    };
                    if let Err(e) = written {
                        holes.push(Hole { from: at, to, why: Some(format!("there is no room for a copy: {e}")) });
                        break;
                    }
                    match there.last_mut().filter(|t| t.1 == at) {
                        Some(t) => t.1 += n as u64,
                        None => there.push((at, at + n as u64, length)),
                    }
                    (at, length, failed) = (at + n as u64, length + n as u64, 0);
                    continue;
                }
                Err(NoByte::Reason(Reason::Changed)) => return Err(()),
                Err(NoByte::Reason(Reason::Cancelled)) => {
                    holes.push(Hole { from: at, to, why: None });
                    break;
                }
                Err(why) => why,
            };
            // The next place that may be there; nothing more if the source is gone or says that this is the end.
            (failed, all) = (failed + 1, all + 1);
            let step = if failed > NEAR { self.about.block.max(self.about.align) } else { self.about.align };
            let on = !matches!(why, NoByte::Trouble(_) | NoByte::Reason(Reason::End));
            let next = if on { (at / step + 1).checked_mul(step).map_or(to, |n| n.min(to)) } else { to };
            let why = Some(why.to_string());
            match holes.last_mut().filter(|h| h.to == at && h.why == why) {
                Some(h) => h.to = next,
                None => holes.push(Hole { from: at, to: next, why }),
            }
            at = next;
        }
        let kept = Arc::new(kept);
        Ok((there.into_iter().map(|(from, to, at)| Copied { from, to, kept: kept.clone(), at }).collect(), holes))
    }

    /// Whether the target stays as the source leaves it, such as halted. The user has to know.
    pub fn leaves(&self) -> bool {
        self.session().hello.at_exit == AtExit::Left
    }

    pub fn window(&self, from: u64, to: u64) -> Window {
        Window { session: self.session.clone(), handle: self.handle, from, to, allowed: false, missed: Arc::default() }
    }

    /// The bytes that a first part names: `LOCATOR`, or `LOCATOR#dat+slice:/?offset=N&length=N`.
    pub fn named(&self, part: &str) -> Result<Window, String> {
        if self.names.is_some() {
            return Err(NAMES.into());
        }
        let Some((_, slice)) = part.split_once('#') else {
            return match &self.regions[..] {
                [one] => Ok(self.window(one.from, one.to)),
                all => Err(format!("it has {} readable regions: choose a range with #dat+slice:/?offset=ADDRESS&length=N", all.len())),
            };
        };
        let (from, length) = parse_part(slice).ok().as_ref().and_then(slice_of).ok_or(NO_FILES)?;
        let to = from.checked_add(length).ok_or("the slice reaches past the last address")?;
        let region = self.regions[..self.regions.partition_point(|r| r.from <= from)].last();
        // The first address that isn't there.
        let gap = region.map_or(from, |r| r.to.max(from));
        if length > 0 && gap < to { Err(format!("there is no readable memory at {gap:#x}")) } else { Ok(self.window(from, to)) }
    }
}

/// What is said when something in memory refers to another file.
pub const NO_FILES: &str = "memory has no files beside it";
const NAMES: &str = "it holds names and no bytes";

/// How often what changes while it is read is begun again.
pub const AGAIN: usize = 3;
