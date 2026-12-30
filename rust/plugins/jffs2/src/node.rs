//! What the nodes look like. Their numbers have the byte order of the device.

use alloc::vec::Vec;
use pparse_digest::Crc32;

/// What each node begins with.
pub const HEAD: usize = 12;
/// The heads of an inode, a name, an attribute, and of what gives one to an inode.
pub const INODE: usize = 68;
const NAME: usize = 40;
pub const ATTRIBUTE: usize = 32;
const OF: usize = 28;
/// Longer ones don't exist: a node lies in one erase block, and a piece of a file is as long as a page.
const LONGEST: u64 = 160 << 10;
/// The bit that is erased when a node no longer counts.
const COUNTS: u16 = 0x2000;

/// The first bytes of an image, little-endian and big-endian.
pub const STARTS: [(&str, &[u8]); 8] = [
    ("block-le", b"\x85\x19\x03\x20"), ("block-be", b"\x19\x85\x20\x03"), ("name-le", b"\x85\x19\x01\xe0"), ("name-be", b"\x19\x85\xe0\x01"),
    ("inode-le", b"\x85\x19\x02\xe0"), ("inode-be", b"\x19\x85\xe0\x02"), ("attribute-le", b"\x85\x19\x08\xe0"), ("attribute-be", b"\x19\x85\xe0\x08"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// The beginning of an erase block that was erased completely.
    Block,
    Name,
    Inode,
    Attribute,
    Of,
    /// The end of an erase block.
    Summary,
    Other,
    /// It no longer counts.
    Old,
}

/// Without the inversions that others have.
pub fn crc(b: &[u8]) -> u32 {
    let mut c = Crc32::from_value(!0);
    c.update(b);
    !c.value()
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Order {
    pub big: bool,
}

impl Order {
    pub fn of(b: &[u8]) -> Option<Order> {
        Some(Order { big: match b.get(..2)? {
            [0x85, 0x19] => false,
            [0x19, 0x85] => true,
            _ => return None,
        } })
    }
    pub fn n16(self, b: &[u8], at: usize) -> u16 {
        let n = b.get(at..at + 2).map_or([0; 2], |b| [b[0], b[1]]);
        if self.big { u16::from_be_bytes(n) } else { u16::from_le_bytes(n) }
    }
    pub fn n32(self, b: &[u8], at: usize) -> u32 {
        let n = b.get(at..at + 4).map_or([0; 4], |b| [b[0], b[1], b[2], b[3]]);
        if self.big { u32::from_be_bytes(n) } else { u32::from_le_bytes(n) }
    }
    /// The length and the kind of the node that begins here.
    pub fn header(self, b: &[u8]) -> Option<(u64, Kind)> {
        let mut head = *b.first_chunk::<HEAD>()?;
        let (kind, length) = (self.n16(b, 2), u64::from(self.n32(b, 4)));
        if Order::of(b) != Some(self) || !(HEAD as u64..=LONGEST).contains(&length) {
            return None;
        }
        let whole = kind | COUNTS;
        head[2..4].copy_from_slice(&if self.big { whole.to_be_bytes() } else { whole.to_le_bytes() });
        if crc(&head[..8]) != self.n32(b, 8) {
            return None;
        }
        Some((length, match kind {
            0x2003 => Kind::Block,
            0xe001 => Kind::Name,
            0xe002 => Kind::Inode,
            0x2006 => Kind::Summary,
            0xe008 => Kind::Attribute,
            0xe009 => Kind::Of,
            k if k & COUNTS == 0 => Kind::Old,
            _ => Kind::Other,
        }))
    }
}

/// A name in a directory. Without an inode, it takes the name away.
#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub parent: u32,
    pub version: u32,
    pub inode: u32,
    pub name: Vec<u8>,
}

/// A state of an inode, and some of its bytes.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Part {
    pub version: u32,
    /// Where the node is.
    pub at: u64,
    pub from: u32,
    pub packed: u32,
    pub length: u32,
    pub codec: u8,
}

/// The bytes of a node, if its checksums are right.
pub fn name(o: Order, b: &[u8]) -> Option<Name> {
    let name = b.get(NAME..NAME + usize::from(*b.get(28)?))?;
    let right = crc(&b[..32]) == o.n32(b, 32) && crc(name) == o.n32(b, 36);
    right.then(|| Name { parent: o.n32(b, 12), version: o.n32(b, 16), inode: o.n32(b, 20), name: name.to_vec() })
}

pub fn inode(o: Order, b: &[u8], at: u64) -> Option<(u32, Part)> {
    let p = Part { version: o.n32(b, 16), at, from: o.n32(b, 44), packed: o.n32(b, 48), length: o.n32(b, 52), codec: *b.get(56)? };
    let data = b.get(INODE..INODE.checked_add(p.packed as usize)?)?;
    let right = crc(&b[..60]) == o.n32(b, 64) && crc(data) == o.n32(b, 60);
    right.then(|| (o.n32(b, 12), p))
}

/// Its number, its version, and how long its name and its value are.
pub fn attribute(o: Order, b: &[u8]) -> Option<(u32, u32)> {
    let n = usize::from(*b.get(21)?) + 1 + usize::from(o.n16(b, 22));
    let data = b.get(ATTRIBUTE..ATTRIBUTE + n)?;
    (crc(&b[..28]) == o.n32(b, 28) && crc(data) == o.n32(b, 24)).then(|| (o.n32(b, 12), o.n32(b, 16)))
}

/// The inode, the number of its attribute, and a number that counts up.
pub fn of(o: Order, b: &[u8]) -> Option<(u32, u32, u32)> {
    (b.len() >= OF && crc(&b[..24]) == o.n32(b, 24)).then(|| (o.n32(b, 12), o.n32(b, 16), o.n32(b, 20)))
}
