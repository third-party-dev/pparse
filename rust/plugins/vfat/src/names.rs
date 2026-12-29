//! Names in a directory: the short one of each entry, and the long one in the entries before it.

use alloc::vec::Vec;
use pparse_sdk::fs::{Loader, Saver, utf16};

use crate::boot::trim;

/// The parts of a long name, which come last first.
#[derive(Default)]
pub struct Long {
    units: Vec<u16>,
    /// The checksum of the short name that they belong to.
    sum: u8,
    /// The number of the part that was last, from 1; 0 if there is none.
    last: u8,
    deleted: bool,
}

fn units(e: &[u8]) -> Vec<u16> {
    [&e[1..11], &e[14..26], &e[28..32]].concat().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

fn checksum(name: &[u8]) -> u8 {
    name.iter().fold(0u8, |s, c| s.rotate_right(1).wrapping_add(*c))
}

impl Long {
    /// Another part. The first byte is its number, or only says that it is deleted.
    pub fn add(&mut self, e: &[u8]) {
        let (deleted, number, sum) = (e[0] == 0xe5, e[0] & 0x3f, e[13]);
        let goes_on = self.last > 0 && self.deleted == deleted && self.sum == sum;
        if deleted {
            // Without numbers, a part belongs to the ones before it if it says the same checksum.
            if !goes_on || self.units.len() >= 260 {
                *self = Long { sum, last: 1, deleted, ..Long::default() };
            }
        } else if e[0] & 0x40 != 0 && (1..=20).contains(&number) {
            *self = Long { sum, last: number, ..Long::default() };
        } else if goes_on && number > 0 && number + 1 == self.last {
            self.last = number;
        } else {
            *self = Long::default();
            return;
        }
        self.units.splice(0..0, units(e));
    }

    /// The long name for the entry with this short one, if all parts are there. For a deleted entry, the first letter of the short one is missing, and the checksum says whether it is the one of the long name.
    pub fn take(&mut self, e: &[u8]) -> Option<(Vec<u8>, Option<u8>)> {
        let me = core::mem::take(self);
        let deleted = e[0] == 0xe5;
        if me.last != 1 || me.deleted != deleted {
            return None;
        }
        let n = me.units.iter().position(|u| *u == 0).unwrap_or(me.units.len());
        let name = utf16(&me.units[..n]);
        if !deleted {
            return (n > 0 && checksum(&e[..11]) == me.sum).then_some((name, None));
        }
        let first = name.first()?.to_ascii_uppercase();
        let mut short = e[..11].to_vec();
        short[0] = first;
        (checksum(&short) == me.sum).then_some((name, Some(first)))
    }

    pub fn save(&self, to: &mut Saver) {
        to.ints(&[self.sum.into(), self.last.into(), self.deleted.into()]);
        to.ints(&self.units.iter().map(|u| u64::from(*u)).collect::<Vec<_>>());
    }
    pub fn load(from: &mut Loader) -> Option<Long> {
        let [sum, last, deleted] = from.ints()?[..] else { return None };
        Some(Long { sum: sum as u8, last: last as u8, deleted: deleted != 0, units: from.ints()?.into_iter().map(|u| u as u16).collect() })
    }
}

/// The short name of an entry. Its bytes are those of a code page that the disk doesn't name, so they stay. Two bits say that a part of it is meant to be in small letters.
pub fn short(e: &[u8], first: Option<u8>) -> Vec<u8> {
    let (mut base, mut end) = (e[..8].to_vec(), trim(&e[8..11]));
    base[0] = match (base[0], first) {
        (0xe5, first) => first.unwrap_or(b'_'),
        // This letter is written so, since its own number says that the entry is deleted.
        (0x05, _) => 0xe5,
        (c, _) => c,
    };
    let mut base = trim(&base);
    if e[12] & 8 != 0 {
        base.make_ascii_lowercase();
    }
    if e[12] & 16 != 0 {
        end.make_ascii_lowercase();
    }
    if !end.is_empty() {
        base.push(b'.');
        base.extend(end);
    }
    base
}
