//! Tables of a FlatBuffer, read through [`Reads`] by the number of a field: for a plugin that needs a few things of one and not its tree.
//! Every position is one in the source.

use alloc::vec::Vec;

use crate::reads::{Miss, Reads};

const MAX_NAME: u64 = 64 << 10;
/// What is read of a table, a vtable and a name at first.
const TABLE: u64 = 64;
const NAME: u64 = 256;

/// A table: its position and its vtable.
pub struct Table {
    pos: u64,
    slots: Vec<u16>,
}

pub fn table(r: &Reads, pos: u64) -> Result<Table, Miss> {
    let body = r.up_to(pos, TABLE)?;
    let back = i32::from_le_bytes(body.get(..4).and_then(|b| b.try_into().ok()).ok_or(Miss::Cut)?);
    let vt = pos.checked_add_signed(-(back as i64)).ok_or(Miss::Cut)?;
    let head = r.up_to(vt, TABLE)?;
    let len = head.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u64).ok_or(Miss::Cut)?;
    let all = if len > TABLE { r.get(vt, len)? } else { head.get(..len as usize).ok_or(Miss::Cut)? };
    Ok(Table { pos, slots: all.chunks_exact(2).skip(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect() })
}

impl Table {
    pub fn at(&self, slot: usize) -> Option<u64> {
        self.slots.get(slot).filter(|o| **o != 0).map(|o| self.pos + *o as u64)
    }
    pub fn uint(&self, r: &Reads, slot: usize, size: u64) -> Result<u64, Miss> {
        self.at(slot).map_or(Ok(0), |at| r.uint(at, size))
    }
    /// The position of what an offset field leads to.
    pub fn follow(&self, r: &Reads, slot: usize) -> Result<Option<u64>, Miss> {
        self.at(slot).map(|at| Ok(at + r.uint(at, 4)?)).transpose()
    }
    /// The position and length of a vector or string.
    pub fn list(&self, r: &Reads, slot: usize) -> Result<(u64, u64), Miss> {
        match self.follow(r, slot)? {
            Some(at) => Ok((at + 4, r.uint(at, 4)?)),
            None => Ok((0, 0)),
        }
    }
}

/// The table at a place of a vector of tables.
pub fn item(r: &Reads, list: (u64, u64), index: u64) -> Result<Table, Miss> {
    let at = list.0 + index * 4;
    table(r, at + r.uint(at, 4)?)
}

pub fn name(r: &Reads, t: &Table, slot: usize) -> Result<Vec<u8>, Miss> {
    let Some(at) = t.follow(r, slot)? else { return Ok(Vec::new()) };
    let head = r.up_to(at, NAME)?;
    let n = u32::from_le_bytes(head.get(..4).and_then(|b| b.try_into().ok()).ok_or(Miss::Cut)?) as u64;
    // A zero byte is after it, so a file that ends right after the name is cut.
    let n = n.min(MAX_NAME);
    Ok(r.get(at, 4 + n + 1)?[4..4 + n as usize].to_vec())
}
