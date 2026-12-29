//! From one directory to the next, and along the clusters of each file.

use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

use crate::boot::{Boot, trim};
use crate::names::{Long, short};

/// A directory has at most this many entries of 32 bytes.
const ENTRIES: u64 = 65536;
const BLOCK: u64 = 4096;
const CUT_DIR: &str = "the disk ends before the directory does";
const DIR_SIZE: &str = "a directory without a place";

/// An entry whose clusters are still to be followed.
struct Found {
    entry: Vec<u8>,
    /// In UTF-8, or the bytes of a short name.
    name: Vec<u8>,
    short: Option<Vec<u8>>,
}

#[derive(Default)]
pub struct Fat {
    started: bool,
    ended: bool,
    boot: Boot,
    dirs: Dirs,
    /// The pieces of the directories that are to be read, in the same order as in `dirs`.
    maps: VecDeque<Vec<Piece>>,
    dir: Option<Dir>,
    map: Vec<Piece>,
    pos: u64,
    /// All blocks of the directory were read.
    over: bool,
    long: Long,
    found: VecDeque<Found>,
    chain: Option<Chain>,
    taken: Taken,
    label: bool,
}

fn n16(e: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([e[at], e[at + 1]])
}

fn is_dir(e: &[u8]) -> bool {
    e[11] & 0x10 != 0
}

fn size(e: &[u8]) -> u64 {
    u64::from(n16(e, 28)) | u64::from(n16(e, 30)) << 16
}

fn first(e: &[u8], bits: u64) -> u64 {
    u64::from(n16(e, 26)) | if bits == 32 { u64::from(n16(e, 20)) << 16 } else { 0 }
}

fn value(e: &[u8], bits: u64, path: Vec<u8>, short: Option<Vec<u8>>) -> Fields {
    let mut v = vec![("name", Say::Text(path))];
    if !is_dir(e) {
        v.push(("size", Say::Int(size(e))));
    }
    let times = [("mtime", dos_time(n16(e, 24), Some(n16(e, 22)), 0)), ("atime", dos_time(n16(e, 18), None, 0)), ("crtime", dos_time(n16(e, 16), Some(n16(e, 14)), e[13].min(199)))];
    v.extend(times.into_iter().filter_map(|(k, t)| t.map(|t| (k, Say::Text(t)))));
    v.extend([("typeflag", Say::Word(if is_dir(e) { "directory" } else { "regular" })), ("inode", Say::Int(first(e, bits)))]);
    let bits = [(1, "read-only"), (2, "hidden"), (4, "system"), (32, "archive")].into_iter().filter(|(b, _)| e[11] & b != 0).map(|(_, w)| w).collect::<Vec<_>>();
    if !bits.is_empty() {
        v.push(("attributes", Say::Words(bits)));
    }
    v.extend(short.map(|s| ("short_name", Say::Text(s))));
    v
}

impl Fat {
    fn start(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let b = f.get(0, 512)?.to_vec();
        let Some(boot) = Boot::parse(&b) else { return bad(NO_BOOT) };
        let state = boot.row(f, 1)?;
        // Below the bits that a number of a cluster has, one says that the volume was closed.
        let clean = match boot.bits {
            16 => Some(state >> 15 & 1 == 1),
            32 => Some(state >> 27 & 1 == 1),
            _ => None,
        };
        let copy = match boot.copy {
            0 => None,
            at => Some(match f.get(at, 512) {
                Err(Miss::Cut) => "cut",
                c if c? == b => "right",
                _ => "differs",
            }),
        };
        let (serial, name) = boot.names(&b);
        let mut out = vec![Give::Set("variant", Say::Word(match boot.bits { 12 => "fat12", 16 => "fat16", _ => "fat32" }))];
        if !name.is_empty() && name != b"NO NAME" {
            out.push(Give::Set("label", Say::Text(name)));
        }
        if serial != 0 {
            out.push(Give::Set("uuid", Say::Text(alloc::format!("{:04X}-{:04X}", serial >> 16, serial & 0xffff).into_bytes())));
        }
        out.extend([("sector_size", boot.sector), ("block_size", boot.cluster), ("blocks", boot.clusters), ("size", boot.end)].map(|(k, n)| Give::Set(k, Say::Int(n))));
        out.extend(clean.map(|c| Give::Set("state", Say::Word(if c { "clean" } else { "dirty" }))));
        out.extend(copy.map(|c| Give::Set("copy", Say::Word(c))));
        self.dirs = Dirs::root(boot.root_cluster);
        self.boot = boot;
        self.started = true;
        if boot.bits == 32 {
            self.chain = Some(Chain::new(boot.root_cluster, ENTRIES * 32 / boot.cluster + 1, true));
        } else {
            self.maps.push_back(vec![Piece::Disk(boot.root, boot.root_size)]);
        }
        Ok(out)
    }

    /// The next block of the directory that is being read.
    fn block(&mut self, f: &File, dir: &Dir) -> Result<Vec<Give>, Stop> {
        let (at, n) = place_of(&self.map, self.pos).unwrap_or((0, 0));
        let b = f.up_to(at, n.min(BLOCK - self.pos % BLOCK))?;
        let mut out = Vec::new();
        self.pos += b.len() as u64;
        let mut ended = b.len() < 32;
        for e in b.chunks_exact(32) {
            if e[0] == 0 {
                ended = true;
                break;
            }
            if e[11] & 0x3f == 0x0f {
                self.long.add(e);
                continue;
            }
            let long = self.long.take(e);
            let deleted = e[0] == 0xe5;
            // The name of the volume, and the two entries that lead to the directory itself and back.
            if e[11] & 8 != 0 {
                if !deleted && dir.level == 0 && !self.label {
                    self.label = true;
                    out.push(Give::Set("label", Say::Text(trim(&e[..11]))));
                }
                continue;
            }
            if e[..11] == *b".          " || e[..11] == *b"..         " {
                continue;
            }
            let short = short(e, long.as_ref().and_then(|l| l.1));
            let (name, short) = match long {
                Some((l, _)) if l != short => (l, Some(short)),
                _ => (short, None),
            };
            self.found.push_back(Found { entry: e.to_vec(), name, short });
        }
        self.over = ended;
        Ok(out)
    }

    /// The entry at the front of `found`, whose clusters are known now.
    fn entry(&mut self, f: &File, dir: &Dir, x: Found, chain: Option<Chain>) -> Give {
        let e = &x.entry;
        let (path, wrong) = dir.join(&x.name);
        let mut node = Node::entry(value(e, self.boot.bits, path.clone(), x.short));
        if e[0] == 0xe5 {
            return Give::Node(Node { list: Some("deleted"), ..node });
        }
        node.error = wrong;
        let (mut pieces, fault) = chain.map_or((Vec::new(), None), |c| (c.pieces, c.fault));
        if let Some((code, message)) = fault {
            node.error(code, message);
        }
        if !is_dir(e) {
            cut_pieces(&mut pieces, size(e));
            node.data = Some(pieces);
            return Give::Node(node);
        }
        // What can be read of a damaged directory is read. Its own error stays.
        let own = node.error.take();
        if pieces.is_empty() {
            node.error(ErrorCode::Malformed, DIR_SIZE);
        } else {
            self.dirs.found(dir, path, first(e, self.boot.bits), &mut node);
            if node.error.is_none() {
                if pieces.iter().any(|p| matches!(p, Piece::Disk(o, n) if o + n > f.end())) {
                    node.error(ErrorCode::Truncated, CUT_DIR);
                }
                self.maps.push_back(pieces);
            }
        }
        node.error = own.or(node.error);
        Give::Node(node)
    }

    /// Everything that is no file.
    fn rest(&mut self, f: &File) -> Vec<Give> {
        let b = self.boot;
        self.ended = true;
        if f.end() < b.end {
            return vec![Give::Error(ErrorCode::Truncated, Fat::CUT)];
        }
        let mut out = vec![Give::Node(Node::area("boot", 0, b.sector)), Give::Node(Node::area("table", b.sector, b.data - b.sector))];
        out.extend(free_areas(&self.taken, 2..b.clusters + 2, b.data, b.cluster));
        if f.end() > b.end {
            out.push(Give::Node(Node::area("slack", b.end, f.end() - b.end)));
        }
        out
    }
}

const NO_BOOT: &str = "the first sector is not that of a FAT file system";

impl Volume for Fat {
    const MESSAGES: &'static [&'static str] = &[NO_BOOT, CUT_DIR, DIR_SIZE, CHAIN[0], CHAIN[1], CHAIN[2]];
    const CUT: &'static str = "the disk ends before the file system does";

    fn new() -> Self {
        Fat::default()
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        if !self.started {
            return self.start(f).map(Some);
        }
        if self.ended {
            return Ok(None);
        }
        let boot = self.boot;
        if let Some(c) = &mut self.chain {
            if !c.follow(&mut self.taken, boot.cluster, |n| boot.place(n), |n| boot.link(f, n))? {
                return Ok(Some(Vec::new()));
            }
        }
        let chain = self.chain.take();
        let Some(dir) = self.dir.take() else {
            // The clusters of the root directory of FAT32.
            if let Some(c) = chain {
                self.maps.push_back(c.pieces);
                return Ok(Some(c.fault.map(|(code, m)| Give::Error(code, m)).into_iter().collect()));
            }
            if let Some(x) = self.dirs.take() {
                (self.dir, self.pos, self.over, self.long) = (Some(x), 0, false, Long::default());
                self.map = self.maps.pop_front().unwrap_or_default();
                return Ok(Some(Vec::new()));
            }
            return Ok(Some(self.rest(f)));
        };
        let Some(x) = self.found.pop_front() else {
            if self.over {
                return Ok(Some(Vec::new()));
            }
            let out = self.block(f, &dir);
            self.dir = Some(dir);
            return out.map(Some);
        };
        let (start, dir_too) = (first(&x.entry, boot.bits), is_dir(&x.entry));
        let clusters = if x.entry[0] == 0xe5 { 0 } else if dir_too { ENTRIES * 32 / boot.cluster + 1 } else { size(&x.entry).div_ceil(boot.cluster) };
        if chain.is_none() && clusters > 0 {
            self.found.push_front(x);
            self.chain = Some(Chain::new(start, clusters, dir_too));
            self.dir = Some(dir);
            return Ok(Some(Vec::new()));
        }
        let node = self.entry(f, &dir, x, chain);
        self.dir = Some(dir);
        Ok(Some(vec![node]))
    }

    fn save(&self, to: &mut Saver) {
        to.ints(&[self.started.into(), self.ended.into(), self.pos, self.label.into(), self.dir.is_some().into(), self.chain.is_some().into(), self.found.len() as u64, self.maps.len() as u64, self.over.into()]);
        let mut b = self.boot;
        to.ints(&b.numbers().map(|n| *n));
        self.dirs.save(to);
        self.maps.iter().for_each(|m| to.pieces(m));
        to.pieces(&self.map);
        self.long.save(to);
        self.taken.save(to);
        if let Some(d) = &self.dir {
            d.save(to);
        }
        if let Some(c) = &self.chain {
            c.save(to);
        }
        for x in &self.found {
            to.bytes(&x.entry);
            to.bytes(&x.name);
            to.bytes(x.short.as_deref().unwrap_or(&[]));
        }
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [started, ended, pos, label, dir, chain, found, maps, over] = from.ints()?[..] else { return None };
        let mut s = Fat { started: started != 0, ended: ended != 0, pos, label: label != 0, over: over != 0, ..Fat::default() };
        let numbers = from.ints()?;
        for (to, n) in s.boot.numbers().into_iter().zip(numbers) {
            *to = n;
        }
        s.dirs = Dirs::load(from)?;
        s.maps = (0..maps).map(|_| from.pieces()).collect::<Option<_>>()?;
        s.map = from.pieces()?;
        s.long = Long::load(from)?;
        s.taken = Taken::load(from)?;
        if dir != 0 {
            s.dir = Some(Dir::load(from)?);
        }
        if chain != 0 {
            s.chain = Some(Chain::load(from)?);
        }
        for _ in 0..found {
            let (entry, name, short) = (from.bytes()?, from.bytes()?, from.bytes()?);
            if entry.len() != 32 {
                return None;
            }
            s.found.push_back(Found { entry, name, short: (!short.is_empty()).then_some(short) });
        }
        Some(s)
    }
}
