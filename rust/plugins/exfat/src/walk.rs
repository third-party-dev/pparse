//! From one directory to the next, and to the clusters of each file: along the table, or in a row.

use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::Say;
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

use crate::boot::{self, Boot};
use crate::set::{FILE, IN_USE, Set, goes_on};

/// The most bytes that a directory can have.
const DIR_BYTES: u64 = 256 << 20;
const BLOCK: u64 = 4096;
/// Bytes of the bitmap that are compared at once, and the most that are compared at all.
const BITS: u64 = 64 << 10;
const BITMAP: u64 = 16 << 20;

const NO_BOOT: &str = "the first sector is not that of an exFAT file system";
const BOOT_SUM: &str = "the checksum of the boot region is wrong";
const TEXFAT: &str = "TexFAT, with two tables, is not supported";
const REVISION: &str = "this revision of exFAT is not supported";
const CUT_DIR: &str = "the disk ends before the directory does";
const DIR_SIZE: &str = "a directory without a place";
const SET: &str = "the entries of the file are not all there, or their checksum is wrong";
const VALID: &str = "more bytes are written than the file has";
const OUTSIDE: &str = "the file goes on behind the last cluster";

const BITMAP_ENTRY: u8 = 0x81;
const UPCASE_ENTRY: u8 = 0x82;
const LABEL_ENTRY: u8 = 0x83;
const GUID_ENTRY: u8 = 0xa0;

#[derive(Default)]
pub struct Exfat {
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
    /// The entries of a set whose end is not there yet.
    set: Vec<u8>,
    /// Sets, and the entries for the bitmap and the table of capitals, whose clusters are still to be followed.
    found: VecDeque<Vec<u8>>,
    chain: Option<Chain>,
    taken: Taken,
    /// Where the bitmap and the table of capitals are, and the bitmap alone.
    tables: Vec<Piece>,
    bitmap: Vec<Piece>,
    /// How much of the bitmap was compared, and how many clusters it says are in use.
    compared: u64,
    used: u64,
}

impl Exfat {
    fn start(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let Some(boot) = Boot::parse(f.get(0, 512)?) else { return bad(NO_BOOT) };
        let region = boot.sector * 12;
        let main = match f.get(0, region) {
            Err(Miss::Cut) => None,
            b => Some(b?),
        };
        let copy = match (main, f.get(region, region)) {
            (None, _) | (_, Err(Miss::Cut)) => "cut",
            (Some(main), b) => if boot::same(main, b?) { "right" } else { "differs" },
        };
        let mut out = vec![Give::Set("variant", Say::Word(if boot.tables == 2 { "texfat" } else { "exfat" }))];
        if boot.serial != 0 {
            out.push(Give::Set("uuid", Say::Text(alloc::format!("{:04X}-{:04X}", boot.serial >> 16, boot.serial & 0xffff).into_bytes())));
        }
        out.extend([("sector_size", boot.sector), ("block_size", boot.cluster), ("blocks", boot.clusters), ("size", boot.end)].map(|(k, n)| Give::Set(k, Say::Int(n))));
        out.push(Give::Set("state", Say::Word(if boot.flags & 2 == 0 { "clean" } else { "dirty" })));
        out.push(Give::Set("copy", Say::Word(copy)));
        if main.is_some_and(|b| !boot::right(b)) {
            out.push(Give::Error(ErrorCode::Malformed, BOOT_SUM));
        }
        self.started = true;
        self.boot = boot;
        if boot.tables == 2 || boot.revision != 1 {
            out.push(Give::Error(ErrorCode::Unsupported, if boot.tables == 2 { TEXFAT } else { REVISION }));
            self.ended = true;
            return Ok(out);
        }
        self.dirs = Dirs::root(boot.root_cluster);
        self.chain = Some(Chain::new(boot.root_cluster, DIR_BYTES / boot.cluster + 1, true));
        Ok(out)
    }

    /// The set ends here, whether it is whole or not. What is left of a deleted one only counts if all of it is there.
    fn end_set(&mut self) {
        let set = core::mem::take(&mut self.set);
        if !set.is_empty() && (set[0] & IN_USE != 0 || Set(&set).whole()) {
            self.found.push_back(set);
        }
    }

    /// The next block of the directory that is being read.
    fn block(&mut self, f: &File, root: bool) -> Result<Vec<Give>, Stop> {
        let (at, n) = place_of(&self.map, self.pos).unwrap_or((0, 0));
        let b = f.up_to(at, n.min(BLOCK - self.pos % BLOCK))?;
        let mut out = Vec::new();
        self.pos += b.len() as u64;
        self.over = b.len() < 32;
        for e in b.chunks_exact(32) {
            if !self.set.is_empty() {
                if goes_on(self.set[0], e[0]) {
                    self.set.extend_from_slice(e);
                    if self.set.len() == Set::count(&self.set) * 32 {
                        self.end_set();
                    }
                    continue;
                }
                self.end_set();
            }
            match e[0] {
                0 => {
                    self.over = true;
                    break;
                }
                t if t | IN_USE == FILE => {
                    self.set = e.to_vec();
                    if Set::count(e) == 1 {
                        self.end_set();
                    }
                }
                BITMAP_ENTRY | UPCASE_ENTRY if root => self.found.push_back(e.to_vec()),
                LABEL_ENTRY if root && e[1] > 0 => {
                    let units = e[2..24].chunks_exact(2).take(e[1].into()).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>();
                    out.push(Give::Set("label", Say::Text(utf16(&units))));
                }
                GUID_ENTRY if root => out.push(Give::Set("guid", Say::Text(guid(&e[6..22])))),
                _ => {}
            }
        }
        if self.over {
            self.end_set();
        }
        Ok(out)
    }

    /// The clusters of a file whose clusters lie in a row.
    fn row(&mut self, first: u64, clusters: u64) -> Chain {
        let mut c = Chain::default();
        let Some(at) = self.boot.place(first) else {
            c.fault = Some((ErrorCode::Malformed, OUTSIDE));
            return c;
        };
        let there = clusters.min(self.boot.clusters + 2 - first);
        let got = self.taken.most(first, there);
        add_piece(&mut c.pieces, Piece::Disk(at, got * self.boot.cluster));
        if got < there {
            c.fault = Some((ErrorCode::Malformed, CHAIN[2]));
        } else if there < clusters {
            c.fault = Some((ErrorCode::Malformed, OUTSIDE));
        }
        c
    }

    /// The set at the front of `found`, whose clusters are known now.
    fn entry(&mut self, f: &File, dir: &Dir, b: &[u8], chain: Option<Chain>) -> Give {
        let set = Set(b);
        let (path, wrong) = dir.join(&set.name());
        let mut node = Node::entry(set.value(path.clone()));
        if set.deleted() {
            return Give::Node(Node { list: Some("deleted"), ..node });
        }
        if !set.whole() {
            node.error(ErrorCode::Malformed, SET);
        }
        if let Some((code, message)) = wrong {
            node.error(code, message);
        }
        let (mut pieces, fault) = chain.map_or((Vec::new(), None), |c| (c.pieces, c.fault));
        if let Some((code, message)) = fault {
            node.error(code, message);
        }
        let size = set.size();
        if !set.is_dir() {
            if set.valid() > size {
                node.error(ErrorCode::Malformed, VALID);
            }
            // The clusters behind what was written have old bytes of somebody else.
            cut_pieces(&mut pieces, size.min(set.valid()));
            if fault.is_none() {
                add_piece(&mut pieces, Piece::Zeros(size.saturating_sub(set.valid())));
            }
            node.data = Some(pieces);
            return Give::Node(node);
        }
        // What can be read of a damaged directory is read. Its own error stays.
        cut_pieces(&mut pieces, size);
        let own = node.error.take();
        if pieces.is_empty() {
            if size > 0 {
                node.error(ErrorCode::Malformed, DIR_SIZE);
            }
        } else {
            self.dirs.found(dir, path, set.first(), &mut node);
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

    /// Everything that is no file. The bitmap is compared first, a part in each call.
    fn rest(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let b = self.boot;
        if f.end() < b.end {
            self.ended = true;
            return Ok(vec![Give::Error(ErrorCode::Truncated, Exfat::CUT)]);
        }
        let bytes = b.clusters.div_ceil(8);
        let compare = !self.bitmap.is_empty() && bytes <= BITMAP;
        if compare && self.compared < bytes {
            if let Some((at, n)) = place_of(&self.bitmap, self.compared) {
                let bits = f.get(at, n.min(BITS).min(bytes - self.compared))?;
                let last = b.clusters % 8;
                // The last byte has bits that belong to no cluster.
                let extra = if self.compared + bits.len() as u64 == bytes && last > 0 { bits.last().map_or(0, |x| (x >> last).count_ones()) } else { 0 };
                self.used += u64::from(bits.iter().map(|x| x.count_ones()).sum::<u32>() - extra);
                self.compared += bits.len() as u64;
                return Ok(Vec::new());
            }
        }
        self.ended = true;
        let mut out = Vec::new();
        if compare {
            let free: u64 = self.taken.free(2, b.clusters + 2).map(|(_, n)| n).sum();
            out.push(Give::Set("bitmap", Say::Word(if self.compared == bytes && self.used + free == b.clusters { "right" } else { "differs" })));
        }
        out.extend([("boot", 0, b.sector * 24), ("table", b.table, b.table_size)].map(|(w, at, n)| Give::Node(Node::area(w, at, n))));
        out.extend(self.tables.iter().filter_map(|p| if let Piece::Disk(at, n) = p { Some(Give::Node(Node::area("table", *at, *n))) } else { None }));
        out.extend(free_areas(&self.taken, 2..b.clusters + 2, b.data, b.cluster));
        if f.end() > b.end {
            out.push(Give::Node(Node::area("slack", b.end, f.end() - b.end)));
        }
        Ok(out)
    }
}

/// In mixed byte order, as GPT writes it.
fn guid(b: &[u8]) -> Vec<u8> {
    let mut out = alloc::string::String::new();
    for (i, at) in [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15].into_iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        out += &alloc::format!("{:02x}", b[at]);
    }
    out.into_bytes()
}

impl Volume for Exfat {
    const ID: &'static str = "exfat";
    const MESSAGES: &'static [&'static str] = &[NO_BOOT, BOOT_SUM, TEXFAT, REVISION, CUT_DIR, DIR_SIZE, SET, VALID, OUTSIDE, CHAIN[0], CHAIN[1], CHAIN[2]];
    const CUT: &'static str = "the disk ends before the file system does";

    fn new() -> Self {
        Exfat::default()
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
        let mut chain = self.chain.take();
        let Some(dir) = self.dir.take() else {
            // The clusters of the root directory.
            if let Some(c) = chain {
                self.maps.push_back(c.pieces);
                return Ok(Some(c.fault.map(|(code, m)| Give::Error(code, m)).into_iter().collect()));
            }
            if let Some(x) = self.dirs.take() {
                (self.dir, self.pos, self.over) = (Some(x), 0, false);
                self.map = self.maps.pop_front().unwrap_or_default();
                return Ok(Some(Vec::new()));
            }
            return self.rest(f).map(Some);
        };
        let Some(x) = self.found.pop_front() else {
            if self.over {
                return Ok(Some(Vec::new()));
            }
            let out = self.block(f, dir.level == 0);
            self.dir = Some(dir);
            return out.map(Some);
        };
        let table = x[0] != FILE && x[0] | IN_USE != FILE;
        // The entries of the two tables have their place where the second entry of a set has it.
        let (first, size) = if table { (u64::from(u32::from_le_bytes([x[20], x[21], x[22], x[23]])), x[24..32].iter().rev().fold(0, |v, b| v << 8 | u64::from(*b))) } else { (Set(&x).first(), Set(&x).size()) };
        let clusters = if !table && Set(&x).deleted() { 0 } else { size.div_ceil(boot.cluster) };
        if chain.is_none() && clusters > 0 {
            if table || !Set(&x).in_a_row() {
                self.found.push_front(x);
                self.chain = Some(Chain::new(first, clusters, false));
                self.dir = Some(dir);
                return Ok(Some(Vec::new()));
            }
            chain = Some(self.row(first, clusters));
        }
        let out = if table {
            let c = chain.unwrap_or_default();
            let mut pieces = c.pieces;
            cut_pieces(&mut pieces, size);
            self.tables.extend(pieces.iter().copied());
            if x[0] == BITMAP_ENTRY {
                self.bitmap = pieces;
            }
            c.fault.map(|(code, m)| Give::Error(code, m)).into_iter().collect()
        } else {
            vec![self.entry(f, &dir, &x, chain)]
        };
        self.dir = Some(dir);
        Ok(Some(out))
    }

    fn save(&self, to: &mut Saver) {
        to.ints(&[self.started.into(), self.ended.into(), self.pos, self.over.into(), self.compared, self.used, self.dir.is_some().into(), self.chain.is_some().into(), self.found.len() as u64, self.maps.len() as u64]);
        let mut b = self.boot;
        to.ints(&b.numbers().map(|n| *n));
        self.dirs.save(to);
        self.maps.iter().for_each(|m| to.pieces(m));
        to.pieces(&self.map);
        to.pieces(&self.tables);
        to.pieces(&self.bitmap);
        to.bytes(&self.set);
        self.taken.save(to);
        if let Some(d) = &self.dir {
            d.save(to);
        }
        if let Some(c) = &self.chain {
            c.save(to);
        }
        self.found.iter().for_each(|x| to.bytes(x));
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [started, ended, pos, over, compared, used, dir, chain, found, maps] = from.ints()?[..] else { return None };
        let mut s = Exfat { started: started != 0, ended: ended != 0, pos, over: over != 0, compared, used, ..Exfat::default() };
        let numbers = from.ints()?;
        for (to, n) in s.boot.numbers().into_iter().zip(numbers) {
            *to = n;
        }
        s.dirs = Dirs::load(from)?;
        s.maps = (0..maps).map(|_| from.pieces()).collect::<Option<_>>()?;
        (s.map, s.tables, s.bitmap) = (from.pieces()?, from.pieces()?, from.pieces()?);
        let whole = |b: Vec<u8>| (b.len() % 32 == 0).then_some(b);
        s.set = whole(from.bytes()?)?;
        s.taken = Taken::load(from)?;
        if dir != 0 {
            s.dir = Some(Dir::load(from)?);
        }
        if chain != 0 {
            s.chain = Some(Chain::load(from)?);
        }
        for _ in 0..found {
            s.found.push_back(whole(from.bytes()?).filter(|b| !b.is_empty())?);
        }
        Some(s)
    }
}
