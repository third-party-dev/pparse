//! The table: a header that says how it lies, and copies of it for each slot.

use alloc::vec::Vec;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::sha256;
use pparse_sdk::walk::{File, Stop, bad};

/// `gDla`, and the length of what it begins.
pub const MARK: &[u8] = b"gDla\x34\0\0\0";
/// Bytes at the beginning that nothing is in, and those of each copy of the first header.
pub const FREE: u64 = 4096;
pub const SHAPE: u64 = 4096;
const SECTOR: u64 = 512;
/// Copies that are read, how long one is, and what one has of each kind.
const SLOTS: u64 = 16;
const LONGEST: u64 = 1 << 20;

const NONE: &str = "this is no super partition";
const BOTH: &str = "the checksums of both copies of the geometry are wrong";
const FIRST: &str = "the first copy of the geometry is damaged, so the second one was read";
const SLOT: &str = "the metadata of a slot is damaged, so its copy was read";
const GONE: &str = "the metadata of a slot is damaged, and its copy, too";
const LARGE: &str = "the metadata is larger than what is read";
const VERSION: &str = "a version of the metadata that is not known";

pub type Faults = Vec<(ErrorCode, &'static str)>;

fn n(b: &[u8], at: usize, length: usize) -> u64 {
    b.get(at..at + length).map_or(0, |b| b.iter().rev().fold(0, |n, b| n << 8 | u64::from(*b)))
}

fn name(b: &[u8]) -> Vec<u8> {
    b.split(|c| *c == 0).next().unwrap_or(&[]).to_vec()
}

/// Is the checksum at `at` that of `b`, in which it counts as zeros?
fn right(b: &[u8], at: usize) -> bool {
    let mut own = b.to_vec();
    let sum: Vec<u8> = own[at..at + 32].to_vec();
    own[at..at + 32].fill(0);
    sha256(&own)[..] == sum[..]
}

#[derive(Clone, Copy)]
pub struct Shape {
    /// Where the metadata begins: an image without partitions has nothing in front, and only one copy.
    pub start: u64,
    pub longest: u64,
    pub slots: u64,
    pub block: u64,
}

impl Shape {
    fn parse(b: &[u8], start: u64) -> Option<(Shape, bool)> {
        (b.len() >= 52 && b.starts_with(MARK)).then(|| (Shape { start, longest: n(b, 40, 4), slots: n(b, 44, 4), block: n(b, 48, 4) }, right(&b[..52], 8)))
    }

    pub fn read(f: &File, faults: &mut Faults) -> Result<Shape, Stop> {
        let b = f.up_to(0, FREE + 2 * SHAPE)?;
        let at = |i: u64| b.get(i as usize..).unwrap_or(&[]);
        if let Some((mut s, fine)) = Shape::parse(at(0), SHAPE) {
            s.slots = 0;
            if !fine {
                faults.push((ErrorCode::Malformed, BOTH));
            }
            return Ok(s);
        }
        let start = FREE + 2 * SHAPE;
        let (one, two) = (Shape::parse(at(FREE), start), Shape::parse(at(FREE + SHAPE), start));
        match (one, two) {
            (Some((s, true)), _) => Ok(s),
            (_, Some((s, true))) => {
                faults.push((ErrorCode::Malformed, FIRST));
                Ok(s)
            }
            (Some((s, _)), _) | (_, Some((s, _))) => {
                faults.push((ErrorCode::Malformed, BOTH));
                Ok(s)
            }
            _ if (b.len() as u64) < start => Err(Miss::Cut.into()),
            _ => bad(NONE),
        }
    }

    /// Where the two copies of the metadata of a slot are.
    pub fn places(&self, slot: u64) -> [Option<u64>; 2] {
        let at = |i: u64| self.start + i * self.longest;
        [Some(at(slot)), (self.slots > 0).then(|| at(self.slots + slot))]
    }
    /// What all of it takes.
    pub fn end(&self) -> u64 {
        self.start + 2 * self.slots * self.longest
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Partition {
    pub name: Vec<u8>,
    pub attributes: u64,
    pub group: u64,
    /// The numbers of its extents.
    pub extents: core::ops::Range<u64>,
}

/// So many bytes, of a device or zeros.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    pub length: u64,
    pub at: Option<(u64, u64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: Vec<u8>,
    pub first: u64,
    pub size: u64,
    pub suffix: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Metadata {
    /// Of the header and all tables.
    pub length: u64,
    pub minor: u64,
    pub flags: u64,
    pub partitions: Vec<Partition>,
    pub extents: Vec<Extent>,
    /// The name, whether a letter for the slot belongs to it, and how large it can be.
    pub groups: Vec<(Vec<u8>, bool, u64)>,
    pub devices: Vec<Device>,
}

enum Found {
    Fine(Metadata),
    Wrong,
    Large,
    Unknown,
}

impl Metadata {
    fn at(f: &File, at: u64, longest: u64) -> Result<Found, Miss> {
        const HEAD: usize = 128;
        let b = match f.near(at, HEAD as u64, longest.clamp(4096, 65536)) {
            Err(Miss::Cut) => return Ok(Found::Wrong),
            b => b?,
        };
        let (head, tables) = (n(b, 8, 4), n(b, 44, 4));
        if &b[..4] != b"0PLA" || !(HEAD as u64..=4096).contains(&head) {
            return Ok(Found::Wrong);
        }
        if n(b, 4, 2) != 10 {
            return Ok(Found::Unknown);
        }
        if tables > LONGEST {
            return Ok(Found::Large);
        }
        let b = match f.get(at, head + tables) {
            Err(Miss::Cut) => return Ok(Found::Wrong),
            b => b?,
        };
        let (h, t) = b.split_at(head as usize);
        if !right(h, 12) || sha256(t)[..] != h[48..80] {
            return Ok(Found::Wrong);
        }
        let rows = |i: usize, least: usize| {
            let (from, count, each) = (n(h, i, 4) as usize, n(h, i + 4, 4) as usize, n(h, i + 8, 4) as usize);
            let fits = each >= least && count.checked_mul(each).and_then(|n| n.checked_add(from)).is_some_and(|e| e <= t.len());
            (fits || count == 0).then(|| if count == 0 { [].chunks_exact(1) } else { t[from..from + count * each].chunks_exact(each) })
        };
        let (Some(partitions), Some(extents), Some(groups), Some(devices)) = (rows(80, 52), rows(92, 24), rows(104, 48), rows(116, 64)) else { return Ok(Found::Wrong) };
        let sectors = |b: &[u8], at: usize| n(b, at, 8).saturating_mul(SECTOR);
        Ok(Found::Fine(Metadata {
            length: SHAPE + head + tables,
            minor: n(h, 6, 2),
            flags: if head >= 132 { n(h, 128, 4) } else { 0 },
            partitions: partitions.map(|b| { let first = n(b, 40, 4); Partition { name: name(&b[..36]), attributes: n(b, 36, 4), extents: first..first + n(b, 44, 4), group: n(b, 48, 4) } }).collect(),
            extents: extents.map(|b| Extent { length: sectors(b, 0), at: (n(b, 8, 4) == 0).then(|| (n(b, 20, 4), sectors(b, 12))) }).collect(),
            groups: groups.map(|b| (name(&b[..36]), n(b, 36, 4) & 1 != 0, n(b, 40, 8))).collect(),
            devices: devices.map(|b| Device { name: name(&b[24..60]), first: sectors(b, 0), size: n(b, 16, 8), suffix: n(b, 60, 4) & 1 != 0 }).collect(),
        }))
    }

    /// The table of each slot, as far as one of its copies is right.
    pub fn read(f: &File, s: &Shape, faults: &mut Faults) -> Result<Vec<(u64, Metadata)>, Miss> {
        let (mut out, mut miss) = (Vec::new(), None);
        let mut say = |m: (ErrorCode, &'static str)| if !faults.contains(&m) { faults.push(m) };
        if s.slots > SLOTS {
            say((ErrorCode::Limit, LARGE));
        }
        for slot in 0..s.slots.clamp(1, SLOTS) {
            let mut last = GONE;
            for (at, second) in s.places(slot).into_iter().flatten().zip([false, true]) {
                match Metadata::at(f, at, s.longest) {
                    Ok(Found::Fine(m)) => {
                        if second {
                            say((ErrorCode::Malformed, SLOT));
                        }
                        out.push((slot, m));
                        last = "";
                        break;
                    }
                    Ok(Found::Wrong) => {}
                    Ok(Found::Large) => last = LARGE,
                    Ok(Found::Unknown) => last = VERSION,
                    Err(m) => {
                        miss = Some(m);
                        last = "";
                        break;
                    }
                }
            }
            if !last.is_empty() {
                say((if last == GONE { ErrorCode::Malformed } else if last == LARGE { ErrorCode::Limit } else { ErrorCode::Unsupported }, last));
            }
        }
        miss.map_or(Ok(out), Err)
    }
}
