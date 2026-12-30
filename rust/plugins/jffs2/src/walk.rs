//! All nodes first, and then one directory after the other, with what the newest nodes say.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

use crate::node::*;
use crate::scan::{Found, Scan};

const ROOT: u32 = 1;
const WINDOW: u64 = 1 << 20;
/// Nodes that are remembered.
const RECORDS: u64 = 1 << 20;
/// Attributes of one file that are shown.
const ATTRIBUTES: usize = 256;
/// What names of attributes begin with.
const PREFIXES: [&str; 6] = ["", "user.", "security.", "system.posix_acl_access", "system.posix_acl_default", "trusted."];

const NO_NODES: &str = "there is no node of JFFS2 at the beginning";
const DAMAGED: &str = "some nodes are damaged, and what was in them is missing, or older";
const MANY: &str = "there are more nodes than are remembered";
const NO_INODE: &str = "its inode is missing or damaged";
const NO_CODEC: &str = "the compression of some of its bytes is not known";
const NO_TARGET: &str = "where it leads to is missing";

/// The newest state of a name: its version, and its inode.
type Names = BTreeMap<(u32, Vec<u8>), (u32, u32)>;

#[derive(Default)]
pub struct Jffs2 {
    begun: bool,
    listed: bool,
    scan: Scan,
    names: Names,
    /// By inode and version; if two have the same, the later one counts.
    parts: BTreeMap<(u32, u32), Part>,
    /// Attributes: version, place and length.
    values: BTreeMap<u32, (u32, u64, u64)>,
    /// Those of an inode, and the highest number.
    owned: BTreeMap<(u32, u32), u32>,
    /// How many names an inode has, if it has more than one, and the first one that was shown.
    links: BTreeMap<u32, (u64, Vec<u8>)>,
    dirs: Dirs,
    dir: Option<Dir>,
    found: VecDeque<(u32, Vec<u8>)>,
}

impl Jffs2 {
    fn take(&mut self, x: Found) {
        match x {
            Found::Block => {}
            Found::Name(n) => {
                let e = self.names.entry((n.parent, n.name)).or_insert((n.version, n.inode));
                if n.version >= e.0 {
                    *e = (n.version, n.inode);
                }
            }
            Found::Inode(n, p) => {
                self.parts.insert((n, p.version), p);
            }
            Found::Attribute(n, version, at, length) => {
                let e = self.values.entry(n).or_insert((version, at, length));
                if version >= e.0 {
                    *e = (version, at, length);
                }
            }
            Found::Of(inode, value, order) => {
                let e = self.owned.entry((inode, value)).or_insert(order);
                *e = order.max(*e);
            }
        }
    }

    fn list(&mut self) {
        let mut count: BTreeMap<u32, u64> = BTreeMap::new();
        for (_, inode) in self.names.values().filter(|(_, i)| *i != 0) {
            *count.entry(*inode).or_default() += 1;
        }
        self.links = count.into_iter().filter(|(_, n)| *n > 1).map(|(i, n)| (i, (n, Vec::new()))).collect();
        self.dirs = Dirs::root(ROOT.into());
        self.listed = true;
    }

    fn parts(&self, inode: u32) -> impl DoubleEndedIterator<Item = &Part> {
        self.parts.range((inode, 0)..=(inode, u32::MAX)).map(|(_, p)| p)
    }

    /// The bytes of a file: the newest ones, and zeros where nothing is.
    fn bytes(&self, inode: u32, size: u64) -> (Vec<Piece>, bool) {
        let (mut taken, mut all, mut known) = (Taken::default(), Vec::new(), true);
        for p in self.parts(inode).rev() {
            let (start, end) = (u64::from(p.from), (u64::from(p.from) + u64::from(p.length)).min(size));
            let free: Vec<_> = if start < end { taken.free(start, end).collect() } else { continue };
            for (at, n) in free {
                let (skip, data) = (at - start, p.at + INODE as u64);
                let piece = match p.codec {
                    0 if u64::from(p.packed) >= skip + n => Piece::Disk(data + skip, n),
                    1 => Piece::Zeros(n),
                    2 | 3 | 5..=8 => Piece::Packed(Packed { codec: [0, 0, 0, 1, 0, 2, 3, 4, 5][usize::from(p.codec)], at: data, packed: p.packed.into(), skip, length: n }),
                    _ => {
                        known = false;
                        continue;
                    }
                };
                all.push((at, piece));
            }
            taken.all(start, end - start);
        }
        all.sort_by_key(|(at, _)| *at);
        let (mut out, mut length) = (Vec::new(), 0);
        for (at, p) in all.into_iter().chain([(size, Piece::Zeros(0))]) {
            add_piece(&mut out, Piece::Zeros(at - length));
            length = at + p.length();
            add_piece(&mut out, p);
        }
        (out, known)
    }

    fn attributes(&self, f: &File, inode: u32) -> Result<Vec<(Vec<u8>, Say)>, Miss> {
        let (mut out, o, mut miss) = (Vec::new(), self.scan.order, false);
        // An odd number takes it away.
        for ((_, value), _) in self.owned.range((inode, 0)..=(inode, u32::MAX)).filter(|(_, n)| *n & 1 == 0).take(ATTRIBUTES) {
            let Some(&(version, at, n)) = self.values.get(value) else { continue };
            if version == u32::MAX {
                continue;
            }
            match f.get(at, n) {
                Err(Miss::Need) => miss = true,
                Err(Miss::Cut) => {}
                Ok(b) => {
                    let (prefix, long, value) = (usize::from(b[20]), usize::from(b[21]), usize::from(o.n16(b, 22)));
                    let name = [PREFIXES.get(prefix).unwrap_or(&"").as_bytes(), &b[ATTRIBUTE..][..long]].concat();
                    out.push((name, Say::Bytes(b[ATTRIBUTE + long + 1..][..value].to_vec())));
                }
            }
        }
        if miss {
            return Err(Miss::Need);
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out.dedup_by(|a, b| a.0 == b.0);
        Ok(out)
    }

    fn entry(&mut self, f: &File, dir: &Dir) -> Result<Vec<Give>, Miss> {
        let Some((inode, name)) = self.found.front() else { return Ok(Vec::new()) };
        let (inode, o) = (*inode, self.scan.order);
        // Those of the next names are asked for as well.
        for (next, _) in self.found.iter().take(32) {
            if let Some(p) = self.parts(*next).next_back() {
                let _ = f.around(p.at, INODE as u64);
            }
        }
        let (path, wrong) = dir.join(name);
        let Some(last) = self.parts(inode).next_back().copied() else {
            let mut node = Node::entry(vec![("name", Say::Text(path)), ("typeflag", Say::Word("other")), ("inode", Say::Int(inode.into()))]);
            node.error(ErrorCode::Malformed, NO_INODE);
            self.found.pop_front();
            return Ok(vec![Give::Node(node)]);
        };
        let b = f.around(last.at, INODE as u64)?;
        let (mode, size) = (o.n32(b, 20), u64::from(o.n32(b, 28)));
        let kind = mode >> 12 & 15;
        let data = if matches!(kind, 2 | 6 | 10) && last.codec == 0 { f.get(last.at + INODE as u64, last.packed.min(4096).into())? } else { &[] };
        let attributes = self.attributes(f, inode)?;

        let mut v: Fields = vec![("name", Say::Text(path.clone()))];
        if kind == 8 {
            v.push(("size", Say::Int(size)));
        }
        v.extend([("mode", mode & 0o7777), ("uid", o.n16(b, 24).into()), ("gid", o.n16(b, 26).into()), ("mtime", o.n32(b, 36)), ("atime", o.n32(b, 32)), ("ctime", o.n32(b, 40))].map(|(k, n)| (k, Say::Int(n.into()))));
        let first = self.links.get(&inode).map(|l| l.1.clone()).filter(|p| !p.is_empty() && kind != 4);
        let word = match kind {
            _ if first.is_some() => "hardlink",
            1 => "fifo",
            2 => "chardev",
            4 => "directory",
            6 => "blockdev",
            8 => "regular",
            10 => "symlink",
            12 => "socket",
            _ => "other",
        };
        v.extend([("typeflag", Say::Word(word)), ("inode", Say::Int(inode.into()))]);
        if kind == 2 || kind == 6 {
            let (major, minor) = match data.len() {
                0..4 => (o.n16(data, 0) >> 8, u32::from(o.n16(data, 0) & 0xff)),
                _ => ((o.n32(data, 0) >> 8 & 0xfff) as u16, o.n32(data, 0) & 0xff | o.n32(data, 0) >> 12 & 0xfff00),
            };
            v.push(("rdev", Say::Ints(vec![major.into(), minor.into()])));
        }
        if !attributes.is_empty() {
            v.push(("xattrs", Say::Map(attributes)));
        }
        let mut node = Node::entry(v);
        if let Some((code, message)) = wrong {
            node.error(code, message);
        }
        if let Some(first) = first {
            node.value.extend([("linkname", Say::Text(first.clone())), ("link", Say::Word("hard")), ("target", Say::Text(first))]);
        } else if kind == 10 {
            if data.is_empty() {
                node.error(ErrorCode::Malformed, NO_TARGET);
            }
            node.value.push(("linkname", Say::Text(data.to_vec())));
        } else if kind == 4 {
            let own = node.error.take();
            self.dirs.found(dir, path.clone(), inode.into(), &mut node);
            node.error = own.or(node.error);
        } else if kind == 8 {
            let (pieces, known) = self.bytes(inode, size);
            if !known {
                node.error(ErrorCode::Unsupported, NO_CODEC);
            }
            node.data = known.then_some(pieces);
        }
        if let Some(l) = self.links.get_mut(&inode).filter(|l| l.1.is_empty()) {
            l.1 = path;
        }
        self.found.pop_front();
        Ok(vec![Give::Node(node)])
    }
}

impl Volume for Jffs2 {
    const ID: &'static str = "jffs2";
    const MESSAGES: &'static [&'static str] = &[NO_NODES, DAMAGED, MANY, NO_INODE, NO_CODEC, NO_TARGET];
    const CUT: &'static str = "the disk ends inside a node";
    /// The numbers of OpenWrt's LZMA are not on the chip.
    const CODECS: &'static [Codec] = &[("rtime", "rtime", &[]), ("rtime", "rubinmips", &[]), ("rtime", "dynrubin", &[]), ("deflate", "zlib", &[]), ("lzo", "", &[]), ("lzma", "raw", &[0, 0, 0, 1, 0])];

    fn new() -> Self {
        Jffs2::default()
    }

    fn used(&self, whole: u64) -> u64 {
        self.scan.whole().min(whole)
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        if !self.begun {
            let b = f.up_to(0, HEAD as u64)?;
            let Some(order) = Order::of(b).filter(|o| o.header(b).is_some()) else { return bad(NO_NODES) };
            (self.scan.order, self.begun) = (order, true);
            return Ok(Some(vec![Give::Set("byte_order", Say::Word(if order.big { "big" } else { "little" }))]));
        }
        if !self.listed {
            let (mut s, mut out) = (self.scan, Vec::new());
            if s.at < f.end() && !s.over && s.nodes < RECORDS {
                let b = f.up_to(s.at, WINDOW)?;
                let last = s.at + b.len() as u64 >= f.end();
                s.window(b, s.at, last, |x| self.take(x));
                self.scan = s;
                return Ok(Some(out));
            }
            out.extend(s.erase().map(|n| Give::Set("erase_size", Say::Int(n))));
            out.extend([("records", s.nodes), ("damaged", s.damaged)].map(|(k, n)| Give::Set(k, Say::Int(n))));
            if s.nodes >= RECORDS {
                out.push(Give::Error(ErrorCode::Limit, MANY));
            }
            if s.cut {
                out.push(Give::Error(ErrorCode::Truncated, Self::CUT));
            }
            if s.damaged > 0 {
                out.push(Give::Error(ErrorCode::Malformed, DAMAGED));
            }
            self.list();
            return Ok(Some(out));
        }
        if let Some(dir) = self.dir.clone() {
            if !self.found.is_empty() {
                return Ok(Some(self.entry(f, &dir)?));
            }
            self.dir = None;
        }
        let Some(dir) = self.dirs.take() else { return Ok(None) };
        let id = dir.id as u32;
        let names = self.names.range((id, Vec::new())..).take_while(|((p, _), _)| *p == id).filter(|(_, (_, i))| *i != 0);
        self.found = names.map(|((_, name), (_, i))| (*i, name.clone())).collect();
        self.dir = Some(dir);
        Ok(Some(Vec::new()))
    }

    fn save(&self, to: &mut Saver) {
        to.ints(&[self.begun.into(), self.listed.into(), self.dir.is_some().into()]);
        self.scan.save(to);
        to.int(self.names.len() as u64);
        for ((parent, name), (version, inode)) in &self.names {
            to.ints(&[*parent, *version, *inode].map(u64::from));
            to.bytes(name);
        }
        to.ints(&self.parts.iter().flat_map(|((n, v), p)| [(*n).into(), (*v).into(), p.at, p.from.into(), p.packed.into(), p.length.into(), p.codec.into()]).collect::<Vec<_>>());
        to.ints(&self.values.iter().flat_map(|(n, (v, at, l))| [(*n).into(), (*v).into(), *at, *l]).collect::<Vec<_>>());
        to.ints(&self.owned.iter().flat_map(|((i, n), o)| [*i, *n, *o].map(u64::from)).collect::<Vec<_>>());
        to.int(self.links.len() as u64);
        for (i, (n, path)) in &self.links {
            to.ints(&[(*i).into(), *n]);
            to.bytes(path);
        }
        self.dirs.save(to);
        self.dir.iter().for_each(|d| d.save(to));
        to.int(self.found.len() as u64);
        for (i, name) in &self.found {
            to.int((*i).into());
            to.bytes(name);
        }
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [begun, listed, dir] = from.ints()?[..] else { return None };
        let mut s = Jffs2 { begun: begun != 0, listed: listed != 0, scan: Scan::load(from)?, ..Jffs2::default() };
        for _ in 0..from.count(16)? {
            let [parent, version, inode] = from.ints()?[..] else { return None };
            s.names.insert((parent as u32, from.bytes()?), (version as u32, inode as u32));
        }
        for c in from.ints()?.chunks_exact(7) {
            s.parts.insert((c[0] as u32, c[1] as u32), Part { version: c[1] as u32, at: c[2], from: c[3] as u32, packed: c[4] as u32, length: c[5] as u32, codec: c[6] as u8 });
        }
        s.values = from.ints()?.chunks_exact(4).map(|c| (c[0] as u32, (c[1] as u32, c[2], c[3]))).collect();
        s.owned = from.ints()?.chunks_exact(3).map(|c| ((c[0] as u32, c[1] as u32), c[2] as u32)).collect();
        for _ in 0..from.count(16)? {
            let [i, n] = from.ints()?[..] else { return None };
            s.links.insert(i as u32, (n, from.bytes()?));
        }
        s.dirs = Dirs::load(from)?;
        if dir != 0 {
            s.dir = Some(Dir::load(from)?);
        }
        for _ in 0..from.count(16)? {
            s.found.push_back((from.int()? as u32, from.bytes()?));
        }
        Some(s)
    }
}
