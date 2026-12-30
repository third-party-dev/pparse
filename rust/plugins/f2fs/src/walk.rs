//! From the superblock and the checkpoint through the directories to the files, then through the segments for what is free.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Place, Say};
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

use crate::inode::{Inode, footer, names};
use crate::map::{self, Map, Newer, Nodes, places};
use crate::sb::{Cp, LENGTH, MAGIC, PLACE, Sb, n16, superblock, words};

const NO_SB: &str = "there is no superblock of F2FS, and no copy of one";
const COPY: &str = "the first superblock is damaged; its copy was used";
const SB_SUM: &str = "the checksum of the superblock is wrong";
const NO_CP: &str = "both checkpoints are damaged, so nobody knows where the files are";
const CUT_CP: &str = "the disk ends before the checkpoints";
const ONE_CP: &str = "one of the two checkpoints is damaged: if it was the newer one, then what is here is old";
const NO_ROOT: &str = "the root directory is damaged";
const NO_INODE: &str = "there is no such inode";
const CUT_INODE: &str = "the disk ends before its inode";
const INODE_SUM: &str = "the checksum of the inode is wrong";
const SHARED: &str = "another name has the same inode, which has only one";
const DIR: &str = "a block of a directory is damaged";
const CUT_DIR: &str = "the disk ends before the directory does";
const MANY: &str = "the directories are longer than what is read";
const FIELDS: &str = "its attributes are damaged";
const LINK: &str = "the target of the link can't be read";
const INSIDE: &str = "it is said to be in its inode, but is larger than the room there";

/// Damaged blocks of a directory, after which the rest isn't read.
const DAMAGED: u64 = 16;
/// How many times larger than the disk all directories may be.
const LARGER: u64 = 16;
/// Files with several names that are remembered, and names that were written after the checkpoint.
const LINKS: usize = 1 << 20;
/// Nodes after the checkpoint: those that one call reads, and all of them.
const TURN: u64 = 64;
const NODES: u64 = 1 << 20;
/// Segments that one call looks at.
const SEGMENTS: u64 = 256;
const PER_SEGMENT: u64 = 512;
/// The longest target of a link.
const TARGET: u64 = 4096;
const FSYNC: u64 = 2;
const DENTRY: u64 = 4;

#[derive(Default)]
pub struct F2fs {
    sb: Option<Sb>,
    cp: Cp,
    ended: bool,
    /// The next node after the checkpoint, or 0, and how many there were.
    next: u64,
    count: u64,
    newer: Newer,
    /// The names that came with them: of an inode, in which directory; then for each directory.
    named: BTreeMap<u64, (u64, Vec<u8>)>,
    /// Blocks of the files that were written then.
    seen: Taken,
    dirs: Dirs,
    dir: Option<Dir>,
    /// Its blocks are known, and it is encrypted.
    open: bool,
    secret: bool,
    /// Which of its pieces comes next, the place in it, its damaged blocks, and the bytes of all directories so far.
    piece: u64,
    pos: u64,
    damaged: u64,
    names: u64,
    pieces: Vec<Piece>,
    found: VecDeque<(u64, Vec<u8>)>,
    map: Option<Map>,
    links: BTreeMap<u64, Vec<u8>>,
    /// Files with one name that were given.
    files: Taken,
    /// The next segment, and what is free: the first runs, how many there are, their blocks, and the end of the last one.
    segment: u64,
    free: Vec<u64>,
    runs: u64,
    sum: u64,
    last: u64,
}

/// `None` for what isn't there.
fn there<T>(x: Result<T, Miss>) -> Result<Option<T>, Miss> {
    match x {
        Err(Miss::Cut) => Ok(None),
        x => x.map(Some),
    }
}

impl F2fs {
    fn start(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let Some((sb, first)) = superblock(f)? else {
            let b = f.up_to(PLACE, LENGTH)?;
            return if (b.len() as u64) < LENGTH && b.starts_with(MAGIC) { Err(Miss::Cut.into()) } else { bad(NO_SB) };
        };
        let b = &sb.raw;
        let mut out = Vec::new();
        let label = b[124..1148].chunks_exact(2).map(|c| n16(c, 0) as u16).take_while(|c| *c != 0).collect::<Vec<_>>();
        out.extend((!label.is_empty()).then(|| Give::Set("label", Say::Text(pparse_sdk::fs::utf16(&label)))));
        let hex = |r: core::ops::Range<usize>| b[r].iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().concat();
        let uuid = [hex(108..112), hex(112..114), hex(114..116), hex(116..118), hex(118..124)].join("-");
        out.push(Give::Set("uuid", Say::Text(uuid.into_bytes())));
        out.extend([("block_size", sb.block()), ("size", sb.blocks() << sb.bits)].map(|(k, n)| Give::Set(k, Say::Int(n))));
        out.push(Give::Set("features", Say::Texts(words(sb.feature()))));
        let devices = sb.devices();
        if !devices.is_empty() {
            let one = |(name, blocks): (Vec<u8>, u64)| Say::Map(vec![(b"name".to_vec(), Say::Text(name)), (b"size".to_vec(), Say::Int(blocks << sb.bits))]);
            out.push(Give::Set("devices", Say::All(devices.into_iter().map(one).collect())));
        }
        if !first {
            out.push(Give::Error(ErrorCode::Malformed, COPY));
        } else if !sb.right() {
            out.push(Give::Error(ErrorCode::Malformed, SB_SUM));
        }
        match Cp::newest(f, &sb)? {
            Some((cp, damaged)) => {
                out.push(Give::Set("state", Say::Word(if cp.clean() { "clean" } else { "dirty" })));
                if damaged {
                    out.push(Give::Error(ErrorCode::Malformed, ONE_CP));
                }
                self.next = cp.next;
                self.dirs = Dirs::root(sb.root());
                self.cp = cp;
            }
            None => {
                self.ended = true;
                let cut = f.end() < (sb.cp() + (2 << sb.seg)) << sb.bits;
                out.push(if cut { Give::Error(ErrorCode::Truncated, CUT_CP) } else { Give::Error(ErrorCode::Malformed, NO_CP) });
            }
        }
        self.sb = Some(sb);
        Ok(out)
    }

    /// Nodes that were written after the checkpoint, for programs that wanted to be sure of a file. Each one leads to the next.
    fn replay(&mut self, f: &File, sb: &Sb) -> Result<Vec<Give>, Miss> {
        for _ in 0..TURN {
            if self.next == 0 {
                break;
            }
            let block = self.next;
            let b = if sb.is_main(block) && self.count < NODES { there(f.near(block << sb.bits, sb.block(), 16 << sb.bits))? } else { None };
            let Some(b) = b.filter(|b| self.cp.is_newer(footer(b).version)) else {
                self.next = 0;
                break;
            };
            let e = footer(b);
            if e.flag & FSYNC != 0 {
                self.newer.insert((e.inode, e.flag >> 3), block);
                if let Some(i) = Inode::new(b, block << sb.bits, e.inode).filter(|_| e.flag & DENTRY != 0 && self.named.len() < LINKS) {
                    self.named.insert(e.inode, (i.parent(), i.name().to_vec()));
                }
            }
            (self.next, self.count) = (e.next, self.count + 1);
        }
        let done = self.next == 0 && !self.newer.is_empty();
        Ok(done.then_some(Give::Set("journal", Say::Word("replayed"))).into_iter().collect())
    }

    fn nodes<'a>(&'a self, f: &'a File<'a>, sb: &'a Sb) -> Nodes<'a> {
        Nodes { f, sb, cp: &self.cp, newer: &self.newer }
    }

    /// Follow the map of a file; true if all of it is known.
    fn follow(&mut self, f: &File, sb: &Sb, number: u64, size: u64) -> Result<bool, Miss> {
        let mut m = self.map.take().filter(|m| m.inode == number);
        let mut seen = core::mem::take(&mut self.seen);
        let n = self.nodes(f, sb);
        let r = n.inode(number).and_then(|i| match i {
            Some(i) => m.get_or_insert_with(|| Map::new(&i, sb, size)).follow(&n, &i, &mut seen),
            None => Ok(true),
        });
        (self.map, self.seen) = (m, seen);
        r
    }

    /// Where the names of the directory are.
    fn open(&mut self, f: &File, sb: &Sb, dir: &Dir) -> Result<Vec<Give>, Miss> {
        let root = dir.path.is_empty();
        let n = self.nodes(f, sb);
        let (code, message) = if root { (ErrorCode::Malformed, NO_ROOT) } else { (ErrorCode::Malformed, DIR) };
        let i = match n.inode(dir.id) {
            Err(Miss::Cut) => Err((ErrorCode::Truncated, CUT_INODE)),
            i => i?.filter(|i| i.is(4)).ok_or((code, message)),
        };
        let i = match i {
            Ok(i) => i,
            Err((code, message)) => {
                self.dir = None;
                return Ok(vec![Give::Error(code, message)]);
            }
        };
        let (secret, size, mut out) = (i.encrypted(), i.size().max(n.grown(&i)?), Vec::new());
        if i.is_inline() {
            let (at, room) = i.inside(sb);
            let (all, right) = names(i.b.get(at..at + room).unwrap_or(&[]));
            self.add(dir, all);
            out.extend((!right).then_some(Give::Error(ErrorCode::Malformed, DIR)));
        } else {
            if !self.follow(f, sb, dir.id, size)? {
                return Ok(Vec::new());
            }
            let m = self.map.take().unwrap_or_default();
            self.pieces = m.pieces;
            out.extend(m.fault.map(|(code, message)| Give::Error(code, message)));
        }
        (self.open, self.secret) = (true, secret);
        Ok(out)
    }

    /// Names of a directory. One that was written after the checkpoint takes the place of an older one.
    fn add(&mut self, dir: &Dir, all: Vec<(u64, Vec<u8>)>) {
        for (number, name) in all {
            let other = self.named.iter().find(|(_, (d, n))| *d == dir.id && *n == name).map(|(i, _)| *i);
            if other.is_none_or(|i| i == number) {
                if other.is_some() {
                    self.named.remove(&number);
                }
                self.found.push_back((number, name));
            }
        }
    }

    /// The next block with names.
    fn block(&mut self, f: &File, sb: &Sb, dir: &Dir) -> Result<Vec<Give>, Miss> {
        let Some(p) = self.pieces.get(self.piece as usize).copied() else {
            // The names that are only in newer nodes.
            let own = self.named.iter().filter(|(_, (d, _))| *d == dir.id).map(|(i, (_, n))| (*i, n.clone())).collect::<Vec<_>>();
            own.iter().for_each(|(i, _)| drop(self.named.remove(i)));
            if own.is_empty() {
                self.dir = None;
            }
            self.found.extend(own);
            return Ok(Vec::new());
        };
        let Piece::Disk(at, length) = p else {
            (self.piece, self.pos) = (self.piece + 1, 0);
            return Ok(Vec::new());
        };
        let b = there(f.near(at + self.pos, sb.block(), (length - self.pos).min(64 << sb.bits)))?;
        let cut = b.is_none();
        let (all, right) = b.map_or((Vec::new(), true), names);
        self.pos += sb.block();
        self.names += sb.block();
        if self.pos >= length {
            (self.piece, self.pos) = (self.piece + 1, 0);
        }
        self.add(dir, all);
        self.damaged += u64::from(!right);
        let many = self.names > f.end().max(1 << 20).saturating_mul(LARGER);
        if cut || many || self.damaged >= DAMAGED {
            self.piece = self.pieces.len() as u64;
        }
        Ok(if cut {
            vec![Give::Error(ErrorCode::Truncated, CUT_DIR)]
        } else if many {
            vec![Give::Error(ErrorCode::Limit, MANY)]
        } else if !right && self.damaged == 1 {
            vec![Give::Error(ErrorCode::Malformed, DIR)]
        } else {
            Vec::new()
        })
    }

    /// The name at the front of `found`. Nothing comes of it as long as the map of its blocks is followed.
    fn entry(&mut self, f: &File, sb: &Sb, dir: &Dir, s: &Sources) -> Result<Vec<Give>, Miss> {
        let Some((number, name)) = self.found.front().cloned() else { return Ok(Vec::new()) };
        let n = self.nodes(f, sb);
        let (mut code, mut message) = (ErrorCode::Malformed, NO_INODE);
        let i = match n.inode(number) {
            Err(Miss::Cut) => {
                (code, message) = (ErrorCode::Truncated, CUT_INODE);
                None
            }
            Err(m) => {
                // Those of the next names are asked for as well.
                self.found.iter().skip(1).take(64).for_each(|(i, _)| drop(n.inode(*i)));
                return Err(m);
            }
            Ok(i) => i,
        };
        let (path, wrong) = dir.join(&name);
        let Some(i) = i else {
            let mut node = Node::entry(vec![("name", Say::Text(path)), ("typeflag", Say::Word("other")), ("inode", Say::Int(number))]);
            node.error(code, message);
            self.found.pop_front();
            return Ok(vec![Give::Node(node)]);
        };
        let size = i.size().max(n.grown(&i)?);
        // The map changes what the inode was found with.
        let b = i.b.to_vec();
        let i = Inode { b: &b, ..i };
        let first = self.links.get(&number).cloned();
        let shared = first.is_none() && !i.is(4) && self.files.has(number, 1);
        let plain = first.is_none() && !shared && !i.encrypted() && (i.is(8) || i.is(10));
        let device = i.device(sb);
        let mapped = plain && !i.is_inline() && device.is_none();
        if mapped && !self.follow(f, sb, number, size)? {
            return Ok(Vec::new());
        }
        let n = self.nodes(f, sb);
        let (attributes, right) = match there(n.attributes(&i))? {
            Some(None) => i.xattrs(sb, None),
            Some(Some(Some(b))) => i.xattrs(sb, Some(b)),
            _ => (i.xattrs(sb, None).0, false),
        };
        let mut node = Node::entry(i.value(path.clone(), size));
        // An encrypted name can be any bytes.
        if let Some((code, message)) = wrong.filter(|_| !self.secret) {
            node.error(code, message);
        }
        // A damaged map says more, since it costs bytes.
        if let Some((code, message)) = self.map.as_ref().filter(|_| mapped).and_then(|m| m.fault) {
            node.error(code, message);
        }
        let (at, room) = i.inside(sb);
        if plain && i.is_inline() && size > room as u64 {
            node.error(ErrorCode::Malformed, INSIDE);
        }
        if !i.right(sb) {
            node.error(ErrorCode::Malformed, INODE_SUM);
        }
        if !attributes.is_empty() {
            node.value.push(("xattrs", Say::Map(attributes)));
        }
        if !right {
            node.error(ErrorCode::Malformed, FIELDS);
        }
        if shared {
            node.error(ErrorCode::Malformed, SHARED);
        }
        if let Some(first) = first {
            node.value.iter_mut().filter(|(k, _)| *k == "typeflag").for_each(|(_, v)| *v = Say::Word("hardlink"));
            node.value.extend([("linkname", Say::Text(first.clone())), ("link", Say::Word("hard")), ("target", Say::Text(first))]);
        }
        let mut pieces = Vec::new();
        if plain && i.is_inline() {
            add_piece(&mut pieces, Piece::Disk(i.at + at as u64, size.min(room as u64)));
        } else if let Some(p) = device.filter(|_| plain) {
            add_piece(&mut pieces, p);
        } else if let Some(m) = self.map.as_ref().filter(|_| mapped) {
            node.own = if i.is(8) { m.own(&i, sb, size, s)? } else { None };
            pieces = m.pieces.clone();
        }
        cut_pieces(&mut pieces, size);
        if plain && i.is(10) {
            let target = match pieces[..] {
                [Piece::Disk(at, n)] if n == size && n <= TARGET => there(f.get(at, n))?.map(<[u8]>::to_vec),
                _ => None,
            };
            match target {
                Some(t) => node.value.push(("linkname", Say::Text(t))),
                None => node.error(ErrorCode::Malformed, LINK),
            }
        } else if plain && node.own.is_none() {
            node.data = Some(pieces);
        }
        let (links, is_dir) = (i.links(), i.is(4));
        if is_dir {
            // An error of its inode is no reason not to read it.
            let own = node.error.take();
            self.dirs.found(dir, path.clone(), number, &mut node);
            node.error = own.or(node.error);
        } else if links > 1 && self.links.len() < LINKS {
            self.links.entry(number).or_insert(path);
        } else {
            self.files.add(number, 1);
        }
        self.map = None;
        self.found.pop_front();
        Ok(vec![Give::Node(node)])
    }

    /// Blocks that nobody uses, one run after another.
    fn run(&mut self, from: u64, count: u64) {
        if self.runs > 0 && from == self.last {
            if self.runs as usize <= FREE {
                self.free.last_mut().into_iter().for_each(|n| *n += count);
            }
        } else {
            self.runs += 1;
            if self.runs as usize <= FREE {
                self.free.extend([from, count]);
            }
        }
        self.sum += count;
        self.last = from + count;
    }

    /// Everything that is no file.
    fn rest(&mut self, f: &File, sb: &Sb) -> Result<Vec<Give>, Miss> {
        if f.end() < sb.size() {
            self.ended = true;
            return Ok(vec![Give::Error(ErrorCode::Truncated, Self::CUT)]);
        }
        for _ in 0..SEGMENTS {
            if self.segment >= sb.segments() {
                break;
            }
            let map: [u8; 64] = self.cp.segment(f, sb, self.segment)?.try_into().unwrap_or([0xff; 64]);
            let first = sb.main() + self.segment * PER_SEGMENT;
            let fresh = self.seen.free(first, first + PER_SEGMENT).map(|(_, n)| n).sum::<u64>() == PER_SEGMENT;
            if map == [0; 64] && fresh {
                self.run(first, PER_SEGMENT);
            } else if map != [0xff; 64] {
                for i in 0..PER_SEGMENT {
                    if !Cp::uses(&map, i) && (fresh || !self.seen.has(first + i, 1)) {
                        self.run(first + i, 1);
                    }
                }
            }
            self.segment += 1;
        }
        if self.segment < sb.segments() {
            return Ok(Vec::new());
        }
        self.ended = true;
        let area = |w, at: u64, n: u64| Give::Node(Node::area(w, at, n));
        let mut out = vec![area("boot", 0, PLACE), area("table", PLACE, (sb.main() << sb.bits) - PLACE)];
        out.extend(self.free.chunks_exact(2).map(|c| area("free", c[0] << sb.bits, c[1] << sb.bits)));
        let end = if sb.devices().is_empty() { sb.size() } else { (sb.blocks() << sb.bits).min(f.end()) };
        if f.end() > end {
            out.push(area("slack", end, f.end() - end));
        }
        out.extend([("free_areas", self.runs), ("free", self.sum << sb.bits)].map(|(k, n)| Give::Set(k, Say::Int(n))));
        Ok(out)
    }

    fn go(&mut self, f: &File, sb: &Sb, s: &Sources) -> Result<Vec<Give>, Miss> {
        if self.next != 0 {
            return self.replay(f, sb);
        }
        if let Some(dir) = self.dir.clone() {
            return if !self.found.is_empty() {
                self.entry(f, sb, &dir, s)
            } else if self.open {
                self.block(f, sb, &dir)
            } else {
                self.open(f, sb, &dir)
            };
        }
        self.dir = self.dirs.take();
        (self.open, self.piece, self.pos, self.damaged) = (false, 0, 0, 0);
        self.pieces.clear();
        if self.dir.is_some() { Ok(Vec::new()) } else { self.rest(f, sb) }
    }
}

impl Volume for F2fs {
    const ID: &'static str = "f2fs";
    const MESSAGES: &'static [&'static str] = &[
        NO_SB, COPY, SB_SUM, NO_CP, CUT_CP, ONE_CP, NO_ROOT, NO_INODE, CUT_INODE, INODE_SUM, SHARED, DIR, CUT_DIR, MANY, FIELDS, LINK, INSIDE, map::NODE, map::ADDRESS, map::CUT_NODE, map::LARGE, map::COMPRESSED, "the disk ends before the file system does",
    ];
    const CUT: &'static str = "the disk ends before the file system does";

    fn new() -> Self {
        F2fs::default()
    }

    fn next(&mut self, _: &File) -> Result<Option<Vec<Give>>, Stop> {
        Ok(None)
    }

    fn next_from(&mut self, f: &File, _: &Blocks, s: &Sources) -> Result<Option<Vec<Give>>, Stop> {
        let Some(sb) = self.sb.take() else { return self.start(f).map(Some) };
        let out = if self.ended { Ok(None) } else { self.go(f, &sb, s).map(Some) };
        self.sb = Some(sb);
        Ok(out?)
    }

    fn map(note: &[u64], offset: u64, length: u64, files: &[File]) -> Result<Vec<Place>, Stop> {
        places(note, offset, length, files)
    }

    fn used(&self, whole: u64) -> u64 {
        self.sb.as_ref().map_or(whole, |s| if s.devices().is_empty() { s.size() } else { (s.blocks() << s.bits).min(whole) })
    }

    fn save(&self, to: &mut Saver) {
        to.ints(&[
            self.ended.into(), self.next, self.count, self.open.into(), self.secret.into(), self.piece, self.pos, self.damaged, self.names, self.segment, self.runs, self.sum, self.last, self.dir.is_some().into(), self.map.is_some().into(),
            self.found.len() as u64, self.links.len() as u64, self.named.len() as u64,
        ]);
        to.bytes(self.sb.as_ref().map_or(&[], |s| &s.raw));
        self.cp.save(to);
        to.ints(&self.newer.iter().flat_map(|((a, b), c)| [*a, *b, *c]).collect::<Vec<_>>());
        for (i, (d, name)) in &self.named {
            to.ints(&[*i, *d]);
            to.bytes(name);
        }
        [&self.seen, &self.files].into_iter().for_each(|t| t.save(to));
        self.dirs.save(to);
        self.dir.iter().for_each(|d| d.save(to));
        to.pieces(&self.pieces);
        for (n, name) in &self.found {
            to.int(*n);
            to.bytes(name);
        }
        self.map.iter().for_each(|m| m.save(to));
        for (n, path) in &self.links {
            to.int(*n);
            to.bytes(path);
        }
        to.ints(&self.free);
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [ended, next, count, open, secret, piece, pos, damaged, names, segment, runs, sum, last, dir, map, found, links, named] = from.ints()?[..] else { return None };
        let mut s = F2fs { ended: ended != 0, next, count, open: open != 0, secret: secret != 0, piece, pos, damaged, names, segment, runs, sum, last, ..F2fs::default() };
        let raw = from.bytes()?;
        if !raw.is_empty() {
            s.sb = Some(Sb::parse(&raw)?);
        }
        s.cp = Cp::load(from)?;
        s.newer = from.ints()?.chunks_exact(3).map(|c| ((c[0], c[1]), c[2])).collect();
        for _ in 0..named {
            let [i, d] = from.ints()?[..] else { return None };
            s.named.insert(i, (d, from.bytes()?));
        }
        (s.seen, s.files, s.dirs) = (Taken::load(from)?, Taken::load(from)?, Dirs::load(from)?);
        if dir != 0 {
            s.dir = Some(Dir::load(from)?);
        }
        s.pieces = from.pieces()?;
        for _ in 0..found {
            s.found.push_back((from.int()?, from.bytes()?));
        }
        if map != 0 {
            s.map = Some(Map::load(from)?);
        }
        for _ in 0..links {
            s.links.insert(from.int()?, from.bytes()?);
        }
        s.free = from.ints()?;
        Some(s)
    }
}
