//! The values arena: every Value the store keeps, as canonical CBOR, each distinct value once.

use crate::Result;
use alloc::vec::Vec;
use pparse_cbor::{Limits, Value, decode_value, encode_value};

/// Handle to a value in a [`Values`] arena. Equal values have equal ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ValueId(u32);

/// The arena is an append-only byte buffer of canonical encodings plus an interning index.
/// Whole values are interned, so repeated strings, spans and states cost one copy.
#[derive(Clone, Debug)]
pub struct Values {
    bytes: Vec<u8>,
    /// Where each value ends. It begins where the one before it ends.
    ends: Vec<usize>,
    /// A hash table with open addressing, of a power of two: half of the hash above the number of the value and 1, or 0 for an empty slot.
    table: Vec<u64>,
}

/// It is only used in memory, so it can be any that is quick and spreads well.
fn hash(data: &[u8]) -> u32 {
    let mix = |h: u64, v: u64| {
        let m = u128::from(h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835);
        (m >> 64) as u64 ^ m as u64
    };
    let mut eights = data.chunks_exact(8);
    let mut h = data.len() as u64 ^ 0xcbf2_9ce4_8422_2325;
    for e in &mut eights {
        h = mix(h, e.iter().rev().fold(0, |v, &b| v << 8 | u64::from(b)));
    }
    h = mix(h, eights.remainder().iter().fold(1, |v, &b| v << 8 | u64::from(b)));
    (h >> 32) as u32 ^ h as u32
}

impl Default for Values {
    fn default() -> Self {
        Self::new()
    }
}

impl Values {
    /// The bytes the arena holds, with its index: it grows until it is built again ([`Values::moving`]).
    pub fn footprint(&self) -> u64 {
        (self.bytes.len() + self.ends.len() * 8 + self.table.len() * 8) as u64
    }

    /// An arena where [`Values::NULL`] is already interned.
    pub fn new() -> Self {
        let mut v = Values { bytes: Vec::new(), ends: Vec::new(), table: alloc::vec![0; 16] };
        let null = v.intern_checked(&[0xf6]);
        debug_assert_eq!(null, Self::NULL);
        v
    }

    pub const NULL: ValueId = ValueId(0);

    fn intern_checked(&mut self, enc: &[u8]) -> ValueId {
        match self.find(enc) {
            Ok(id) => id,
            Err((h, slot)) => self.push(enc, h, slot),
        }
    }

    /// The value with this encoding, or its hash and the empty slot for it.
    fn find(&self, enc: &[u8]) -> core::result::Result<ValueId, (u32, usize)> {
        let h = hash(enc);
        let mut slot = h as usize & (self.table.len() - 1);
        loop {
            let t = self.table[slot];
            if t == 0 {
                return Err((h, slot));
            }
            let id = ValueId(t as u32 - 1);
            if (t >> 32) as u32 == h && self.encoded(id) == enc {
                return Ok(id);
            }
            slot = (slot + 1) & (self.table.len() - 1);
        }
    }

    fn push(&mut self, enc: &[u8], h: u32, slot: usize) -> ValueId {
        let id = self.ends.len() as u32;
        self.bytes.extend_from_slice(enc);
        self.ends.push(self.bytes.len());
        self.table[slot] = u64::from(h) << 32 | u64::from(id + 1);
        if self.ends.len() * 4 > self.table.len() * 3 {
            let mask = self.table.len() * 2 - 1;
            let mut new = alloc::vec![0; mask + 1];
            for &t in self.table.iter().filter(|t| **t != 0) {
                let mut slot = (t >> 32) as usize & mask;
                while new[slot] != 0 {
                    slot = (slot + 1) & mask;
                }
                new[slot] = t;
            }
            self.table = new;
        }
        ValueId(id)
    }

    /// Intern `v`. Fails if its encoding is outside the decode limits, so every stored value reads back.
    pub fn intern(&mut self, v: &Value) -> Result<ValueId> {
        let mut enc = Vec::new();
        encode_value(&mut enc, v);
        self.intern_encoded(&enc)
    }

    /// Intern one already encoded Value (strict canonical form is checked).
    pub fn intern_encoded(&mut self, enc: &[u8]) -> Result<ValueId> {
        // One that is there was checked when it came.
        match self.find(enc) {
            Ok(id) => Ok(id),
            Err((h, slot)) => {
                decode_value(enc, &Limits::DEFAULT)?;
                Ok(self.push(enc, h, slot))
            }
        }
    }

    /// The canonical encoding of a value.
    pub fn encoded(&self, id: ValueId) -> &[u8] {
        let i = id.0 as usize;
        &self.bytes[i.checked_sub(1).map_or(0, |b| self.ends[b])..self.ends[i]]
    }

    /// Decode a value, borrowing from the arena.
    pub fn get(&self, id: ValueId) -> Value<'_> {
        // Every entry was validated by `intern_encoded`, so this cannot fail.
        decode_value(self.encoded(id), &Limits::DEFAULT).unwrap_or(Value::Null)
    }

    /// Number of distinct values held.
    pub fn len(&self) -> usize {
        self.ends.len()
    }

    /// Start a new arena for those of these values that are still named.
    pub(crate) fn moving(&self) -> Moving<'_> {
        Moving { old: self, new: Values::new(), moved: alloc::vec![None; self.ends.len()] }
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Bytes of encoded values held.
    pub fn byte_len(&self) -> usize {
        self.bytes.len()
    }
}

/// A new arena while the values that are kept move into it, each with a new id.
pub(crate) struct Moving<'a> {
    old: &'a Values,
    new: Values,
    moved: Vec<Option<ValueId>>,
}

impl Moving<'_> {
    pub fn keep(&mut self, id: ValueId) -> ValueId {
        let slot = &mut self.moved[id.0 as usize];
        *slot.get_or_insert_with(|| self.new.intern_checked(self.old.encoded(id)))
    }

    pub fn done(self) -> Values {
        self.new
    }
}
