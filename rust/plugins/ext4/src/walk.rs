//! From one directory to the next, then through the groups for what is free.

use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::Say;
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

use crate::inode::Inode;
use crate::journal::{self, Journal};
use crate::map::{self, Map, Names, Used};
use crate::sb::{AT, LENGTH, MARK, Sb, crc, n32};
use crate::xattr;

const ROOT: u64 = 2;
/// Groups that one call reads.
const GROUPS: u64 = 16;
/// Files with several names that are remembered.
const LINKS: usize = 1 << 20;

const NO_SB: &str = "there is no superblock of ext2, ext3 or ext4, and no copy of one";
const COPY: &str = "the first superblock is damaged; the copy in `superblock` was used";
const SB_SUM: &str = "the checksum of the superblock is wrong";
const GROUP_SUM: &str = "the checksum of a group's descriptor is wrong";
const GROUP_PLACE: &str = "a group's descriptor leads out of the file system";
const JOURNAL: &str = "this is the journal of another file system";
const FEATURES: &str = "a feature is not supported: see `unsupported`";
const NO_ROOT: &str = "the root directory is damaged";
const NO_INODE: &str = "there is no such inode, or no file uses it";
const INODE_SUM: &str = "the checksum of the inode is wrong";
const DIR_BLOCK: &str = "a block of a directory is damaged";
const DIR_SUM: &str = "the checksum of a block of a directory is wrong";
const CUT_DIR: &str = "the disk ends before the directory does";
const CUT_LINK: &str = "the disk ends before the target of the link does";
const ATTRIBUTES: &str = "its attributes are damaged";
const REPLAY: &str = "the journal is damaged, so what is on the disk can be old";
const FAR: &str = "the journal is on another disk, so what is on this one can be old";
const FAST: &str = "the journal has fast commits, which are not read, so what is on the disk can be old";
const MANY: &str = "not all inodes were looked at for deleted files";
/// Deleted files that are given, inodes that are looked at for them, and how many one call looks at.
const DELETED: u64 = 1 << 16;
const INODES: u64 = 1 << 22;
const TURN: u64 = 512;

/// A name in a directory, or the root, which has none.
struct Found {
    number: u64,
    name: Vec<u8>,
    root: bool,
}

/// The search for deleted files, after everything else.
#[derive(Default)]
struct Gone {
    /// The inode that comes next, how many were looked at, and how many files were given.
    next: u64,
    looked: u64,
    given: u64,
    /// The orphan that comes next, and all of them: files that were deleted while a program still had them open.
    orphan: u64,
    orphans: BTreeSet<u64>,
    /// The file with more of them: 1 while its map is followed, then its bytes and the place in them.
    stage: u64,
    file: Vec<Piece>,
    pos: u64,
    /// Names that were left in directories.
    names: BTreeMap<u64, Vec<u8>>,
    /// The blocks of the file that is looked at.
    files: Taken,
    maps: Taken,
}

/// Where a directory is, and what the checksums of its blocks begin with.
#[derive(Default)]
struct Place {
    pieces: Vec<Piece>,
    /// In the inode.
    inside: bool,
    seed: u32,
}

#[derive(Default)]
pub struct Ext {
    started: bool,
    ended: bool,
    sb: Sb,
    dirs: Dirs,
    /// The places of the directories that are to be read, in the same order as in `dirs`.
    places: VecDeque<Place>,
    dir: Option<Dir>,
    place: Place,
    pos: u64,
    found: VecDeque<Found>,
    map: Option<Map>,
    files: Taken,
    maps: Taken,
    /// The first name of each inode that has several.
    links: BTreeMap<u64, Vec<u8>>,
    /// Which errors of the root were given: each of them comes once.
    said: u64,
    /// The journal is read first if the file system was not closed: 1 is its map, 2 the journal.
    replay: u64,
    journal: Journal,
    gone: Gone,
    /// The group that is next, the tables of all, and what is free: the first runs, how many there are, their blocks, and the end of the last one.
    group: u64,
    tables: Taken,
    free: Vec<u64>,
    runs: u64,
    sum: u64,
    last: u64,
}

fn length(p: &[Piece]) -> u64 {
    p.iter().map(|p| match p { Piece::Disk(_, n) | Piece::Zeros(n) => *n }).sum()
}

impl Ext {
    /// The first superblock, or else the first copy that is right. They are at the start of a group, which has 8 blocks for each byte of a block.
    fn superblock(f: &File) -> Result<Option<(Sb, bool)>, Miss> {
        let at = |at| match f.get(at, LENGTH) {
            Err(Miss::Cut) => Ok(None),
            b => b.map(Some),
        };
        let first = at(AT)?.and_then(|b| Sb::parse(b, u64::from(n32(b, 0x18) == 0)));
        if first.as_ref().is_some_and(Sb::right) {
            return Ok(first.map(|s| (s, true)));
        }
        let mut miss = false;
        for g in [1, 3, 5, 7] {
            for block in [1024u64, 2048, 4096, 8192, 16384, 32768, 65536] {
                let home = g * block * 8 + u64::from(block == 1024);
                match at(home * block) {
                    Err(_) => miss = true,
                    Ok(b) => {
                        if let Some(s) = b.and_then(|b| Sb::parse(b, home)).filter(|s| s.block == block && s.right() && s.group() == g) {
                            return Ok(Some((s, false)));
                        }
                    }
                }
            }
            if miss {
                return Err(Miss::Need);
            }
        }
        // One with a wrong checksum is better than none.
        Ok(first.map(|s| (s, true)))
    }

    fn say(&mut self, out: &mut Vec<Give>, message: &'static str) {
        let bit = 1 << Self::MESSAGES.iter().position(|m| *m == message).unwrap_or(63);
        if self.said & bit == 0 {
            self.said |= bit;
            out.push(Give::Error(ErrorCode::Malformed, message));
        }
    }

    fn start(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let Some((sb, first)) = Self::superblock(f)? else { return bad(NO_SB) };
        let b = &sb.raw;
        let text = |from: usize, n: usize| b[from..from + n].iter().copied().take_while(|c| *c != 0).collect::<Vec<_>>();
        let mut out = vec![Give::Set("variant", Say::Word(sb.variant()))];
        out.extend([("label", text(0x78, 16)), ("last_mounted", text(0x88, 64))].into_iter().filter(|(_, t)| !t.is_empty()).map(|(k, t)| Give::Set(k, Say::Text(t))));
        let hex = |r: core::ops::Range<usize>| b[r].iter().map(|x| alloc::format!("{x:02x}")).collect::<Vec<_>>().concat();
        let uuid = [hex(0x68..0x6c), hex(0x6c..0x6e), hex(0x6e..0x70), hex(0x70..0x72), hex(0x72..0x78)].join("-");
        out.push(Give::Set("uuid", Say::Text(uuid.into_bytes())));
        out.extend([("block_size", sb.block), ("blocks", sb.blocks), ("size", sb.size()), ("inodes", sb.inodes())].map(|(k, n)| Give::Set(k, Say::Int(n))));
        out.push(Give::Set("state", Say::Word(if sb.clean() { "clean" } else { "dirty" })));
        out.push(Give::Set("features", Say::Texts(sb.features())));
        if !first {
            out.push(Give::Set("superblock", Say::Int(sb.home)));
            out.push(Give::Error(ErrorCode::Malformed, COPY));
        } else if !sb.right() {
            out.push(Give::Error(ErrorCode::Malformed, SB_SUM));
        }
        self.started = true;
        let unknown = sb.unknown();
        if sb.is_journal() || !unknown.is_empty() {
            self.ended = true;
            let message = if sb.is_journal() { JOURNAL } else { FEATURES };
            if !sb.is_journal() {
                out.push(Give::Set("unsupported", Say::Texts(unknown)));
            }
            out.push(Give::Error(ErrorCode::Unsupported, message));
            return Ok(out);
        }
        if sb.has_journal() {
            let far = n32(&sb.raw, 0xe0) == 0;
            if !sb.needs_recovery() {
                out.push(Give::Set("journal", Say::Word("clean")));
            } else if far {
                out.push(Give::Set("journal", Say::Word("external")));
                self.say(&mut out, FAR);
            } else {
                self.replay = 1;
            }
        }
        self.sb = sb;
        self.dirs = Dirs::root(ROOT);
        // The root is found in a directory that has nothing else.
        self.dir = Some(Dir::default());
        self.found.push_back(Found { number: ROOT, name: Vec::new(), root: true });
        Ok(out)
    }

    /// The blocks that are newer in the journal.
    fn read_journal(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        use journal::End;
        let mut end = Some(End::Damaged);
        if self.replay == 1 {
            let inode = match Inode::read(f, &self.sb, n32(&self.sb.raw, 0xe0)) {
                Err(Miss::Cut) => None,
                i => i?.filter(Inode::is_file),
            };
            if let Some(i) = inode {
                let m = self.map.get_or_insert_with(|| Map::new(&i, &self.sb));
                if !m.follow(f, &self.sb, &mut Used { files: &mut self.files, maps: &mut self.maps, free: false })? {
                    return Ok(Vec::new());
                }
                if m.fault.is_none() {
                    self.journal = Journal::new(core::mem::take(&mut m.pieces), self.sb.block);
                    end = None;
                }
                self.map = None;
                self.replay = 2;
            }
        } else {
            end = self.journal.follow(f)?;
        }
        let Some(end) = end else { return Ok(Vec::new()) };
        // The superblock can be in it, too.
        let over = self.journal.over();
        let at = over.at(AT, self.sb.block);
        if at != AT && self.sb.home * self.sb.block <= AT {
            let b = match f.get(at, LENGTH) {
                Err(Miss::Cut) => &[],
                b => b?,
            };
            if let Some(sb) = Sb::parse(b, self.sb.home).filter(|s| s.block == self.sb.block && s.blocks == self.sb.blocks) {
                self.sb = sb;
            }
        }
        self.sb.over = over;
        (self.replay, self.journal) = (0, Journal::default());
        let mut out = vec![Give::Set("journal", Say::Word(if end == End::Damaged { "damaged" } else if end == End::Clean { "clean" } else { "replayed" }))];
        match end {
            End::Damaged => self.say(&mut out, REPLAY),
            End::Fast => self.say(&mut out, FAST),
            _ => {}
        }
        Ok(out)
    }

    /// The next block of the directory that is being read, or `None` at its end.
    fn block(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        let mut out = Vec::new();
        if self.place.inside {
            // The number of the parent, then names, and more of them in a second place.
            let i = self.pos as usize;
            let Some(Piece::Disk(at, n)) = self.place.pieces.get(i).copied() else { return Ok(None) };
            let skip = if i == 0 { 4 } else { 0 };
            if n > skip {
                let names = map::names(f.around(at + skip, n - skip)?, self.sb.has_types());
                if !self.add(names) {
                    self.say(&mut out, DIR_BLOCK);
                }
            }
            self.pos += 1;
            return Ok(Some(out));
        }
        if self.pos >= length(&self.place.pieces) {
            return Ok(None);
        }
        let size = self.sb.block;
        if let Some((at, _)) = place_of(&self.place.pieces, self.pos) {
            let b = match f.get(at, size) {
                // The directory has an error for that already.
                Err(Miss::Cut) => &[],
                b => b?,
            };
            // The last 12 bytes look like an entry without a name, and have the checksum.
            let tail = b.len().saturating_sub(12);
            let summed = self.sb.checksums() && b.get(tail..tail + 8) == Some(&[0, 0, 0, 0, 12, 0, 0, 0xde]);
            let wrong = summed && u64::from(crc(self.place.seed, &[&b[..tail]])) != n32(b, tail + 8);
            let names = map::names(b, self.sb.has_types());
            if !self.add(names) {
                self.say(&mut out, DIR_BLOCK);
            }
            if wrong {
                self.say(&mut out, DIR_SUM);
            }
        }
        self.pos += size;
        Ok(Some(out))
    }

    /// False if the block is damaged.
    fn add(&mut self, all: Names) -> bool {
        self.found.extend(all.names.into_iter().filter(|(_, n)| n != b"." && n != b"..").map(|(number, name)| Found { number, name, root: false }));
        if let Some(dir) = &self.dir {
            for (number, name) in all.left {
                if self.gone.names.len() < DELETED as usize {
                    self.gone.names.entry(number).or_insert_with(|| dir.join(&name).0);
                }
            }
        }
        all.right
    }

    /// The name at the front of `found`. Nothing comes of it as long as the map of its blocks is followed.
    fn entry(&mut self, f: &File, dir: &Dir) -> Result<Vec<Give>, Stop> {
        let Some(x) = self.found.front() else { return Ok(Vec::new()) };
        let inode = match Inode::read(f, &self.sb, x.number) {
            Err(Miss::Cut) => Err((ErrorCode::Truncated, Self::CUT)),
            i => i?.filter(|i| i.links() > 0 && i.mode() != 0).ok_or((ErrorCode::Malformed, if x.root { NO_ROOT } else { NO_INODE })),
        };
        let (path, wrong) = dir.join(&x.name);
        let i = match inode {
            Ok(i) if !x.root || i.is_dir() => i,
            other => {
                let (root, number) = (x.root, x.number);
                let (code, message) = other.err().unwrap_or((ErrorCode::Malformed, NO_ROOT));
                self.found.pop_front();
                if root {
                    self.dirs.take();
                    return Ok(vec![Give::Error(code, message)]);
                }
                let mut node = Node::entry(vec![("name", Say::Text(path)), ("typeflag", Say::Word("other")), ("inode", Say::Int(number))]);
                node.error(code, message);
                return Ok(vec![Give::Node(node)]);
            }
        };
        let root = x.root;
        let first = if i.links() > 1 && !i.is_dir() { self.links.get(&i.number) } else { None };
        // Encrypted names and bytes are given as they are to nobody: without the key they mean nothing.
        let mapped = first.is_none() && !i.is_inline() && !(i.encrypted() && i.is_file()) && (i.is_dir() || i.is_file() || i.is_link() && i.short_link().is_none());
        if mapped {
            let m = self.map.get_or_insert_with(|| Map::new(&i, &self.sb));
            if !m.follow(f, &self.sb, &mut Used { files: &mut self.files, maps: &mut self.maps, free: false })? {
                return Ok(Vec::new());
            }
        }
        let (attributes, right) = xattr::attributes(f, &self.sb, &i)?;
        let mut node = Node::entry(i.value(path.clone()));
        if let Some((code, message)) = wrong.filter(|_| !root) {
            node.error(code, message);
        }
        // A damaged map says more, since it costs bytes.
        if let Some((code, message)) = self.map.as_ref().filter(|_| mapped).and_then(|m| m.fault) {
            node.error(code, message);
        }
        if !i.right(&self.sb) {
            node.error(ErrorCode::Malformed, INODE_SUM);
        }
        if !attributes.is_empty() {
            node.value.push(("xattrs", Say::Map(attributes)));
        }
        if !right {
            node.error(ErrorCode::Malformed, ATTRIBUTES);
        }
        if let Some(first) = first {
            for (k, v) in &mut node.value {
                if *k == "typeflag" {
                    *v = Say::Word("hardlink");
                }
            }
            node.value.extend([("linkname", Say::Text(first.clone())), ("link", Say::Word("hard")), ("target", Say::Text(first.clone()))]);
            self.found.pop_front();
            return Ok(vec![Give::Node(node)]);
        }
        // The target of a long link is read before the map is given up.
        let mut pieces = match &self.map {
            Some(m) if mapped => m.pieces.clone(),
            _ if i.is_inline() && !i.is_link() => map::inside(&i),
            _ => Vec::new(),
        };
        let known = i.links() > 1 && !i.is_dir() && self.links.len() < LINKS;
        cut_pieces(&mut pieces, i.size());
        if i.is_link() {
            let target = match (i.short_link(), place_of(&pieces, 0)) {
                _ if i.encrypted() => None,
                (Some(t), _) => Some(t),
                (None, Some((at, n))) => match f.get(at, n.min(4096)) {
                    Err(Miss::Cut) => {
                        node.error(ErrorCode::Truncated, CUT_LINK);
                        None
                    }
                    b => Some(b?.to_vec()),
                },
                _ => None,
            };
            node.value.extend(target.map(|t| ("linkname", Say::Text(t))));
        } else if i.is_dir() {
            let place = Place { inside: i.is_inline(), seed: i.seed(&self.sb), pieces };
            let cut = place.pieces.iter().any(|p| matches!(p, Piece::Disk(o, n) if o + n > f.end()));
            if root {
                self.map = None;
                self.found.pop_front();
                self.places.push_back(place);
                return Ok(node.error.take().map(|(code, m)| Give::Error(code, m)).into_iter().collect());
            }
            let own = node.error.take();
            self.dirs.found(dir, path.clone(), i.number, &mut node);
            if node.error.is_none() {
                if cut {
                    node.error(ErrorCode::Truncated, CUT_DIR);
                }
                self.places.push_back(place);
            }
            node.error = own.or(node.error);
        } else if i.is_file() && !i.encrypted() {
            node.data = Some(pieces);
        }
        if known {
            self.links.insert(i.number, path);
        }
        self.map = None;
        self.found.pop_front();
        Ok(vec![Give::Node(node)])
    }

    /// The files that were deleted while they were open: a list that leads from inode to inode, and since 2021 a file with their numbers. `None` when all are known.
    fn orphans(&mut self, f: &File) -> Result<Option<()>, Miss> {
        let g = &mut self.gone;
        if g.orphan != 0 {
            let next = match Inode::read(f, &self.sb, g.orphan) {
                Err(Miss::Cut) => 0,
                i => i?.map_or(0, |i| i.deleted()),
            };
            g.orphan = if g.orphans.len() < DELETED as usize && g.orphans.insert(g.orphan) { next } else { 0 };
            return Ok(Some(()));
        }
        if g.stage == 1 {
            let inode = match Inode::read(f, &self.sb, n32(&self.sb.raw, 0x280)) {
                Err(Miss::Cut) => None,
                i => i?.filter(Inode::is_file),
            };
            if let Some(i) = inode {
                let m = self.map.get_or_insert_with(|| Map::new(&i, &self.sb));
                if !m.follow(f, &self.sb, &mut Used { files: &mut g.files, maps: &mut g.maps, free: false })? {
                    return Ok(Some(()));
                }
                g.file = core::mem::take(&mut m.pieces);
            }
            (self.map, g.files, g.maps, g.stage) = (None, Taken::default(), Taken::default(), 2);
        }
        let Some((at, _)) = place_of(&g.file, g.pos) else { return Ok(None) };
        let b = match f.get(at, self.sb.block) {
            Err(Miss::Cut) => return Ok(None),
            b => b?,
        };
        // The last 8 bytes are a mark and a checksum.
        g.orphans.extend(b[..b.len() - 8].chunks_exact(4).map(|c| n32(c, 0)).filter(|n| *n != 0).take(DELETED as usize));
        g.pos += self.sb.block;
        Ok(Some(()))
    }

    /// Inodes that no name leads to any more. `None` when all were looked at.
    fn deleted(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        if self.gone.next == 0 {
            let raw = &self.sb.raw;
            self.gone.next = if n32(raw, 0x4c) == 0 { 11 } else { n32(raw, 0x54).max(1) };
            self.gone.orphan = n32(raw, 0xe8);
            // Its flag says that there are numbers in the file.
            self.gone.stage = u64::from(self.sb.compat() & 0x1000 != 0 && self.sb.read_only() & 0x10000 != 0);
        }
        if self.orphans(f)?.is_some() {
            return Ok(Some(Vec::new()));
        }
        for _ in 0..TURN {
            let (number, per) = (self.gone.next, self.sb.inodes_per_group());
            if number > self.sb.inodes() || self.gone.given >= DELETED {
                return Ok(None);
            }
            if self.gone.looked >= INODES {
                let mut out = Vec::new();
                self.gone.next = u64::MAX;
                self.say(&mut out, MANY);
                return Ok(Some(out));
            }
            let g = (number - 1) / per;
            if (number - 1) % per >= per - self.sb.read_group(f, g)?.unused {
                self.gone.next = (g + 1) * per + 1;
                continue;
            }
            let i = match Inode::read(f, &self.sb, number) {
                Err(Miss::Cut) => return Ok(None),
                i => i?,
            };
            let orphan = self.gone.orphans.contains(&number);
            let Some(i) = i.filter(|i| i.links() == 0 && i.typeflag() != "other" && (i.deleted() != 0 || orphan)) else {
                (self.gone.next, self.gone.looked) = (number + 1, self.gone.looked + 1);
                continue;
            };
            let g = &mut self.gone;
            let mut data = None;
            if i.is_file() && i.size() > 0 && !i.encrypted() {
                if i.is_inline() {
                    data = Some(map::inside(&i));
                } else {
                    let m = self.map.get_or_insert_with(|| Map::new(&i, &self.sb));
                    if !m.follow(f, &self.sb, &mut Used { files: &mut g.files, maps: &mut g.maps, free: !orphan })? {
                        return Ok(Some(Vec::new()));
                    }
                    let mut pieces = core::mem::take(&mut m.pieces);
                    cut_pieces(&mut pieces, i.size());
                    // Bytes that may be those of another file are none, and neither are those of a file whose list of blocks was wiped.
                    data = Some(pieces).filter(|p| m.fault.is_none() && p.iter().any(|p| matches!(p, Piece::Disk(..))));
                }
            }
            let name = g.names.remove(&number).unwrap_or_else(|| alloc::format!("<{number}>").into_bytes());
            let mut node = Node { list: Some("deleted"), data, ..Node::entry(i.value(name)) };
            node.value.push(if orphan { ("orphan", Say::Yes) } else { ("dtime", Say::Int(i.deleted())) });
            node.value.extend(i.short_link().filter(|t| i.is_link() && !t.is_empty()).map(|t| ("linkname", Say::Text(t))));
            (self.map, g.files, g.maps) = (None, Taken::default(), Taken::default());
            (g.next, g.looked, g.given) = (number + 1, g.looked + 1, g.given + 1);
            return Ok(Some(vec![Give::Node(node)]));
        }
        Ok(Some(Vec::new()))
    }

    /// Blocks that the bitmap of a group calls free, one run after another.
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

    /// The tables of some groups, and what is free in them.
    fn groups(&mut self, f: &File, sb: &Sb) -> Result<Vec<Give>, Stop> {
        let mut out = Vec::new();
        for _ in 0..GROUPS.min(sb.groups() - self.group) {
            let g = self.group;
            let d = sb.read_group(f, g)?;
            let (first, end) = (sb.group_at(g), (sb.group_at(g) + sb.per_group()).min(sb.blocks));
            let fits = d.block_bitmap < sb.blocks && d.inode_bitmap < sb.blocks && d.inode_table + sb.table() <= sb.blocks;
            let bits = if d.no_bitmap || !fits { &[] } else { f.get(sb.over.at(d.block_bitmap * sb.block, sb.block), sb.block)? };
            self.group += 1;
            if !d.right {
                self.say(&mut out, GROUP_SUM);
            }
            if !fits {
                self.say(&mut out, GROUP_PLACE);
                continue;
            }
            for (at, n) in [(first, sb.copies(g)), (d.block_bitmap, 1), (d.inode_bitmap, 1), (d.inode_table, sb.table())] {
                self.tables.most(at, n);
            }
            if d.no_bitmap {
                // Only the tables of the group itself are in use, as Linux fills it.
                let mut own = Taken::default();
                own.most(first, sb.copies(g));
                own.most(d.block_bitmap, 1);
                own.most(d.inode_bitmap, 1);
                own.most(d.inode_table, sb.table());
                own.free(first, end).collect::<Vec<_>>().into_iter().for_each(|(at, n)| self.run(at, n));
                continue;
            }
            let ratio = sb.cluster_ratio();
            let used = |i: u64| bits.get((i / 8) as usize).is_none_or(|b| b >> (i % 8) & 1 == 1);
            let count = (end - first).div_ceil(ratio);
            let mut i = 0;
            while i < count {
                let from = i;
                while i < count && !used(i) {
                    // Eight at once where nothing is used.
                    i += if i % 8 == 0 && i + 8 <= count && bits[(i / 8) as usize] == 0 { 8 } else { 1 };
                }
                if i > from {
                    self.run(first + from * ratio, (i * ratio).min(end - first) - from * ratio);
                }
                while i < count && used(i) {
                    i += if i % 8 == 0 && i + 8 <= count && bits[(i / 8) as usize] == 0xff { 8 } else { 1 };
                }
            }
        }
        Ok(out)
    }

    /// Everything that is no file.
    fn rest(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let (unit, size) = (self.sb.block, self.sb.size());
        if f.end() < size {
            self.ended = true;
            return Ok(vec![Give::Error(ErrorCode::Truncated, Self::CUT)]);
        }
        if self.gone.next != u64::MAX {
            if let Some(out) = self.deleted(f)? {
                return Ok(out);
            }
            self.gone = Gone { next: u64::MAX, ..Gone::default() };
        }
        if self.group < self.sb.groups() {
            let sb = core::mem::take(&mut self.sb);
            let out = self.groups(f, &sb);
            self.sb = sb;
            return out;
        }
        self.ended = true;
        let area = |w, at: u64, n: u64| Give::Node(Node::area(w, at, n));
        let mut out = vec![area("boot", 0, AT)];
        for (at, n) in self.tables.runs().take(FREE) {
            // The boot sector may be in the same block as the superblock.
            let from = (at * unit).max(AT);
            out.push(area("table", from, (at + n) * unit - from));
        }
        out.extend(self.free.chunks_exact(2).map(|c| area("free", c[0] * unit, c[1] * unit)));
        if f.end() > size {
            out.push(area("slack", size, f.end() - size));
        }
        out.extend([("free_areas", self.runs), ("free", self.sum * unit)].map(|(k, n)| Give::Set(k, Say::Int(n))));
        Ok(out)
    }
}

impl Volume for Ext {
    const ID: &'static str = "ext4";
    const MESSAGES: &'static [&'static str] = &[
        NO_SB, COPY, SB_SUM, GROUP_SUM, GROUP_PLACE, JOURNAL, FEATURES, NO_ROOT, NO_INODE, INODE_SUM, DIR_BLOCK, DIR_SUM, CUT_DIR, CUT_LINK, map::MESSAGES[0], map::MESSAGES[1], map::MESSAGES[2], map::MESSAGES[3], map::MESSAGES[4], map::MESSAGES[5],
        ATTRIBUTES, REPLAY, FAR, FAST, MANY,
        "the disk ends before the file system does",
    ];
    const CUT: &'static str = "the disk ends before the file system does";

    fn new() -> Self {
        Ext::default()
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        if !self.started {
            return self.start(f).map(Some);
        }
        if self.ended {
            return Ok(None);
        }
        if self.replay != 0 {
            return self.read_journal(f).map(Some);
        }
        if let Some(dir) = self.dir.clone() {
            if !self.found.is_empty() {
                return self.entry(f, &dir).map(Some);
            }
            if let Some(out) = self.block(f)? {
                return Ok(Some(out));
            }
            self.dir = None;
        }
        if let Some(x) = self.dirs.take() {
            (self.dir, self.pos) = (Some(x), 0);
            self.place = self.places.pop_front().unwrap_or_default();
            return Ok(Some(Vec::new()));
        }
        self.rest(f).map(Some)
    }

    fn save(&self, to: &mut Saver) {
        to.ints(&[
            self.started.into(), self.ended.into(), self.pos, self.said, self.group, self.runs, self.sum, self.last, self.sb.home, self.dir.is_some().into(), self.map.is_some().into(), self.found.len() as u64, self.places.len() as u64,
            self.links.len() as u64, self.replay, self.gone.names.len() as u64,
        ]);
        to.bytes(&self.sb.raw);
        self.dirs.save(to);
        self.dir.iter().for_each(|d| d.save(to));
        for p in core::iter::once(&self.place).chain(&self.places) {
            to.pieces(&p.pieces);
            to.ints(&[p.inside.into(), p.seed.into()]);
        }
        for x in &self.found {
            to.bytes(&x.name);
            to.ints(&[x.number, x.root.into()]);
        }
        self.map.iter().for_each(|m| m.save(to));
        for (n, path) in &self.links {
            to.int(*n);
            to.bytes(path);
        }
        [&self.files, &self.maps, &self.tables].into_iter().for_each(|t| t.save(to));
        to.ints(&self.free);
        self.sb.over.save(to);
        self.journal.save(to);
        let g = &self.gone;
        to.ints(&[g.next, g.looked, g.given, g.orphan, g.stage, g.pos]);
        to.ints(&g.orphans.iter().copied().collect::<Vec<_>>());
        to.pieces(&g.file);
        for (n, name) in &g.names {
            to.int(*n);
            to.bytes(name);
        }
        g.files.save(to);
        g.maps.save(to);
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [started, ended, pos, said, group, runs, sum, last, home, dir, map, found, places, links, replay, names] = from.ints()?[..] else { return None };
        let mut s = Ext { started: started != 0, ended: ended != 0, pos, said, group, runs, sum, last, replay, ..Ext::default() };
        let raw = from.bytes()?;
        if !raw.is_empty() {
            s.sb = Sb::parse(&raw, home)?;
        }
        s.dirs = Dirs::load(from)?;
        if dir != 0 {
            s.dir = Some(Dir::load(from)?);
        }
        for i in 0..=places {
            let pieces = from.pieces()?;
            let [inside, seed] = from.ints()?[..] else { return None };
            let p = Place { pieces, inside: inside != 0, seed: seed as u32 };
            if i == 0 { s.place = p } else { s.places.push_back(p) }
        }
        for _ in 0..found {
            let name = from.bytes()?;
            let [number, root] = from.ints()?[..] else { return None };
            s.found.push_back(Found { number, name, root: root != 0 });
        }
        if map != 0 {
            s.map = Some(Map::load(from)?);
        }
        for _ in 0..links {
            s.links.insert(from.int()?, from.bytes()?);
        }
        (s.files, s.maps, s.tables) = (Taken::load(from)?, Taken::load(from)?, Taken::load(from)?);
        s.free = from.ints()?;
        s.sb.over = journal::Over::load(from)?;
        s.journal = Journal::load(from)?;
        let [next, looked, given, orphan, stage, pos] = from.ints()?[..] else { return None };
        s.gone = Gone { next, looked, given, orphan, stage, pos, orphans: from.ints()?.into_iter().collect(), file: from.pieces()?, ..Gone::default() };
        for _ in 0..names {
            s.gone.names.insert(from.int()?, from.bytes()?);
        }
        (s.gone.files, s.gone.maps) = (Taken::load(from)?, Taken::load(from)?);
        Some(s)
    }
}

pub fn plausible(b: &[u8]) -> bool {
    b.len() >= (AT + LENGTH) as usize && b[1080..1082] == *MARK && Sb::parse(&b[AT as usize..], 0).is_some_and(|s| s.group() == 0)
}
