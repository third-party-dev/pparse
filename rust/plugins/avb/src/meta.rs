//! The signed description of a partition or of several, and the footer that says where it is.

use alloc::vec;
use alloc::vec::Vec;
use pparse_digest::sha1;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad, digits};

pub const META: &[u8] = b"AVB0\0\0\0\x01";
pub const FOOTER: &[u8] = b"AVBf\0\0\0\x01";
pub const HEAD: u64 = 256;
pub const FOOT: u64 = 64;
/// Linux and the boot loaders take no more than 64 KiB.
const LONGEST: u64 = 1 << 20;
/// Longer values are only given with their range.
const SHOWN: usize = 4096;
const DESCRIPTORS: u64 = 4096;

const NONE: &str = "there is no footer of verified boot at the end";
const HEADER: &str = "the header is damaged";
const LIST: &str = "a descriptor is damaged";
const MANY: &str = "it has more descriptors than are read";
const PLACE: &str = "the footer has places outside of the partition";
const META_BAD: &str = "the description that the footer names isn't there";

fn b32(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 4).map_or(0, |b| b.iter().fold(0, |n, x| n << 8 | u64::from(*x)))
}
fn b64(b: &[u8], at: usize) -> u64 {
    b32(b, at) << 32 | b32(b, at + 4)
}
fn text(b: &[u8]) -> Vec<u8> {
    b.split(|c| *c == 0).next().unwrap_or(&[]).to_vec()
}

/// The header of a description.
pub struct Head {
    value: Fields,
    pub size: u64,
    signature: (u64, u64),
    key: (u64, u64),
    metadata: (u64, u64),
    descriptors: (u64, u64),
}

impl Head {
    /// `None` if its numbers can't be right.
    pub fn parse(b: &[u8]) -> Option<Head> {
        let b = b.get(..HEAD as usize).filter(|b| b.starts_with(META))?;
        let (auth, aux) = (b64(b, 12), b64(b, 20));
        if auth > LONGEST || aux > LONGEST || (auth | aux) % 64 != 0 || b32(b, 28) > 64 || b[176..].iter().any(|c| *c != 0) {
            return None;
        }
        let part = |at: usize, first: u64, room: u64| {
            let (o, n) = (b64(b, at), b64(b, at + 8));
            o.checked_add(n).filter(|e| *e <= room).map(|_| (first + o, n))
        };
        let (_, signature) = (part(32, HEAD, auth)?, part(48, HEAD, auth)?);
        let aux_at = HEAD + auth;
        let (key, metadata, descriptors) = (part(64, aux_at, aux)?, part(80, aux_at, aux)?, part(96, aux_at, aux)?);
        const NAMES: [&str; 7] = ["NONE", "SHA256_RSA2048", "SHA256_RSA4096", "SHA256_RSA8192", "SHA512_RSA2048", "SHA512_RSA4096", "SHA512_RSA8192"];
        let algorithm = NAMES.get(b32(b, 28) as usize).map_or(Say::Int(b32(b, 28)), |w| Say::Word(w));
        let mut value = vec![
            ("variant", Say::Word("vbmeta")),
            ("version", version(b)),
            ("algorithm", algorithm),
            ("rollback_index", Say::Int(b64(b, 112))),
            ("rollback_index_location", Say::Int(b32(b, 124))),
            ("release", Say::Text(text(&b[128..176]))),
        ];
        value.extend(flags(b32(b, 120), &["hashtree_disabled", "verification_disabled"]));
        Some(Head { value, size: aux_at + aux, signature, key, metadata, descriptors })
    }
}

fn version(b: &[u8]) -> Say {
    Say::Text([digits(b32(b, 4)), digits(b32(b, 8))].join(&b"."[..]))
}

/// The flags that are set, if any.
fn flags(n: u64, names: &[&'static str]) -> Option<(&'static str, Say)> {
    let set: Vec<&'static str> = names.iter().enumerate().filter(|(i, _)| n >> i & 1 == 1).map(|(_, w)| *w).collect();
    (!set.is_empty()).then_some(("flags", Say::Words(set)))
}

/// Where a partition has the tree of its hashes and the bytes that repair it.
#[derive(Default)]
struct Tree {
    tree: (u64, u64),
    repair: (u64, u64),
}

/// The descriptors, as nodes, and the first tree of hashes. `base` is where the description begins.
fn descriptors(h: &Head, b: &[u8], base: u64, out: &mut Vec<Give>) -> Option<Tree> {
    let mut found = None;
    let (mut at, end) = (h.descriptors.0 as usize, (h.descriptors.0 + h.descriptors.1) as usize);
    let mut index = 0;
    while at < end {
        if index == DESCRIPTORS {
            out.push(Give::Error(ErrorCode::Limit, MANY));
            break;
        }
        let n = b64(b, at + 8);
        let Some(d) = (at + 16 <= end && n <= (end - at - 16) as u64 && n % 8 == 0).then(|| b.get(at..at + 16 + n as usize)).flatten() else {
            out.push(Give::Error(ErrorCode::Malformed, LIST));
            break;
        };
        let mut node = Node { kind: Some("node"), data: Some(vec![Piece::Disk(base + at as u64, d.len() as u64)]), ..Node::default() };
        // The texts and hashes are behind each other, from this place on.
        let take = |first: usize, sizes: [u64; 3]| -> Option<[&[u8]; 3]> {
            let mut p = first;
            let mut each = |n: u64| {
                let b = d.get(p..p.checked_add(usize::try_from(n).ok()?)?)?;
                p += b.len();
                Some(b)
            };
            Some([each(sizes[0])?, each(sizes[1])?, each(sizes[2])?])
        };
        let value: Option<Fields> = match b64(d, 0) {
            0 => (|| {
                let (k, v) = (b64(d, 16), b64(d, 24));
                let [key, zero, value] = take(32, [k, 1, v])?;
                if zero != [0] {
                    return None;
                }
                node.kind = Some("property");
                node.data = Some(vec![Piece::Disk(base + (at + 32) as u64 + k + 1, v)]);
                let mut out = vec![("name", Say::Text(key.to_vec()))];
                if value.len() <= SHOWN {
                    let printed = value.iter().all(|c| matches!(c, 9 | 10 | 13 | 32..=126 | 128..));
                    out.push(if printed && core::str::from_utf8(value).is_ok() { ("text", Say::Text(value.to_vec())) } else { ("bytes", Say::Bytes(value.to_vec())) });
                }
                Some(out)
            })(),
            1 => take(180, [b32(d, 104), b32(d, 108), b32(d, 112)]).map(|[name, salt, digest]| {
                let tree = Tree { tree: (b64(d, 28), b64(d, 36)), repair: (b64(d, 56), b64(d, 64)) };
                let mut value = vec![
                    ("name", Say::Text(name.to_vec())),
                    ("type", Say::Word("hashtree")),
                    ("size", Say::Int(b64(d, 20))),
                    ("algorithm", Say::Text(text(&d[72..104]))),
                    ("salt", Say::Bytes(salt.to_vec())),
                    ("digest", Say::Bytes(digest.to_vec())),
                    ("verity_version", Say::Int(b32(d, 16))),
                    ("data_block_size", Say::Int(b32(d, 44))),
                    ("hash_block_size", Say::Int(b32(d, 48))),
                    ("tree_offset", Say::Int(tree.tree.0)),
                    ("tree_size", Say::Int(tree.tree.1)),
                    ("fec_roots", Say::Int(b32(d, 52))),
                    ("fec_offset", Say::Int(tree.repair.0)),
                    ("fec_size", Say::Int(tree.repair.1)),
                ];
                value.extend(flags(b32(d, 116), &["do_not_use_ab", "check_at_most_once"]));
                found.get_or_insert(tree);
                value
            }),
            2 => take(132, [b32(d, 56), b32(d, 60), b32(d, 64)]).map(|[name, salt, digest]| {
                let mut value = vec![
                    ("name", Say::Text(name.to_vec())),
                    ("type", Say::Word("hash")),
                    ("size", Say::Int(b64(d, 16))),
                    ("algorithm", Say::Text(text(&d[24..56]))),
                    ("salt", Say::Bytes(salt.to_vec())),
                    ("digest", Say::Bytes(digest.to_vec())),
                ];
                value.extend(flags(b32(d, 68), &["do_not_use_ab"]));
                value
            }),
            3 => take(24, [b32(d, 20), 0, 0]).map(|[line, ..]| {
                let mut value = vec![("name", Say::Word("cmdline")), ("type", Say::Word("cmdline")), ("text", Say::Text(line.to_vec()))];
                value.extend(flags(b32(d, 16), &["if_hashtree_not_disabled", "if_hashtree_disabled"]));
                value
            }),
            4 => take(92, [b32(d, 20), b32(d, 24), 0]).map(|[name, key, _]| {
                vec![("name", Say::Text(name.to_vec())), ("type", Say::Word("chain")), ("rollback_index_location", Say::Int(b32(d, 16))), ("key_bits", Say::Int(b32(key, 0))), ("key_sha1", Say::Bytes(sha1(&[key]).to_vec()))]
            }),
            kind => Some(vec![("name", Say::Text(digits(index))), ("type", Say::Int(kind))]),
        };
        match value {
            Some(v) => node.value = v,
            None => {
                node.value = vec![("name", Say::Text(digits(index)))];
                node.error(ErrorCode::Malformed, LIST);
            }
        }
        out.push(Give::Node(node));
        at += d.len();
        index += 1;
    }
    found
}

#[derive(Default)]
pub struct Meta {
    /// Where it ends, once all was read.
    end: u64,
}

fn set(out: &mut Vec<Give>, value: Fields) {
    out.extend(value.into_iter().map(|(k, v)| Give::Set(k, v)));
}

fn entry(name: &'static str, at: u64, n: u64) -> Give {
    Give::Node(Node { data: Some(vec![Piece::Disk(at, n)]), ..Node::entry(vec![("name", Say::Word(name)), ("size", Say::Int(n))]) })
}

fn area(word: &'static str, (at, n): (u64, u64)) -> Option<Give> {
    (n > 0).then(|| Give::Node(Node::area(word, at, n)))
}

impl Meta {
    fn whole(&mut self, f: &File) -> Result<Vec<Give>, Stop> {
        let Some(h) = Head::parse(f.get(0, HEAD)?) else { return bad(HEADER) };
        let b = f.up_to(0, h.size)?;
        let mut out = Vec::new();
        set(&mut out, h.value.clone());
        if let Some(key) = b.get(h.key.0 as usize..(h.key.0 + h.key.1) as usize).filter(|k| k.len() > 8) {
            set(&mut out, vec![("key_bits", Say::Int(b32(key, 0))), ("key_sha1", Say::Bytes(sha1(&[key]).to_vec()))]);
        }
        out.push(Give::Node(Node::area("header", 0, HEAD)));
        // The list needs all of it.
        if b.len() as u64 == h.size {
            out.extend([area("signature", h.signature), area("key", h.key), area("key_metadata", h.metadata)].into_iter().flatten());
            descriptors(&h, b, 0, &mut out);
        }
        self.end = h.size;
        Ok(out)
    }

    /// A partition with a footer in its last 64 bytes.
    fn partition(f: &File) -> Result<Vec<Give>, Stop> {
        let end = f.end();
        let Some(at) = end.checked_sub(FOOT) else { return bad(NONE) };
        let b = f.get(at, FOOT)?;
        if !b.starts_with(FOOTER) {
            return bad(NONE);
        }
        let (image, place, size) = (b64(b, 12), b64(b, 20), b64(b, 28));
        let mut out = Vec::new();
        let alone = at == 0;
        set(&mut out, vec![("variant", Say::Word(if alone { "footer" } else { "partition" })), ("version", version(b)), ("size", Say::Int(image)), ("vbmeta_offset", Say::Int(place)), ("vbmeta_size", Say::Int(size))]);
        if alone {
            return Ok(out);
        }
        if image > place || place.checked_add(size).is_none_or(|e| e > at) {
            out.push(Give::Error(ErrorCode::Malformed, PLACE));
            out.push(Give::Node(Node::area("footer", at, FOOT)));
            return Ok(out);
        }
        out.push(entry("image", 0, image));
        let mut found = Vec::new();
        let head = Head::parse(f.up_to(place, HEAD)?).filter(|h| h.size <= size);
        let tree = match head {
            Some(h) => descriptors(&h, f.get(place, h.size)?, place, &mut found),
            None => {
                out.push(Give::Error(ErrorCode::Malformed, META_BAD));
                None
            }
        }
        .unwrap_or_default();
        let inside = |(o, n): (u64, u64)| o >= image && o.checked_add(n).is_some_and(|e| e <= place);
        for (word, range) in [("hash_tree", tree.tree), ("fec", tree.repair)] {
            out.extend(area(word, range).filter(|_| inside(range)));
        }
        out.push(entry("vbmeta", place, size));
        out.push(Give::Node(Node::area("footer", at, FOOT)));
        Ok(out)
    }
}

impl Volume for Meta {
    const ID: &'static str = "avb";
    const MESSAGES: &'static [&'static str] = &[NONE, HEADER, LIST, MANY, PLACE, META_BAD];
    const CUT: &'static str = "the file ends before the description does";

    fn new() -> Self {
        Meta::default()
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        if self.end > 0 {
            return if self.end > f.end() { Err(Stop::Miss(Miss::Cut)) } else { Ok(None) };
        }
        let b = f.up_to(0, 8)?;
        if META.starts_with(b) {
            return self.whole(f).map(Some);
        }
        let out = Self::partition(f)?;
        self.end = f.end();
        Ok(Some(out))
    }

    fn used(&self, _: u64) -> u64 {
        self.end
    }

    fn save(&self, to: &mut Saver) {
        to.int(self.end);
    }

    fn load(from: &mut Loader) -> Option<Self> {
        Some(Meta { end: from.int()? })
    }
}
