//! What each erase block begins with, and the names of the volumes. All numbers are big-endian.

use alloc::vec::Vec;
use pparse_digest::crc32;

pub const EC: &[u8] = b"UBI#";
const VID: &[u8] = b"UBI!";
pub const LENGTH: u64 = 64;
/// The volume that has the names of the others, twice.
pub const LAYOUT: u64 = 0x7fff_efff;
/// Volumes that are for UBI itself begin here.
pub const INTERNAL: u64 = LAYOUT;
/// The most volumes there can be, and the length of what is said of one.
pub const VOLUMES: u64 = 128;
pub const RECORD: u64 = 172;

pub fn b16(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 2).map_or(0, |b| u64::from(u16::from_be_bytes([b[0], b[1]])))
}
pub fn b32(b: &[u8], at: usize) -> u64 {
    b16(b, at) << 16 | b16(b, at + 2)
}
fn b64(b: &[u8], at: usize) -> u64 {
    b32(b, at) << 32 | b32(b, at + 4)
}

/// CRC-32 without the last step.
pub fn crc(b: &[u8]) -> u64 {
    u64::from(!crc32(b))
}

/// The header of a block that UBI knows: how often it was erased, and where the others are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ec {
    pub count: u64,
    pub vid: u64,
    pub data: u64,
    pub image: u64,
}

impl Ec {
    pub fn parse(b: &[u8]) -> Option<Ec> {
        if b.len() < LENGTH as usize || !b.starts_with(EC) || b[4] != 1 || crc(&b[..60]) != b32(b, 60) {
            return None;
        }
        let e = Ec { count: b64(b, 8), vid: b32(b, 16), data: b32(b, 20), image: b32(b, 24) };
        (e.vid >= LENGTH && e.data >= e.vid + LENGTH && e.data <= 1 << 20).then_some(e)
    }
    /// Is it of the same image?
    pub fn fits(&self, e: &Ec) -> bool {
        (self.vid, self.data, self.image) == (e.vid, e.data, e.image)
    }
}

/// The header of a block that belongs to a volume.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vid {
    pub fixed: bool,
    pub copy: bool,
    pub volume: u64,
    pub number: u64,
    pub size: u64,
    /// How many blocks a static volume has.
    pub blocks: u64,
    pub pad: u64,
    pub crc: u64,
    pub order: u64,
}

impl Vid {
    pub fn parse(b: &[u8]) -> Option<Vid> {
        if b.len() < LENGTH as usize || !b.starts_with(VID) || crc(&b[..60]) != b32(b, 60) || !matches!(b[5], 1 | 2) {
            return None;
        }
        Some(Vid { fixed: b[5] == 2, copy: b[6] != 0, volume: b32(b, 8), number: b32(b, 12), size: b32(b, 20), blocks: b32(b, 24), pad: b32(b, 28), crc: b32(b, 32), order: b64(b, 40) })
    }
}

/// What the table says of a volume.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub blocks: u64,
    pub pad: u64,
    pub fixed: bool,
    /// Somebody was replacing it.
    pub updating: bool,
    pub grows: bool,
    pub name: Vec<u8>,
}

impl Record {
    /// `Err` if the checksum is wrong, `None` for a place without a volume.
    pub fn parse(b: &[u8]) -> Result<Option<Record>, ()> {
        if b.len() < RECORD as usize || crc(&b[..168]) != b32(b, 168) {
            return Err(());
        }
        let n = b16(b, 14).min(127) as usize;
        let r = Record { blocks: b32(b, 0), pad: b32(b, 8), fixed: b[12] == 2, updating: b[13] != 0, grows: b[144] & 1 != 0, name: b[16..16 + n].to_vec() };
        Ok((r.blocks != 0).then_some(r))
    }
}
