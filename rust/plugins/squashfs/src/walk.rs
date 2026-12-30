//! From one directory to the next.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::Say;
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad};

use crate::sb::*;
use crate::table::*;

/// Files with several names that are remembered.
const LINKS: usize = 1 << 20;

const NO_SB: &str = "there is no superblock of SquashFS, or it is damaged";
const VERSION: &str = "only version 4.0 is read";
const COMPRESSION: &str = "the compression is not known";
const NO_ROOT: &str = "the root directory is damaged";
const NO_INODE: &str = "its inode is damaged";
const DIR: &str = "a directory is damaged, and names in it are missing";
const FIELDS: &str = "its owner or its attributes are damaged";
const BLOCKS: &str = "the list of its blocks is damaged";

/// A name in a directory, or the root, which has none.
struct Found {
    inode: u64,
    name: Vec<u8>,
    root: bool,
}

/// The names of a directory that are still to be read.
#[derive(Clone, Copy, Default)]
struct Names {
    at: Place,
    left: u64,
}

#[derive(Default)]
pub struct Squash {
    sb: Option<Sb>,
    ended: bool,
    /// How many bytes it has.
    size: u64,
    dirs: Dirs,
    /// Where the names of the directories that are to be read are, in the same order as in `dirs`.
    places: VecDeque<Names>,
    dir: Option<Dir>,
    names: Names,
    found: VecDeque<Found>,
    /// The first name of each inode that has several.
    links: BTreeMap<u64, Vec<u8>>,
    /// The error for damaged directories comes once.
    said: bool,
}

impl Squash {
    fn start(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let b = f.up_to(0, 128)?;
        let Some(sb) = Sb::parse(b) else {
            if (b.len() as u64) < LENGTH && f.end() < LENGTH && (b.starts_with(MAGIC) || b.starts_with(SWAPPED)) {
                return Err(Miss::Cut.into());
            }
            let Some(old) = Old::parse(b) else { return bad(NO_SB) };
            (self.ended, self.size) = (true, old.size);
            let version = alloc::format!("{}.{}", old.major, old.minor).into_bytes();
            return Ok(vec![
                Give::Set("version", Say::Text(version)),
                Give::Set("byte_order", Say::Word(if old.big { "big" } else { "little" })),
                Give::Set("size", Say::Int(old.size)),
                Give::Error(ErrorCode::Unsupported, VERSION),
            ]);
        };
        let mut out = vec![Give::Set("version", Say::Word("4.0"))];
        if sb.known() {
            out.push(Give::Set("compression", Say::Word(COMPRESSIONS[sb.compression as usize - 1])));
        }
        out.extend([("block_size", sb.block), ("inodes", sb.inodes), ("fragments", sb.fragments), ("size", sb.size), ("crtime", sb.time)].map(|(k, n)| Give::Set(k, Say::Int(n))));
        self.size = sb.size;
        // The tables are behind all files, so nothing is known of a disk that ends too early.
        let cut = sb.size > f.end();
        if cut {
            out.push(Give::Error(ErrorCode::Truncated, Self::CUT));
        } else if !sb.known() {
            out.push(Give::Error(ErrorCode::Unsupported, COMPRESSION));
        }
        self.ended = cut || !sb.known();
        self.found.push_back(Found { inode: sb.root, name: Vec::new(), root: true });
        self.dirs = Dirs::root(0);
        self.dir = Some(Dir::default());
        self.sb = Some(sb);
        Ok(out)
    }

    /// Up to 256 names, whose inodes are in the same block.
    fn run(&mut self, t: &Tables) -> Result<(), Miss> {
        let mut n = self.names;
        let mut some = Vec::new();
        let mut read = |length: u64| {
            n.left = n.left.checked_sub(length).ok_or(Miss::Cut)?;
            t.read(&mut n.at, length)
        };
        let h = read(12)?;
        let (count, block) = (n32(&h, 0) + 1, n32(&h, 4));
        if count > 256 {
            return Err(Miss::Cut);
        }
        for _ in 0..count {
            let e = read(8)?;
            some.push(Found { inode: block << 16 | n16(&e, 0), name: read(n16(&e, 6) + 1)?, root: false });
        }
        self.found.extend(some);
        self.names = n;
        Ok(())
    }

    /// The name at the front of `found`.
    fn entry(&mut self, t: &Tables, dir: &Dir) -> Result<Vec<Give>, Miss> {
        let Some(x) = self.found.front() else { return Ok(Vec::new()) };
        let inode = there(Inode::read(t, x.inode))?.flatten();
        let (path, wrong) = dir.join(&x.name);
        if x.root {
            let i = inode.filter(|i| i.kind == 1);
            let out = match &i {
                Some(i) => {
                    let (at, left) = i.names(t.sb);
                    // Now its number is known: no directory leads back to it.
                    self.dirs = Dirs::root(i.number);
                    self.places.push_back(Names { at, left });
                    Vec::new()
                }
                None => {
                    self.dirs.take();
                    vec![Give::Error(ErrorCode::Malformed, NO_ROOT)]
                }
            };
            self.found.pop_front();
            return Ok(out);
        }
        let Some(i) = inode else {
            let mut node = Node::entry(vec![("name", Say::Text(path)), ("typeflag", Say::Word("other"))]);
            node.error(ErrorCode::Malformed, NO_INODE);
            self.found.pop_front();
            return Ok(vec![Give::Node(node)]);
        };
        let (value, right) = i.value(t, path.clone())?;
        let mut node = Node::entry(value);
        if let Some((code, message)) = wrong {
            node.error(code, message);
        }
        if let Some(first) = self.links.get(&i.number).filter(|_| i.links > 1 && i.kind != 1) {
            for (k, v) in &mut node.value {
                if *k == "typeflag" {
                    *v = Say::Word("hardlink");
                }
            }
            node.value.retain(|(k, _)| *k != "linkname");
            node.value.extend([("linkname", Say::Text(first.clone())), ("link", Say::Word("hard")), ("target", Say::Text(first.clone()))]);
        } else if i.kind == 2 {
            let (pieces, whole) = i.pieces(t)?;
            if !whole {
                node.error(ErrorCode::Malformed, BLOCKS);
            }
            node.data = Some(pieces);
        } else if i.kind == 1 {
            let own = node.error.take();
            self.dirs.found(dir, path.clone(), i.number, &mut node);
            if node.error.is_none() {
                let (at, left) = i.names(t.sb);
                self.places.push_back(Names { at, left });
            }
            node.error = own.or(node.error);
        }
        if !right {
            node.error(ErrorCode::Malformed, FIELDS);
        }
        if i.links > 1 && i.kind != 1 && self.links.len() < LINKS {
            self.links.entry(i.number).or_insert(path);
        }
        self.found.pop_front();
        Ok(vec![Give::Node(node)])
    }
}

impl Volume for Squash {
    const ID: &'static str = "squashfs";
    const MESSAGES: &'static [&'static str] = &[NO_SB, VERSION, COMPRESSION, NO_ROOT, NO_INODE, DIR, FIELDS, BLOCKS];
    const CUT: &'static str = "the disk ends before the file system does, whose tables are at its end";
    /// In the order of [`COMPRESSIONS`].
    const CODECS: &'static [Codec] = &[("deflate", "zlib", &[]), ("lzma", "alone", &[]), ("lzo", "", &[]), ("lzma", "xz", &[]), ("lz4", "raw", &[]), ("zstd", "", &[])];
    const BLOCKS: (u64, u64) = (2, BLOCK);

    fn new() -> Self {
        Squash::default()
    }

    fn block_head(compression: u64, b: &[u8]) -> (u64, Option<u64>) {
        let (n, packed) = head(b);
        (n, packed.then(|| compression.wrapping_sub(1)))
    }

    fn tables(&self) -> u64 {
        self.sb.as_ref().map_or(0, |s| s.compression)
    }

    fn used(&self, _: u64) -> u64 {
        self.size
    }

    fn next(&mut self, _: &File) -> Result<Option<Vec<Give>>, Stop> {
        Ok(None)
    }

    fn next_with(&mut self, f: &File, blocks: &Blocks) -> Result<Option<Vec<Give>>, Stop> {
        if self.ended {
            return Ok(None);
        }
        let Some(sb) = self.sb.clone() else { return self.start(f).map(Some) };
        let t = Tables { f, blocks, sb: &sb };
        if let Some(dir) = self.dir.clone() {
            if !self.found.is_empty() {
                return Ok(self.entry(&t, &dir).map(Some)?);
            }
            if self.names.left > 0 {
                if there(self.run(&t))?.is_none() {
                    self.names.left = 0;
                    if !core::mem::replace(&mut self.said, true) {
                        return Ok(Some(vec![Give::Error(ErrorCode::Malformed, DIR)]));
                    }
                }
                return Ok(Some(Vec::new()));
            }
            self.dir = None;
        }
        self.dir = self.dirs.take();
        self.names = self.places.pop_front().unwrap_or_default();
        Ok(self.dir.is_some().then(Vec::new))
    }

    fn save(&self, to: &mut Saver) {
        let s = self.sb.clone().unwrap_or_default();
        to.ints(&[
            self.sb.is_some().into(), self.ended.into(), self.size, self.said.into(), self.dir.is_some().into(), self.places.len() as u64, self.found.len() as u64, self.links.len() as u64,
        ]);
        to.ints(&[s.inodes, s.time, s.block, s.fragments, s.compression, s.flags, s.ids, s.root, s.size, s.id_table, s.xattr_table, s.inode_table, s.dir_table, s.fragment_table]);
        self.dirs.save(to);
        self.dir.iter().for_each(|d| d.save(to));
        for n in core::iter::once(&self.names).chain(&self.places) {
            to.ints(&[n.at.block, n.at.skip, n.left]);
        }
        for x in &self.found {
            to.bytes(&x.name);
            to.ints(&[x.inode, x.root.into()]);
        }
        for (n, path) in &self.links {
            to.int(*n);
            to.bytes(path);
        }
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [some, ended, size, said, dir, places, found, links] = from.ints()?[..] else { return None };
        let mut s = Squash { ended: ended != 0, size, said: said != 0, ..Squash::default() };
        let [inodes, time, block, fragments, compression, flags, ids, root, size, id_table, xattr_table, inode_table, dir_table, fragment_table] = from.ints()?[..] else { return None };
        s.sb = (some != 0).then_some(Sb { inodes, time, block, fragments, compression, flags, ids, root, size, id_table, xattr_table, inode_table, dir_table, fragment_table });
        s.dirs = Dirs::load(from)?;
        if dir != 0 {
            s.dir = Some(Dir::load(from)?);
        }
        for i in 0..=places {
            let [block, skip, left] = from.ints()?[..] else { return None };
            let n = Names { at: Place { block, skip }, left };
            if i == 0 { s.names = n } else { s.places.push_back(n) }
        }
        for _ in 0..found {
            let name = from.bytes()?;
            let [inode, root] = from.ints()?[..] else { return None };
            s.found.push_back(Found { inode, name, root: root != 0 });
        }
        for _ in 0..links {
            s.links.insert(from.int()?, from.bytes()?);
        }
        Some(s)
    }
}
