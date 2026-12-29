//! How a flash chip is divided. Some makers put a table on it ([`crate::tables`]). On the others, the text `mtdparts=` for the kernel does, or a node `fixed-partitions` in a device tree. So both are looked for in the bytes of the chip, and the first one that fits best is taken.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Item, Layout, Say, Table};
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad, digits};

use crate::tables::{QUALCOMM, REDBOOT, esp_tables, qualcomm, redboot};

pub const TEXT: &[u8] = b"mtdparts=";
/// The version of U-Boot, which is a hint that it is there.
const LOADER: &[u8] = b"U-Boot 20";
pub const NODE: &[u8] = b"fixed-partitions\0";
const TREE: &[u8] = &[0xd0, 0x0d, 0xfe, 0xed];
/// Parts begin at multiples of this: no chip has smaller blocks.
const BLOCK: u64 = 4 << 10;
const PARTS: usize = 256;
const TABLES: usize = 32;
/// A text is not longer, nor a node of a tree.
const LONGEST: u64 = 4 << 10;
const NODE_SIZE: u64 = 16 << 10;
/// How far in front of the node its tree can begin.
const BEFORE: u64 = 96 << 10;

const TEXTS: &str = "mtdparts";
const NODES: &str = "fixed-partitions";
/// Rockchip counts the partitions in sectors.
const ROCKCHIP: &[u8] = b"rk29xxnand";

const NONE: &str = "nothing says how it is divided";
const UNFIT: &str = "what says how a flash chip is divided doesn't fit these bytes";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub name: Vec<u8>,
    pub at: u64,
    /// `None`: all that is left.
    pub size: Option<u64>,
    pub read_only: bool,
    /// What a table says it is, and whether it is encrypted.
    pub kind: Option<Say>,
    pub encrypted: bool,
}

/// What divides one chip, and where that is said.
#[derive(Clone, Debug, PartialEq)]
pub struct Division {
    pub device: Vec<u8>,
    pub parts: Vec<Part>,
    pub source: &'static str,
    pub place: (u64, u64),
    /// How large the chip is, if something on it says so.
    pub chip: u64,
}

/// How well a division fits.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Fit {
    No,
    /// A real table, but the parts are longer than the chip: some of it is missing.
    Longer,
    /// Something is left behind the last part.
    Smaller,
    /// The last part has all that is left.
    Rest,
    Exact,
}

impl Division {
    /// A table, and not a text or a tree that happens to be there.
    pub fn is_table(&self) -> bool {
        self.source != TEXTS && self.source != NODES
    }

    /// Where the last part ends that has a size.
    pub fn end(&self) -> u64 {
        self.parts.iter().map(|p| p.at.saturating_add(p.size.unwrap_or(0))).max().unwrap_or(0)
    }

    pub fn fit(&self, whole: u64) -> Fit {
        let blocks = self.parts.iter().all(|p| p.at.is_multiple_of(BLOCK) && p.size != Some(0));
        let end = self.end();
        let rest = self.parts.iter().any(|p| p.size.is_none());
        match end.cmp(&whole) {
            // A chip has only whole blocks.
            _ if !blocks || self.parts.is_empty() || !whole.is_multiple_of(BLOCK) && !self.is_table() => Fit::No,
            core::cmp::Ordering::Greater if self.is_table() => Fit::Longer,
            core::cmp::Ordering::Greater => Fit::No,
            core::cmp::Ordering::Equal if rest => Fit::No,
            core::cmp::Ordering::Equal => Fit::Exact,
            core::cmp::Ordering::Less if rest => Fit::Rest,
            core::cmp::Ordering::Less => Fit::Smaller,
        }
    }

    /// How many parts begin as something that belongs on a flash chip, among the first 64.
    pub fn marks(&self, f: &File) -> Result<usize, Miss> {
        // All are asked for at once.
        let heads: Vec<_> = self.parts.iter().take(64).map(|p| f.up_to(p.at, 8)).collect();
        let mut n = 0;
        for h in heads {
            let h = h?;
            n += usize::from(MARKS.iter().any(|m| h.starts_with(m)));
        }
        Ok(n)
    }

    /// Is the place where it is said in a part that is called so?
    pub fn is_home(&self, whole: u64) -> bool {
        let at = self.place.0;
        self.parts.iter().any(|p| (p.at..p.at.saturating_add(p.size.unwrap_or(whole))).contains(&at) && [&b"env"[..], b"dtb", b"fdt", b"kernel", b"conf"].iter().any(|w| p.name.windows(w.len()).any(|n| n.eq_ignore_ascii_case(w))))
    }
}

/// U-Boot's images, trees, SquashFS, UBI, JFFS2, cramfs, ELF, gzip, xz, Android.
const MARKS: [&[u8]; 14] = [&[0x27, 0x05, 0x19, 0x56], TREE, b"hsqs", b"sqsh", b"UBI#", &[0x85, 0x19], &[0x19, 0x85], &[0x45, 0x3d, 0xcd, 0x28], &[0x28, 0xcd, 0x3d, 0x45], b"\x7fELF", &[0x1f, 0x8b, 8], b"\xfd7zXZ", b"ANDROID!", b"070701"];

/// A number as the kernel reads it, with its unit, and what is behind it.
fn number(b: &[u8]) -> Option<(u64, &[u8])> {
    let (base, b) = if b.len() > 2 && b[..2].eq_ignore_ascii_case(b"0x") { (16, &b[2..]) } else { (10, b) };
    let digits = b.iter().take_while(|c| char::from(**c).is_digit(base)).count();
    let n = b[..digits].iter().try_fold(0u64, |n, c| n.checked_mul(u64::from(base))?.checked_add(u64::from(char::from(*c).to_digit(base)?)))?;
    let unit = match b.get(digits)?.to_ascii_lowercase() {
        b'k' => 10,
        b'm' => 20,
        b'g' => 30,
        _ => return (digits > 0).then_some((n, &b[digits..])),
    };
    (digits > 0 && n < 1 << 30).then_some((n << unit, &b[digits + 1..]))
}

/// `256k(u-boot)ro,64k@0x40000(env),-(rest)`
fn parts(text: &[u8]) -> Option<Vec<Part>> {
    let (mut out, mut next) = (Vec::new(), 0u64);
    let mut left = text;
    loop {
        let mut p = Part { at: next, ..Part::default() };
        // What ends the text ends a number, too.
        let all = [left, b";"].concat();
        let mut b = &all[..];
        if b[0] == b'-' {
            b = &b[1..];
        } else {
            let (n, more) = number(b)?;
            (p.size, b) = (Some(n), more);
        }
        if b[0] == b'@' {
            (p.at, b) = number(&b[1..])?;
        }
        if b[0] == b'(' {
            let n = b.iter().position(|c| *c == b')')?;
            (p.name, b) = (b[1..n].to_vec(), &b[n + 1..]);
        } else {
            p.name = [b"Partition_", &digits(out.len() as u64)[..]].concat();
        }
        while let Some(more) = [&b"ro"[..], b"lk", b"slc"].iter().find_map(|w| b.strip_prefix(*w)) {
            p.read_only |= b.starts_with(b"ro");
            b = more;
        }
        next = p.at.checked_add(p.size.unwrap_or(0))?;
        let rest = p.size.is_none();
        out.push(p);
        let b = &b[..b.len() - 1];
        match b.first() {
            None => return Some(out),
            Some(b',') if !rest && out.len() < PARTS => left = &left[left.len() - b.len() + 1..],
            _ => return None,
        }
    }
}

/// What the text behind `mtdparts=` says: `DEVICE:PARTS;DEVICE:PARTS`.
pub fn text(f: &File, hit: u64) -> Result<Vec<Division>, Miss> {
    let mut at = hit + TEXT.len() as u64;
    let mut b = f.up_to(at, LONGEST)?;
    // The value of the variable `mtdparts` begins so again.
    while let Some(more) = b.strip_prefix(TEXT) {
        (at, b) = (at + TEXT.len() as u64, more);
    }
    let n = b.iter().position(|c| *c <= 32 || matches!(c, b'"' | b'\'' | 127..)).unwrap_or(0);
    let mut out = Vec::new();
    for d in b[..n].split(|c| *c == b';') {
        let head = d.iter().position(|c| *c == b'(').unwrap_or(d.len());
        if let Some(colon) = d[..head].iter().rposition(|c| *c == b':')
            && let Some(mut parts) = parts(&d[colon + 1..])
        {
            if &d[..colon] == ROCKCHIP {
                for p in &mut parts {
                    (p.at, p.size) = (p.at.saturating_mul(512), p.size.map(|n| n.saturating_mul(512)));
                }
            }
            out.push(Division { device: d[..colon].to_vec(), parts, source: TEXTS, place: (at, d.len() as u64), chip: 0 });
        }
        at += d.len() as u64 + 1;
    }
    Ok(out)
}

pub fn b32(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 4).map_or(0, |b| u64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]])))
}

/// What the node says that has this `compatible`.
pub fn node(f: &File, hit: u64) -> Result<Option<Division>, Miss> {
    let low = hit.saturating_sub(BEFORE);
    let b = f.up_to(low, hit - low)?;
    // The tree that this is a part of, and its names.
    let tree = (0..b.len().saturating_sub(40)).rev().find_map(|i| {
        let h = &b[i..];
        let (start, n) = (low + i as u64, |i: usize| b32(h, i * 4));
        (h.starts_with(TREE) && (16..=17).contains(&n(5)) && start + n(2) < hit && start + n(1) > hit).then(|| (start + n(3), n(8)))
    });
    let Some((words, length)) = tree else { return Ok(None) };
    let words = f.up_to(words, length.min(32 << 10))?;
    let word = |n: u64| words.get(n as usize..).and_then(|w| w.split(|c| *c == 0).next()).unwrap_or(&[]);
    if hit < 12 || word(b32(f.get(hit - 4, 4)?, 0)) != b"compatible" {
        return Ok(None);
    }
    let b = f.up_to(hit, NODE_SIZE)?;
    let mut at = (b32(f.get(hit - 8, 4)?, 0) as usize).next_multiple_of(4);
    let (mut parts, mut level, mut part, mut sized) = (Vec::new(), 0, Part::default(), false);
    // Its properties come before the nodes in it.
    while at + 4 <= b.len() && parts.len() < PARTS {
        match b32(b, at) {
            1 => {
                let Some(name) = b[at + 4..].split(|c| *c == 0).next() else { break };
                level += 1;
                if level == 1 {
                    // Without a label it is called as its node.
                    (part, sized) = (Part { name: name.to_vec(), ..Part::default() }, false);
                }
                at = (at + 4 + name.len() + 1).next_multiple_of(4);
            }
            2 if level == 0 => {
                let place = (hit, at as u64 + 4);
                return Ok(Some(Division { device: Vec::new(), parts, source: NODES, place, chip: 0 }));
            }
            2 => {
                if level == 1 && sized {
                    parts.push(core::mem::take(&mut part));
                }
                level -= 1;
                at += 4;
            }
            3 => {
                let (n, name) = (b32(b, at + 4) as usize, word(b32(b, at + 8)));
                let Some(v) = b.get(at + 12..).and_then(|b| b.get(..n)) else { break };
                let long = |at| b32(v, at) << 32 | b32(v, at + 4);
                match (level, name, n) {
                    (1, b"reg", 8) => (part.at, part.size, sized) = (b32(v, 0), Some(b32(v, 4)), true),
                    (1, b"reg", 12) => (part.at, part.size, sized) = (long(0), Some(b32(v, 8)), true),
                    (1, b"reg", 16) => (part.at, part.size, sized) = (long(0), Some(long(8)), true),
                    (1, b"label", _) => part.name = v.split(|c| *c == 0).next().unwrap_or(v).to_vec(),
                    (1, b"read-only", _) => part.read_only = true,
                    _ => {}
                }
                at = (at + 12 + n).next_multiple_of(4);
            }
            4 => at += 4,
            _ => break,
        }
    }
    Ok(None)
}

fn list(parts: &[Part]) -> Say {
    Say::All(parts.iter().map(|p| Say::All(vec![Say::Text(p.name.clone()), Say::Int(p.at), p.size.map_or(Say::Word("rest"), Say::Int)])).collect())
}

pub struct Mtd;

impl Table for Mtd {
    const FIND: &'static [&'static [u8]] = &[TEXT, NODE, LOADER, QUALCOMM, REDBOOT];

    fn read_found(f: &File, found: &[(usize, u64)]) -> Result<Layout, Stop> {
        let whole = f.end();
        let mut all: Vec<Division> = Vec::new();
        let mut need = false;
        match esp_tables(f) {
            Ok(some) => all.extend(some),
            Err(Miss::Need) => need = true,
            Err(Miss::Cut) => {}
        }
        let mut loaders: Vec<Vec<u8>> = Vec::new();
        for (kind, at) in found {
            if *kind == 2 {
                match f.up_to(*at, 128) {
                    Ok(b) => {
                        let v: Vec<u8> = b.iter().copied().take_while(|c| (32..=126).contains(c)).collect();
                        if v.get(9..12).is_some_and(|b| b[0].is_ascii_digit() && b[2] == b'.') && !loaders.contains(&v) && loaders.len() < 8 {
                            loaders.push(v);
                        }
                    }
                    Err(_) => need = true,
                }
                continue;
            }
            let some = if *kind == 3 {
                qualcomm(f, *at, Some(0)).map(|d| d.map(|d| d.1).into_iter().collect())
            } else if *kind == 4 {
                redboot(f, *at, Some(0)).map(|d| d.map(|d| d.1).into_iter().collect())
            } else if *kind == 0 { text(f, *at) } else { node(f, *at).map(|d| d.into_iter().collect()) };
            match some {
                Ok(some) => {
                    for d in some {
                        if all.len() < TABLES && !d.parts.is_empty() && !all.iter().any(|a| a.parts == d.parts) {
                            all.push(d);
                        }
                    }
                }
                Err(Miss::Need) => need = true,
                Err(Miss::Cut) => {}
            }
        }
        if need {
            return Err(Stop::Miss(Miss::Need));
        }
        // Tables come first.
        all.sort_by_key(|d| !d.is_table());
        let mut best: Option<(Fit, usize)> = None;
        for (i, d) in all.iter().enumerate() {
            let fit = d.fit(whole);
            if fit > best.map_or(Fit::No, |b| b.0) {
                best = Some((fit, i));
            }
        }
        if all.is_empty() {
            return bad(NONE);
        }
        let mut l = Layout::default();
        if let Some((fit, i)) = best {
            let d = &all[i];
            l.root = vec![("source", Say::Word(d.source))];
            l.root.extend((!d.device.is_empty()).then(|| ("device", Say::Text(d.device.clone()))));
            l.root.extend([("size", Say::Int(whole)), ("parts", Say::Int(d.parts.len() as u64))]);
            if fit == Fit::Smaller {
                l.end = Some(d.end().max(d.chip).min(whole));
            }
            for (p, i) in d.parts.iter().zip(0..) {
                let mut value: Fields = vec![("index", Say::Int(i)), ("name", Say::Text(p.name.clone()))];
                value.extend(p.read_only.then_some(("read_only", Say::Yes)));
                value.extend(p.encrypted.then_some(("encrypted", Say::Yes)));
                value.extend(p.kind.clone().map(|k| ("type", k)));
                l.items.push(Item::part(value, Some((p.at, p.size.unwrap_or(whole.saturating_sub(p.at))))));
            }
        } else {
            l.errors.push((ErrorCode::Malformed, UNFIT));
            l.root = vec![("size", Say::Int(whole)), ("parts", Say::Int(0))];
        }
        l.root.extend((!loaders.is_empty()).then(|| ("loaders", Say::Texts(loaders))));
        let parts = l.items.len();
        let to = l.end.unwrap_or(whole);
        l.gaps(to);
        if parts == 0 {
            l.items.clear();
        }
        for (i, d) in all.iter().enumerate() {
            let mut item = Item::area("table", d.place);
            item.value.push(("source", Say::Word(d.source)));
            item.value.extend((!d.device.is_empty()).then(|| ("device", Say::Text(d.device.clone()))));
            item.value.extend([("fits", if d.fit(whole) > Fit::No { Say::Yes } else { Say::No }), ("used", if best.is_some_and(|b| b.1 == i) { Say::Yes } else { Say::No }), ("parts", list(&d.parts))]);
            l.items.push(item);
        }
        Ok(l)
    }
}
