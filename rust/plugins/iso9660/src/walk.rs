//! From one directory to the next, in one view of the disc after another. The first view is the tree; of the others, only files count whose bytes nothing has named yet.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::Say;
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad, unsupported};

use crate::boot;
use crate::desc::{AREA, ENHANCED, JOLIET, MARK, PRIMARY, SECTOR, Set};
use crate::record::{self, ASSOCIATED, DIR, HIDDEN, MORE, Record, Rock};

/// The most bytes that a directory can have, and files whose paths are kept, to find a second name.
const DIR_BYTES: u64 = 256 << 20;
const LINKS: usize = 1 << 17;
/// Sessions that are looked for.
const SESSIONS: usize = 64;
/// Files that only another view names.
const OTHERS: u64 = 1 << 16;

const NO_SET: &str = "there is no primary volume descriptor that makes sense";
const NO_VIEW: &str = "the disc has no such view";
const NO_END: &str = "the list of volume descriptors has no end";
const BOTH: &str = "a number is there in both byte orders, and they don't agree";
const CUT_DIR: &str = "the disk ends before the directory does";
const NO_DIR: &str = "a directory whose first record is not that of itself";
const RECORD: &str = "a record of a directory is damaged";
const SYSTEM: &str = "the entries of Rock Ridge behind the name are damaged";
const CHILD: &str = "the directory was moved, and is not where it should be";
const PARTS: &str = "the last part of the file is missing";
const OUTSIDE: &str = "it lies behind the end of the disc";
const ZISOFS: &str = "the file is marked as compressed with zisofs, but its blocks make no sense";
const CATALOG: &str = "the boot catalog is damaged";

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Sessions,
    Choose,
    Trees,
    Boot,
    Rest,
    Done,
}

const PHASES: [Phase; 6] = [Phase::Sessions, Phase::Choose, Phase::Trees, Phase::Boot, Phase::Rest, Phase::Done];

/// One way to see the files.
#[derive(Clone, Copy, Default)]
struct View {
    set: usize,
    /// Of an earlier session: which kind of names is only settled when it is read.
    earlier: bool,
    kind: usize,
    /// It has Rock Ridge, and this many bytes behind each name belong to somebody else.
    rock: Option<usize>,
}

/// A file whose bytes are in several extents.
#[derive(Default)]
struct Parts {
    first: Vec<u8>,
    pieces: Vec<Piece>,
    size: u64,
}

#[derive(Default)]
pub struct Iso {
    phase: Phase,
    asked: Option<usize>,
    /// The sets of descriptors. `copied`: the first is a copy of the newest one, and the sessions come behind it.
    sets: Vec<Set>,
    copied: bool,
    /// The one whose files are shown.
    now: Set,
    views: VecDeque<View>,
    view: Option<View>,
    /// It is the first one.
    main: bool,
    /// Errors of the root that were said.
    said: u64,
    dirs: Dirs,
    /// The lengths of the directories that are to be read, in the same order as in `dirs`.
    sizes: VecDeque<u64>,
    dir: Option<Dir>,
    size: u64,
    pos: u64,
    over: bool,
    /// Records that were read.
    found: VecDeque<Vec<u8>>,
    parts: Option<Parts>,
    /// Files by their first block: how long they are, and their path.
    links: BTreeMap<u64, (u64, Vec<u8>)>,
    others: u64,
    taken: Taken,
    /// How many images of the boot catalog were given.
    boots: u64,
}

fn trimmed(b: &[u8]) -> Vec<u8> {
    let b = b.split(|c| *c == 0).next().unwrap_or(&[]);
    b[..b.iter().rposition(|c| *c != b' ').map_or(0, |i| i + 1)].to_vec()
}

impl Iso {
    fn say(&mut self, out: &mut Vec<Give>, message: &'static str) {
        let bit = 1 << Self::MESSAGES.iter().position(|m| *m == message).unwrap_or(63);
        if self.said & bit == 0 {
            self.said |= bit;
            out.push(Give::Error(ErrorCode::Malformed, message));
        }
    }

    /// Bytes as blocks: the first one, and how many.
    fn blocks(&self, at: u64, n: u64) -> (u64, u64) {
        let (first, end) = (at / self.now.block, at.saturating_add(n).div_ceil(self.now.block));
        (first, end - first)
    }
    fn take(&mut self, at: u64, n: u64) {
        let (first, count) = self.blocks(at, n);
        self.taken.all(first, count);
    }
    fn end(&self, f: &File) -> u64 {
        self.now.end(f.end())
    }

    /// Does the primary tree have Rock Ridge? Then how many bytes to skip behind each name.
    fn rock(f: &File, set: &Set) -> Result<Option<usize>, Miss> {
        let b = match f.around(set.roots[PRIMARY].0 * set.block, SECTOR.min(set.block)) {
            Err(Miss::Cut) if f.end() >= set.end(f.end()) => return Ok(None),
            b => b?,
        };
        let Some(r) = Record::at(b) else { return Ok(None) };
        let Some(at) = record::start(r) else { return Ok(None) };
        let own = 33 + r.raw_name().len() + (r.raw_name().len() + 1) % 2 + at;
        let skip = r.0.get(own + 6).copied().unwrap_or(0);
        Ok(Rock::read(f, r, at, set.block)?.is.then_some(skip.into()))
    }

    /// One session in each call. Sometimes the head of the disc is a copy of the newest session's, and the first one begins at sector 32.
    fn sessions(&mut self, f: &File) -> Result<(), Stop> {
        let Some(last) = self.sets.last().copied() else {
            let Some(first) = Set::read(f, 0)? else { return bad(NO_SET) };
            let second = match f.around((32 + AREA) * SECTOR, SECTOR) {
                Err(Miss::Cut) => None,
                b if b?.starts_with(MARK) => Set::read(f, 32)?,
                _ => None,
            };
            self.sets.push(first);
            self.copied = second.is_some();
            self.sets.extend(second);
            return Ok(());
        };
        let next = match last.next(f)? {
            Some(at) if self.sets.len() < SESSIONS => match Set::read(f, at) {
                Err(Miss::Cut) => None,
                s => s?,
            },
            _ => None,
        };
        match next {
            Some(s) => self.sets.push(s),
            None => self.phase = Phase::Choose,
        }
        Ok(())
    }

    /// Which view is shown, and what the root says.
    fn choose(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let at = if self.copied { 0 } else { self.sets.len() - 1 };
        let now = self.sets[at];
        let rock = Self::rock(f, &now)?;
        let primary = View { set: at, kind: PRIMARY, rock, earlier: false };
        let mut views = vec![primary];
        for kind in [JOLIET, ENHANCED] {
            if now.roots[kind] != (0, 0) && now.roots[kind].0 != now.roots[PRIMARY].0 {
                views.push(View { kind, rock: None, ..primary });
            }
        }
        let mut words = vec!["plain"];
        words.extend(rock.map(|_| "rock-ridge"));
        words.extend(views[1..].iter().map(Self::word));
        let joliet = views.iter().position(|v| v.kind == JOLIET);
        let chosen = match self.asked {
            Some(PLAIN) => {
                views[0].rock = None;
                Some(0)
            }
            Some(_) => joliet,
            None if rock.is_some() => Some(0),
            None => Some(joliet.unwrap_or(0)),
        };
        let Some(chosen) = chosen else { return unsupported(NO_VIEW) };
        let first = views.remove(chosen);
        let b = f.around(now.at[first.kind] * SECTOR, SECTOR)?;
        let text = |from: usize, to: usize| {
            let b = &b[from..to];
            if first.kind == JOLIET { trimmed(&utf16(&b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>())) } else { trimmed(b) }
        };
        let mut out = vec![Give::Set("variant", Say::Word(Self::word(&first))), Give::Set("views", Say::Words(words))];
        for (key, from, to) in [("label", 40, 72), ("system", 8, 40), ("volume_set", 190, 318), ("publisher", 318, 446), ("preparer", 446, 574), ("application", 574, 702)] {
            out.extend(Some(text(from, to)).filter(|t| !t.is_empty()).map(|t| Give::Set(key, Say::Text(t))));
        }
        for (key, ns, at) in [("crtime", "crtime_ns", 813), ("mtime", "mtime_ns", 830)] {
            if let Some((t, part)) = record::long_time(&b[at..at + 17]) {
                out.push(Give::Set(key, Say::Num(t.into())));
                out.extend((part > 0).then(|| Give::Set(ns, Say::Int(part))));
            }
        }
        let own = self.sets.iter().enumerate().filter(|(i, s)| *i != at && s.roots[PRIMARY] != now.roots[PRIMARY]).map(|(i, _)| i).collect::<Vec<_>>();
        out.extend([("block_size", now.block), ("blocks", now.blocks), ("size", now.end(f.end()))].map(|(k, n)| Give::Set(k, Say::Int(n))));
        out.extend((!own.is_empty()).then(|| Give::Set("sessions", Say::Int(own.len() as u64 + 1))));
        // The first 32 KiB belong to nobody, and there can be the tables of a disk.
        let (head, gpt) = (f.around(0, 1024)?, "gpt");
        let hybrid = [(head[510..512] == [0x55, 0xaa], "mbr"), (&head[512..520] == b"EFI PART", gpt)];
        let hybrid = hybrid.into_iter().filter(|h| h.0).map(|h| h.1).collect::<Vec<_>>();
        out.extend((!hybrid.is_empty()).then(|| Give::Set("hybrid", Say::Words(hybrid))));
        self.now = now;
        self.main = true;
        if !now.ended {
            self.say(&mut out, NO_END);
        }
        if !now.right {
            self.say(&mut out, BOTH);
        }
        self.views = [first].into_iter().chain(views).collect();
        self.views.extend(own.iter().rev().map(|i| View { set: *i, earlier: true, ..View::default() }));
        self.phase = Phase::Trees;
        Ok(out)
    }

    fn word(v: &View) -> &'static str {
        match (v.kind, v.rock) {
            (JOLIET, _) => "joliet",
            (ENHANCED, _) => "enhanced",
            (_, Some(_)) => "rock-ridge",
            _ => "plain",
        }
    }

    /// Go to the root of the next view.
    fn open(&mut self, f: &File) -> Result<(), Stop> {
        let Some(mut v) = self.views.front().copied() else {
            self.phase = Phase::Boot;
            return Ok(());
        };
        let set = self.sets[v.set];
        if v.earlier {
            v.rock = Self::rock(f, &set).or_else(|m| if m == Miss::Cut { Ok(None) } else { Err(m) })?;
            v.kind = if v.rock.is_none() && set.roots[JOLIET] != (0, 0) { JOLIET } else { PRIMARY };
        }
        self.views.pop_front();
        let (root, size) = set.roots[v.kind];
        self.view = Some(v);
        self.dirs = Dirs::root(root);
        self.sizes = VecDeque::from([size.min(DIR_BYTES)]);
        Ok(())
    }

    /// The next sector of the directory that is being read.
    fn block(&mut self, f: &File, dir: &Dir, unit: u64) -> Result<Vec<Give>, Stop> {
        let at = dir.id.saturating_mul(unit) + self.pos;
        let n = SECTOR.min(self.size - self.pos).min(f.end().saturating_sub(at));
        let b = f.around(at, n)?;
        let mut out = Vec::new();
        let mut fault = None;
        self.over = self.pos + n >= self.size || n < SECTOR;
        if self.pos == 0 && !b.first().is_some_and(|_| Record::at(b).is_some_and(|r| r.raw_name() == [0])) {
            (self.over, fault) = (true, Some(NO_DIR));
        } else {
            let mut at = 0;
            while at < b.len() && b[at] != 0 {
                let Some(r) = Record::at(&b[at..]) else {
                    fault = Some(RECORD);
                    break;
                };
                if !r.is_dot() {
                    self.found.push_back(r.0.to_vec());
                }
                at += r.0.len();
            }
        }
        if let Some(m) = fault.filter(|_| self.main && (n > 0 || f.end() >= self.end(f))) {
            self.say(&mut out, m);
        }
        self.take(dir.id.saturating_mul(unit) + self.pos, n);
        self.pos += SECTOR;
        Ok(out)
    }

    /// The record at the front of `found`, or the parts of a file whose last one is missing.
    fn entry(&mut self, f: &File, dir: &Dir, v: View) -> Result<Vec<Give>, Stop> {
        let set = self.sets[v.set];
        let next = self.found.front().cloned();
        // Parts of one file have the same name and follow each other.
        let missing = self.parts.as_ref().is_some_and(|p| next.as_ref().is_none_or(|x| Record(x).raw_name() != Record(&p.first).raw_name()));
        let (own, mut pieces, mut total) = match (&self.parts, &next) {
            (Some(p), _) => (p.first.clone(), p.pieces.clone(), p.size),
            (None, Some(x)) => (x.clone(), Vec::new(), 0),
            _ => return Ok(Vec::new()),
        };
        let r = Record(&own);
        let mut open = false;
        if let Some(last) = next.as_deref().map(Record).filter(|_| !missing) {
            let mut at = last.first() * set.block;
            let mut left = last.size();
            let (row, gap) = last.gaps().map_or((left, 0), |(a, b)| (a * set.block, b * set.block));
            while left > 0 && pieces.len() <= MOST_PIECES {
                add_piece(&mut pieces, Piece::Disk(at, left.min(row)));
                at += row + gap;
                left -= left.min(row);
            }
            total += last.size();
            open = last.flags() & (MORE | DIR) == MORE;
        }
        if open {
            self.found.pop_front();
            self.parts = Some(Parts { first: own, pieces, size: total });
            return Ok(Vec::new());
        }
        let joliet = v.kind == JOLIET;
        let mut rock = match v.rock {
            Some(skip) => Rock::read(f, r, skip, set.block)?,
            None => Rock::default(),
        };
        let short = r.name(joliet);
        let name = Some(core::mem::take(&mut rock.name)).filter(|n| !n.is_empty()).unwrap_or_else(|| short.clone());
        let (path, bad) = dir.join(&name);
        let mut node = Node::default();
        if let Some((code, message)) = bad {
            node.error(code, message);
        }
        if missing {
            node.error(ErrorCode::Malformed, PARTS);
        }
        if !r.right() {
            node.error(ErrorCode::Malformed, BOTH);
        }
        let (mut first, mut time) = (r.first(), r.time());
        let is_dir = r.flags() & DIR != 0 || rock.child.is_some();
        let moved = rock.moved;
        if let Some(child) = rock.child {
            // What is known of it is in its own first record.
            let b = match f.around(child * set.block, set.block) {
                Err(Miss::Cut) => &[],
                b => b?,
            };
            match b.first().and_then(|_| Record::at(b)).filter(|r| r.raw_name() == [0]) {
                Some(own) => {
                    let wrong = rock.wrong;
                    rock = Rock::read(f, own, v.rock.unwrap_or(0), set.block)?;
                    rock.wrong |= wrong;
                    (first, total, time) = (child, own.size(), own.time());
                }
                None => node.error(ErrorCode::Malformed, CHILD),
            }
        }
        if rock.wrong {
            node.error(ErrorCode::Malformed, SYSTEM);
        }
        let mut packed = None;
        let plain_file = !is_dir && rock.typeflag().is_none_or(|t| t == "regular");
        if let (Some(z), true, [Piece::Disk(at, stored)]) = (rock.zisofs, plain_file, &pieces[..]) {
            packed = Some(Self::unpacked(f, &z, *at, *stored)?);
        }
        // From here on nothing is read any more.
        for b in &rock.blocks {
            self.take(b * set.block, set.block);
        }
        if !missing && next.is_some() {
            self.found.pop_front();
        }
        self.parts = None;
        // The place to which a deep directory was moved. It is listed where it belongs.
        if moved {
            return Ok(Vec::new());
        }
        node.value.push(("name", Say::Text(path.clone())));
        let typeflag = if is_dir { "directory" } else { rock.typeflag().map_or("regular", |t| if t == "directory" { "other" } else { t }) };
        let mut extra = Vec::new();
        if short != name && !short.eq_ignore_ascii_case(&name) {
            extra.push(("short_name", Say::Text(short)));
        }
        if r.flags() & HIDDEN != 0 {
            extra.push(("attributes", Say::Words(vec!["hidden"])));
        }
        if r.flags() & ASSOCIATED != 0 {
            extra.push(("associated", Say::Yes));
        }
        if is_dir {
            rock.fields(&mut node.value, time, typeflag);
            node.value.extend(extra);
            let own = node.error.take();
            if own.is_none_or(|(_, m)| m != CHILD) {
                self.dirs.found(dir, path, first, &mut node);
                if node.error.is_none() {
                    self.sizes.push_back(total.min(DIR_BYTES));
                    if (first * set.block).saturating_add(total) > f.end() {
                        node.error(ErrorCode::Truncated, CUT_DIR);
                    }
                }
            }
            node.error = own.or(node.error);
            return Ok(if self.main { vec![Give::Node(node)] } else { Vec::new() });
        }
        let places = pieces.iter().filter_map(|p| if let Piece::Disk(at, n) = p { Some(self.blocks(*at, *n)) } else { None }).collect::<Vec<_>>();
        // What lies outside of a whole disc was never there.
        let outside = f.end() >= self.end(f) && pieces.iter().any(|p| matches!(p, Piece::Disk(at, n) if at.saturating_add(*n) > f.end()));
        if typeflag == "regular" {
            match &packed {
                Some(Some((size, _))) => node.value.extend([("size", Say::Int(*size)), ("packed_size", Say::Int(total)), ("compression", Say::Word("zisofs"))]),
                _ => node.value.push(("size", Say::Int(total))),
            }
        }
        rock.fields(&mut node.value, time, typeflag);
        if typeflag != "regular" {
            node.value.extend(extra);
            return Ok(if self.main { vec![Give::Node(node)] } else { Vec::new() });
        }
        if !self.main {
            if total == 0 || outside || self.others >= OTHERS || places.iter().all(|(a, n)| self.taken.has(*a, *n)) {
                return Ok(Vec::new());
            }
            self.others += 1;
            node.list = Some("other_views");
            extra.push(("view", if v.earlier { Say::Text(alloc::format!("session-{}", v.set + usize::from(!self.copied)).into_bytes()) } else { Say::Word(Self::word(&v)) }));
        }
        node.value.extend(extra);
        if outside {
            node.error(ErrorCode::Malformed, OUTSIDE);
            return Ok(vec![Give::Node(node)]);
        }
        if self.main && total > 0 {
            let key = self.blocks(first * set.block, 1).0;
            if let Some((_, known)) = self.links.get(&key).filter(|(n, _)| *n == total) {
                for (k, v) in &mut node.value {
                    if *k == "typeflag" {
                        *v = Say::Word("hardlink");
                    }
                }
                node.value.extend([("linkname", Say::Text(known.clone())), ("link", Say::Word("hard")), ("target", Say::Text(known.clone()))]);
                return Ok(vec![Give::Node(node)]);
            }
            if self.links.len() < LINKS {
                self.links.entry(key).or_insert((total, path));
            }
        }
        places.iter().for_each(|(a, n)| self.taken.all(*a, *n));
        node.data = Some(match packed {
            Some(Some((_, p))) => p,
            other => {
                if other.is_some() {
                    node.error(ErrorCode::Malformed, ZISOFS);
                }
                pieces
            }
        });
        Ok(vec![Give::Node(node)])
    }

    /// The size and the pieces of a file whose bytes at `at` are those of zisofs. `None` if they make no sense.
    #[allow(clippy::type_complexity)]
    fn unpacked(f: &File, z: &record::Zisofs, at: u64, stored: u64) -> Result<Option<(u64, Vec<Piece>)>, Stop> {
        const HEAD: [u8; 8] = [0x37, 0xe4, 0x53, 0x96, 0xc9, 0xdb, 0xd6, 0x07];
        if !z.known || !(15..=17).contains(&z.block) || z.header < 16 {
            return Ok(None);
        }
        let head = match f.get(at, stored.min(z.header + 4 * (z.size.div_ceil(1 << z.block) + 1))) {
            Err(Miss::Cut) => return Ok(None),
            b => b?,
        };
        let Some(blocks) = record::blocks(z, head, stored).filter(|_| head.starts_with(&HEAD)) else { return Ok(None) };
        let (mut out, mut left) = (Vec::new(), z.size);
        for (from, n) in blocks {
            let length = left.min(1 << z.block);
            left -= length;
            add_piece(&mut out, if n == 0 { Piece::Zeros(length) } else { Piece::Packed(Packed { codec: 0, at: at + from, packed: n, skip: 0, length }) });
        }
        Ok(Some((z.size, out)))
    }

    /// The next image of the boot catalog. It is an entry if no file has its bytes.
    fn boot(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let mut out = Vec::new();
        let at = self.now.catalog * SECTOR;
        let whole = f.end() >= self.end(f);
        let b = match f.around(at, SECTOR) {
            _ if at == 0 => &[],
            Err(Miss::Cut) => &[],
            b => b?,
        };
        if b.is_empty() {
            self.phase = Phase::Rest;
            if at > 0 && whole {
                self.say(&mut out, CATALOG);
            }
            return Ok(out);
        }
        let (all, right) = boot::catalog(b);
        let one = all.get(self.boots as usize).copied();
        let size = match one.map(|b| b.size(f)) {
            Some(Err(Miss::Cut)) => None,
            n => Some(n.transpose()?.unwrap_or(0)),
        };
        if self.boots == 0 {
            self.take(at, SECTOR);
            out.push(Give::Node(Node::area("table", at, SECTOR)));
            if !right {
                self.say(&mut out, CATALOG);
            }
        }
        // Of an image that is cut off, nobody knows how long it would be.
        let one = one.filter(|_| size.is_some() || whole);
        let size = size.unwrap_or(0);
        let Some(b) = one else {
            self.phase = Phase::Rest;
            return Ok(out);
        };
        self.boots += 1;
        let start = b.at * SECTOR;
        let file = self.links.get(&self.blocks(start, 1).0).cloned();
        let size = file.as_ref().map_or(size, |(n, _)| *n);
        let size = if whole { size.min(f.end().saturating_sub(start)) } else { size };
        let mut fields = vec![("index", Say::Int(self.boots)), ("platform", Say::Word(b.platform())), ("emulation", Say::Word(b.media()))];
        fields.extend(b.bootable.then_some(("bootable", Say::Yes)));
        if let Some((_, path)) = file {
            fields.push(("file", Say::Text(path)));
        } else if size > 0 {
            let name = alloc::format!("[boot]/{}-{}.img", self.boots, b.platform()).into_bytes();
            let mut value = vec![("name", Say::Text(name)), ("size", Say::Int(size)), ("typeflag", Say::Word("regular"))];
            value.extend(fields);
            out.push(Give::Node(Node { data: Some(vec![Piece::Disk(start, size)]), ..Node::entry(value) }));
            self.take(start, size);
            return Ok(out);
        }
        let mut node = Node::area("boot", start, size);
        node.value.extend(fields);
        out.push(Give::Node(node));
        Ok(out)
    }

    /// Everything that is no file.
    fn rest(&mut self, f: &File) -> Vec<Give> {
        self.phase = Phase::Done;
        let end = self.end(f);
        if f.end() < end {
            return vec![Give::Error(ErrorCode::Truncated, Iso::CUT)];
        }
        let mut out = vec![Give::Node(Node::area("boot", 0, AREA * SECTOR))];
        for s in self.sets.clone() {
            let tables = [((s.start + AREA) * SECTOR, s.count * SECTOR), (s.paths[1] * s.block, s.paths[0]), (s.paths[2] * s.block, s.paths[0])];
            for (at, n) in tables {
                let (first, count) = self.blocks(at, n);
                if at > 0 && n > 0 && at + n <= f.end() && !self.taken.has(first, count) {
                    out.push(Give::Node(Node::area("table", at, n)));
                    self.taken.all(first, count);
                }
            }
        }
        let first = AREA * SECTOR / self.now.block;
        out.extend(free_areas(&self.taken, first..(end / self.now.block).max(first), AREA * SECTOR, self.now.block));
        // An image that was added behind the volume is no slack.
        let slack = self.blocks(end, f.end().saturating_sub(end));
        for (at, n) in self.taken.free(slack.0, slack.0 + slack.1).take(FREE) {
            let at = at * self.now.block;
            out.push(Give::Node(Node::area("slack", at, (n * self.now.block).min(f.end() - at))));
        }
        out
    }
}

/// The number in [`Volume::VIEWS`].
const PLAIN: usize = 0;

impl Volume for Iso {
    const ID: &'static str = "iso9660";
    const MESSAGES: &'static [&'static str] = &[NO_SET, NO_VIEW, NO_END, BOTH, CUT_DIR, NO_DIR, RECORD, SYSTEM, CHILD, PARTS, OUTSIDE, ZISOFS, CATALOG];
    const CUT: &'static str = "the disk ends before the file system does";
    const CODECS: &'static [(&'static str, &'static str)] = &[("deflate", "zlib")];
    const PACKED: &'static str = "zisofs";
    const VIEWS: &'static [&'static str] = &["plain", "joliet"];

    fn new() -> Self {
        Iso::default()
    }

    fn view(&mut self, i: usize) {
        self.asked = Some(i);
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        match self.phase {
            Phase::Sessions => return self.sessions(f).map(|()| Some(Vec::new())),
            Phase::Choose => return self.choose(f).map(Some),
            Phase::Boot => return self.boot(f).map(Some),
            Phase::Rest => return Ok(Some(self.rest(f))),
            Phase::Done => return Ok(None),
            Phase::Trees => {}
        }
        let Some(v) = self.view else { return self.open(f).map(|()| Some(Vec::new())) };
        let Some(dir) = self.dir.clone() else {
            match self.dirs.take() {
                Some(d) => {
                    (self.dir, self.pos, self.over) = (Some(d), 0, false);
                    self.size = self.sizes.pop_front().unwrap_or(0);
                }
                None => (self.view, self.main) = (None, false),
            }
            return Ok(Some(Vec::new()));
        };
        if !self.found.is_empty() || self.over && self.parts.is_some() {
            return self.entry(f, &dir, v).map(Some);
        }
        if self.over {
            self.dir = None;
            return Ok(Some(Vec::new()));
        }
        self.block(f, &dir, self.sets[v.set].block).map(Some)
    }

    fn save(&self, to: &mut Saver) {
        let phase = PHASES.iter().position(|p| *p == self.phase).unwrap_or(0) as u64;
        let flag = |b: bool| u64::from(b);
        to.ints(&[
            phase, flag(self.copied), flag(self.main), self.said, self.size, self.pos, flag(self.over), self.others, self.boots, self.sets.len() as u64, self.found.len() as u64,
            self.links.len() as u64, flag(self.dir.is_some()), flag(self.parts.is_some()), flag(self.view.is_some()),
        ]);
        self.sets.iter().for_each(|s| to.ints(&s.numbers()));
        if self.now.block != 0 {
            to.ints(&self.now.numbers());
        } else {
            to.ints(&[]);
        }
        to.ints(&self.view.iter().chain(&self.views).flat_map(|v| [v.set as u64, flag(v.earlier), v.kind as u64, v.rock.map_or(0, |r| r as u64 + 1)]).collect::<Vec<_>>());
        self.dirs.save(to);
        to.ints(&self.sizes.iter().copied().collect::<Vec<_>>());
        self.found.iter().for_each(|x| to.bytes(x));
        for (at, (n, path)) in &self.links {
            to.int(*at);
            to.int(*n);
            to.bytes(path);
        }
        self.taken.save(to);
        if let Some(d) = &self.dir {
            d.save(to);
        }
        if let Some(p) = &self.parts {
            to.bytes(&p.first);
            to.pieces(&p.pieces);
            to.int(p.size);
        }
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [phase, copied, main, said, size, pos, over, others, boots, sets, found, links, dir, parts, view] = from.ints()?[..] else { return None };
        let mut s = Iso { phase: *PHASES.get(phase as usize)?, copied: copied != 0, main: main != 0, said, size, pos, over: over != 0, others, boots, ..Iso::default() };
        for _ in 0..sets {
            s.sets.push(Set::load(&from.ints()?)?);
        }
        let now = from.ints()?;
        if !now.is_empty() {
            s.now = Set::load(&now)?;
        } else if phase > 1 {
            return None;
        }
        for c in from.ints()?.chunks_exact(4) {
            let v = View { set: c[0] as usize, earlier: c[1] != 0, kind: c[2] as usize, rock: (c[3] as usize).checked_sub(1) };
            if v.set >= s.sets.len() || v.kind > ENHANCED {
                return None;
            }
            s.views.push_back(v);
        }
        if view != 0 {
            s.view = s.views.pop_front();
        }
        s.dirs = Dirs::load(from)?;
        s.sizes = from.ints()?.into();
        let whole = |b: Vec<u8>| b.first().is_some_and(|_| Record::at(&b).is_some_and(|r| r.0.len() == b.len())).then_some(b);
        for _ in 0..found {
            s.found.push_back(whole(from.bytes()?)?);
        }
        for _ in 0..links {
            s.links.insert(from.int()?, (from.int()?, from.bytes()?));
        }
        s.taken = Taken::load(from)?;
        if dir != 0 {
            s.dir = Some(Dir::load(from)?);
        }
        if parts != 0 {
            s.parts = Some(Parts { first: whole(from.bytes()?)?, pieces: from.pieces()?, size: from.int()? });
        }
        Some(s)
    }
}
