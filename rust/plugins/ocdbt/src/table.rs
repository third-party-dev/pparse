//! The decoded body of an OCDBT object: numbers and names in columns.

use alloc::vec::Vec;

const MAX_ROWS: u64 = 1 << 20;
const MAX_KEY: u64 = 64 << 10;
/// All keys of a node together: they share beginnings, so a small file could stand for very much.
const MAX_KEYS: u64 = 64 << 20;
const MAX_HEIGHT: u8 = 64;

/// A range in a file: its name, how many bytes of that are the folder for what is further down, offset and length.
pub struct Place {
    pub file: Vec<u8>,
    pub base: u64,
    pub offset: u64,
    pub length: u64,
}

pub enum Row {
    /// A tree of keys; `file` is `None` for an empty one.
    Tree { key: Vec<u8>, prefix: u64, place: Option<Place>, generation: Option<(u64, u64)>, height: u8, statistics: [u64; 3] },
    /// Versions that are in another object.
    History { generation: u64, generations: u64, height: u8, time: u64, place: Option<Place> },
    /// A value in this body.
    Here { key: Vec<u8>, offset: u64, length: u64 },
    There { key: Vec<u8>, place: Place },
}

pub struct Config {
    pub uuid: [u8; 16],
    pub numbered: bool,
    pub max_inline: u64,
    pub max_node: u64,
    pub arity: u8,
    pub zstd: Option<i32>,
}

pub enum Head {
    Manifest(Config),
    Version { arity: u8, height: u8 },
    Btree { height: u8 },
}

type Res<T> = Result<T, &'static str>;

struct Columns<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Columns<'a> {
    fn left(&self) -> u64 {
        (self.b.len() - self.at) as u64
    }

    fn take(&mut self, n: u64) -> Res<&'a [u8]> {
        if n > self.left() {
            return Err("a field goes past the end of the object");
        }
        let from = self.at;
        self.at += n as usize;
        Ok(&self.b[from..self.at])
    }

    fn byte(&mut self) -> Res<u8> {
        Ok(self.take(1)?[0])
    }

    fn u64(&mut self) -> Res<u64> {
        Ok(self.take(8)?.iter().rev().fold(0, |n, b| n << 8 | u64::from(*b)))
    }

    fn varint(&mut self) -> Res<u64> {
        let mut n = 0;
        for i in 0..10 {
            let b = self.byte()?;
            if i == 9 && b > 1 {
                break;
            }
            n |= u64::from(b & 127) << (7 * i);
            if b < 128 {
                return Ok(n);
            }
        }
        Err("a number is too large")
    }

    /// How many rows follow, each of `least` bytes or more.
    fn count(&mut self, least: u64) -> Res<u64> {
        let n = self.varint()?;
        if n > self.left() / least {
            return Err("there are more rows than fit into the object");
        }
        if n > MAX_ROWS { Err("the object has more than a million rows") } else { Ok(n) }
    }

    fn column(&mut self, n: u64) -> Res<Vec<u64>> {
        (0..n).map(|_| self.varint()).collect()
    }

    /// Of each name, how much it shares with the one before it and how much is its own.
    fn lengths(&mut self, n: u64) -> Res<Vec<(u64, u64)>> {
        let mut shared = if n > 0 { self.column(n - 1)? } else { Vec::new() };
        shared.insert(0, 0);
        Ok(shared.into_iter().zip(self.column(n)?).collect())
    }

    fn names(&mut self, lengths: &[(u64, u64)]) -> Res<Vec<Vec<u8>>> {
        let mut total = 0;
        let mut out: Vec<Vec<u8>> = Vec::with_capacity(lengths.len());
        for (shared, own) in lengths {
            let before = out.last().map_or(&[][..], |b| b);
            let own = self.take(*own)?;
            let shared = before.get(..usize::try_from(*shared).unwrap_or(usize::MAX)).ok_or("a name shares more than the one before it has")?;
            let n = (shared.len() + own.len()) as u64;
            total += n;
            if n > MAX_KEY || total > MAX_KEYS {
                return Err("the names of the object are too long");
            }
            out.push([shared, own].concat());
        }
        Ok(out)
    }

    fn files(&mut self) -> Res<Vec<(Vec<u8>, u64)>> {
        let n = self.count(2)?;
        let lengths = self.lengths(n)?;
        let bases = self.column(n)?;
        let names = self.names(&lengths)?;
        if names.iter().zip(&bases).any(|(f, b)| *b > f.len() as u64) {
            return Err("the folder of a file is longer than its name");
        }
        Ok(names.into_iter().zip(bases).collect())
    }
}

/// `None` for what is nowhere: both numbers have all bits set.
fn place(files: &[(Vec<u8>, u64)], file: u64, offset: u64, length: u64) -> Res<Option<Place>> {
    if (offset, length) == (u64::MAX, u64::MAX) {
        return Ok(None);
    }
    let (Some((file, base)), Some(_)) = (usize::try_from(file).ok().and_then(|i| files.get(i)), offset.checked_add(length)) else {
        return Err("a reference names no file of the object");
    };
    Ok(Some(Place { file: file.clone(), base: *base, offset, length }))
}

/// Trees with their versions, or the objects that have these.
fn versions(c: &mut Columns, files: &[(Vec<u8>, u64)], trees: bool, height: Option<u8>, out: &mut Vec<Row>) -> Res<()> {
    let n = c.count(if trees { 16 } else { 13 })?;
    let generations = c.column(n)?;
    let mut heights = if trees { c.take(n)?.to_vec() } else { Vec::new() };
    let (ids, offsets, lengths) = (c.column(n)?, c.column(n)?, c.column(n)?);
    let first = c.column(n)?;
    let more = if trees { [c.column(n)?, c.column(n)?] } else { [Vec::new(), Vec::new()] };
    let times: Vec<u64> = (0..n).map(|_| c.u64()).collect::<Res<_>>()?;
    if !trees {
        heights = match height {
            None => c.take(n)?.to_vec(),
            Some(h) => core::iter::repeat_n(h.wrapping_sub(1), n as usize).collect(),
        };
    }
    let mut last = 0;
    for i in 0..n as usize {
        let (generation, height, time) = (generations[i], heights[i], times[i]);
        if generation <= last || height > MAX_HEIGHT {
            return Err("the versions are not in order");
        }
        last = generation;
        let place = place(files, ids[i], offsets[i], lengths[i])?;
        out.push(if trees {
            Row::Tree { key: Vec::new(), prefix: 0, place, generation: Some((generation, time)), height, statistics: [first[i], more[0][i], more[1][i]] }
        } else {
            Row::History { generation, generations: first[i], height, time, place }
        });
    }
    Ok(())
}

fn btree(c: &mut Columns) -> Res<(Head, Vec<Row>)> {
    let height = c.byte()?;
    if height > MAX_HEIGHT {
        return Err("the tree is too high");
    }
    let files = c.files()?;
    let n = c.count(2)?;
    let lengths = c.lengths(n)?;
    let prefixes = if height > 0 { c.column(n)? } else { Vec::new() };
    let keys = c.names(&lengths)?;
    if keys.windows(2).any(|w| w[0] >= w[1]) {
        return Err("the keys are not in order");
    }
    let mut out = Vec::with_capacity(keys.len());
    if height > 0 {
        let (ids, offsets, lengths) = (c.column(n)?, c.column(n)?, c.column(n)?);
        let stats = [c.column(n)?, c.column(n)?, c.column(n)?];
        for (i, key) in keys.into_iter().enumerate() {
            if prefixes[i] > key.len() as u64 {
                return Err("keys share more than they have");
            }
            let place = place(&files, ids[i], offsets[i], lengths[i])?;
            out.push(Row::Tree { key, prefix: prefixes[i], place, generation: None, height: height - 1, statistics: [stats[0][i], stats[1][i], stats[2][i]] });
        }
        return Ok((Head::Btree { height }, out));
    }
    let (lengths, kinds) = (c.column(n)?, c.column(n)?);
    if kinds.iter().any(|k| *k > 1) {
        return Err("a value is stored in a way that is not known");
    }
    let refs = kinds.iter().sum();
    let mut places = c.column(refs)?.into_iter().zip(c.column(refs)?);
    for ((key, length), kind) in keys.into_iter().zip(lengths).zip(kinds) {
        out.push(match if kind == 1 { places.next() } else { None } {
            Some((file, offset)) => Row::There { key, place: place(&files, file, offset, length)?.ok_or("a value is nowhere")? },
            None => {
                let offset = c.at as u64;
                c.take(length)?;
                Row::Here { key, offset, length }
            }
        });
    }
    Ok((Head::Btree { height }, out))
}

/// The body of an object of a kind: 0 a manifest, 1 a node of the versions, 2 one of the keys.
pub fn parse(kind: u8, body: &[u8]) -> Res<(Head, Vec<Row>)> {
    let mut c = Columns { b: body, at: 0 };
    let (head, rows) = match kind {
        0 => {
            let mut uuid = [0; 16];
            uuid.copy_from_slice(c.take(16)?);
            let numbered = match c.varint()? {
                n @ (0 | 1) => n == 1,
                _ => return Err("the manifest is of a kind that is not known"),
            };
            let (max_inline, max_node, arity) = (c.varint()?, c.varint()?, c.byte()?);
            let zstd = match c.varint()? {
                0 => None,
                1 => Some(c.take(4)?.iter().rev().fold(0, |n, b| n << 8 | i32::from(*b))),
                _ => return Err("the manifest names a compression that is not known"),
            };
            let mut rows = Vec::new();
            if !numbered {
                let files = c.files()?;
                let mut trees = Vec::new();
                versions(&mut c, &files, true, None, &mut trees)?;
                versions(&mut c, &files, false, None, &mut rows)?;
                rows.extend(trees);
            }
            (Head::Manifest(Config { uuid, numbered, max_inline, max_node, arity, zstd }), rows)
        }
        1 => {
            let (arity, height) = (c.byte()?, c.byte()?);
            if height > MAX_HEIGHT {
                return Err("the tree is too high");
            }
            let files = c.files()?;
            let mut rows = Vec::new();
            versions(&mut c, &files, height == 0, Some(height), &mut rows)?;
            (Head::Version { arity, height }, rows)
        }
        _ => btree(&mut c)?,
    };
    if c.left() > 0 { Err("the object goes on after its last field") } else { Ok((head, rows)) }
}
