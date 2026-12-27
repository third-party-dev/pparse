//! Sources of bytes that are not files (spec/source.md): the memory of a program, a debugger, a store of objects.
//!
//! A [`Source`] is what answers, in this program or behind a pipe. A [`Session`] is the host's side of it. It trusts no answer: each one is checked by the rules of
//! "What the host checks", and the first one that breaks a rule ends the session. [`Window`] is a part of such a source as a reader like that of a file.

use crate::ReadAt;
use pparse_digest::sha256;
use pparse_msg::source::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use std::{fmt, io};

mod process;
pub use process::{Process, Times, serve};

/// Most ranges of a map and entries of a list, the pages of one, and the bytes of names and labels in it.
pub const MOST_PARTS: usize = 1_000_000;
pub const MOST_PAGES: usize = 65_536;
pub const MOST_NAMES: usize = 64 << 20;
/// Most handles that are open at once.
pub const MOST_HANDLES: usize = 4096;
/// What the host opens by itself. No source can take these over.
const OWN: [&str; 4] = ["file", "http", "https", "data"];

/// When a source has to stop. It looks between two blocks, or once a second.
#[derive(Clone, Debug, Default)]
pub struct Stop {
    flag: Arc<AtomicBool>,
    pub by: Option<Instant>,
}

impl Stop {
    /// From another thread, too.
    pub fn set(&self, on: bool) {
        self.flag.store(on, Ordering::Relaxed);
    }

    pub fn now(&self) -> bool {
        self.flag.load(Ordering::Relaxed) || self.by.is_some_and(|t| Instant::now() >= t)
    }
}

/// Something that answers a host. An embedded source implements this; it answers `Hello` first, and `Close { handle: None }` last.
pub trait Source: Send {
    /// `buf` is as long as a `Read` asks for and empty for other requests; `Say::Read` says how much of it was filled. Only a source in another process has a [`Fault`].
    fn answer(&mut self, ask: &Ask, buf: &mut [u8], stop: &Stop) -> Result<Say, Fault>;
}

/// Why there is no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// What came is no message, or is for another request.
    NoMessage,
    /// Nothing came in time, also after a cancel.
    Time,
    /// The source ended by itself.
    Ended,
}

/// Why a request came to nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The source says so. The session goes on.
    Error { code: Code, message: String },
    /// The answer breaks this rule of "What the host checks", and the session is over.
    Refused(u8),
    /// There was no answer, and the session is over.
    Gone(Fault),
    /// The session was over before.
    Over,
    /// The host doesn't ask for this.
    Host(&'static str),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // Of the source's own words nothing can be trusted, not even that they are for a terminal.
            Trouble::Error { code, message } if message.is_empty() => write!(f, "the source says: {}", code.name()),
            Trouble::Error { code, message } => write!(f, "the source says: {} ({})", code.name(), message.escape_debug()),
            Trouble::Refused(rule) => write!(f, "the source gave a wrong answer ({}), and is not asked again", RULES[*rule as usize - 1]),
            Trouble::Gone(Fault::Ended) => write!(f, "the source ended by itself"),
            Trouble::Gone(_) => write!(f, "the source did not answer in time, and is not asked again"),
            Trouble::Over => write!(f, "the source is closed"),
            Trouble::Host(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for Trouble {}

/// The numbered rules of the specification, in a few words.
const RULES: [&str; 7] = [
    "no message, or not for this request",
    "what it can do, or the names of its schemes",
    "a handle that it gave before",
    "facts about the target that don't fit together",
    "more or fewer bytes than its reason allows",
    "ranges of a map that overlap, or go backwards or too far",
    "more entries than asked for, or the same page again",
];

#[derive(Default)]
struct Handle {
    /// The handle that it was opened through.
    parent: Option<u64>,
    about: Option<About>,
    /// Hashes of the cursors of the list that is being read.
    cursors: BTreeSet<[u8; 32]>,
}

/// What a map or a list gave. `whole` is false if there was more than the host takes.
#[derive(Debug, PartialEq, Eq)]
pub struct Found<T> {
    pub items: Vec<T>,
    pub whole: bool,
}

pub struct Session {
    source: Box<dyn Source>,
    pub hello: Hello,
    pub stop: Stop,
    handles: BTreeMap<u64, Handle>,
    given: BTreeSet<u64>,
    over: bool,
}

type Answer<T> = Result<T, Trouble>;

impl Session {
    pub fn start(source: Box<dyn Source>) -> Answer<Session> {
        let hello = Hello { name: String::new(), release: String::new(), capabilities: Vec::new(), schemes: Vec::new(), at_exit: AtExit::Untouched };
        let mut s = Session { source, hello, stop: Stop::default(), handles: BTreeMap::new(), given: BTreeSet::new(), over: false };
        if let Say::Hello(h) = s.ask(&Ask::Hello, &mut [])? {
            s.hello = h;
        }
        Ok(s)
    }

    pub fn can(&self, what: Capability) -> bool {
        self.hello.capabilities.contains(&what)
    }

    /// Ask, and check the answer. `buf` is for a read, and as long as that asks for.
    pub fn ask(&mut self, ask: &Ask, buf: &mut [u8]) -> Answer<Say> {
        if self.over {
            return Err(Trouble::Over);
        }
        if let Some(why) = self.senseless(ask, buf) {
            return Err(Trouble::Host(why));
        }
        let checked = match self.source.answer(ask, buf, &self.stop) {
            Ok(Say::Error { code, message }) if message.len() <= LONGEST => return Err(Trouble::Error { code, message }),
            Err(fault) if fault != Fault::NoMessage => {
                self.end();
                return Err(Trouble::Gone(fault));
            }
            Ok(say) if say.fits() && say.name() == ask.name() => self.check(ask, &say).map(|()| say),
            _ => Err(1),
        };
        checked.map_err(|rule| {
            self.end();
            Trouble::Refused(rule)
        })
    }

    /// What no request of a host may be.
    fn senseless(&self, ask: &Ask, buf: &[u8]) -> Option<&'static str> {
        let handle = match ask {
            Ask::Open { target: Target::Locator(l), .. } => {
                let secret = l.split_once("//").is_some_and(|(_, l)| l.split(['/', '?', '#']).next().and_then(|a| a.rsplit_once('@')).is_some_and(|(who, _)| who.contains(':')));
                return if secret { Some("a locator can't have a password: give it as a credential") } else { self.full() };
            }
            Ask::Open { target: Target::Entry(handle, _), .. } => {
                if let Some(why) = self.full() {
                    return Some(why);
                }
                handle
            }
            Ask::Cancel => return Some("only a request that is running can be cancelled"),
            Ask::Hello | Ask::Close { handle: None } => return None,
            Ask::Map { .. } if !self.can(Capability::Map) => return Some("the source has no map"),
            Ask::List { .. } if !self.can(Capability::List) => return Some("the source has no list"),
            Ask::Read { .. } if !self.can(Capability::Read) => return Some("the source has no bytes"),
            Ask::Read { offset, length, .. } if *length != buf.len() as u64 || offset.checked_add(*length).is_none() => return Some("a read of bytes that can't be"),
            Ask::About { handle } | Ask::Map { handle, .. } | Ask::Read { handle, .. } | Ask::List { handle, .. } | Ask::Close { handle: Some(handle) } => handle,
        };
        let h = self.handles.get(handle);
        match ask {
            _ if h.is_none() => Some("the handle isn't open"),
            Ask::Map { .. } | Ask::Read { .. } if h.is_some_and(|h| h.about.is_none()) => Some("nothing is known about the handle yet"),
            _ => None,
        }
    }

    fn full(&self) -> Option<&'static str> {
        (self.handles.len() >= MOST_HANDLES).then_some("too many handles are open")
    }

    /// Whether the answer keeps the rules; or the number of the first that it breaks.
    fn check(&mut self, ask: &Ask, say: &Say) -> Result<(), u8> {
        let rule = |good: bool, n: u8| if good { Ok(()) } else { Err(n) };
        let mapped = self.can(Capability::Map);
        let known = |handles: &BTreeMap<u64, Handle>, handle: &u64| handles.get(handle).and_then(|h| h.about.as_ref()).map_or((None, false), |a| (a.length, a.stability == Stability::Moving));
        match (ask, say) {
            (_, Say::Hello(h)) => {
                let has = |c| h.capabilities.contains(&c);
                let twice = h.capabilities.iter().enumerate().any(|(n, c)| h.capabilities[..n].contains(c)) || h.schemes.iter().enumerate().any(|(n, s)| h.schemes[..n].contains(s));
                rule(!twice && (has(Capability::Read) || has(Capability::List)) && (has(Capability::Read) || !has(Capability::Map)) && !h.schemes.iter().any(|s| OWN.contains(&s.as_str())), 2)
            }
            (Ask::Open { target, .. }, Say::Open { handle, .. }) => {
                rule(self.given.insert(*handle), 3)?;
                let parent = if let Target::Entry(p, _) = target { Some(*p) } else { None };
                self.handles.insert(*handle, Handle { parent, ..Handle::default() });
                Ok(())
            }
            (Ask::About { handle }, Say::About(a)) => {
                rule((a.length.is_some() || mapped) && a.snapshot.is_none() == (a.stability == Stability::Moving) && a.align.is_power_of_two() && a.align <= a.block, 4)?;
                if let Some(h) = self.handles.get_mut(handle) {
                    h.about = Some(a.clone());
                }
                Ok(())
            }
            (Ask::Read { handle, offset, length, .. }, Say::Read { got, reason, .. }) => {
                let (there, moving) = known(&self.handles, handle);
                rule(got <= length && (*reason == Reason::Complete) == (got == length) && (*reason != Reason::Changed || *got == 0 && !moving), 5)?;
                // `offset + length` was checked before it was asked for.
                let to = offset + got;
                rule(there.is_none_or(|n| if *reason == Reason::End { to == n.max(*offset) } else { *got == 0 || to <= n }), 5)
            }
            (Ask::Map { handle, start, max, .. }, Say::Map { ranges, next }) => {
                rule(ranges.len() as u64 <= *max, 6)?;
                let top = known(&self.handles, handle).0.unwrap_or(u64::MAX);
                let mut at = *start;
                for r in ranges {
                    let to = r.start.checked_add(r.length).filter(|to| r.length > 0 && r.start >= at && *to <= top);
                    at = to.ok_or(6)?;
                }
                rule(next.is_none_or(|n| n >= at && n > *start), 6)
            }
            (Ask::List { handle, cursor, max }, Say::List { entries, next }) => {
                rule(entries.len() as u64 <= *max, 7)?;
                let Some(h) = self.handles.get_mut(handle) else { return Err(7) };
                if cursor.is_none() {
                    h.cursors.clear();
                }
                rule(next.as_ref().is_none_or(|n| h.cursors.insert(sha256(n))), 7)
            }
            (Ask::Close { handle }, Say::Close) => {
                self.forget(*handle);
                Ok(())
            }
            _ => Err(1),
        }
    }

    /// The handle, and all that were opened through it, are gone.
    fn forget(&mut self, handle: Option<u64>) {
        let Some(handle) = handle else {
            self.handles.clear();
            self.over = true;
            return;
        };
        let mut gone = vec![handle];
        while let Some(h) = gone.pop() {
            self.handles.remove(&h);
            gone.extend(self.handles.iter().filter(|(_, x)| x.parent == Some(h)).map(|(n, _)| *n));
        }
    }

    /// The source leaves its target as it promised. What it answers doesn't matter any more.
    fn end(&mut self) {
        if !self.over {
            self.forget(None);
            self.stop = Stop::default();
            let _ = self.source.answer(&Ask::Close { handle: None }, &mut [], &self.stop);
        }
    }

    pub fn open(&mut self, target: Target, options: Vec<(String, String)>, credentials: Option<Credentials>) -> Answer<(u64, Kind)> {
        match self.ask(&Ask::Open { target, options, credentials }, &mut [])? {
            Say::Open { handle, kind } => Ok((handle, kind)),
            _ => Err(Trouble::Over),
        }
    }

    pub fn about(&mut self, handle: u64) -> Answer<About> {
        match self.ask(&Ask::About { handle }, &mut [])? {
            Say::About(a) => Ok(a),
            _ => Err(Trouble::Over),
        }
    }

    /// The whole map of a handle; what `about` said has to be known. A source without one is readable from 0 to its length.
    pub fn map(&mut self, handle: u64) -> Answer<Found<Mapped>> {
        let about = match self.handles.get(&handle).and_then(|h| h.about.clone()) {
            Some(a) => a,
            None => self.about(handle)?,
        };
        if !self.can(Capability::Map) {
            let length = about.length.unwrap_or(0);
            let items = if length > 0 { vec![Mapped { start: 0, length, state: State::Readable, label: None }] } else { Vec::new() };
            return Ok(Found { items, whole: true });
        }
        let mut start = 0;
        self.pages(
            |r: &Mapped| r.label.as_ref().map_or(0, |l| l.as_bytes().len()),
            |s| match s.ask(&Ask::Map { handle, snapshot: about.snapshot.clone(), start, max: MOST_ITEMS }, &mut [])? {
                Say::Map { ranges, next } => {
                    start = next.unwrap_or(0);
                    Ok((ranges, next.is_some()))
                }
                _ => Err(Trouble::Over),
            },
        )
    }

    /// All names in a namespace.
    pub fn list(&mut self, handle: u64) -> Answer<Found<Entry>> {
        let mut cursor = None;
        self.pages(
            |e: &Entry| e.name.len(),
            |s| match s.ask(&Ask::List { handle, cursor: cursor.take(), max: MOST_ITEMS }, &mut [])? {
                Say::List { entries, next } => {
                    cursor = next;
                    Ok((entries, cursor.is_some()))
                }
                _ => Err(Trouble::Over),
            },
        )
    }

    fn pages<T>(&mut self, size: impl Fn(&T) -> usize, mut page: impl FnMut(&mut Self) -> Answer<(Vec<T>, bool)>) -> Answer<Found<T>> {
        let (mut items, mut names) = (Vec::new(), 0);
        for _ in 0..MOST_PAGES {
            let (more, on) = page(self)?;
            for item in more {
                names += size(&item);
                if items.len() == MOST_PARTS || names > MOST_NAMES {
                    return Ok(Found { items, whole: false });
                }
                items.push(item);
            }
            if !on {
                return Ok(Found { items, whole: true });
            }
        }
        Ok(Found { items, whole: false })
    }

    /// Fill `buf` from `offset` on. How many bytes there are, and why there are no more.
    pub fn read(&mut self, handle: u64, offset: u64, buf: &mut [u8], allowed: bool) -> Answer<(usize, Reason)> {
        if self.over {
            return Err(Trouble::Over);
        }
        let Some(about) = self.handles.get(&handle).and_then(|h| h.about.clone()) else { return Err(Trouble::Host("nothing is known about the handle yet")) };
        // A block of a few bytes would be a request for each few bytes.
        let block = if about.speed == Speed::Slow { about.block } else { about.block.max(64 << 10) } / about.align * about.align;
        let (mut got, mut spare) = (0, Vec::new());
        while got < buf.len() {
            let Some(at) = offset.checked_add(got as u64) else { return Ok((got, Reason::End)) };
            let from = at / about.align * about.align;
            let before = at - from;
            // Behind the last whole multiple of `align` that an offset can be, there is nothing that can be asked for.
            let want = (before + (buf.len() - got) as u64).next_multiple_of(about.align).min(block).min((u64::MAX - from) / about.align * about.align);
            if want == 0 {
                return Ok((got, Reason::End));
            }
            let ask = |s: &mut Self, into: &mut [u8]| match s.ask(&Ask::Read { handle, snapshot: about.snapshot.clone(), offset: from, length: want, allowed }, into)? {
                Say::Read { got, reason, .. } => Ok((got, reason)),
                _ => Err(Trouble::Over),
            };
            let (n, reason) = if before == 0 && want <= (buf.len() - got) as u64 {
                ask(self, &mut buf[got..][..want as usize])?
            } else {
                spare.resize(want as usize, 0);
                let (n, reason) = ask(self, &mut spare)?;
                let mine = &spare[(before.min(n)) as usize..n as usize];
                let k = mine.len().min(buf.len() - got);
                buf[got..got + k].copy_from_slice(&mine[..k]);
                (k as u64, reason)
            };
            got += n as usize;
            if reason != Reason::Complete && got < buf.len() {
                return Ok((got, reason));
            }
        }
        Ok((got, Reason::Complete))
    }

    pub fn close(&mut self, handle: u64) -> Answer<()> {
        self.ask(&Ask::Close { handle: Some(handle) }, &mut []).map(|_| ())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.end();
    }
}

/// Bytes `from..to` of a handle, as a reader. Its offsets begin at 0.
pub struct Window {
    pub session: Arc<Mutex<Session>>,
    pub handle: u64,
    pub from: u64,
    pub to: u64,
    /// The user allowed this range, though the map calls it unsafe.
    pub allowed: bool,
    /// The first read that failed, which a parser takes for the end: the address, and why.
    pub missed: Arc<Mutex<Option<(u64, NoByte)>>>,
}

/// Why a [`Window`] has no byte at an offset that is inside of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoByte {
    Reason(Reason),
    Trouble(Trouble),
}

impl fmt::Display for NoByte {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoByte::Reason(r) => write!(f, "the source has no byte there: {}", r.name()),
            NoByte::Trouble(t) => t.fmt(f),
        }
    }
}

impl std::error::Error for NoByte {}

impl Window {
    /// Bytes from `offset` on, which is inside: at least one, or why there is none.
    pub fn bytes(&self, offset: u64, buf: &mut [u8]) -> Result<usize, NoByte> {
        match self.session.lock().unwrap_or_else(|e| e.into_inner()).read(self.handle, self.from + offset, buf, self.allowed) {
            Ok((0, reason)) => Err(NoByte::Reason(reason)),
            Ok((got, _)) => Ok(got),
            Err(t) => Err(NoByte::Trouble(t)),
        }
    }
}

impl ReadAt for Window {
    fn len(&self) -> io::Result<u64> {
        Ok(self.to - self.from)
    }

    /// A hole is an error, and never the end: bytes before it are given first.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let left = (self.to - self.from).saturating_sub(offset);
        let n = usize::try_from(left).unwrap_or(usize::MAX).min(buf.len());
        if n == 0 {
            return Ok(0);
        }
        self.bytes(offset, &mut buf[..n]).map_err(|why| {
            self.missed.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| (self.from + offset, why.clone()));
            io::Error::other(why)
        })
    }
}
