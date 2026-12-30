//! From the superblock through the directories to the files.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Place, Say};
use pparse_sdk::fs::*;
use pparse_sdk::msg::{ErrorCode, Span};
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad, unsupported};

use crate::inode::{Inode, Places};
use crate::map::{DISK, INDEX, INLINE, KEY, LAYOUT, NO_PACKED, PLAIN, Plan};
use crate::sb::{COMPRESSIONS, CONFIGS, FEATURES, LENGTH, MAGIC, METABOX, PLACE, PLAIN_PREFIXES, Sb, n16, n32, n64, right, up};

const NO_SB: &str = "there is no superblock of EROFS";
const SUM: &str = "the checksum of the superblock is wrong";
const FEATURE: &str = "the file system has features that this parser doesn't know: see unknown_features";
const NO_ROOT: &str = "the root is no directory";
const NO_METABOX: &str = "the part with the packed inodes can't be read";
const CUT_INODE: &str = "the disk ends before its inode";
const NO_INODE: &str = "there is no such inode";
const DIR: &str = "a block of the directory is damaged";
const MANY: &str = "the directories are longer than what is read";
const FIELDS: &str = "its attributes are damaged";
const LINK: &str = "the target of the link can't be read";

/// Damaged blocks of a directory, after which the rest isn't read.
const DAMAGED: u64 = 16;
/// How many times larger than the disk all directories may be.
const LARGER: u64 = 64;
/// Names of links that are remembered.
const LINKS: usize = 1 << 16;
/// The longest target of a link, and an entry of a directory.
const TARGET: u64 = 4096;
const ENTRY: usize = 12;

#[derive(Default)]
pub struct Erofs {
    sb: Option<Sb>,
    ready: bool,
    ended: bool,
    dictionary: u64,
    metabox: Option<Own>,
    packed: Option<Own>,
    prefixes: Vec<(u8, Vec<u8>)>,
    dirs: Dirs,
    dir: Option<Dir>,
    /// How far it is read.
    pos: u64,
    /// Its damaged blocks, and the bytes of all directories so far.
    damaged: u64,
    names: u64,
    found: VecDeque<(u64, Vec<u8>)>,
    links: BTreeMap<u64, Vec<u8>>,
}

/// `None` for what isn't there.
fn there<T>(x: Result<T, Miss>) -> Result<Option<T>, Miss> {
    match x {
        Err(Miss::Cut) => Ok(None),
        x => x.map(Some),
    }
}

/// The same for what is damaged, too.
fn fine<T>(x: Result<T, Stop>) -> Result<Option<T>, Miss> {
    match x {
        Err(Stop::Miss(Miss::Need)) => Err(Miss::Need),
        x => Ok(x.ok()),
    }
}

/// The names in one block of a directory, with the numbers of their inodes; false if they can't all be right.
fn names(b: &[u8]) -> (Vec<(u64, Vec<u8>)>, bool) {
    let first = n16(b, 8) as usize;
    if first < ENTRY || first % ENTRY != 0 || first > b.len() {
        return (Vec::new(), false);
    }
    let (count, mut out) = (first / ENTRY, Vec::new());
    for i in 0..count {
        let from = n16(b, i * ENTRY + 8) as usize;
        let to = if i + 1 < count { n16(b, (i + 1) * ENTRY + 8) as usize } else { b.len() };
        let Some(name) = b.get(from..to) else { return (out, false) };
        let name = name.split(|c| *c == 0).next().unwrap_or(&[]);
        if name != b"." && name != b".." {
            out.push((n64(b, i * ENTRY), name.to_vec()));
        }
    }
    (out, true)
}

impl Erofs {
    fn start(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let b = f.up_to(PLACE, LENGTH)?;
        if (b.len() as u64) < LENGTH && b.starts_with(MAGIC) {
            return Err(Miss::Cut.into());
        }
        let Some(sb) = Sb::parse(b) else { return bad(NO_SB) };
        let mut out = Vec::new();
        if let Some(n) = sb.checked()
            && !there(f.get(PLACE, n))?.is_some_and(right)
        {
            out.push(Give::Error(ErrorCode::Malformed, SUM));
        }
        let text = |r: core::ops::Range<usize>| sb.uuid[r].iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().concat();
        if sb.uuid != [0; 16] {
            let uuid = [text(0..4), text(4..6), text(6..8), text(8..10), text(10..16)].join("-");
            out.push(Give::Set("uuid", Say::Text(uuid.into_bytes())));
        }
        let label = sb.label.split(|c| *c == 0).next().unwrap_or(&[]);
        out.extend((!label.is_empty()).then(|| Give::Set("label", Say::Text(label.to_vec()))));
        out.extend([("block_size", sb.block()), ("inodes", sb.inodes), ("size", sb.size())].map(|(k, n)| Give::Set(k, Say::Int(n))));
        out.push(Give::Set("crtime", Say::Num((sb.epoch as i64).wrapping_add(sb.built as i64).into())));
        if sb.has(CONFIGS) {
            let all = COMPRESSIONS.iter().zip(0..).filter(|(_, i)| sb.compressions >> i & 1 != 0).map(|(w, _)| *w).collect();
            out.push(Give::Set("compression", Say::Words(all)));
        }
        out.push(Give::Set("features", Say::Words(FEATURES.iter().filter(|(b, _)| sb.has(*b)).map(|(_, w)| *w).collect())));
        if sb.unknown() != 0 {
            out.extend([Give::Set("unknown_features", Say::Text(format!("{:#x}", sb.unknown()).into_bytes())), Give::Error(ErrorCode::Unsupported, FEATURE)]);
            self.ended = true;
            self.sb = Some(sb);
            return Ok(out);
        }
        let mut devices = Vec::new();
        for i in 0..sb.devices.min(256) {
            let Some(b) = there(f.get(sb.slots + 128 * i, 128))? else { break };
            let name = b[..64].split(|c| *c == 0).next().unwrap_or(&[]).to_vec();
            devices.push(Say::Map(vec![(b"name".to_vec(), Say::Text(name)), (b"size".to_vec(), Say::Int(n32(b, 64) << sb.bits))]));
        }
        out.extend((!devices.is_empty()).then_some(Give::Set("devices", Say::All(devices))));
        if sb.size() > f.end() {
            out.push(Give::Error(ErrorCode::Truncated, Self::CUT));
        }
        self.dirs = Dirs::root(sb.root);
        self.sb = Some(sb);
        Ok(out)
    }

    /// What is needed before the first file: the configuration of LZMA, the two hidden files, and the long beginnings of the names of attributes.
    fn prepare(&mut self, f: &File, s: &Sources) -> Result<Vec<Give>, Miss> {
        let sb = self.sb.clone().unwrap_or_default();
        let mut out = Vec::new();
        self.dictionary = 0;
        let mut at = sb.end;
        for i in 0..16 {
            if sb.compressions >> i & 1 != 0 {
                at = up(at, 4);
                let Some(n) = there(f.uint(at, 2))? else { break };
                if i == 1 {
                    self.dictionary = there(f.u32(at + 2))?.unwrap_or(0);
                }
                at += 2 + n;
            }
        }
        if sb.has(METABOX) {
            self.metabox = None;
            // Its own inode isn't in it.
            if let Some(i) = there(self.inode(f, s, sb.metabox & !(1 << 63)))?.flatten() {
                self.metabox = fine(self.own(f, s, &i))?;
            }
            if self.metabox.is_none() {
                out.push(Give::Error(ErrorCode::Malformed, NO_METABOX));
            }
        }
        if sb.packed != 0 {
            self.packed = None;
            if let Some(i) = there(self.inode(f, s, sb.packed))?.flatten() {
                self.packed = fine(self.own(f, s, &i))?;
            }
        }
        if sb.prefixes > 0 {
            let plain = sb.compat & PLAIN_PREFIXES != 0;
            let own = self.metabox.as_ref().filter(|_| sb.has(METABOX)).or(self.packed.as_ref()).filter(|_| !plain);
            let made = match own {
                Some(o) => there(s.file(o))?,
                None => None,
            };
            let (f, mut at) = (if own.is_some() { made.as_ref() } else { Some(f) }, sb.prefix_place);
            self.prefixes.clear();
            for _ in 0..sb.prefixes {
                let Some(b) = f.map(|f| f.uint(at, 2).and_then(|n| f.get(at + 2, n))).map_or(Ok(None), there)?.filter(|b| !b.is_empty()) else { break };
                self.prefixes.push((b[0], b[1..].to_vec()));
                at = up(at + 2 + b.len() as u64, 4);
            }
        }
        Ok(out)
    }

    fn with<T>(&self, f: &File, s: &Sources, get: impl FnOnce(&Places) -> Result<T, Miss>) -> Result<T, Miss> {
        let Some(sb) = &self.sb else { return Err(Miss::Cut) };
        let metabox = match &self.metabox {
            Some(own) => there(s.file(own))?,
            None => None,
        };
        get(&Places { disk: f, metabox: metabox.as_ref(), sb, prefixes: &self.prefixes })
    }

    /// The inode with its index.
    fn inode(&self, f: &File, s: &Sources, number: u64) -> Result<Option<Inode>, Miss> {
        self.with(f, s, |p| Inode::read(p, number))
    }

    /// The source for the bytes of a file.
    fn own(&self, f: &File, s: &Sources, i: &Inode) -> Result<Own, Stop> {
        let mut plan = Plan { dictionary: self.dictionary, ..i.plan };
        let whole = match self.metabox.as_ref().filter(|_| i.in_metabox) {
            Some(own) => {
                plan.complete(&s.file(own)?)?;
                s.span(own)?
            }
            None => {
                plan.complete(f)?;
                s.disk()
            }
        };
        let at = plan.at.min(whole.length);
        let mut inputs = vec![Span { offset: whole.offset + at, length: KEY.min(whole.length - at), ..whole }, s.disk()];
        if plan.in_parts() {
            let Some(own) = &self.packed else { return bad(NO_PACKED) };
            inputs.push(s.span(own)?);
        }
        plan.home = DISK as u64;
        if i.in_metabox {
            plan.home = inputs.len() as u64;
            inputs.push(whole);
        }
        Ok(Own { note: plan.note(), length: plan.size, inputs })
    }

    /// `length` bytes of a file from `pos` on, which are in one block or in the source for all of them.
    fn bytes(&self, f: &File, s: &Sources, i: &Inode, pos: u64, length: u64) -> Result<Vec<u8>, Stop> {
        let p = &i.plan;
        if p.layout == PLAIN || p.layout == INLINE {
            let flat = p.flat();
            if pos >= flat && p.layout == INLINE {
                return Ok(self.with(f, s, |all| all.metabox.filter(|_| i.in_metabox).unwrap_or(f).get(p.body.saturating_add(pos - flat), length).map(<[u8]>::to_vec))?);
            }
            if pos + length <= flat && p.start != u64::MAX {
                return Ok(f.near(p.start.saturating_mul(1 << p.bits).saturating_add(pos), length, length)?.to_vec());
            }
        }
        Ok(s.file(&self.own(f, s, i)?)?.get(pos, length)?.to_vec())
    }

    /// The bytes of a regular file, as pieces if they are on the disk as they are.
    fn data(&self, f: &File, s: &Sources, i: &Inode, node: &mut Node) -> Result<(), Miss> {
        let p = &i.plan;
        node.data = Some(Vec::new());
        if p.size == 0 {
            return Ok(());
        }
        let block = 1 << p.bits;
        let rest = p.size - p.flat();
        if p.layout == INLINE && p.body % block + rest > block {
            node.error(ErrorCode::Malformed, LAYOUT);
        } else if matches!(p.layout, PLAIN | INLINE) && !(p.start == u64::MAX || i.in_metabox && rest > 0) {
            let mut pieces = Vec::new();
            add_piece(&mut pieces, Piece::Disk(p.start.saturating_mul(block), p.flat()));
            add_piece(&mut pieces, Piece::Disk(p.body, rest));
            node.data = Some(pieces);
        } else {
            match self.own(f, s, i) {
                Ok(own) => (node.data, node.own) = (None, Some(own)),
                Err(Stop::Miss(Miss::Need)) => return Err(Miss::Need),
                Err(Stop::Miss(Miss::Cut)) => node.error(ErrorCode::Truncated, INDEX),
                Err(Stop::Bad(code, message)) => node.error(code, message),
            }
        }
        Ok(())
    }

    /// The name at the front of `found`.
    fn entry(&mut self, f: &File, s: &Sources, dir: &Dir) -> Result<Vec<Give>, Miss> {
        let Some((number, name)) = self.found.front().cloned() else { return Ok(Vec::new()) };
        let (mut code, mut message) = (ErrorCode::Malformed, NO_INODE);
        let i = match self.inode(f, s, number) {
            Err(Miss::Cut) => {
                (code, message) = (ErrorCode::Truncated, CUT_INODE);
                None
            }
            Err(m) => {
                // Those of the next names are asked for as well.
                for (n, _) in self.found.iter().skip(1).take(64) {
                    let _ = self.inode(f, s, *n);
                }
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
        let first = if i.links > 1 && !i.is(4) { self.links.get(&number).cloned() } else { None };
        let mut node = Node::entry(i.value(path.clone()));
        if let Some((code, message)) = wrong {
            node.error(code, message);
        }
        let (attributes, right) = self.with(f, s, |p| i.attributes(p))?;
        if !attributes.is_empty() {
            node.value.push(("xattrs", Say::Map(attributes)));
        }
        if let Some(first) = first {
            for (k, v) in &mut node.value {
                if *k == "typeflag" {
                    *v = Say::Word("hardlink");
                }
            }
            node.value.extend([("linkname", Say::Text(first.clone())), ("link", Say::Word("hard")), ("target", Say::Text(first))]);
        } else if i.is(10) {
            match fine(self.bytes(f, s, &i, 0, i.plan.size.min(TARGET)))? {
                Some(t) => node.value.push(("linkname", Say::Text(t))),
                None => node.error(ErrorCode::Malformed, LINK),
            }
        } else if i.is(4) {
            let own = node.error.take();
            self.dirs.found(dir, path.clone(), number, &mut node);
            node.error = own.or(node.error);
        } else if i.is(8) {
            self.data(f, s, &i, &mut node)?;
        }
        if !right {
            node.error(ErrorCode::Malformed, FIELDS);
        }
        if i.links > 1 && !i.is(4) && self.links.len() < LINKS {
            self.links.entry(number).or_insert(path);
        }
        self.found.pop_front();
        Ok(vec![Give::Node(node)])
    }

    /// The next block of names.
    fn block(&mut self, f: &File, s: &Sources, dir: &Dir) -> Result<Vec<Give>, Miss> {
        let i = there(self.inode(f, s, dir.id))?.flatten().filter(|i| i.is(4));
        let Some(i) = i else {
            // Of others it was said where their name is.
            self.dir = None;
            return Ok(if dir.path.is_empty() { vec![Give::Error(ErrorCode::Malformed, NO_ROOT)] } else { Vec::new() });
        };
        if self.pos >= i.plan.size {
            self.dir = None;
            return Ok(Vec::new());
        }
        if self.names > f.end().max(1 << 20).saturating_mul(LARGER) {
            self.dir = None;
            self.ended = true;
            return Ok(vec![Give::Error(ErrorCode::Limit, MANY)]);
        }
        let length = (i.plan.size - self.pos).min(1 << i.plan.bits);
        let b = fine(self.bytes(f, s, &i, self.pos, length))?;
        let (some, right) = b.as_ref().map_or((Vec::new(), false), |b| names(b));
        self.pos += length;
        self.names += length;
        self.damaged += u64::from(!right);
        if b.is_none() || self.damaged >= DAMAGED {
            // Nothing behind it is there, either.
            self.pos = u64::MAX;
        }
        self.found.extend(some);
        Ok(if right || self.damaged > 1 { Vec::new() } else { vec![Give::Error(ErrorCode::Malformed, DIR)] })
    }
}

impl Volume for Erofs {
    const ID: &'static str = "erofs";
    const MESSAGES: &'static [&'static str] = &[NO_SB, SUM, FEATURE, NO_ROOT, NO_METABOX, CUT_INODE, NO_INODE, DIR, MANY, FIELDS, LINK, INDEX, LAYOUT, NO_PACKED];
    const CUT: &'static str = "the disk ends before the file system does";

    fn new() -> Self {
        Erofs::default()
    }

    fn used(&self, _: u64) -> u64 {
        self.sb.as_ref().map_or(0, Sb::size)
    }

    fn next(&mut self, _: &File) -> Result<Option<Vec<Give>>, Stop> {
        Ok(None)
    }

    fn next_from(&mut self, f: &File, _: &Blocks, s: &Sources) -> Result<Option<Vec<Give>>, Stop> {
        if self.sb.is_none() {
            return self.start(f).map(Some);
        }
        if self.ended {
            return Ok(None);
        }
        if !self.ready {
            let out = self.prepare(f, s)?;
            self.ready = true;
            return Ok(Some(out));
        }
        if let Some(dir) = self.dir.clone() {
            let out = if self.found.is_empty() { self.block(f, s, &dir)? } else { self.entry(f, s, &dir)? };
            return Ok(Some(out));
        }
        (self.dir, self.pos, self.damaged) = (self.dirs.take(), 0, 0);
        Ok(self.dir.is_some().then(Vec::new))
    }

    fn map(note: &[u64], offset: u64, length: u64, files: &[File]) -> Result<Vec<Place>, Stop> {
        Plan::read(note).map_or_else(|| unsupported(LAYOUT), |p| p.places(offset, length, files))
    }

    fn save(&self, to: &mut Saver) {
        to.ints(&[self.sb.is_some().into(), self.ready.into(), self.ended.into(), self.dictionary, self.dir.is_some().into(), self.pos, self.damaged, self.names, self.prefixes.len() as u64, self.found.len() as u64, self.links.len() as u64]);
        if let Some(s) = &self.sb {
            to.ints(&[
                s.bits, s.compat, s.features, s.root, s.inodes, s.epoch, s.nanoseconds, s.built, s.blocks, s.meta, s.shared, s.compressions, s.devices, s.slots, s.prefixes, s.prefix_place, s.packed, s.metabox, s.end,
            ]);
        }
        Own::save_some(self.metabox.as_ref(), to);
        Own::save_some(self.packed.as_ref(), to);
        for (n, b) in &self.prefixes {
            to.int((*n).into());
            to.bytes(b);
        }
        self.dirs.save(to);
        self.dir.iter().for_each(|d| d.save(to));
        for (n, name) in &self.found {
            to.int(*n);
            to.bytes(name);
        }
        for (n, path) in &self.links {
            to.int(*n);
            to.bytes(path);
        }
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [some, ready, ended, dictionary, dir, pos, damaged, names, prefixes, found, links] = from.ints()?[..] else { return None };
        let mut e = Erofs { ready: ready != 0, ended: ended != 0, dictionary, pos, damaged, names, ..Erofs::default() };
        if some != 0 {
            let [bits, compat, features, root, inodes, epoch, nanoseconds, built, blocks, meta, shared, compressions, devices, slots, prefixes, prefix_place, packed, metabox, end] = from.ints()?[..] else { return None };
            // Its names were said already.
            e.sb = Some(Sb { bits, compat, features, root, inodes, epoch, nanoseconds, built, blocks, meta, shared, uuid: [0; 16], label: [0; 16], compressions, devices, slots, prefixes, prefix_place, packed, metabox, end });
        }
        (e.metabox, e.packed) = (Own::load_some(from)?, Own::load_some(from)?);
        for _ in 0..prefixes {
            e.prefixes.push((from.int()? as u8, from.bytes()?));
        }
        e.dirs = Dirs::load(from)?;
        if dir != 0 {
            e.dir = Some(Dir::load(from)?);
        }
        for _ in 0..found {
            e.found.push_back((from.int()?, from.bytes()?));
        }
        for _ in 0..links {
            e.links.insert(from.int()?, from.bytes()?);
        }
        Some(e)
    }
}
