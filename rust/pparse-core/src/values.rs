//! The values arena: every Value the store keeps, as canonical CBOR, each distinct value once.

use crate::Result;
use alloc::collections::BTreeSet;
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
    ranges: Vec<(usize, usize)>,
    /// (hash, value): most hashes have one value, so a list for each would take more than all the rest.
    by_hash: BTreeSet<(u64, u32)>,
}

fn fnv(data: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in data {
        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

impl Default for Values {
    fn default() -> Self {
        Self::new()
    }
}

impl Values {
    /// The bytes the arena holds, with its index: it grows until it is built again ([`Values::moving`]).
    pub fn footprint(&self) -> u64 {
        (self.bytes.len() + self.ranges.len() * (16 + 24)) as u64
    }

    /// An arena where [`Values::NULL`] is already interned.
    pub fn new() -> Self {
        let mut v = Values { bytes: Vec::new(), ranges: Vec::new(), by_hash: BTreeSet::new() };
        let null = v.intern_checked(&[0xf6]);
        debug_assert_eq!(null, Self::NULL);
        v
    }

    pub const NULL: ValueId = ValueId(0);

    fn intern_checked(&mut self, enc: &[u8]) -> ValueId {
        let h = fnv(enc);
        for &(_, i) in self.by_hash.range((h, 0)..=(h, u32::MAX)) {
            let (s, e) = self.ranges[i as usize];
            if &self.bytes[s..e] == enc {
                return ValueId(i);
            }
        }
        let id = self.ranges.len() as u32;
        let s = self.bytes.len();
        self.bytes.extend_from_slice(enc);
        self.ranges.push((s, self.bytes.len()));
        self.by_hash.insert((h, id));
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
        decode_value(enc, &Limits::DEFAULT)?;
        Ok(self.intern_checked(enc))
    }

    /// The canonical encoding of a value.
    pub fn encoded(&self, id: ValueId) -> &[u8] {
        let (s, e) = self.ranges[id.0 as usize];
        &self.bytes[s..e]
    }

    /// Decode a value, borrowing from the arena.
    pub fn get(&self, id: ValueId) -> Value<'_> {
        // Every entry was validated by `intern_encoded`, so this cannot fail.
        decode_value(self.encoded(id), &Limits::DEFAULT).unwrap_or(Value::Null)
    }

    /// Number of distinct values held.
    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    /// Start a new arena for those of these values that are still named.
    pub(crate) fn moving(&self) -> Moving<'_> {
        Moving { old: self, new: Values::new(), moved: alloc::vec![None; self.ranges.len()] }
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
