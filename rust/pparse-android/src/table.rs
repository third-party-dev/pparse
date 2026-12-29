//! The parts of a table of resources, and what a number leads to.

use alloc::vec::Vec;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::{Chunk, NONE, POOL, Scalar, Strings, TABLE};

pub const PACKAGE: u64 = 0x200;
pub const TYPE: u64 = 0x201;
pub const LIBRARY: u64 = 0x203;

const SPARSE: u64 = 1;
const SHORT: u64 = 2;

const BAG: u64 = 1;
pub const PUBLIC: u64 = 2;
const COMPACT: u64 = 8;

/// Values of one resource that are shown.
pub const MOST: u64 = 1 << 16;
/// References that lead to references.
const DEEPEST: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Package {
    pub chunk: Chunk,
    pub id: u64,
    pub types: Strings,
    pub keys: Strings,
    /// Added to the numbers of the types.
    pub shift: u64,
}

impl Package {
    pub fn read(f: &File, chunk: Chunk) -> Result<Package, Miss> {
        let n = |at| Ok(if at + 4 <= chunk.head { chunk.number(f, at, 4)?.unwrap_or(0) } else { 0 });
        let pool = |at: u64| -> Result<Strings, Miss> {
            if at < 8 || at + 8 > chunk.size {
                return Ok(Strings::default());
            }
            match Chunk::read(f, chunk.at + at, chunk.end())? {
                Some(c) if c.kind == POOL => Strings::read(f, c),
                _ => Ok(Strings::default()),
            }
        };
        Ok(Package { chunk, id: n(8)?, types: pool(n(268)?)?, keys: pool(n(276)?)?, shift: n(284)? })
    }

    /// Up to the first zero.
    pub fn name(&self, f: &File) -> Result<Vec<u8>, Miss> {
        if self.chunk.head < 268 {
            return Ok(Vec::new());
        }
        let b = f.around(self.chunk.at + 12, 256)?;
        let n = b.chunks_exact(2).position(|c| c == [0, 0]).unwrap_or(128);
        Ok(crate::utf16(&b[..2 * n]))
    }

    /// The name of a type.
    pub fn type_name(&self, f: &File, id: u64) -> Result<Option<Vec<u8>>, Miss> {
        match id.checked_sub(1 + self.shift) {
            Some(i) => self.types.get(f, i),
            None => Ok(None),
        }
    }

    /// The number of a resource.
    pub fn resource(&self, kind: u64, entry: u64) -> u64 {
        (self.id & 255) << 24 | (kind & 255) << 16 | (entry & 0xffff)
    }
}

/// The resources of a type for one configuration.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Type {
    pub chunk: Chunk,
    pub id: u64,
    pub flags: u64,
    pub count: u64,
    entries: u64,
}

pub struct Entry {
    /// Which one it is, of its type.
    pub number: u64,
    pub at: u64,
    pub size: u64,
    pub flags: u64,
    pub key: u64,
    pub value: Value,
}

pub enum Value {
    One(Scalar),
    /// The parent, and numbers with values. `cut`: there are more.
    Many { parent: u64, items: Vec<(u64, Scalar)>, cut: bool },
}

impl Value {
    pub fn cost(&self) -> u64 {
        match self {
            Value::One(v) => v.cost(),
            Value::Many { items, .. } => items.iter().map(|i| i.1.cost()).sum::<u64>() + 16,
        }
    }

    pub fn lost(&self) -> bool {
        match self {
            Value::One(v) => *v == Scalar::Lost,
            Value::Many { items, .. } => items.iter().any(|i| i.1 == Scalar::Lost),
        }
    }
}

impl Type {
    pub fn numbers(&self) -> [u64; 4] {
        [self.id, self.flags, self.count, self.entries]
    }

    pub fn from_numbers(chunk: Chunk, n: [u64; 4]) -> Type {
        Type { chunk, id: n[0], flags: n[1], count: n[2], entries: n[3] }
    }

    pub fn read(f: &File, chunk: Chunk) -> Result<Option<Type>, Miss> {
        if chunk.head < 24 {
            return Ok(None);
        }
        let n = |at, length| Ok(chunk.number(f, at, length)?.unwrap_or(0));
        Ok(Some(Type { chunk, id: n(8, 1)?, flags: n(9, 1)?, count: n(12, 4)?, entries: n(16, 4)? }))
    }

    pub fn form(&self) -> Option<&'static str> {
        match self.flags {
            n if n & SPARSE != 0 => Some("sparse"),
            n if n & SHORT != 0 => Some("short"),
            _ => None,
        }
    }

    pub fn config(&self, f: &File) -> Result<Vec<u8>, Miss> {
        Ok(match self.chunk.number(f, 20, 4)? {
            Some(n) if n >= 4 && 20 + n <= self.chunk.head => f.around(self.chunk.at + 20, n)?.to_vec(),
            _ => Vec::new(),
        })
    }

    /// Where the entry is that the index has at `i`, and its number. `Err` in it: the index ends before.
    #[allow(clippy::type_complexity)]
    pub fn place(&self, f: &File, i: u64) -> Result<Option<Option<(u64, u64)>>, Miss> {
        let step = if self.flags & (SPARSE | SHORT) == SHORT { 2 } else { 4 };
        let Some(n) = self.chunk.number(f, self.chunk.head + i * step, step)? else { return Ok(None) };
        Ok(Some(match () {
            _ if self.flags & SPARSE != 0 => Some((n & 0xffff, (n >> 16) * 4)),
            _ if step == 2 && n == 0xffff || n == NONE => None,
            _ if step == 2 => Some((i, n * 4)),
            _ => Some((i, n)),
        }))
    }

    /// `None` if it isn't in the chunk.
    pub fn entry(&self, f: &File, strings: &Strings, (number, offset): (u64, u64)) -> Result<Option<Entry>, Miss> {
        let c = self.chunk;
        let at = self.entries + offset;
        let (Some(size), Some(flags), Some(key)) = (c.number(f, at, 2)?, c.number(f, at + 2, 2)?, c.number(f, at + 4, 4)?) else { return Ok(None) };
        let done = |length, key, value| Ok(Some(Entry { number, at: c.at + at, size: length, flags, key, value }));
        if flags & COMPACT != 0 {
            // The first number is the key, and the last one the data.
            return done(8, size, Value::One(Scalar::read(f, strings, flags >> 8, key)?));
        }
        let scalar = |at| -> Result<Option<Scalar>, Miss> {
            let (Some(kind), Some(data)) = (c.number(f, at + 3, 1)?, c.number(f, at + 4, 4)?) else { return Ok(None) };
            Scalar::read(f, strings, kind, data).map(Some)
        };
        if flags & BAG == 0 {
            return match scalar(at + size)? {
                Some(v) => done(size + 8, key, Value::One(v)),
                None => Ok(None),
            };
        }
        let (Some(parent), Some(count)) = (c.number(f, at + 8, 4)?, c.number(f, at + 12, 4)?) else { return Ok(None) };
        let mut items = Vec::new();
        for i in 0..count.min(MOST) {
            let at = at + size + 12 * i;
            let (Some(name), Some(v)) = (c.number(f, at, 4)?, scalar(at + 4)?) else { return Ok(None) };
            items.push((name, v));
        }
        done(size + 12 * items.len() as u64, key, Value::Many { parent, items, cut: count > MOST })
    }
}

/// The value of a resource, through references: the first that the table has, which is the one for every configuration if there is such a one. `None`: it isn't there, or
/// isn't one value, or the references never end.
pub fn resolve(f: &File, mut id: u64) -> Result<Option<Scalar>, Miss> {
    for _ in 0..DEEPEST {
        match find(f, id)? {
            Some(Scalar::Link("reference", next)) => id = next,
            v => return Ok(v),
        }
    }
    Ok(None)
}

fn find(f: &File, id: u64) -> Result<Option<Scalar>, Miss> {
    let whole = |at, end| if f.has(at, 8).is_ok() { Chunk::read(f, at, end) } else { Ok(None) };
    let Some(table) = whole(0, f.end())?.filter(|c| c.kind == TABLE) else { return Ok(None) };
    let mut strings = Strings::default();
    let mut at = table.head;
    while let Some(c) = whole(at, table.end())? {
        at = c.end();
        if c.kind == POOL && strings == Strings::default() {
            strings = Strings::read(f, c)?;
        }
        if c.kind != PACKAGE || c.number(f, 8, 4)? != Some(id >> 24) {
            continue;
        }
        let mut at = c.at + c.head;
        while let Some(t) = whole(at, c.end())? {
            at = t.end();
            if t.kind != TYPE {
                continue;
            }
            let Some(t) = Type::read(f, t)?.filter(|t| t.id == id >> 16 & 255) else { continue };
            let wanted = id & 0xffff;
            let place = if t.flags & SPARSE == 0 {
                if wanted < t.count { t.place(f, wanted)?.flatten() } else { None }
            } else {
                // They are sorted.
                let (mut low, mut high) = (0, t.count);
                while low < high {
                    let middle = (low + high) / 2;
                    match t.place(f, middle)?.flatten() {
                        Some((n, _)) if n < wanted => low = middle + 1,
                        _ => high = middle,
                    }
                }
                if low < t.count { t.place(f, low)?.flatten().filter(|p| p.0 == wanted) } else { None }
            };
            let Some(place) = place else { continue };
            if let Some(Entry { value: Value::One(v), .. }) = t.entry(f, &strings, place)? {
                return Ok(Some(v));
            }
        }
    }
    Ok(None)
}
