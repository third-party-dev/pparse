//! From the superblock to the index and what was written after it, and then from one directory to the next.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

use crate::index::*;
use crate::node::*;

const ROOT: u64 = 1;
/// The place of the first log block, behind the superblock and two copies of the master node.
const LOG: u64 = 3;
/// Files with several names that are remembered.
const LINKS: usize = 1 << 20;
/// Names, blocks and attributes that one question asks for.
const NAMES: usize = 256;
const BLOCKS: usize = 1024;
const ATTRIBUTES: usize = 256;
/// Bits of the superblock.
const FEATURES: [(u64, &str); 4] = [(4, "space-fixup"), (8, "double-hash"), (16, "encryption"), (32, "authentication")];
const COMPRESSIONS: [&str; 4] = ["none", "lzo", "zlib", "zstd"];
/// Of an inode: its bytes and its names are encrypted.
const ENCRYPTED: u64 = 0x40;

const NO_SB: &str = "there is no superblock of UBIFS, or it is damaged";
const NO_MASTER: &str = "both copies of the master node are damaged; the files were collected from all nodes, and can be older ones";
const NO_INDEX: &str = "the index is damaged; the files were collected from all nodes, and can be older ones";
const MANY: &str = "there are more nodes than are remembered";
const NO_ROOT: &str = "the root directory is missing";
const NO_INODE: &str = "its inode is missing or damaged";
const BAD_NAMES: &str = "names in a directory are damaged";
const BAD_DATA: &str = "the nodes with its bytes are damaged";
const BAD_ATTRIBUTES: &str = "its attributes are damaged";

/// What is done now.
#[derive(Clone, Copy, Default, PartialEq)]
enum Stage {
    #[default]
    Start,
    Check,
    Log,
    /// The nodes that were written last.
    Buds,
    /// All nodes, one erase block at a time.
    Scan,
    Files,
    End,
}
const STAGES: [Stage; 7] = [Stage::Start, Stage::Check, Stage::Log, Stage::Buds, Stage::Scan, Stage::Files, Stage::End];

/// The newest master node.
#[derive(Clone, Copy, Default)]
struct Master {
    order: u64,
    commit: u64,
    dirty: bool,
    log: u64,
    root: Branch,
}

/// The bytes of a file, as far as they are known.
#[derive(Default)]
struct Bytes {
    pieces: Vec<Piece>,
    length: u64,
    /// The key that comes next.
    next: u64,
    broken: bool,
}

#[derive(Default)]
pub struct Ubifs {
    stage: Stage,
    sb: Option<Sb>,
    master: Master,
    index: Index,
    check: Check,
    /// Where the newest nodes are: the erase block, and from where on in it.
    buds: VecDeque<(u64, u64)>,
    recs: Vec<Rec>,
    /// The erase block that is read next.
    block: u64,
    dirs: Dirs,
    dir: Option<Dir>,
    /// The key of the name that comes next, 0 if there is none.
    next: u64,
    found: VecDeque<(u64, Vec<u8>)>,
    bytes: Option<Bytes>,
    links: BTreeMap<u64, Vec<u8>>,
}

/// The nodes of files in one erase block, from `skip` on. What was written together counts only if all of it is there.
fn recs(b: &[u8], at: u64, skip: u64, out: &mut Vec<Rec>) {
    let mut some: Vec<(Rec, u8)> = Vec::new();
    nodes(b.get(skip as usize..).unwrap_or(&[]), at + skip, |_, b, at| some.extend(Rec::parse(b, at).map(|r| (r, b[21]))));
    while some.last().is_some_and(|(_, group)| *group == 1) {
        some.pop();
    }
    out.extend(some.into_iter().map(|s| s.0));
}

/// `None` for what isn't there.
fn there<T>(x: Result<T, Miss>) -> Result<Option<T>, Miss> {
    match x {
        Err(Miss::Cut) => Ok(None),
        x => x.map(Some),
    }
}

impl Ubifs {
    fn erase(&self) -> u64 {
        self.index.erase
    }

    fn start(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let b = match f.get(0, Sb::LENGTH) {
            Err(Miss::Cut) if f.up_to(0, 4)?.starts_with(MARK) => return Err(Miss::Cut.into()),
            Err(Miss::Cut) => return bad(NO_SB),
            b => b?,
        };
        let Some(sb) = Sb::parse(b).filter(|_| right(b, SB)) else { return bad(NO_SB) };
        // The master node is written behind the last one, first in one block and then in the other.
        let mut newest: Option<Master> = None;
        for block in 1..LOG {
            let b = f.up_to(block * sb.erase, sb.erase)?;
            nodes(b, 0, |kind, b, _| {
                let root = Branch { at: n32(b, 48) * sb.erase + n32(b, 52), length: n32(b, 56), key: 0 };
                let m = Master { order: n64(b, 8), commit: n64(b, 32), dirty: n32(b, 40) & 1 != 0, log: n32(b, 44), root };
                if kind == MASTER && b.len() >= 512 && newest.is_none_or(|n| m.order > n.order) {
                    newest = Some(m);
                }
            });
        }
        let text = |r: core::ops::Range<usize>| sb.uuid[r].iter().map(|x| alloc::format!("{x:02x}")).collect::<Vec<_>>().concat();
        let uuid = [text(0..4), text(4..6), text(6..8), text(8..10), text(10..16)].join("-");
        let mut out = vec![Give::Set("version", Say::Int(sb.version)), Give::Set("uuid", Say::Text(uuid.into_bytes()))];
        out.extend(COMPRESSIONS.get(sb.compression as usize).map(|c| Give::Set("compression", Say::Word(c))));
        out.extend([("block_size", BLOCK), ("erase_size", sb.erase), ("size", sb.size())].map(|(k, n)| Give::Set(k, Say::Int(n))));
        out.push(Give::Set("features", Say::Words(FEATURES.iter().filter(|(b, _)| sb.flags & b != 0).map(|(_, w)| *w).collect())));
        if sb.size() > f.end() {
            out.push(Give::Error(ErrorCode::Truncated, Self::CUT));
        }
        self.index.erase = sb.erase;
        match newest {
            Some(m) => {
                out.push(Give::Set("state", Say::Word(if m.dirty { "dirty" } else { "clean" })));
                (self.master, self.check, self.stage) = (m, Check::new(m.root), Stage::Check);
            }
            None => {
                out.push(Give::Error(ErrorCode::Malformed, NO_MASTER));
                (self.stage, self.block) = (Stage::Scan, LOG);
            }
        }
        self.sb = Some(sb);
        Ok(out)
    }

    /// Of the log: where the nodes are that aren't in the index yet.
    fn log(&mut self, f: &File, sb: &Sb) -> Result<(), Miss> {
        let (mut buds, mut start): (BTreeMap<u64, u64>, Option<u64>) = (BTreeMap::new(), None);
        for i in 0..sb.log {
            let block = LOG + (self.master.log.saturating_sub(LOG) + i) % sb.log;
            let b = f.up_to(block * sb.erase, sb.erase)?;
            let (mut first, mut old) = (true, false);
            nodes(b, 0, |kind, b, _| {
                let order = n64(b, 8);
                if core::mem::take(&mut first) {
                    match start {
                        None if kind == START && n64(b, 24) == self.master.commit => start = Some(order),
                        None => old = true,
                        Some(s) => old = order < s,
                    }
                }
                if !old && kind == REF {
                    let from = buds.entry(n32(b, 24)).or_insert(u64::MAX);
                    *from = n32(b, 28).min(*from);
                }
            });
            if first || old {
                break;
            }
        }
        self.buds = buds.into_iter().filter(|(b, from)| *b < sb.count && *from < sb.erase).collect();
        Ok(())
    }

    /// All that is known of the nodes is there: the root directory comes next.
    fn list(&mut self) {
        self.index.later.apply(core::mem::take(&mut self.recs));
        self.dirs = Dirs::root(ROOT);
        self.stage = Stage::Files;
    }

    fn inode<'f>(&self, f: &'f File, number: u64) -> Result<Option<Inode<'f>>, Miss> {
        if number >> 32 != 0 {
            return Ok(None);
        }
        let Some((at, n)) = self.index.one(f, key(number, INO, 0))? else { return Ok(None) };
        if n > INODE + BLOCK {
            return Ok(None);
        }
        let b = there(f.around(at, n))?.filter(|b| right(b, INO) && b.len() as u64 >= INODE + n32(b, 112) && key_at(b, 24) == key(number, INO, 0));
        Ok(b.map(|b| Inode { b, number }))
    }

    /// Where the inode of a name is.
    fn target(&self, f: &File, at: u64, n: u64) -> Result<Option<u64>, Miss> {
        let b = there(f.around(at, n.min(8192)))?;
        Ok(b.filter(|b| right(b, DENT) || right(b, XENT)).map(|b| n64(b, 40)))
    }

    fn attributes(&self, f: &File, inode: u64) -> Result<(Vec<(Vec<u8>, Say)>, bool), Miss> {
        let (names, next) = self.index.range(f, key(inode, XENT, 0), key(inode, XENT, REST), ATTRIBUTES)?;
        let (mut out, mut right, mut miss) = (Vec::new(), next.is_none(), false);
        for (_, name, at, n) in names {
            let value = self.target(f, at, n).and_then(|t| t.map_or(Ok(None), |t| self.inode(f, t)));
            match value {
                Err(_) => miss = true,
                Ok(None) => right = false,
                Ok(Some(i)) => out.push((name, Say::Bytes(i.data().to_vec()))),
            }
        }
        if miss {
            return Err(Miss::Need);
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok((out, right))
    }

    /// More of the bytes of a file. True when all are there.
    fn follow(&mut self, f: &File, inode: u64, size: u64) -> Result<bool, Miss> {
        let last = key(inode, DAT, (size.max(1) - 1).div_euclid(BLOCK).min(REST));
        let now = self.bytes.as_ref();
        let (lo, mut length, mut broken) = now.map_or((key(inode, DAT, 0), 0, false), |b| (b.next, b.length, b.broken));
        let (mut some, mut next, mut miss) = (Vec::new(), None, false);
        if size > 0 {
            let (all, more) = self.index.range(f, lo, last, BLOCKS)?;
            next = more;
            let mut add = |length: &mut u64, p: Piece| {
                *length += p.length();
                add_piece(&mut some, p);
            };
            for (k, _, at, n) in all {
                let b = match f.get(at, DATA) {
                    Err(Miss::Need) => {
                        miss = true;
                        continue;
                    }
                    Err(Miss::Cut) => &[],
                    Ok(b) => b,
                };
                let (from, full, kind) = ((k & REST) * BLOCK, n32(b, 40), n16(b, 44));
                let right = header(b) == Some((n, DAT)) && key_at(b, 24) == k && (1..=BLOCK).contains(&full) && n > DATA && kind < COMPRESSIONS.len() as u64;
                if !right || kind == 0 && n - DATA < full {
                    broken = true;
                    continue;
                }
                if miss || from < length {
                    continue;
                }
                let hole = from - length;
                add(&mut length, Piece::Zeros(hole));
                let take = full.min(size - from);
                add(&mut length, if kind == 0 { Piece::Disk(at + DATA, take) } else { Piece::Packed(Packed { codec: kind - 1, at: at + DATA, packed: n - DATA, skip: 0, length: take }) });
            }
            if next.is_none() {
                let hole = size.saturating_sub(length);
                add(&mut length, Piece::Zeros(hole));
            }
        }
        if miss {
            return Err(Miss::Need);
        }
        let b = self.bytes.get_or_insert_default();
        some.into_iter().for_each(|p| add_piece(&mut b.pieces, p));
        (b.length, b.broken, b.next) = (length, broken, next.unwrap_or(0));
        Ok(next.is_none() || b.pieces.len() > MOST_PIECES)
    }

    /// The name at the front of `found`. Nothing comes of it as long as its bytes are followed.
    fn entry(&mut self, f: &File, dir: &Dir) -> Result<Vec<Give>, Miss> {
        let Some((number, name)) = self.found.front() else { return Ok(Vec::new()) };
        let i = match self.inode(f, *number) {
            Err(m) => {
                // Those of the next names are asked for as well.
                for (n, _) in self.found.iter().skip(1).take(32) {
                    let _ = self.inode(f, *n);
                }
                return Err(m);
            }
            i => i?,
        };
        let (path, wrong) = dir.join(name);
        let wrong = wrong.filter(|_| !dir_encrypted(self, f, dir));
        let Some(i) = i else {
            let mut node = Node::entry(vec![("name", Say::Text(path)), ("typeflag", Say::Word("other")), ("inode", Say::Int(*number))]);
            node.error(ErrorCode::Malformed, NO_INODE);
            self.found.pop_front();
            return Ok(vec![Give::Node(node)]);
        };
        let size = i.size().max(self.index.later.size.get(&i.number).copied().unwrap_or(0));
        let first = if i.links() > 1 && !i.is(4) { self.links.get(&i.number).cloned() } else { None };
        let bytes = first.is_none() && i.is(8) && !i.encrypted();
        let (attributes, right) = self.attributes(f, i.number)?;
        // Last, since it changes what is known of the bytes.
        if bytes && !self.follow(f, i.number, size)? {
            return Ok(Vec::new());
        }
        let mut node = Node::entry(i.value(path.clone(), size));
        if let Some((code, message)) = wrong {
            node.error(code, message);
        }
        if !attributes.is_empty() {
            node.value.push(("xattrs", Say::Map(attributes)));
        }
        if let Some(first) = first {
            for (k, v) in &mut node.value {
                if *k == "typeflag" {
                    *v = Say::Word("hardlink");
                }
            }
            node.value.retain(|(k, _)| *k != "linkname");
            node.value.extend([("linkname", Say::Text(first.clone())), ("link", Say::Word("hard")), ("target", Say::Text(first))]);
        } else if i.is(4) {
            let own = node.error.take();
            self.dirs.found(dir, path.clone(), i.number, &mut node);
            node.error = own.or(node.error);
        } else if bytes {
            let b = self.bytes.take().unwrap_or_default();
            if b.broken {
                node.error(ErrorCode::Malformed, BAD_DATA);
            }
            node.data = Some(b.pieces);
        }
        if !right {
            node.error(ErrorCode::Malformed, BAD_ATTRIBUTES);
        }
        if i.links() > 1 && !i.is(4) && self.links.len() < LINKS {
            self.links.entry(i.number).or_insert(path);
        }
        self.found.pop_front();
        Ok(vec![Give::Node(node)])
    }

    fn files(&mut self, f: &File) -> Result<Option<Vec<Give>>, Miss> {
        if let Some(dir) = self.dir.clone() {
            if !self.found.is_empty() {
                return self.entry(f, &dir).map(Some);
            }
            if self.next != 0 {
                let (names, next) = self.index.range(f, self.next, key(dir.id, DENT, REST), NAMES)?;
                let (mut some, mut miss, mut damaged) = (Vec::new(), false, false);
                for (_, name, at, n) in names {
                    match self.target(f, at, n) {
                        Err(_) => miss = true,
                        Ok(Some(to)) => some.push((to, name)),
                        Ok(None) => damaged = true,
                    }
                }
                if miss {
                    return Err(Miss::Need);
                }
                self.found.extend(some);
                self.next = next.unwrap_or(0);
                return Ok(Some(if damaged { vec![Give::Error(ErrorCode::Malformed, BAD_NAMES)] } else { vec![] }));
            }
            self.dir = None;
        }
        let mut out = Vec::new();
        if self.dirs.peek().is_some_and(|d| d.path.is_empty()) && self.inode(f, ROOT)?.is_none_or(|i| !i.is(4)) {
            out.push(Give::Error(ErrorCode::Malformed, NO_ROOT));
        }
        let Some(dir) = self.dirs.take() else { return Ok(None) };
        self.next = key(dir.id, DENT, 0);
        self.dir = Some(dir);
        Ok(Some(out))
    }
}

/// Names in such a directory are any bytes.
fn dir_encrypted(u: &Ubifs, f: &File, dir: &Dir) -> bool {
    u.inode(f, dir.id).ok().flatten().is_some_and(|i| i.encrypted())
}

struct Inode<'a> {
    b: &'a [u8],
    number: u64,
}

impl Inode<'_> {
    fn is(&self, kind: u64) -> bool {
        n32(self.b, 104) >> 12 & 15 == kind
    }
    fn links(&self) -> u64 {
        n32(self.b, 92)
    }
    fn size(&self) -> u64 {
        n64(self.b, 48)
    }
    fn encrypted(&self) -> bool {
        n32(self.b, 108) & ENCRYPTED != 0
    }
    /// The target of a link, the number of a device, or the value of an attribute.
    fn data(&self) -> &[u8] {
        &self.b[INODE as usize..][..n32(self.b, 112) as usize]
    }
    fn value(&self, path: Vec<u8>, size: u64) -> Fields {
        let b = self.b;
        let mut v = vec![("name", Say::Text(path))];
        if self.is(8) {
            v.push(("size", Say::Int(size)));
        }
        v.extend([("mode", n32(b, 104) & 0o7777), ("uid", n32(b, 96)), ("gid", n32(b, 100))].map(|(k, n)| (k, Say::Int(n))));
        for (key, rest, at, more) in [("mtime", "mtime_ns", 72, 88), ("atime", "atime_ns", 56, 80), ("ctime", "ctime_ns", 64, 84)] {
            v.push((key, Say::Num(i128::from(n64(b, at) as i64))));
            if n32(b, more) != 0 {
                v.push((rest, Say::Int(n32(b, more))));
            }
        }
        let word = match n32(b, 104) >> 12 & 15 {
            1 => "fifo",
            2 => "chardev",
            4 => "directory",
            6 => "blockdev",
            8 => "regular",
            10 => "symlink",
            12 => "socket",
            _ => "other",
        };
        v.extend([("typeflag", Say::Word(word)), ("inode", Say::Int(self.number))]);
        if self.is(2) || self.is(6) {
            let d = n32(self.data(), 0);
            v.push(("rdev", Say::Ints(vec![d >> 8 & 0xfff, d & 0xff | d >> 12 & 0xfff00])));
        }
        if self.encrypted() {
            v.push(("encrypted", Say::Yes));
        } else if self.is(10) {
            v.push(("linkname", Say::Text(self.data().to_vec())));
        }
        v
    }
}

impl Volume for Ubifs {
    const ID: &'static str = "ubifs";
    const MESSAGES: &'static [&'static str] = &[NO_SB, NO_MASTER, NO_INDEX, MANY, NO_ROOT, NO_INODE, BAD_NAMES, BAD_DATA, BAD_ATTRIBUTES];
    const CUT: &'static str = "the disk ends before the file system does";
    const CODECS: &'static [(&'static str, &'static str)] = &[("lzo", ""), ("deflate", "raw"), ("zstd", "")];

    fn new() -> Self {
        Ubifs::default()
    }

    fn used(&self, whole: u64) -> u64 {
        self.sb.as_ref().map_or(whole, Sb::size)
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        let none = Ok(Some(Vec::new()));
        let Some(sb) = self.sb.clone() else { return self.start(f).map(Some) };
        match self.stage {
            Stage::Start | Stage::End => return Ok(None),
            Stage::Check => match self.check.step(f, sb.erase)? {
                None => {}
                Some(true) => {
                    self.index.root = Some(self.master.root);
                    self.stage = Stage::Log;
                }
                Some(false) => {
                    (self.stage, self.block) = (Stage::Scan, LOG);
                    return Ok(Some(vec![Give::Error(ErrorCode::Malformed, NO_INDEX)]));
                }
            },
            Stage::Log => {
                self.log(f, &sb)?;
                self.stage = Stage::Buds;
            }
            Stage::Buds => {
                let Some(&(block, from)) = self.buds.front() else {
                    let some = !self.recs.is_empty();
                    self.list();
                    return Ok(Some(vec![Give::Set("journal", Say::Word(if some { "replayed" } else { "clean" }))]));
                };
                let b = f.up_to(block * sb.erase, sb.erase)?;
                recs(b, block * sb.erase, from, &mut self.recs);
                self.buds.pop_front();
            }
            Stage::Scan => {
                let at = self.block * self.erase();
                let many = self.recs.len() > RECS;
                if self.block >= sb.count || at >= f.end() || many {
                    self.list();
                    return Ok(Some(if many { vec![Give::Error(ErrorCode::Limit, MANY)] } else { vec![] }));
                }
                recs(f.up_to(at, sb.erase)?, at, 0, &mut self.recs);
                self.block += 1;
            }
            Stage::Files => match self.files(f)? {
                None => self.stage = Stage::End,
                some => return Ok(some),
            },
        }
        none
    }

    fn save(&self, to: &mut Saver) {
        let stage = STAGES.iter().position(|s| *s == self.stage).unwrap_or(0) as u64;
        let (m, r) = (&self.master, self.index.root.unwrap_or_default());
        to.ints(&[stage, self.sb.is_some().into(), self.index.root.is_some().into(), self.dir.is_some().into(), self.bytes.is_some().into(), self.block, self.next, self.index.erase]);
        to.ints(&[m.order, m.commit, m.dirty.into(), m.log, m.root.at, m.root.length, m.root.key, r.at, r.length, r.key]);
        if let Some(s) = &self.sb {
            to.ints(&[s.flags, s.unit, s.erase, s.count, s.log, s.version, s.compression]);
            to.bytes(&s.uuid);
        }
        self.check.save(to);
        self.index.later.save(to);
        to.ints(&self.buds.iter().flat_map(|(a, b)| [*a, *b]).collect::<Vec<_>>());
        to.int(self.recs.len() as u64);
        for r in &self.recs {
            let (kind, n, name) = match &r.what {
                What::Inode(n) => (0, *n, &[][..]),
                What::Data(n) => (1, *n, &[][..]),
                What::Name(name, n) => (2, *n, &name[..]),
                What::Cut(n) => (3, *n, &[][..]),
            };
            to.ints(&[r.order, r.key, r.at, r.length, kind, n]);
            to.bytes(name);
        }
        self.dirs.save(to);
        self.dir.iter().for_each(|d| d.save(to));
        if let Some(b) = &self.bytes {
            to.pieces(&b.pieces);
            to.ints(&[b.length, b.next, b.broken.into()]);
        }
        for list in [&mut self.found.iter().map(|(n, p)| (*n, p)) as &mut dyn Iterator<Item = (u64, &Vec<u8>)>, &mut self.links.iter().map(|(n, p)| (*n, p))] {
            let all: Vec<_> = list.collect();
            to.int(all.len() as u64);
            for (n, name) in all {
                to.int(n);
                to.bytes(name);
            }
        }
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [stage, sb, root, dir, bytes, block, next, erase] = from.ints()?[..] else { return None };
        let mut s = Ubifs { stage: *STAGES.get(stage as usize)?, block, next, ..Ubifs::default() };
        let [order, commit, dirty, log, at, length, key, r_at, r_length, r_key] = from.ints()?[..] else { return None };
        s.master = Master { order, commit, dirty: dirty != 0, log, root: Branch { at, length, key } };
        s.index.erase = erase;
        s.index.root = (root != 0).then_some(Branch { at: r_at, length: r_length, key: r_key });
        if sb != 0 {
            let [flags, unit, erase, count, log, version, compression] = from.ints()?[..] else { return None };
            s.sb = Some(Sb { flags, unit, erase, count, log, version, compression, uuid: from.bytes()? });
        }
        s.check = Check::load(from)?;
        s.index.later = Later::load(from)?;
        s.buds = from.ints()?.chunks_exact(2).map(|c| (c[0], c[1])).collect();
        for _ in 0..from.count(16)? {
            let [order, key, at, length, kind, n] = from.ints()?[..] else { return None };
            let name = from.bytes()?;
            let what = match kind {
                0 => What::Inode(n),
                1 => What::Data(n),
                2 => What::Name(name, n),
                _ => What::Cut(n),
            };
            s.recs.push(Rec { order, key, at, length, what });
        }
        s.dirs = Dirs::load(from)?;
        if dir != 0 {
            s.dir = Some(Dir::load(from)?);
        }
        if bytes != 0 {
            let pieces = from.pieces()?;
            let [length, next, broken] = from.ints()?[..] else { return None };
            s.bytes = Some(Bytes { pieces, length, next, broken: broken != 0 });
        }
        for _ in 0..from.count(16)? {
            s.found.push_back((from.int()?, from.bytes()?));
        }
        for _ in 0..from.count(16)? {
            s.links.insert(from.int()?, from.bytes()?);
        }
        Some(s)
    }
}
