//! What a host and a source of bytes say to each other (spec/source.md, cddl/source.cddl). The messages own what is in them, but for the bytes of a read.

use crate::codec::*;
use crate::{Error, Result};
use alloc::string::String;
use alloc::vec::Vec;
use pparse_cbor::{Decoder, Limits};

pub const VERSION: u64 = 1;
/// The most ranges or entries of one answer.
pub const MOST_ITEMS: u64 = 4096;
/// The most bytes of one read.
pub const MOST_BYTES: u64 = 16 << 20;
/// The longest name, label, cursor or message.
pub const LONGEST: usize = 4096;
const LONGEST_SNAPSHOT: usize = 256;
const LONGEST_LOCATOR: usize = 65_536;

names!(Capability, CAPABILITIES, [Read = "read", Map = "map", List = "list"]);
names!(AtExit, AT_EXITS, [Untouched = "untouched", Resumed = "resumed", Left = "left"]);
names!(Kind, KINDS, [Bytes = "bytes", Namespace = "namespace", Both = "both", Link = "link", Special = "special"]);
names!(Stability, STABILITIES, [Still = "still", Watched = "watched", Moving = "moving"]);
names!(Speed, SPEEDS, [Fast = "fast", Network = "network", Slow = "slow"]);
names!(State, STATES, [Readable = "readable", Unreadable = "unreadable", Unsafe = "unsafe"]);
names!(Reason, REASONS, [Complete = "complete", End = "end", Unreadable = "unreadable", Unsafe = "unsafe", Changed = "changed", Cancelled = "cancelled", Failed = "failed"]);
names!(Code, CODES, [
    Unsupported = "unsupported", Invalid = "invalid", NotFound = "not-found", Denied = "denied", Credentials = "credentials", Changed = "changed", Unavailable = "unavailable",
    Cancelled = "cancelled", Limit = "limit", Internal = "internal"
]);

impl Kind {
    pub fn has_bytes(self) -> bool {
        matches!(self, Kind::Bytes | Kind::Both)
    }

    fn opens(self) -> bool {
        matches!(self, Kind::Bytes | Kind::Namespace | Kind::Both)
    }
}

/// Names and secrets. `Debug` shows the names only, so that no log has the others.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials(pub Vec<(String, Vec<u8>)>);

impl core::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.0.iter().map(|c| &c.0)).finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Locator(String),
    /// A name that `list` gave for this handle.
    Entry(u64, Vec<u8>),
}

/// What a host asks for. There is no `write`: the name is reserved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Hello,
    Open { target: Target, options: Vec<(String, String)>, credentials: Option<Credentials> },
    About { handle: u64 },
    Map { handle: u64, snapshot: Option<Vec<u8>>, start: u64, max: u64 },
    Read { handle: u64, snapshot: Option<Vec<u8>>, offset: u64, length: u64, allowed: bool },
    List { handle: u64, cursor: Option<Vec<u8>>, max: u64 },
    /// It has the number of the request that is to end, and no answer.
    Cancel,
    /// `None` is everything, and the end of the session.
    Close { handle: Option<u64> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    pub name: String,
    pub release: String,
    pub capabilities: Vec<Capability>,
    pub schemes: Vec<String>,
    pub at_exit: AtExit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    pub length: Option<u64>,
    pub stability: Stability,
    pub snapshot: Option<Vec<u8>>,
    pub block: u64,
    pub align: u64,
    pub speed: Speed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Label {
    Text(String),
    Bytes(Vec<u8>),
}

impl Label {
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Label::Text(t) => t.as_bytes(),
            Label::Bytes(b) => b,
        }
    }
}

/// A part of an address space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapped {
    pub start: u64,
    pub length: u64,
    pub state: State,
    pub label: Option<Label>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: Vec<u8>,
    pub kind: Kind,
    pub size: Option<u64>,
    /// In seconds since 1970.
    pub modified: Option<i64>,
}

/// What a source answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Say {
    Hello(Hello),
    Open { handle: u64, kind: Kind },
    About(About),
    Map { ranges: Vec<Mapped>, next: Option<u64> },
    /// The bytes are not in it: `got` is how many the caller's buffer has now, from its beginning.
    Read { got: u64, reason: Reason, message: Option<String> },
    List { entries: Vec<Entry>, next: Option<Vec<u8>> },
    Close,
    Error { code: Code, message: String },
}

fn sized(least: usize, most: usize, n: usize) -> Result<()> {
    if (least..=most).contains(&n) { Ok(()) } else { Err(Error::Value) }
}

/// A list that has no more items than any message can have: the memory for them is taken first.
fn few<'a, T>(d: &mut Decoder<'a>, mut f: impl FnMut(&mut Decoder<'a>) -> Result<T>) -> Result<Vec<T>> {
    let n = d.array_len()?;
    sized(0, MOST_ITEMS as usize, n)?;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        v.push(f(d)?);
    }
    Ok(v)
}

fn text(d: &mut Decoder, least: usize, most: usize) -> Result<String> {
    let t = d.text()?;
    sized(least, most, t.len())?;
    Ok(t.into())
}

fn bytes(d: &mut Decoder, least: usize, most: usize) -> Result<Vec<u8>> {
    let b = d.bytes()?;
    sized(least, most, b.len())?;
    Ok(b.into())
}

fn opt<'a, T>(d: &mut Decoder<'a>, f: impl FnOnce(&mut Decoder<'a>) -> Result<T>) -> Result<Option<T>> {
    if null(d)? { Ok(None) } else { f(d).map(Some) }
}

fn pair<'a, A, B>(d: &mut Decoder<'a>, a: impl FnOnce(&mut Decoder<'a>) -> Result<A>, b: impl FnOnce(&mut Decoder<'a>) -> Result<B>) -> Result<(A, B)> {
    arr(d, 2)?;
    Ok((a(d)?, b(d)?))
}

fn snapshot(d: &mut Decoder) -> Result<Option<Vec<u8>>> {
    opt(d, |d| bytes(d, 1, LONGEST_SNAPSHOT))
}

fn cursor(d: &mut Decoder) -> Result<Option<Vec<u8>>> {
    opt(d, |d| bytes(d, 1, LONGEST))
}

fn message(d: &mut Decoder) -> Result<String> {
    text(d, 0, LONGEST)
}

fn seconds(d: &mut Decoder) -> Result<i64> {
    let h = d.head()?;
    let n = i64::try_from(h.arg);
    match h.major {
        0 => n.map_err(|_| Error::Value),
        1 => n.map(|n| -1 - n).map_err(|_| Error::Value),
        _ => Err(Error::Type),
    }
}

/// The name of a source or a scheme.
fn is_word(w: &str) -> bool {
    let b = w.as_bytes();
    b.len() <= 64 && b.first().is_some_and(u8::is_ascii_lowercase) && b.iter().all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'+' | b'.' | b'-'))
}

fn word(d: &mut Decoder) -> Result<String> {
    let w = d.text()?;
    if is_word(w) { Ok(w.into()) } else { Err(Error::Value) }
}

/// One message, all of the bytes.
fn whole<'a, T>(data: &'a [u8], f: impl FnOnce(&mut Decoder<'a>, &'a str, usize) -> Result<T>) -> Result<(u64, T)> {
    let mut d = Decoder::new(data, Limits::DEFAULT)?;
    let (name, n) = variant(&mut d)?;
    let id = if n == 0 { return Err(Error::Type) } else { u64_(&mut d)? };
    let m = f(&mut d, name, n - 1)?;
    d.finish()?;
    Ok((id, m))
}

/// The name and the number of a message, to answer one that can't be read.
pub fn head(data: &[u8]) -> Option<(&str, u64)> {
    let mut d = Decoder::new(data, Limits::DEFAULT).ok()?;
    let (name, n) = variant(&mut d).ok()?;
    if n > 0 { Some((name, d.uint().ok()?)) } else { None }
}

fn w_name(out: &mut Vec<u8>, name: &str, id: u64, more: usize) {
    w_variant(out, name, more + 1);
    w_u64(out, id);
}

fn w_raw(out: &mut Vec<u8>, v: &Option<Vec<u8>>) {
    w_opt(out, v, |o, b| w_bytes(o, b));
}

impl Ask {
    pub fn name(&self) -> &'static str {
        match self {
            Ask::Hello => "hello",
            Ask::Open { .. } => "open",
            Ask::About { .. } => "about",
            Ask::Map { .. } => "map",
            Ask::Read { .. } => "read",
            Ask::List { .. } => "list",
            Ask::Cancel => "cancel",
            Ask::Close { .. } => "close",
        }
    }

    pub fn decode(data: &[u8]) -> Result<(u64, Ask)> {
        whole(data, |d, name, n| {
            want(match name { "cancel" => 0, "hello" | "about" | "close" => 1, "open" | "list" => 3, "map" => 4, "read" => 5, _ => return Err(Error::Variant) }, n)?;
            Ok(match name {
                "hello" => {
                    within(d, VERSION, VERSION)?;
                    Ask::Hello
                }
                "open" => {
                    let target = match variant(d)? {
                        ("locator", 1) => Target::Locator(text(d, 1, LONGEST_LOCATOR)?),
                        ("entry", 2) => Target::Entry(u64_(d)?, bytes(d, 1, LONGEST)?),
                        _ => return Err(Error::Variant),
                    };
                    let options = list(d, |d| pair(d, |d| text(d, 0, usize::MAX), |d| text(d, 0, usize::MAX)))?;
                    let credentials = opt(d, |d| list1(d, |d| pair(d, |d| text(d, 0, usize::MAX), |d| bytes(d, 0, usize::MAX))))?;
                    Ask::Open { target, options, credentials: credentials.map(Credentials) }
                }
                "about" => Ask::About { handle: u64_(d)? },
                "map" => Ask::Map { handle: u64_(d)?, snapshot: snapshot(d)?, start: u64_(d)?, max: within(d, 1, MOST_ITEMS)? },
                "read" => Ask::Read { handle: u64_(d)?, snapshot: snapshot(d)?, offset: u64_(d)?, length: within(d, 1, MOST_BYTES)?, allowed: bool_(d)? },
                "list" => Ask::List { handle: u64_(d)?, cursor: cursor(d)?, max: within(d, 1, MOST_ITEMS)? },
                "cancel" => Ask::Cancel,
                _ => Ask::Close { handle: opt(d, u64_)? },
            })
        })
    }

    pub fn encode(&self, id: u64) -> Vec<u8> {
        let mut out = Vec::new();
        let o = &mut out;
        let mut head = |more| w_name(o, self.name(), id, more);
        match self {
            Ask::Hello => {
                head(1);
                w_u64(o, VERSION);
            }
            Ask::Open { target, options, credentials } => {
                head(3);
                match target {
                    Target::Locator(l) => {
                        w_variant(o, "locator", 1);
                        w_text(o, l);
                    }
                    Target::Entry(handle, name) => {
                        w_variant(o, "entry", 2);
                        w_u64(o, *handle);
                        w_bytes(o, name);
                    }
                }
                w_list(o, options, |o, (k, v)| {
                    w_arr(o, 2);
                    w_text(o, k);
                    w_text(o, v);
                });
                w_opt(o, credentials, |o, c| {
                    w_list(o, &c.0, |o, (k, v)| {
                        w_arr(o, 2);
                        w_text(o, k);
                        w_bytes(o, v);
                    })
                });
            }
            Ask::About { handle } => {
                head(1);
                w_u64(o, *handle);
            }
            Ask::Map { handle, snapshot, start, max } => {
                head(4);
                w_u64(o, *handle);
                w_raw(o, snapshot);
                w_u64(o, *start);
                w_u64(o, *max);
            }
            Ask::Read { handle, snapshot, offset, length, allowed } => {
                head(5);
                w_u64(o, *handle);
                w_raw(o, snapshot);
                w_u64(o, *offset);
                w_u64(o, *length);
                w_bool(o, *allowed);
            }
            Ask::List { handle, cursor, max } => {
                head(3);
                w_u64(o, *handle);
                w_raw(o, cursor);
                w_u64(o, *max);
            }
            Ask::Cancel => head(0),
            Ask::Close { handle } => {
                head(1);
                w_opt(o, handle, |o, h| w_u64(o, *h));
            }
        }
        out
    }
}

impl Say {
    /// The name of the request that it answers; `error` answers any.
    pub fn name(&self) -> &'static str {
        match self {
            Say::Hello(_) => "hello",
            Say::Open { .. } => "open",
            Say::About(_) => "about",
            Say::Map { .. } => "map",
            Say::Read { .. } => "read",
            Say::List { .. } => "list",
            Say::Close => "close",
            Say::Error { .. } => "error",
        }
    }

    /// An answer and the bytes of a read, which are empty for all others.
    pub fn decode(data: &[u8]) -> Result<(u64, Say, &[u8])> {
        let mut read: &[u8] = &[];
        let (id, say) = whole(data, |d, name, n| {
            want(match name { "close" => 0, "open" | "map" | "list" | "error" => 2, "read" => 3, "hello" | "about" => 6, _ => return Err(Error::Variant) }, n)?;
            Ok(match name {
                "hello" => {
                    within(d, VERSION, VERSION)?;
                    Say::Hello(Hello { name: word(d)?, release: text(d, 1, 64)?, capabilities: few(d, Capability::read)?, schemes: few(d, word)?, at_exit: AtExit::read(d)? })
                }
                "open" => Say::Open { handle: u64_(d)?, kind: Kind::read(d)? },
                "about" => Say::About(About {
                    length: opt(d, u64_)?,
                    stability: Stability::read(d)?,
                    snapshot: snapshot(d)?,
                    block: within(d, 1, MOST_BYTES)?,
                    align: within(d, 1, MOST_BYTES)?,
                    speed: Speed::read(d)?,
                }),
                "map" => {
                    let ranges = few(d, |d| {
                        arr(d, 4)?;
                        let (start, length, state) = (u64_(d)?, u64_(d)?, State::read(d)?);
                        let label = opt(d, |d| if d.peek().is_some_and(|b| b >> 5 == 3) { text(d, 0, LONGEST).map(Label::Text) } else { bytes(d, 0, LONGEST).map(Label::Bytes) })?;
                        Ok(Mapped { start, length, state, label })
                    })?;
                    Say::Map { ranges, next: opt(d, u64_)? }
                }
                "read" => {
                    read = d.bytes()?;
                    Say::Read { got: read.len() as u64, reason: Reason::read(d)?, message: opt(d, message)? }
                }
                "list" => {
                    let entries = few(d, |d| {
                        arr(d, 4)?;
                        Ok(Entry { name: bytes(d, 1, LONGEST)?, kind: Kind::read(d)?, size: opt(d, u64_)?, modified: opt(d, seconds)? })
                    })?;
                    Say::List { entries, next: cursor(d)? }
                }
                "close" => Say::Close,
                _ => Say::Error { code: Code::read(d)?, message: message(d)? },
            })
        })?;
        if say.fits() { Ok((id, say, read)) } else { Err(Error::Value) }
    }

    /// Whether it is one of the schema. The types see to the rest; an answer of a call was in no message yet.
    pub fn fits(&self) -> bool {
        let bytes = |b: &Option<Vec<u8>>, most| b.as_ref().is_none_or(|b| (1..=most).contains(&b.len()));
        match self {
            Say::Hello(h) => is_word(&h.name) && (1..=64).contains(&h.release.len()) && (1..=3).contains(&h.capabilities.len()) && (1..=16).contains(&h.schemes.len()) && h.schemes.iter().all(|s| is_word(s)),
            Say::Open { kind, .. } => kind.opens(),
            Say::About(a) => bytes(&a.snapshot, LONGEST_SNAPSHOT) && (1..=MOST_BYTES).contains(&a.block) && (1..=MOST_BYTES).contains(&a.align),
            Say::Map { ranges, .. } => ranges.iter().all(|r| r.label.as_ref().is_none_or(|l| l.as_bytes().len() <= LONGEST)),
            Say::Read { message, .. } => message.as_ref().is_none_or(|m| m.len() <= LONGEST),
            Say::List { entries, next } => bytes(next, LONGEST) && entries.iter().all(|e| (1..=LONGEST).contains(&e.name.len())),
            Say::Close => true,
            Say::Error { message, .. } => message.len() <= LONGEST,
        }
    }

    /// `read` are the bytes of a read, and as many as it says.
    pub fn encode(&self, id: u64, read: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(read.len() + 64);
        let o = &mut out;
        let mut head = |more| w_name(o, self.name(), id, more);
        match self {
            Say::Hello(h) => {
                head(6);
                w_u64(o, VERSION);
                w_text(o, &h.name);
                w_text(o, &h.release);
                w_list(o, &h.capabilities, |o, c| w_text(o, c.name()));
                w_list(o, &h.schemes, |o, s| w_text(o, s));
                w_text(o, h.at_exit.name());
            }
            Say::Open { handle, kind } => {
                head(2);
                w_u64(o, *handle);
                w_text(o, kind.name());
            }
            Say::About(a) => {
                head(6);
                w_opt(o, &a.length, |o, n| w_u64(o, *n));
                w_text(o, a.stability.name());
                w_raw(o, &a.snapshot);
                w_u64(o, a.block);
                w_u64(o, a.align);
                w_text(o, a.speed.name());
            }
            Say::Map { ranges, next } => {
                head(2);
                w_list(o, ranges, |o, r| {
                    w_arr(o, 4);
                    w_u64(o, r.start);
                    w_u64(o, r.length);
                    w_text(o, r.state.name());
                    w_opt(o, &r.label, |o, l| match l {
                        Label::Text(t) => w_text(o, t),
                        Label::Bytes(b) => w_bytes(o, b),
                    });
                });
                w_opt(o, next, |o, n| w_u64(o, *n));
            }
            Say::Read { reason, message, .. } => {
                head(3);
                w_bytes(o, read);
                w_text(o, reason.name());
                w_opt(o, message, |o, m| w_text(o, m));
            }
            Say::List { entries, next } => {
                head(2);
                w_list(o, entries, |o, e| {
                    w_arr(o, 4);
                    w_bytes(o, &e.name);
                    w_text(o, e.kind.name());
                    w_opt(o, &e.size, |o, n| w_u64(o, *n));
                    w_opt(o, &e.modified, |o, n| w_i64(o, *n));
                });
                w_raw(o, next);
            }
            Say::Close => head(0),
            Say::Error { code, message } => {
                head(2);
                w_text(o, code.name());
                w_text(o, message);
            }
        }
        out
    }
}
