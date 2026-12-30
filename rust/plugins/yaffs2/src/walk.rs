//! All pages first, and then one directory after the other, with what the newest pages say.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

use crate::tags::*;

const WINDOW: u64 = 1 << 20;
/// Pages that are remembered.
const RECORDS: u64 = 1 << 21;
/// So many pages in a row that belong to nothing end the file system.
const JUNK: u64 = 256;
/// Pages of an erase block, as nearly all chips have them.
const BLOCK: u64 = 64;

const NONE: &str = "no size of a page fits, so nobody knows where the headers of the files are";
const NO_SPARE: &str = "the spare bytes of the pages are missing, so nobody knows which bytes belong to which file";
const DAMAGED: &str = "some pages have damaged tags, and what is in them is missing, or older";
const MANY: &str = "there are more pages than are remembered";

/// The newest header of a file: when it was written, and where.
#[derive(Clone, Debug)]
struct Head {
    order: u64,
    /// Of the first version: the number of the copy, in 2 bits.
    copy: u32,
    at: u64,
    h: Header,
}

#[derive(Default, Debug)]
struct Object {
    new: Option<Head>,
    /// The newest one from before it was deleted.
    live: Option<Head>,
    /// When it was made shorter, and to how much.
    cuts: Vec<(u64, u64)>,
}

/// A page with bytes of a file.
#[derive(Clone, Copy, Debug)]
struct Data {
    order: u64,
    copy: u32,
    page: u64,
    length: u32,
}

/// Is what was written as `new` newer than `old`? The first version has no numbers that count up, only those of copies.
fn newer(old: (u64, u32), new: (u64, u32), first: bool) -> bool {
    match new.1.wrapping_sub(old.1) & 3 {
        1 if first => true,
        3 if first => false,
        _ => new.0 >= old.0,
    }
}

/// What comes next in a directory.
type Next = (u32, bool);

#[derive(Default)]
pub struct Yaffs {
    begun: bool,
    listed: bool,
    shape: Shape,
    /// The next page, the end of the last good one, and the pages behind it that belong to nothing.
    at: u64,
    end: u64,
    junk: u64,
    pages: u64,
    damaged: u64,
    bad: u64,
    cut: bool,
    objects: BTreeMap<u32, Object>,
    /// Of a file, by the number of the piece.
    pieces: BTreeMap<(u32, u32), Data>,
    names: BTreeMap<(u32, Vec<u8>, u32), bool>,
    links: BTreeMap<u32, Vec<u8>>,
    dirs: Dirs,
    dir: Option<Dir>,
    found: VecDeque<Next>,
    /// Without spare bytes: the headers, in their order.
    loose: Vec<u64>,
}

impl Yaffs {
    fn head(&mut self, t: &Tags, order: u64, at: u64, h: Header) {
        let (gone, first) = (GONE.contains(&h.parent), self.shape.old());
        let o = self.objects.entry(t.object).or_default();
        if (h.shrinks || gone) && !first {
            o.cuts.push((order, if gone { 0 } else { h.size }));
        }
        let copy = if first { t.order } else { 0 };
        let head = Head { order, copy, at, h };
        let after = |l: &Head| newer((l.order, l.copy), (order, copy), first);
        if !gone && o.live.as_ref().is_none_or(after) {
            o.live = Some(head.clone());
        }
        if o.new.as_ref().is_none_or(after) {
            o.new = Some(head);
        }
    }

    /// Pages from `b`, which is at the page `self.at`.
    fn scan(&mut self, b: &[u8]) {
        let s = self.shape;
        for b in b.chunks_exact(s.step() as usize) {
            let (data, spare) = b.split_at(s.page as usize);
            let (page, at) = (self.at, self.at * s.step());
            self.at += 1;
            if s.spare == 0 {
                if alone(data, s.order).is_some() {
                    self.loose.push(at);
                    self.pages += 1;
                }
                (self.end, self.junk) = (self.at, 0);
                continue;
            }
            match tags(spare, &s) {
                Page::Empty => {
                    // The rest of the erase block belongs to it.
                    if self.junk == 0 && page < self.end.next_multiple_of(BLOCK) {
                        self.end = self.at;
                    }
                    continue;
                }
                Page::Other => {}
                Page::Bad => {
                    self.junk += 1;
                    self.bad += 1;
                    if self.junk >= JUNK {
                        return;
                    }
                    continue;
                }
                Page::Of(t) => {
                    let header = if t.piece == 0 { Header::parse(data, s.order) } else { None };
                    if t.piece == 0 && header.is_none() {
                        self.damaged += 1;
                        continue;
                    }
                    self.pages += 1;
                    let order = if s.old() { page } else { u64::from(t.order) << 32 | page };
                    if let Some(h) = header {
                        self.head(&t, order, at, h);
                    } else {
                        let new = Data { order, copy: if s.old() { t.order } else { 0 }, page, length: t.length };
                        let e = self.pieces.entry((t.object, t.piece)).or_insert(new);
                        if newer((e.order, e.copy), (order, new.copy), s.old()) {
                            *e = new;
                        }
                    }
                }
            }
            // What was damaged lies between good pages.
            self.damaged += core::mem::take(&mut self.bad);
            (self.end, self.junk) = (self.at, 0);
        }
    }

    fn list(&mut self) {
        // A file whose name another one took is gone.
        let taken: Vec<(u32, u64)> = self.objects.values().filter_map(|o| o.new.as_ref()).filter(|n| n.h.replaces > 0).map(|n| (n.h.replaces, n.order)).collect();
        for (number, order) in taken {
            if let Some(o) = self.objects.get_mut(&number)
                && let Some(n) = o.new.as_mut().filter(|n| n.order < order)
            {
                (n.h.parent, n.order) = (GONE[0], order);
            }
        }
        for (number, o) in &self.objects {
            let (Some(new), Some(live)) = (&o.new, &o.live) else { continue };
            if *number != ROOT {
                self.names.insert((live.h.parent, live.h.name.clone(), *number), GONE.contains(&new.h.parent));
            }
        }
        self.dirs = Dirs::root(ROOT.into());
        self.listed = true;
    }

    fn pieces(&self, number: u32) -> impl Iterator<Item = (u64, &Data)> {
        self.pieces.range((number, 1)..=(number, u32::MAX)).map(|((_, n), d)| (u64::from(n - 1) * self.shape.page, d))
    }

    /// The bytes of a file as they were at the time `until`, and whether all of them are there.
    fn bytes(&self, number: u32, size: u64, until: u64) -> (Vec<Piece>, bool) {
        let s = &self.shape;
        let cuts: &[(u64, u64)] = self.objects.get(&number).map_or(&[], |o| &o.cuts);
        let (mut out, mut length, mut whole): (Vec<Piece>, u64, bool) = (Vec::new(), 0, true);
        for (from, d) in self.pieces(number) {
            if from >= size {
                break;
            }
            // It was cut off after it was written.
            if cuts.iter().any(|(when, to)| *when > d.order && *when <= until && *to <= from) {
                continue;
            }
            if from > length {
                // The rest of a page that wasn't full is no page that is missing.
                whole &= from == length.next_multiple_of(s.page);
                add_piece(&mut out, Piece::Zeros(from - length));
            }
            let (at, n) = (d.page * s.step(), u64::from(d.length).min(size - from));
            length = from + n;
            match out.last_mut() {
                Some(Piece::Rows(r)) if r.length % r.take == 0 && r.at + r.length / r.take * r.step == at => r.length += n,
                _ => out.push(Piece::Rows(Rows { at, step: s.step(), take: s.page, length: n })),
            }
        }
        whole &= length.next_multiple_of(s.page) >= size;
        add_piece(&mut out, Piece::Zeros(size.saturating_sub(length)));
        (out, whole)
    }

    fn value(&self, b: &[u8], path: Vec<u8>, head: &Header, size: u64) -> Fields {
        let o = self.shape.order;
        let mut v: Fields = vec![("name", Say::Text(path))];
        if head.kind == Kind::File {
            v.push(("size", Say::Int(size)));
        }
        let mode = o.n32(b, 268);
        if !matches!(head.kind, Kind::Hard(_)) {
            v.extend([("mode", mode & 0o7777), ("uid", o.n32(b, 272)), ("gid", o.n32(b, 276)), ("mtime", o.n32(b, 284)), ("atime", o.n32(b, 280)), ("ctime", o.n32(b, 288))].map(|(k, n)| (k, Say::Int(n.into()))));
        }
        let word = match (head.kind, mode >> 12) {
            (Kind::File, _) => "regular",
            (Kind::Link, _) => "symlink",
            (Kind::Folder, _) => "directory",
            (Kind::Hard(_), _) => "hardlink",
            (_, 1) => "fifo",
            (_, 2) => "chardev",
            (_, 6) => "blockdev",
            (_, 12) => "socket",
            _ => "other",
        };
        v.push(("typeflag", Say::Word(word)));
        if word == "chardev" || word == "blockdev" {
            let d = o.n32(b, 460);
            // Older kernels have 8 bits for each, and newer ones leave these where they were.
            v.push(("rdev", Say::Ints(vec![u64::from(d >> 8 & 0xfff), u64::from(d & 0xff | d >> 12 & 0xfff00)])));
        }
        if head.kind == Kind::Link {
            v.push(("linkname", Say::Text(b[300..460].split(|c| *c == 0).next().unwrap_or(&[]).to_vec())));
        }
        v
    }

    fn entry(&mut self, f: &File, dir: &Dir) -> Result<Vec<Give>, Miss> {
        let Some(&(number, gone)) = self.found.front() else { return Ok(Vec::new()) };
        // Those of the next names are asked for as well.
        for (n, _) in self.found.iter().take(32) {
            if let Some(l) = self.objects.get(n).and_then(|o| o.live.as_ref()) {
                let _ = f.get(l.at, HEADER);
            }
        }
        let Some(live) = self.objects.get(&number).and_then(|o| o.live.clone()) else {
            self.found.pop_front();
            return Ok(Vec::new());
        };
        let b = f.get(live.at, HEADER)?;
        // What was written after the header can be longer.
        let last = self.pieces(number).filter(|(_, d)| !gone && !self.shape.old() && d.order > live.order).map(|(from, d)| from + u64::from(d.length));
        let end = last.max().unwrap_or(0);
        let size = live.h.size.max(end);
        let (path, wrong) = dir.join(&live.h.name);
        let mut value = self.value(b, path.clone(), &live.h, size);
        value.insert(value.len() - usize::from(live.h.kind == Kind::Link), ("inode", Say::Int(number.into())));
        let mut node = Node::entry(value);
        if let Some((code, message)) = wrong {
            node.error(code, message);
        }
        if let Kind::Hard(to) = live.h.kind {
            let target = self.links.get(&to).cloned().or_else(|| self.path(to)).unwrap_or_default();
            node.value.extend([("linkname", Say::Text(target.clone())), ("link", Say::Word("hard")), ("target", Say::Text(target))]);
        }
        if live.h.kind == Kind::File {
            let (pieces, whole) = self.bytes(number, size, if gone { live.order } else { u64::MAX });
            // Of a deleted one, a page that is missing is no hole: it was erased.
            node.data = (whole || !gone).then_some(pieces);
        }
        if gone {
            node.list = Some("deleted");
        } else if live.h.kind == Kind::Folder {
            let own = node.error.take();
            self.dirs.found(dir, path.clone(), number.into(), &mut node);
            node.error = own.or(node.error);
        } else {
            self.links.insert(number, path);
        }
        self.found.pop_front();
        Ok(vec![Give::Node(node)])
    }

    /// The path of a file that was not shown yet.
    fn path(&self, mut number: u32) -> Option<Vec<u8>> {
        let mut out: Vec<Vec<u8>> = Vec::new();
        while number != ROOT {
            let h = &self.objects.get(&number)?.new.as_ref()?.h;
            if GONE.contains(&h.parent) || out.len() > 64 {
                return None;
            }
            out.insert(0, h.name.clone());
            number = h.parent;
        }
        Some(out.join(&b'/'))
    }

    /// The headers of a file system without spare bytes.
    fn loose(&mut self, f: &File) -> Result<Vec<Give>, Miss> {
        let n = self.loose.len().min(64);
        let mut out = Vec::new();
        for at in &self.loose[..n] {
            let _ = f.get(*at, HEADER);
        }
        for at in &self.loose[..n] {
            let b = f.get(*at, HEADER)?;
            let Some(h) = alone(b, self.shape.order).filter(|h| !h.name.is_empty()) else { continue };
            let mut value = self.value(b, h.name.clone(), &h, h.size);
            value.push(("parent", Say::Int(h.parent.into())));
            out.push(Give::Node(Node::entry(value)));
        }
        self.loose.drain(..n);
        Ok(out)
    }
}

impl Volume for Yaffs {
    const ID: &'static str = "yaffs2";
    const MESSAGES: &'static [&'static str] = &[NONE, NO_SPARE, DAMAGED, MANY];
    const CUT: &'static str = "the dump ends inside of a page";
    const PACKED: &'static str = "pages";

    fn new() -> Self {
        Yaffs::default()
    }

    fn used(&self, whole: u64) -> u64 {
        (self.end * self.shape.step()).min(whole)
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        if !self.begun {
            let Some(s) = shape(f)? else { return bad(NONE) };
            (self.shape, self.begun, self.cut) = (s, true, !f.end().is_multiple_of(s.step()));
            let mut out: Vec<_> = [("variant", if s.old() { "yaffs1" } else { "yaffs2" }), ("byte_order", if s.order.big { "big" } else { "little" })].map(|(k, w)| Give::Set(k, Say::Word(w))).into();
            out.extend([("page_size", s.page), ("spare_size", s.spare)].map(|(k, n)| Give::Set(k, Say::Int(n))));
            if s.spare > 0 && !s.old() {
                out.push(Give::Set("tags", Say::Int(s.tags)));
            }
            return Ok(Some(out));
        }
        let step = self.shape.step();
        if !self.listed {
            if (self.at + 1) * step <= f.end() && self.junk < JUNK && self.pages < RECORDS {
                let b = f.up_to(self.at * step, WINDOW / step * step)?;
                self.scan(b);
                return Ok(Some(Vec::new()));
            }
            let mut out = vec![Give::Set("pages", Say::Int(self.pages)), Give::Set("damaged", Say::Int(self.damaged))];
            if self.pages >= RECORDS {
                out.push(Give::Error(ErrorCode::Limit, MANY));
            }
            if self.cut && self.at == self.end {
                out.push(Give::Error(ErrorCode::Truncated, Self::CUT));
            }
            if self.shape.spare == 0 {
                out.push(Give::Error(ErrorCode::Unsupported, NO_SPARE));
            }
            if self.damaged > 0 {
                out.push(Give::Error(ErrorCode::Malformed, DAMAGED));
            }
            self.list();
            return Ok(Some(out));
        }
        if !self.loose.is_empty() {
            return Ok(Some(self.loose(f)?));
        }
        if let Some(dir) = self.dir.clone() {
            if !self.found.is_empty() {
                return Ok(Some(self.entry(f, &dir)?));
            }
            self.dir = None;
        }
        let Some(dir) = self.dirs.take() else { return Ok(None) };
        let id = dir.id as u32;
        self.found = self.names.range((id, Vec::new(), 0)..).take_while(|((p, ..), _)| *p == id).map(|((_, _, n), gone)| (*n, *gone)).collect();
        self.dir = Some(dir);
        Ok(Some(Vec::new()))
    }

    fn save(&self, to: &mut Saver) {
        let s = &self.shape;
        to.ints(&[self.begun.into(), self.listed.into(), self.dir.is_some().into(), s.page, s.spare, s.tags, s.order.big.into()]);
        to.ints(&[self.at, self.end, self.junk, self.pages, self.damaged, self.bad, self.cut.into()]);
        to.int(self.objects.len() as u64);
        for (n, o) in &self.objects {
            to.ints(&[(*n).into(), o.new.is_some().into(), o.live.is_some().into()]);
            for h in [&o.new, &o.live].into_iter().flatten() {
                let (kind, link) = match h.h.kind {
                    Kind::File => (1, 0),
                    Kind::Link => (2, 0),
                    Kind::Folder => (3, 0),
                    Kind::Hard(n) => (4, n.into()),
                    Kind::Special => (5, 0),
                };
                to.ints(&[h.order, h.copy.into(), h.at, kind, link, h.h.parent.into(), h.h.size, h.h.shrinks.into(), h.h.replaces.into()]);
                to.bytes(&h.h.name);
            }
            to.ints(&o.cuts.iter().flat_map(|(a, b)| [*a, *b]).collect::<Vec<_>>());
        }
        to.ints(&self.pieces.iter().flat_map(|((a, b), d)| [(*a).into(), (*b).into(), d.order, d.copy.into(), d.page, d.length.into()]).collect::<Vec<_>>());
        to.int(self.names.len() as u64);
        for ((parent, name, n), gone) in &self.names {
            to.ints(&[(*parent).into(), (*n).into(), (*gone).into()]);
            to.bytes(name);
        }
        to.int(self.links.len() as u64);
        for (n, path) in &self.links {
            to.int((*n).into());
            to.bytes(path);
        }
        self.dirs.save(to);
        self.dir.iter().for_each(|d| d.save(to));
        to.ints(&self.found.iter().flat_map(|(n, g)| [(*n).into(), (*g).into()]).collect::<Vec<_>>());
        to.ints(&self.loose);
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [begun, listed, dir, page, spare, tags, big] = from.ints()?[..] else { return None };
        let [at, end, junk, pages, damaged, bad, cut] = from.ints()?[..] else { return None };
        if begun != 0 && (page < HEADER || page > 1 << 16 || spare > 1 << 12 || spare > 0 && tags + 16 > spare) {
            return None;
        }
        let shape = Shape { page, spare, tags, order: Order { big: big != 0 } };
        let mut s = Yaffs { begun: begun != 0, listed: listed != 0, shape, at, end, junk, pages, damaged, bad, cut: cut != 0, ..Yaffs::default() };
        for _ in 0..from.count(16)? {
            let [n, new, live] = from.ints()?[..] else { return None };
            let mut head = |there: u64| -> Option<Option<Head>> {
                if there == 0 {
                    return Some(None);
                }
                let [order, copy, at, kind, link, parent, size, shrinks, replaces] = from.ints()?[..] else { return None };
                let kind = [Kind::File, Kind::Link, Kind::Folder, Kind::Hard(link as u32), Kind::Special].get((kind as usize).checked_sub(1)?).copied()?;
                Some(Some(Head { order, copy: copy as u32, at, h: Header { kind, parent: parent as u32, name: from.bytes()?, size, shrinks: shrinks != 0, replaces: replaces as u32 } }))
            };
            let (new, live) = (head(new)?, head(live)?);
            let cuts = from.ints()?.chunks_exact(2).map(|c| (c[0], c[1])).collect();
            s.objects.insert(n as u32, Object { new, live, cuts });
        }
        s.pieces = from.ints()?.chunks_exact(6).map(|c| ((c[0] as u32, c[1] as u32), Data { order: c[2], copy: c[3] as u32, page: c[4], length: c[5] as u32 })).collect();
        for _ in 0..from.count(16)? {
            let [parent, n, gone] = from.ints()?[..] else { return None };
            s.names.insert((parent as u32, from.bytes()?, n as u32), gone != 0);
        }
        for _ in 0..from.count(16)? {
            s.links.insert(from.int()? as u32, from.bytes()?);
        }
        s.dirs = Dirs::load(from)?;
        if dir != 0 {
            s.dir = Some(Dir::load(from)?);
        }
        s.found = from.ints()?.chunks_exact(2).map(|c| (c[0] as u32, c[1] != 0)).collect();
        s.loose = from.ints()?;
        Some(s)
    }
}
