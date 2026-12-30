//! The header, and the manifest: a message of Protocol Buffers with the operations that write each partition.

use alloc::vec::Vec;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

pub const MARK: &[u8] = b"CrAU";
/// The header of version 2.
pub const HEAD: u64 = 24;
/// The largest manifests are those of incremental updates, with some MB.
const LONGEST: u64 = 32 << 20;

/// What an operation does with the new partition. The place in this list is its number in the manifest.
pub const TYPES: [&str; 15] = [
    "replace", "replace_bz", "move", "bsdiff", "source_copy", "source_bsdiff", "zero", "discard", "replace_xz", "puffdiff", "brotli_bsdiff", "zucchini", "lz4diff_bsdiff", "lz4diff_puffdiff", "replace_zstd",
];

pub struct Head {
    pub version: u64,
    pub manifest: u64,
    pub signature: u64,
}

impl Head {
    /// `None` if this is none.
    pub fn parse(b: &[u8]) -> Option<Head> {
        let b = b.get(..HEAD as usize).filter(|b| b.starts_with(MARK))?;
        let n = |b: &[u8]| b.iter().fold(0u64, |n, x| n << 8 | u64::from(*x));
        let h = Head { version: n(&b[4..12]), manifest: n(&b[12..20]), signature: n(&b[20..24]) };
        ((1..=16).contains(&h.version) && h.manifest > 0 && h.manifest <= LONGEST && h.signature <= 1 << 20).then_some(h)
    }
    /// Where the data begins.
    pub fn base(&self) -> u64 {
        HEAD + self.manifest + self.signature
    }
}

enum Field<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

impl<'a> Field<'a> {
    fn int(&self) -> u64 {
        if let Field::Int(n) = self { *n } else { 0 }
    }
    fn bytes(&self) -> &'a [u8] {
        if let Field::Bytes(b) = self { b } else { &[] }
    }
}

/// The fields of a message, with their numbers. After the last one that can be read, `None` is given for what can't be.
struct Fields<'a>(&'a [u8]);

fn varint(b: &mut &[u8]) -> Option<u64> {
    let mut n = 0u64;
    for i in 0..10 {
        let (x, rest) = b.split_first()?;
        *b = rest;
        n |= u64::from(x & 0x7f).checked_shl(7 * i)?;
        if x & 0x80 == 0 {
            return Some(n);
        }
    }
    None
}

fn take<'a>(b: &mut &'a [u8], n: u64) -> Option<&'a [u8]> {
    let (first, rest) = b.split_at_checked(usize::try_from(n).ok()?)?;
    *b = rest;
    Some(first)
}

impl<'a> Fields<'a> {
    fn one(&mut self) -> Option<(u64, Field<'a>)> {
        let b = &mut self.0;
        let key = varint(b)?;
        let little = |b: &[u8]| b.iter().rev().fold(0u64, |n, x| n << 8 | u64::from(*x));
        let value = match key & 7 {
            0 => Field::Int(varint(b)?),
            1 => Field::Int(little(take(b, 8)?)),
            2 => {
                let n = varint(b)?;
                Field::Bytes(take(b, n)?)
            }
            5 => Field::Int(little(take(b, 4)?)),
            _ => return None,
        };
        (key >> 3 > 0).then_some((key >> 3, value))
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = Option<(u64, Field<'a>)>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let one = self.one();
        if one.is_none() {
            self.0 = &[];
        }
        Some(one)
    }
}

pub struct Operation {
    pub kind: u64,
    /// Where its data is behind the manifest, and how long it is.
    pub data: (u64, u64),
    /// The blocks that it writes: first one and number.
    pub to: Vec<(u64, u64)>,
}

#[derive(Default)]
pub struct Partition {
    pub name: Vec<u8>,
    pub version: Vec<u8>,
    /// Size and SHA-256 before the update, if the manifest says that, and behind it.
    pub old: Option<(u64, Vec<u8>)>,
    pub new: Option<(u64, Vec<u8>)>,
    pub operations: Vec<Operation>,
}

pub struct Group {
    pub name: Vec<u8>,
    pub size: u64,
    pub partitions: Vec<Vec<u8>>,
}

#[derive(Default)]
pub struct Manifest {
    pub block: u64,
    pub minor: u64,
    pub signatures: (u64, u64),
    pub partitions: Vec<Partition>,
    pub groups: Vec<Group>,
    pub timestamp: Option<u64>,
    pub partial: bool,
    /// A field that can't be read: what is behind it is missing.
    pub damaged: bool,
}

fn info(b: &[u8], damaged: &mut bool) -> (u64, Vec<u8>) {
    let mut out = (0, Vec::new());
    for f in Fields(b) {
        match f {
            Some((1, v)) => out.0 = v.int(),
            Some((2, v)) => out.1 = v.bytes().to_vec(),
            Some(_) => {}
            None => *damaged = true,
        }
    }
    out
}

fn operation(b: &[u8], damaged: &mut bool) -> Operation {
    let mut out = Operation { kind: u64::MAX, data: (0, 0), to: Vec::new() };
    for f in Fields(b) {
        match f {
            Some((1, v)) => out.kind = v.int(),
            Some((2, v)) => out.data.0 = v.int(),
            Some((3, v)) => out.data.1 = v.int(),
            Some((6, v)) => {
                let mut to = (0, 0);
                for f in Fields(v.bytes()) {
                    match f {
                        Some((1, v)) => to.0 = v.int(),
                        Some((2, v)) => to.1 = v.int(),
                        Some(_) => {}
                        None => *damaged = true,
                    }
                }
                out.to.push(to);
            }
            Some(_) => {}
            None => *damaged = true,
        }
    }
    out
}

fn partition(b: &[u8], damaged: &mut bool) -> Partition {
    let mut out = Partition::default();
    for f in Fields(b) {
        match f {
            Some((1, v)) => out.name = v.bytes().to_vec(),
            Some((6, v)) => out.old = Some(info(v.bytes(), damaged)),
            Some((7, v)) => out.new = Some(info(v.bytes(), damaged)),
            Some((8, v)) => out.operations.push(operation(v.bytes(), damaged)),
            Some((17, v)) => out.version = v.bytes().to_vec(),
            Some(_) => {}
            None => *damaged = true,
        }
    }
    out
}

fn groups(b: &[u8], out: &mut Vec<Group>, damaged: &mut bool) {
    for f in Fields(b) {
        match f {
            Some((1, v)) => {
                let mut g = Group { name: Vec::new(), size: 0, partitions: Vec::new() };
                for f in Fields(v.bytes()) {
                    match f {
                        Some((1, v)) => g.name = v.bytes().to_vec(),
                        Some((2, v)) => g.size = v.int(),
                        Some((3, v)) => g.partitions.push(v.bytes().to_vec()),
                        Some(_) => {}
                        None => *damaged = true,
                    }
                }
                out.push(g);
            }
            Some(_) => {}
            None => *damaged = true,
        }
    }
}

impl Manifest {
    pub fn read(f: &File, h: &Head) -> Result<Manifest, Miss> {
        Ok(Manifest::parse(f.get(HEAD, h.manifest)?))
    }

    fn parse(b: &[u8]) -> Manifest {
        let mut m = Manifest { block: 4096, ..Manifest::default() };
        let mut damaged = false;
        for f in Fields(b) {
            match f {
                Some((3, v)) => m.block = v.int(),
                Some((4, v)) => m.signatures.0 = v.int(),
                Some((5, v)) => m.signatures.1 = v.int(),
                Some((12, v)) => m.minor = v.int(),
                Some((13, v)) => m.partitions.push(partition(v.bytes(), &mut damaged)),
                Some((14, v)) => m.timestamp = Some(v.int()),
                Some((15, v)) => groups(v.bytes(), &mut m.groups, &mut damaged),
                Some((16, v)) => m.partial = v.int() != 0,
                Some(_) => {}
                None => damaged = true,
            }
        }
        m.damaged = damaged;
        m
    }

    /// Blocks are as the update engine wants them.
    pub fn right(&self) -> bool {
        self.block.is_power_of_two() && (512..=1 << 20).contains(&self.block)
    }

    /// Where the last data ends, behind the manifest.
    pub fn end(&self) -> u64 {
        let data = self.partitions.iter().flat_map(|p| &p.operations).map(|o| o.data);
        data.chain([self.signatures]).filter(|d| d.1 > 0).map(|(at, n)| at.saturating_add(n)).max().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_read_is_damaged() {
        // block_size = 512, and a partition whose length is too long.
        let m = Manifest::parse(&[0x18, 0x80, 0x04, 0x6a, 0x7f, 1]);
        assert_eq!((m.block, m.partitions.len(), m.damaged), (512, 0, true));
        assert_eq!(varint(&mut &[0xff; 11][..]), None);
        assert_eq!(varint(&mut &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1][..]), Some(u64::MAX));
    }
}
