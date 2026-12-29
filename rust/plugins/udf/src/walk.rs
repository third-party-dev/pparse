//! From one directory to the next.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::Say;
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop};

use crate::icb::{self, DIRECTORY, Icb, STREAMS, SYMLINK};
use crate::tag::*;
use crate::volume::{self, AREA, Volume as Vol};

/// The most bytes that a directory can have, and how many of them are read at once.
const DIR_BYTES: u64 = 256 << 20;
const CHUNK: u64 = 32768;
/// Files whose paths are kept, to find a second name, and names of deleted files.
const LINKS: usize = 1 << 17;
const DELETED: usize = 1 << 16;
/// The longest target of a link.
const TARGET: u64 = 1 << 16;
/// The directory for what has no place among the files.
const BESIDE: &[u8] = b"[streams]";

const NO_DIR: &str = "the root is no directory";
const RECORD: &str = "a name in a directory is damaged, and those behind it are not read";
const NAME: &str = "the checksum of the name is wrong";
const CUT_DIR: &str = "the disk ends before the directory does";
const LARGE: &str = "the directory is larger than what is read";
const LINK: &str = "the target of the link is damaged";

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Open,
    Tree,
    Deleted,
    Rest,
    Done,
}
const PHASES: [Phase; 5] = [Phase::Open, Phase::Tree, Phase::Deleted, Phase::Rest, Phase::Done];

/// A name in a directory.
#[derive(Default)]
struct Name {
    text: Vec<u8>,
    at: u64,
    hidden: bool,
    right: bool,
}

#[derive(Default)]
pub struct Udf {
    phase: Phase,
    vol: Vol,
    dirs: Dirs,
    /// The directories of streams, which come behind the others.
    beside: Dirs,
    dir: Option<Dir>,
    /// Where the bytes of the directory are, how many there are, how far it was read, and what is left of that.
    pieces: Vec<Piece>,
    size: u64,
    pos: u64,
    tail: Vec<u8>,
    found: VecDeque<Name>,
    links: BTreeMap<u64, Vec<u8>>,
    deleted: VecDeque<(Vec<u8>, u64)>,
    /// The disk ends before a directory or an entry does. Nobody knows then what would come behind the files.
    cut: bool,
    /// Blocks of the disk that belong to something, and those with an area.
    taken: Taken,
    tables: Vec<(u64, u64)>,
}

impl Udf {
    fn take(&mut self, pieces: &[Piece]) {
        for p in pieces {
            if let Piece::Disk(at, n) = p {
                let (from, to) = (at / self.vol.block, (at + n).div_ceil(self.vol.block));
                self.taken.all(from, to - from);
            }
        }
    }
    fn free(&self, pieces: &[Piece]) -> bool {
        pieces.iter().all(|p| {
            let Piece::Disk(at, n) = p else { return true };
            let (from, to) = (at / self.vol.block, (at + n).div_ceil(self.vol.block));
            self.taken.free(from, to).next() == Some((from, to - from))
        })
    }
    fn take_entry(&mut self, at: u64) {
        if let Some((n, _)) = self.vol.place(At::of(at)) {
            self.taken.all(n, 1);
        }
    }

    fn open(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let o = volume::open(f)?;
        self.dirs = Dirs::root(o.root.id());
        if let Some(s) = o.streams {
            let mut none = Node::default();
            self.beside.found(&Dir::default(), BESIDE.to_vec(), s.id(), &mut none);
        }
        self.vol = o.volume;
        o.tables.iter().for_each(|(at, n)| self.taken.all(*at, *n));
        self.tables = o.tables;
        self.taken.all(0, AREA / self.vol.block);
        self.phase = Phase::Tree;
        Ok(o.gives)
    }

    /// Begin with a directory: where its bytes are.
    fn enter(&mut self, f: &File, dir: &Dir) -> Result<Vec<Give>, Stop> {
        let mut out = Vec::new();
        let at = At::of(dir.id);
        let entry = icb::read(f, &self.vol, at)?;
        let (mut pieces, mut size) = (Vec::new(), 0);
        // What is wrong with others was said where they were found.
        let root = dir.path.is_empty();
        match entry {
            Ok(i) if matches!(i.kind, DIRECTORY | STREAMS) => {
                let fault;
                (pieces, fault) = icb::extents(f, &self.vol, at.part, &i)?;
                size = i.size.min(DIR_BYTES).min(pieces.iter().map(Piece::length).sum());
                out.extend(fault.or(i.fault()).or(self.short(f, &pieces)).filter(|_| root).map(|(code, m)| Give::Error(code, m)));
            }
            Ok(_) => out.extend(root.then_some(Give::Error(ErrorCode::Malformed, NO_DIR))),
            Err((code, m)) => {
                self.cut |= code == ErrorCode::Truncated;
                out.extend(root.then_some(Give::Error(code, m)));
            }
        }
        self.cut |= self.short(f, &pieces).is_some();
        self.take_entry(dir.id);
        self.take(&pieces);
        (self.pieces, self.size, self.pos, self.tail) = (pieces, size, 0, Vec::new());
        self.dir = Some(dir.clone());
        Ok(out)
    }

    fn short(&self, f: &File, pieces: &[Piece]) -> Option<Fault> {
        pieces.iter().any(|p| matches!(p, Piece::Disk(at, n) if at + n > f.end())).then_some((ErrorCode::Truncated, CUT_DIR))
    }

    /// The next bytes of the directory, and the names in them.
    fn block(&mut self, f: &File, dir: &Dir) -> Result<Vec<Give>, Stop> {
        let mut out = Vec::new();
        let mut damaged = false;
        let mut b = core::mem::take(&mut self.tail);
        match place_of(&self.pieces, self.pos) {
            _ if self.pos >= self.size => {}
            Some((at, run)) => {
                let n = CHUNK.min(run).min(self.size - self.pos);
                let more = match f.up_to(at, n) {
                    Ok(more) => more,
                    Err(m) => {
                        self.tail = b;
                        return Err(m.into());
                    }
                };
                b.extend_from_slice(more);
                self.pos = if (more.len() as u64) < n { self.size } else { self.pos + n };
                if (more.len() as u64) < n {
                    // The disk is cut, and that was said.
                    b.truncate(b.len() / 4 * 4);
                }
            }
            None => (self.pos, damaged) = (self.size, true),
        }
        let cut = self.pos >= self.size && self.short(f, &self.pieces).is_some();
        let mut at = 0;
        while b.len() - at >= 38 {
            let r = &b[at..];
            if tag(r) != Some(IDENTIFIER) {
                damaged = true;
                break;
            }
            let (own, name) = (n16(r, 36) as usize, usize::from(r[19]));
            let length = (38 + own + name).next_multiple_of(4);
            if r.len() < length {
                break;
            }
            let (flags, (extent, icb)) = (r[18], long(r, 20));
            let raw = &r[38 + own..][..name];
            at += length;
            if flags & 8 != 0 {
                continue;
            }
            let text = text(raw).unwrap_or_else(|| raw.to_vec());
            if flags & 4 != 0 {
                if self.deleted.len() < DELETED {
                    let text = if text.is_empty() { alloc::format!("<{}>", icb.block).into_bytes() } else { text };
                    self.deleted.push_back((dir.join(&text).0, if extent > 0 { icb.id() } else { u64::MAX }));
                }
                continue;
            }
            self.found.push_back(Name { text, at: icb.id(), hidden: flags & 1 != 0, right: right(r) });
        }
        self.tail = b.split_off(at);
        if damaged || self.pos >= self.size && !self.tail.is_empty() {
            (self.pos, self.tail) = (self.size, Vec::new());
            if !cut {
                out.push(Give::Error(ErrorCode::Malformed, RECORD));
            }
        }
        Ok(out)
    }

    /// The target of a link: its parts one after another.
    fn target(b: &[u8]) -> Option<Vec<u8>> {
        let (mut out, mut rest) = (Vec::new(), b);
        let mut first = true;
        while !rest.is_empty() {
            let part = rest.get(4..4 + usize::from(*rest.get(1)?))?;
            let name = match rest[0] {
                1 | 2 => {
                    out = b"/".to_vec();
                    first = true;
                    Vec::new()
                }
                3 => b"..".to_vec(),
                4 => b".".to_vec(),
                5 => text(part)?,
                _ => return None,
            };
            if !name.is_empty() {
                if !first {
                    out.push(b'/');
                }
                out.extend(name);
                first = false;
            }
            rest = &rest[4 + part.len()..];
        }
        Some(out)
    }

    /// The name at the front of `found`.
    fn entry(&mut self, f: &File, dir: &Dir) -> Result<Vec<Give>, Stop> {
        let Some(name) = self.found.front() else { return Ok(Vec::new()) };
        let id = name.at;
        let (path, wrong) = dir.join(&name.text);
        let mut node = Node { error: wrong, ..Node::entry(vec![("name", Say::Text(path.clone()))]) };
        if !name.right {
            node.error(ErrorCode::Malformed, NAME);
        }
        let hidden = name.hidden;
        let i = match icb::read(f, &self.vol, At::of(id))? {
            Ok(i) => i,
            Err((code, m)) => {
                self.found.pop_front();
                self.cut |= code == ErrorCode::Truncated;
                node.error(code, m);
                return Ok(vec![Give::Node(node)]);
            }
        };
        let (pieces, mut fault) = icb::extents(f, &self.vol, id >> 32, &i)?;
        let kind = i.typeflag();
        let mut link = None;
        if i.kind == SYMLINK && fault.is_none() {
            let b = if i.size > TARGET { Ok(Vec::new()) } else { icb::bytes(f, &pieces, i.size) };
            link = match b {
                Err(Miss::Cut) => None,
                b => Self::target(&b?).filter(|t| !t.is_empty()),
            };
            if link.is_none() {
                fault = Some((ErrorCode::Malformed, LINK));
            }
        }
        // From here on nothing is read any more.
        self.found.pop_front();
        if let Some((code, m)) = i.fault().or(fault) {
            node.error(code, m);
        }
        self.take_entry(id);
        self.describe(&mut node, &i, kind, hidden);
        node.value.extend(link.map(|t| ("linkname", Say::Text(t))));
        if kind == "directory" {
            let own = node.error.take();
            self.dirs.found(dir, path.clone(), id, &mut node);
            if node.error.is_none() {
                if i.size > DIR_BYTES {
                    node.error(ErrorCode::Limit, LARGE);
                } else if let Some((code, m)) = self.short(f, &pieces) {
                    node.error(code, m);
                }
            }
            node.error = own.or(node.error);
        } else if i.links > 1 && kind != "symlink" {
            if let Some(known) = self.links.get(&id) {
                for (k, v) in &mut node.value {
                    if *k == "typeflag" {
                        *v = Say::Word("hardlink");
                    }
                }
                node.value.extend([("linkname", Say::Text(known.clone())), ("link", Say::Word("hard")), ("target", Say::Text(known.clone()))]);
                return Ok(vec![Give::Node(node)]);
            }
            if self.links.len() < LINKS {
                self.links.insert(id, path.clone());
            }
        }
        if let Some(s) = i.streams {
            // An error about it would be one about the file.
            let mut none = Node::default();
            self.beside.found(dir, [BESIDE, b"/", &path].concat(), s.id(), &mut none);
        }
        self.take(&pieces);
        if kind == "regular" || kind == "other" {
            node.data = Some(pieces);
        }
        Ok(vec![Give::Node(node)])
    }

    fn describe(&self, node: &mut Node, i: &Icb, kind: &'static str, hidden: bool) {
        if matches!(kind, "regular" | "other") {
            node.value.push(("size", Say::Int(i.size)));
        }
        i.fields(&mut node.value);
        node.value.push(("typeflag", Say::Word(kind)));
        if hidden {
            node.value.push(("attributes", Say::Words(vec!["hidden"])));
        }
    }

    /// The next deleted file: its entry can still be there, and its blocks.
    fn removed(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let Some((path, id)) = self.deleted.front().filter(|_| !self.cut) else {
            self.phase = Phase::Rest;
            return Ok(Vec::new());
        };
        let mut node = Node { list: Some("deleted"), ..Node::entry(vec![("name", Say::Text(path.clone()))]) };
        let at = At::of(*id);
        let place = self.vol.place(at).filter(|(n, _)| *id != u64::MAX && !self.taken.has(*n, 1));
        let mut i = None;
        if place.is_some() {
            match icb::read(f, &self.vol, at)? {
                Err((ErrorCode::Truncated, m)) => node.error(ErrorCode::Truncated, m),
                r => i = r.ok().filter(|i| i.fault().is_none()),
            }
        }
        let mut pieces = None;
        if let Some(i) = &i {
            let (p, fault) = icb::extents(f, &self.vol, at.part, i)?;
            pieces = Some(p).filter(|p| fault.is_none() && i.typeflag() == "regular" && self.free(p));
        }
        self.deleted.pop_front();
        if let Some(i) = i {
            self.describe(&mut node, &i, i.typeflag(), false);
        }
        node.data = pieces;
        Ok(vec![Give::Node(node)])
    }

    /// Everything that is no file.
    fn rest(&mut self, f: &File) -> Vec<Give> {
        self.phase = Phase::Done;
        let block = self.vol.block;
        let end = self.vol.blocks * block;
        if f.end() < end {
            return vec![Give::Error(ErrorCode::Truncated, Udf::CUT)];
        }
        let mut out = vec![Give::Node(Node::area("boot", 0, AREA))];
        self.tables.sort_unstable();
        self.tables.dedup();
        let mut last = 0;
        // An anchor can stand behind the end.
        let mut behind = Vec::new();
        for (at, n) in core::mem::take(&mut self.tables) {
            let (from, to) = (at.max(last), (at + n).min(f.end() / block));
            if from < to {
                let to_list = if from < self.vol.blocks { &mut out } else { &mut behind };
                to_list.push(Give::Node(Node::area("table", from * block, (to - from) * block)));
                last = to;
            }
        }
        let first = AREA / block;
        out.extend(free_areas(&self.taken, first..self.vol.blocks.max(first), AREA, block));
        out.extend(behind);
        let slack = self.taken.free(self.vol.blocks, f.end() / block).take(1024);
        out.extend(slack.map(|(at, n)| Give::Node(Node::area("slack", at * block, n * block))));
        out
    }
}

/// All messages, of the three modules.
const ALL: [&str; 23] = {
    let mut all = [""; 23];
    let own = [NO_DIR, RECORD, NAME, CUT_DIR, LARGE, LINK];
    let mut i = 0;
    while i < 23 {
        all[i] = if i < 10 {
            volume::MESSAGES[i]
        } else if i < 17 {
            icb::MESSAGES[i - 10]
        } else {
            own[i - 17]
        };
        i += 1;
    }
    all
};

impl Volume for Udf {
    const ID: &'static str = "udf";
    const MESSAGES: &'static [&'static str] = &ALL;
    const CUT: &'static str = "the disk ends before the file system does";

    fn new() -> Self {
        Udf::default()
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        match self.phase {
            Phase::Open => return self.open(f).map(Some),
            Phase::Deleted => return self.removed(f).map(Some),
            Phase::Rest => return Ok(Some(self.rest(f))),
            Phase::Done => return Ok(None),
            Phase::Tree => {}
        }
        let Some(dir) = self.dir.clone() else {
            let Some(d) = self.dirs.peek().cloned() else {
                self.dirs = core::mem::take(&mut self.beside);
                if self.dirs.peek().is_none() {
                    self.phase = Phase::Deleted;
                }
                return Ok(Some(Vec::new()));
            };
            let out = self.enter(f, &d)?;
            self.dirs.take();
            return Ok(Some(out));
        };
        if !self.found.is_empty() {
            return self.entry(f, &dir).map(Some);
        }
        if self.pos >= self.size {
            self.dir = None;
            return Ok(Some(Vec::new()));
        }
        self.block(f, &dir).map(Some)
    }

    fn save(&self, to: &mut Saver) {
        let phase = PHASES.iter().position(|p| *p == self.phase).unwrap_or(0) as u64;
        to.ints(&[phase, self.size, self.pos, u64::from(self.dir.is_some()), self.found.len() as u64, self.links.len() as u64, self.deleted.len() as u64, self.cut.into()]);
        self.vol.save(to);
        self.dirs.save(to);
        self.beside.save(to);
        if let Some(d) = &self.dir {
            d.save(to);
        }
        to.pieces(&self.pieces);
        to.bytes(&self.tail);
        for n in &self.found {
            to.bytes(&n.text);
            to.ints(&[n.at, n.hidden.into(), n.right.into()]);
        }
        for (at, path) in &self.links {
            to.int(*at);
            to.bytes(path);
        }
        for (path, at) in &self.deleted {
            to.bytes(path);
            to.int(*at);
        }
        self.taken.save(to);
        to.ints(&self.tables.iter().flat_map(|(a, b)| [*a, *b]).collect::<Vec<_>>());
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [phase, size, pos, dir, found, links, deleted, cut] = from.ints()?[..] else { return None };
        let mut s = Udf { phase: *PHASES.get(phase as usize)?, size, pos, cut: cut != 0, vol: Vol::load(from)?, ..Udf::default() };
        if s.vol.block == 0 && s.phase != Phase::Open {
            return None;
        }
        s.dirs = Dirs::load(from)?;
        s.beside = Dirs::load(from)?;
        if dir != 0 {
            s.dir = Some(Dir::load(from)?);
        }
        s.pieces = from.pieces()?;
        s.tail = from.bytes()?;
        for _ in 0..found {
            let text = from.bytes()?;
            let [at, hidden, right] = from.ints()?[..] else { return None };
            s.found.push_back(Name { text, at, hidden: hidden != 0, right: right != 0 });
        }
        for _ in 0..links {
            s.links.insert(from.int()?, from.bytes()?);
        }
        for _ in 0..deleted {
            s.deleted.push_back((from.bytes()?, from.int()?));
        }
        s.taken = Taken::load(from)?;
        s.tables = from.ints()?.chunks_exact(2).map(|c| (c[0], c[1])).collect();
        Some(s)
    }
}
