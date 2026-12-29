//! Which tracks there are. Nothing on an image says it, but a sector of data begins with a mark and says its mode, and one of music doesn't.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::Say;
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

use crate::sector::{self, HEAD, HEADLESS, SECOND, SIZES};

/// Places that one call looks at.
const LOOKS: u64 = 64;
/// Bytes that one call checks.
const CHECK: u64 = 1 << 20;
/// Numbers of damaged sectors that are listed.
const LISTED: usize = 256;
/// Tracks: a disc has at most 99.
const TRACKS: usize = 1024;

const NO_CD: &str = "these are no sectors of a CD";
const DAMAGED: &str = "the checksum of some sectors is wrong";
const MANY: &str = "there are more tracks than a disc can have";

/// What a sector is: 0 is music.
type Kind = u64;
const MUSIC: Kind = 0;
const MODE0: Kind = 1;
const MODE1: Kind = 2;
const MODE2: Kind = 3;
const XA: Kind = 4;

#[derive(Default)]
pub struct Cd {
    started: bool,
    ended: bool,
    check: bool,
    size: u64,
    count: u64,
    /// The track that is being followed: its first sector, and what it is. Up to `known`, its sectors are all of this kind.
    first: u64,
    kind: Kind,
    known: u64,
    /// The first place known to be of another kind, while the first such sector is looked for.
    other: u64,
    /// Numbers of the first sectors of the tracks, and what they are.
    tracks: Vec<[u64; 2]>,
    /// Sectors whose checksum was looked at, how many were wrong, and which ones.
    checked: u64,
    wrong: u64,
    list: Vec<u64>,
}

impl Cd {
    fn one(&self, f: &File, n: u64) -> Result<Kind, Miss> {
        if self.size == HEADLESS {
            return Ok(XA);
        }
        let b = f.get(n * self.size, HEAD + 8)?;
        Ok(match sector::head(b) {
            Some((_, 0)) => MODE0,
            Some((_, 1)) => MODE1,
            Some((_, 2)) if b[16..20] == b[20..24] => XA,
            Some((_, 2)) => MODE2,
            _ => MUSIC,
        })
    }

    /// A sector can be damaged, so it is what one beside it is, too.
    fn kind(&self, f: &File, n: u64) -> Result<Kind, Miss> {
        let (own, next) = (self.one(f, n), self.one(f, (n + 1).min(self.count - 1)));
        let before = self.one(f, n.saturating_sub(1));
        let (own, next, before) = (own?, next?, before?);
        Ok(if next == before { next } else { own })
    }

    fn start(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let head = f.up_to(0, HEAD)?;
        let first = sector::head(head);
        self.size = HEADLESS;
        if let Some((n, _)) = first {
            let mut found = None;
            for s in SIZES {
                match f.get(s, HEAD) {
                    Err(Miss::Cut) => {}
                    b if sector::head(b?).is_some_and(|(m, _)| m == n + 1) => found = Some(s),
                    _ => {}
                }
            }
            self.size = found.unwrap_or(SIZES[0]);
        }
        self.count = f.end() / self.size;
        if self.count == 0 {
            return if f.end() == 0 { bad(NO_CD) } else { Err(Miss::Cut.into()) };
        }
        self.kind = self.kind(f, 0)?;
        self.started = true;
        let mut out = vec![Give::Set("sector_size", Say::Int(self.size)), Give::Set("sectors", Say::Int(self.count))];
        out.extend(first.map(|(n, _)| Give::Set("first", Say::Num(n.into()))));
        // Its number is 0, as that of a table of partitions.
        out.push(Give::Node(Node { data: None, ..Node::area("table", 0, 0) }));
        Ok(out)
    }

    /// The track ends before the sector `end`.
    fn track(&mut self, f: &File, end: u64) -> Give {
        let (offset, sectors) = (self.first * self.size, end - self.first);
        self.tracks.push([self.first, self.kind]);
        let headless = if self.size == HEADLESS { HEAD } else { 0 };
        let (mode, skip, take) = match self.kind {
            MODE0 => ("mode0", 0, 0),
            MODE1 => ("mode1", 16, 2048),
            MODE2 => ("mode2", 16, 2336),
            XA => ("mode2-xa", 24 - headless, 2048),
            _ => ("", 0, 0),
        };
        let mut value = vec![("index", Say::Int(self.tracks.len() as u64)), ("type", Say::Word(if self.kind == MUSIC { "audio" } else { "data" }))];
        if self.kind != MUSIC {
            value.push(("mode", Say::Word(mode)));
        }
        value.extend([("first", Say::Int(self.first)), ("sectors", Say::Int(sectors)), ("offset", Say::Int(offset)), ("size", Say::Int(sectors * self.size))]);
        // Its bytes are those of the sectors without what is around them. Music has nothing around it.
        let data = if take > 0 { Piece::Rows(Rows { at: offset + skip, step: self.size, take, length: sectors * take }) } else { Piece::Disk(offset, (sectors * self.size).min(f.end() - offset)) };
        Give::Node(Node { data: Some(vec![data]), ..Node::entry(value) })
    }

    /// The next places, one in each second. Between two that differ, the first other sector is found by halves.
    fn look(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let last = self.count - 1;
        if self.other > 0 {
            while self.other - self.known > 1 {
                let middle = self.known + (self.other - self.known) / 2;
                if self.kind(f, middle)? == self.kind { self.known = middle } else { self.other = middle }
            }
            let next = self.kind(f, self.other)?;
            let out = self.track(f, self.other);
            (self.first, self.known, self.kind, self.other) = (self.other, self.other, next, 0);
            if self.tracks.len() >= TRACKS {
                self.ended = true;
                return Ok(vec![out, Give::Error(ErrorCode::Limit, MANY)]);
            }
            return Ok(vec![out]);
        }
        if self.known == last {
            let out = self.track(f, self.count);
            self.first = self.count;
            return Ok(vec![out]);
        }
        // All of them are asked for at once.
        let places = (1..=LOOKS).map(|i| (self.known + i * SECOND).min(last));
        let kinds = places.map(|p| (p, self.kind(f, p))).collect::<Vec<_>>();
        for (p, k) in kinds {
            if k? != self.kind {
                self.other = p;
                break;
            }
            self.known = p;
        }
        Ok(Vec::new())
    }

    /// The checksums of the next sectors.
    fn sums(&mut self, f: &File) -> Result<(), Stop> {
        let n = (CHECK / self.size).min(self.count - self.checked);
        let b = f.get(self.checked * self.size, n * self.size)?;
        for (i, b) in (self.checked..).zip(b.chunks_exact(self.size as usize)) {
            let track = self.tracks.iter().rev().find(|t| t[0] <= i);
            if track.is_some_and(|t| t[1] != MUSIC) && !sector::right(b) {
                self.wrong += 1;
                if self.list.len() < LISTED {
                    self.list.push(i);
                }
            }
        }
        self.checked += n;
        Ok(())
    }
}

impl Volume for Cd {
    const ID: &'static str = "rawcd";
    const MESSAGES: &'static [&'static str] = &[NO_CD, DAMAGED, MANY];
    const CUT: &'static str = "the image ends inside of its first sector";
    const PACKED: &'static str = "sectors";
    const VIEWS: &'static [&'static str] = &["checked"];

    fn new() -> Self {
        Cd::default()
    }

    fn view(&mut self, _: usize) {
        self.check = true;
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        if !self.started {
            return self.start(f).map(Some);
        }
        if self.ended {
            return Ok(None);
        }
        if self.first < self.count {
            return self.look(f).map(Some);
        }
        if self.check && self.size != HEADLESS && self.checked < self.count {
            return self.sums(f).map(|()| Some(Vec::new()));
        }
        self.ended = true;
        let mut out = vec![Give::Set("tracks", Say::Int(self.tracks.len() as u64))];
        if self.check && self.size != HEADLESS {
            out.push(Give::Set("damaged", Say::Int(self.wrong)));
            if self.wrong > 0 {
                out.push(Give::Set("damaged_sectors", Say::Ints(self.list.clone())));
                out.push(Give::Error(ErrorCode::Malformed, DAMAGED));
            }
        }
        let end = self.count * self.size;
        if f.end() > end {
            out.push(Give::Node(Node::area("slack", end, f.end() - end)));
        }
        Ok(Some(out))
    }

    fn save(&self, to: &mut Saver) {
        to.ints(&[self.started.into(), self.ended.into(), self.size, self.count, self.first, self.kind, self.known, self.other, self.checked, self.wrong]);
        to.ints(&self.tracks.concat());
        to.ints(&self.list);
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [started, ended, size, count, first, kind, known, other, checked, wrong] = from.ints()?[..] else { return None };
        let tracks = from.ints()?.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
        let right = started == 0 || (SIZES.contains(&size) || size == HEADLESS) && count > 0 && first <= count && known < count && (other == 0 || known < other && other < count) && checked <= count;
        right.then_some(Cd { started: started != 0, ended: ended != 0, check: false, size, count, first, kind, known, other, tracks, checked, wrong, list: from.ints()? })
    }
}
