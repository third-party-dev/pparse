//! The tree: one token after another, and the images of a FIT made of them.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad, unsupported};

pub const MARK: &[u8] = &[0xd0, 0x0d, 0xfe, 0xed];
pub const HEAD: u64 = 40;
const LEVELS: usize = 64;
const PATH: usize = 4096;
/// Rows of reserved memory, and how much of a value is read to be shown.
const ROWS: u64 = 1024;
const SHOWN: u64 = 4096;
/// Hashes and signatures of one image.
const HASHES: usize = 32;

const HEADER: &str = "the header is damaged: its parts aren't where they can be";
const OLD: &str = "a device tree of a version before 16";
const TOKEN: &str = "there is something in the tree that is no part of it";
const TWO: &str = "the tree ends in the middle, or has two roots";
const DEEP: &str = "the tree is deeper than what is read";
const NAME: &str = "a name that can't be read";
const OUTSIDE: &str = "a value goes past the end of the tree";
const NO_DATA: &str = "nothing says where its bytes are";

pub fn b32(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 4).map_or(0, |b| u64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]])))
}
fn b64(b: &[u8], at: usize) -> u64 {
    b32(b, at) << 32 | b32(b, at + 4)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Head {
    pub size: u64,
    pub tree: u64,
    pub words: u64,
    pub reserved: u64,
    pub version: u64,
    pub least: u64,
    pub cpu: u64,
    /// Where the names and the tree end.
    pub words_end: u64,
    pub tree_end: u64,
}

impl Head {
    pub fn parse(b: &[u8]) -> Result<Head, Stop> {
        if !b.starts_with(MARK) || b.len() < 28 {
            return bad(HEADER);
        }
        let n = |i: usize| b32(b, i * 4);
        let mut h = Head { size: n(1), tree: n(2), words: n(3), reserved: n(4), version: n(5), least: n(6), ..Head::default() };
        if h.version < 16 || !(1..=17).contains(&h.least) {
            return if (1..16).contains(&h.version) && h.size > h.tree { unsupported(OLD) } else { bad(HEADER) };
        }
        h.cpu = n(7);
        h.words_end = h.words + n(8);
        h.tree_end = if h.version >= 17 { h.tree + n(9) } else if h.words > h.tree { h.words } else { h.size };
        let right = h.tree % 4 == 0 && h.reserved % 8 == 0 && [h.tree, h.words, h.reserved].iter().all(|n| (HEAD - 4..=h.size).contains(n)) && h.tree_end <= h.size && h.words_end <= h.size && h.tree_end >= h.tree + 8;
        if right { Ok(h) } else { bad(HEADER) }
    }
}

/// What a value is to somebody who doesn't know its name: the same guess as that of `dtc`.
fn shown(b: &[u8]) -> Option<(&'static str, Say)> {
    let zeros = b.iter().filter(|c| **c == 0).count();
    let printed = |c: &u8| matches!(c, 0 | 7..=13 | 32..=126);
    if b.last() == Some(&0) && b.iter().all(printed) && zeros <= b.len() - zeros {
        let mut all: Vec<Say> = b[..b.len() - 1].split(|c| *c == 0).map(|t| Say::Text(t.to_vec())).collect();
        return Some(("text", if all.len() == 1 { all.remove(0) } else { Say::All(all) }));
    }
    if b.is_empty() {
        None
    } else if b.len().is_multiple_of(4) {
        Some(("cells", Say::Ints(b.chunks_exact(4).map(|c| b32(c, 0)).collect())))
    } else {
        Some(("bytes", Say::Bytes(b.to_vec())))
    }
}

/// An image of a FIT that is being read: what its properties say.
#[derive(Clone, Debug, Default)]
struct Image {
    /// The text of these, as they are.
    words: [Vec<u8>; WORDS.len()],
    /// Load address and entry, as they are.
    places: [Vec<u8>; 2],
    /// Offset and length of the property `data`; or from behind the tree, or from the start of the file.
    here: Option<(u64, u64)>,
    offset: Option<u64>,
    position: Option<u64>,
    size: Option<u64>,
    /// Hashes and signatures: is it a signature, what `algo` says, and the value.
    hashes: Vec<(bool, Vec<u8>, Vec<u8>)>,
}

const WORDS: [&str; 5] = ["description", "type", "arch", "os", "compression"];

/// The parser of a tree.
#[derive(Default)]
pub struct Tree {
    /// The next token; 0 before the header.
    at: u64,
    path: Vec<u8>,
    /// How long the path was in each node above.
    above: Vec<u64>,
    rooted: bool,
    image: Option<Image>,
    images: u64,
    /// Where all of it ends, with what is behind the tree.
    end: u64,
    /// Is something behind it?
    behind: bool,
}

fn property(name: Vec<u8>, at: (u64, u64), more: Option<(&'static str, Say)>) -> Give {
    let mut value: Fields = vec![("name", Say::Text(name))];
    value.extend(more);
    Give::Node(Node { kind: Some("property"), value, data: Some(vec![Piece::Disk(at.0, at.1)]), ..Node::default() })
}

fn hex(b: &[u8]) -> Vec<u8> {
    b.iter().flat_map(|b| [b >> 4, b & 15]).map(|n| b"0123456789abcdef"[usize::from(n)]).collect()
}

fn text(b: &[u8]) -> Vec<u8> {
    b.split(|c| *c == 0).next().unwrap_or(b).to_vec()
}

impl Image {
    fn take(&mut self, name: &[u8], at: (u64, u64), b: &[u8]) {
        if let Some(i) = WORDS.iter().position(|w| w.as_bytes() == name) {
            self.words[i] = text(b);
        }
        let int = (b.len() == 4).then(|| b32(b, 0));
        match name {
            b"load" => self.places[0] = b.to_vec(),
            b"entry" => self.places[1] = b.to_vec(),
            b"data" => self.here = Some(at),
            b"data-offset" => self.offset = int,
            b"data-position" => self.position = int,
            b"data-size" => self.size = int,
            _ => {}
        }
    }

    /// `behind`: where data begins that is behind the tree.
    fn node(self, name: Vec<u8>, behind: u64) -> (Node, u64) {
        let mut value: Fields = vec![("name", Say::Text(name))];
        value.extend(WORDS.iter().zip(self.words).filter(|(_, w)| !w.is_empty()).map(|(k, w)| (*k, Say::Text(w))));
        for (key, b) in ["load", "entry"].into_iter().zip(&self.places) {
            value.extend(match b.len() {
                4 => Some((key, Say::Int(b32(b, 0)))),
                8 => Some((key, Say::Int(b64(b, 0)))),
                _ => None,
            });
        }
        let at = self.here.or_else(|| Some((self.position.or(self.offset.map(|o| behind + o))?, self.size?)));
        value.extend(at.map(|(_, n)| ("size", Say::Int(n))));
        let (mut sums, mut have, mut left, mut signed) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (signature, algorithm, b) in &self.hashes {
            if *signature {
                signed.push(algorithm.clone());
                continue;
            }
            have.push((algorithm.clone(), Say::Text(hex(b))));
            sums.extend(match (&algorithm[..], &b[..]) {
                (b"crc32", [a, b, c, d]) => Some(Sum::Crc32(u32::from_be_bytes([*a, *b, *c, *d]))),
                (b"sha256", b) if b.len() == 32 => b.try_into().ok().map(Sum::Sha256),
                _ => {
                    left.push(algorithm.clone());
                    None
                }
            });
        }
        value.extend((!have.is_empty()).then_some(("hashes", Say::Map(have))));
        value.extend((!left.is_empty()).then_some(("unchecked", Say::Texts(left))));
        value.extend((!signed.is_empty()).then_some(("signatures", Say::Texts(signed))));
        let mut n = Node { value, sums, data: at.map(|(o, n)| vec![Piece::Disk(o, n)]), ..Node::default() };
        if at.is_none() {
            n.error(ErrorCode::Malformed, NO_DATA);
        }
        (n, at.map_or(0, |(o, n)| o.saturating_add(n)))
    }
}

impl Tree {
    /// Is the node that is open now an image of a FIT, or a part of one?
    fn in_image(&self) -> usize {
        if self.path.starts_with(b"images/") { self.above.len() } else { 0 }
    }

    fn begin(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let h = Head::parse(f.up_to(0, HEAD)?)?;
        let (mut rows, mut at) = (Vec::new(), h.reserved);
        while rows.len() < ROWS as usize && at + 16 <= h.size {
            let b = f.around(at, 16)?;
            let (from, n) = (b64(b, 0), b64(b, 8));
            if (from, n) == (0, 0) {
                break;
            }
            rows.push(Say::Ints(vec![from, n]));
            at += 16;
        }
        (self.at, self.end) = (h.tree, h.size);
        let mut out = vec![Give::Set("version", Say::Int(h.version)), Give::Set("size", Say::Int(h.size)), Give::Set("boot_cpu", Say::Int(h.cpu))];
        out.extend((!rows.is_empty()).then_some(Give::Set("reserved", Say::All(rows))));
        Ok(out)
    }

    fn token(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        let h = Head::parse(f.up_to(0, HEAD)?)?;
        let at = self.at;
        if at + 4 > h.tree_end {
            return bad(TWO);
        }
        let token = b32(f.around(at, 4)?, 0);
        let mut out = Vec::new();
        match token {
            1 => {
                let Some(name) = f.string(at + 4, h.tree_end)? else { return bad(NAME) };
                let name = name.to_vec();
                if self.above.is_empty() {
                    if self.rooted {
                        return bad(TWO);
                    }
                    self.rooted = true;
                } else if self.above.len() >= LEVELS || self.path.len() + name.len() > PATH {
                    return Err(Stop::Bad(ErrorCode::Limit, DEEP));
                } else if name.is_empty() || name.contains(&b'/') {
                    return bad(NAME);
                }
                self.at = (at + 4 + name.len() as u64 + 1).next_multiple_of(4);
                let first = self.above.is_empty();
                self.above.push(self.path.len() as u64);
                if first {
                    return Ok(Some(out));
                }
                if !self.path.is_empty() {
                    self.path.push(b'/');
                }
                self.path.extend_from_slice(&name);
                match (self.in_image(), &mut self.image) {
                    // Its own node comes when all of it was read.
                    (3, image) => *image = Some(Image::default()),
                    (n, image) => {
                        if let (4, Some(i)) = (n, image) {
                            let signature = name.starts_with(b"signature");
                            if (signature || name.starts_with(b"hash")) && i.hashes.len() < HASHES {
                                i.hashes.push((signature, Vec::new(), Vec::new()));
                            }
                        }
                        out.push(Give::Node(Node { kind: Some("node"), value: vec![("name", Say::Text(self.path.clone()))], ..Node::default() }));
                    }
                }
            }
            2 => {
                let Some(n) = self.above.last().copied() else { return bad(TWO) };
                if self.in_image() == 3
                    && let Some(image) = self.image.take()
                {
                    let (node, end) = image.node(self.path.clone(), h.size.next_multiple_of(4));
                    self.behind |= end > self.end;
                    self.end = self.end.max(end);
                    self.images += 1;
                    out.push(Give::Node(node));
                }
                self.above.pop();
                self.path.truncate(n as usize);
                self.at = at + 4;
            }
            3 => {
                if self.above.is_empty() {
                    return bad(TWO);
                }
                let b = f.around(at + 4, 8)?;
                let (n, word) = (b32(b, 0), h.words + b32(b, 4));
                let from = at + 12;
                if from + n > h.tree_end {
                    return bad(OUTSIDE);
                }
                let Some(name) = (if word < h.words_end { f.string(word, h.words_end)? } else { None }) else { return bad(NAME) };
                let name = name.to_vec();
                let b = if n <= SHOWN { f.around(from, n)? } else { &[] };
                if let Some(i) = &mut self.image {
                    match (self.above.len(), i.hashes.last_mut()) {
                        (3, _) => i.take(&name, (from, n), b),
                        (4, Some(h)) if self.path.rsplit(|c| *c == b'/').next().is_some_and(|p| p.starts_with(if h.0 { b"signature" } else { b"hash" })) => match &name[..] {
                            b"algo" => h.1 = text(b),
                            b"value" => h.2 = b.to_vec(),
                            _ => {}
                        },
                        _ => {}
                    }
                }
                let slash: &[u8] = if self.path.is_empty() { b"" } else { b"/" };
                out.push(property([&self.path, slash, &name].concat(), (from, n), shown(b)));
                self.at = (from + n).next_multiple_of(4);
            }
            4 => self.at = at + 4,
            9 => {
                if !self.above.is_empty() || !self.rooted {
                    return bad(TWO);
                }
                self.at = u64::MAX;
                return Ok(Some(vec![Give::Set("variant", Say::Word(if self.images > 0 { "fit" } else { "dtb" }))]));
            }
            _ => return bad(TOKEN),
        }
        Ok(Some(out))
    }

    /// Where it ends in a file of `whole` bytes, once all of it was read. `mkimage` fills up the last four bytes.
    pub fn end(&self, whole: u64) -> u64 {
        if self.end > whole || !self.behind { self.end } else { self.end.next_multiple_of(4).min(whole) }
    }
}

impl Volume for Tree {
    const ID: &'static str = "fdt";
    const MESSAGES: &'static [&'static str] = &[HEADER, OLD, TOKEN, TWO, DEEP, NAME, OUTSIDE, NO_DATA];
    const CUT: &'static str = "the file ends before what the tree says is in it";

    fn new() -> Self {
        Tree::default()
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        match self.at {
            0 => self.begin(f).map(Some),
            // The tree is all there, but not what is behind it.
            u64::MAX if self.end > f.end() => Err(Stop::Miss(Miss::Cut)),
            u64::MAX => Ok(None),
            _ => self.token(f),
        }
    }

    fn used(&self, whole: u64) -> u64 {
        self.end(whole)
    }

    fn save(&self, to: &mut Saver) {
        to.ints(&[self.at, u64::from(self.rooted), self.images, self.end, u64::from(self.behind), u64::from(self.image.is_some())]);
        to.bytes(&self.path);
        to.ints(&self.above);
        let Some(i) = &self.image else { return };
        i.words.iter().chain(&i.places).for_each(|w| to.bytes(w));
        let one = |n: Option<u64>| n.unwrap_or(u64::MAX);
        to.ints(&[one(i.here.map(|h| h.0)), one(i.here.map(|h| h.1)), one(i.offset), one(i.position), one(i.size)]);
        to.int(i.hashes.len() as u64);
        for (signature, a, b) in &i.hashes {
            to.int(u64::from(*signature));
            to.bytes(a);
            to.bytes(b);
        }
    }

    fn load(from: &mut Loader) -> Option<Self> {
        let [at, rooted, images, end, behind, some] = from.ints()?[..] else { return None };
        let mut t = Tree { at, path: from.bytes()?, above: from.ints()?, rooted: rooted != 0, image: None, images, end, behind: behind != 0 };
        if some != 0 {
            let mut i = Image::default();
            for w in i.words.iter_mut().chain(&mut i.places) {
                *w = from.bytes()?;
            }
            let [a, b, offset, position, size] = from.ints()?[..] else { return None };
            let one = |n: u64| (n != u64::MAX).then_some(n);
            (i.here, i.offset, i.position, i.size) = (one(a).zip(one(b)), one(offset), one(position), one(size));
            i.hashes = (0..from.count(24)?).map(|_| Some((from.int()? != 0, from.bytes()?, from.bytes()?))).collect::<Option<_>>()?;
            t.image = Some(i);
        }
        Some(t)
    }
}
