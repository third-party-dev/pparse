//! Where the bytes of a logical volume are: its segments, as tables that a map can be asked with.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use pparse_sdk::disk::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop};

use crate::thin::Leaf;

pub const SECTOR: u64 = 512;
/// Logical volumes, and pieces of them, in a group.
pub const LOGICAL: usize = 4096;
pub const SEGMENTS: usize = 65536;
/// How deep a volume can be made of others, and the pieces of one answer.
pub const DEEP: usize = 8;
pub const MOST: usize = 4096;
/// The pieces that are read for one volume, and for all of them.
const WIDE: usize = 65536;
const TOTAL: usize = 1 << 20;
/// The tables that are looked into to find one byte, and for one question. If nothing has the byte, every way to it is gone.
const LOOKS: usize = 1 << 16;
pub const LOOKED: usize = 1 << 20;
/// Volumes that are missing, of one logical volume, that are counted.
const NAMED: usize = 64;

pub const PIECES: &str = "its pieces don't lie side by side";
pub const KINDS: &str = "it has pieces of a kind that isn't read";
pub const ROUND: &str = "it is made of itself, or of too many others";
pub const WIDEST: &str = "it is made of more pieces than what is read";
const OLD_LEG: &str = "these bytes are only on a part of the RAID that was out of date";
const NOTHING: &str = "LVM put an error where these bytes were";
pub const LOST: &str = "the tables that say where its bytes are can't be read";

/// Where a piece of a segment is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Where {
    /// Of a file, by its number.
    File(usize),
    /// Of a physical volume that isn't here, by its number among those.
    Missing(usize),
    /// Of another logical volume, by the number of its table.
    Table(usize),
}

/// [`Where`] as numbers.
pub type Where0 = (u64, u64);
/// What it is in, and the offset there.
pub type Area = (Where0, u64);

/// Some extents of a logical volume in a row, in bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Segment {
    pub start: u64,
    pub length: u64,
    pub kind: u64,
    /// The bytes of a stripe or of a chunk.
    pub stripe: u64,
    /// How the parity is laid out, the copies of RAID 10, the root of a thin volume's table, or how many chunks of a snapshot have tables.
    pub more: u64,
    pub areas: Vec<Area>,
    /// How far each half or disk of a RAID is up to date, if not all are.
    pub until: Vec<u64>,
}

pub const STRIPED: u64 = 0;
/// Of a kind that isn't read, or one with an error.
pub const OTHER: u64 = 1;
/// All areas have the same.
pub const MIRROR: u64 = 2;
/// Each stripe is on several of them.
pub const TEN: u64 = 3;
/// RAID 4, 5 and 6.
pub const PARITY: u64 = 4;
/// The tables, the data, and what is behind it.
pub const THIN: u64 = 5;
/// What it was made of, and what has changed since.
pub const SNAPSHOT: u64 = 6;
pub const ZERO: u64 = 7;
pub const ERROR: u64 = 8;
/// Its tables are damaged.
pub const BROKEN: u64 = 9;
/// It has no bytes of its own.
pub const POOL: u64 = 10;

impl Where {
    pub fn load((kind, n): Where0) -> Where {
        match kind {
            0 => Where::File(n as usize),
            1 => Where::Missing(n as usize),
            _ => Where::Table(n as usize),
        }
    }
    pub fn numbers(self) -> Where0 {
        match self {
            Where::File(n) => (0, n as u64),
            Where::Missing(n) => (1, n as u64),
            Where::Table(n) => (2, n as u64),
        }
    }
}

/// The segments of each logical volume that is needed for one.
pub type Tables = Vec<Vec<Segment>>;

pub fn save(t: &Tables) -> Vec<u64> {
    let mut out = vec![t.len() as u64];
    for segments in t {
        out.push(segments.len() as u64);
        for s in segments {
            out.extend([s.start, s.length, s.kind, s.stripe, s.more, s.areas.len() as u64, s.until.len() as u64]);
            out.extend(s.areas.iter().flat_map(|((k, n), at)| [*k, *n, *at]));
            out.extend(&s.until);
        }
    }
    out
}

pub fn load(numbers: &[u64]) -> Option<Tables> {
    let mut i = numbers.iter().copied();
    let mut next = || i.next();
    let mut out = Vec::new();
    for _ in 0..next()?.min(LOGICAL as u64) {
        let mut segments = Vec::new();
        for _ in 0..next()?.min(SEGMENTS as u64) {
            let mut s = Segment { start: next()?, length: next()?, kind: next()?, stripe: next()?, more: next()?, ..Segment::default() };
            let (areas, until) = (next()?, next()?);
            for _ in 0..areas {
                s.areas.push(((next()?, next()?), next()?));
            }
            for _ in 0..until {
                s.until.push(next()?);
            }
            segments.push(s);
        }
        out.push(segments);
    }
    Some(out)
}

/// The names that LVM has for the layouts of md. Those from 9 on are RAID 5 with one more disk, the last, for the second parity.
pub fn layout(name: &[u8]) -> Option<u64> {
    const NAMES: [&[u8]; 15] = [
        b"raid4", b"raid5_n", b"raid5_la", b"raid5_ra", b"raid5_ls", b"raid5_rs", b"raid6_zr", b"raid6_nr", b"raid6_nc", b"raid6_n_6", b"raid6_la_6", b"raid6_ra_6", b"raid6_ls_6", b"raid6_rs_6", b"raid6_0_6",
    ];
    let name: &[u8] = match name {
        b"raid5" => b"raid5_ls",
        b"raid6" => b"raid6_zr",
        n => n,
    };
    NAMES.iter().position(|n| *n == name).map(|n| n as u64)
}

/// How many disks of `n` have data.
pub fn with_data(layout: u64, n: u64) -> u64 {
    n.saturating_sub(if layout < 6 { 1 } else { 2 })
}

/// The disk of a chunk, and the number of its stripe. `n` is at least 2 more than there are parities.
fn parity(layout: u64, n: u64, chunk: u64) -> (u64, u64) {
    let (layout, m) = match layout {
        14 => (0, n - 1),
        9.. => (layout - 8, n - 1),
        _ => (layout, n),
    };
    let data = if layout < 6 { m - 1 } else { m - 2 };
    let (row, d) = (chunk / data, chunk % data);
    // Where the parity is. In the layouts "left" it goes from the last disk to the first.
    let p = match layout {
        2 | 4 | 8 => m - 1 - row % m,
        7 => m - 1 - (row + 1) % m,
        _ => row % m,
    };
    let disk = match layout {
        0 => d + 1,
        1 => d,
        2 | 3 => d + u64::from(d >= p),
        4 | 5 | 8 => (p + 1 + d) % m,
        // Two in a row. If the first is on the last disk, the second is on disk 0.
        _ if p == m - 1 => d + 1,
        _ => d + if d >= p { 2 } else { 0 },
    };
    (disk, row)
}

/// Why nothing can be said now, or what is said instead of a place.
pub enum No {
    Wait(Stop),
    Is(Src),
}

pub struct Map<'a> {
    pub tables: &'a Tables,
    /// The volumes that are missing.
    pub names: &'a [&'a str],
    pub files: &'a [File<'a>],
    /// How many tables may still be looked into.
    pub left: Cell<usize>,
    leaf: RefCell<Option<((usize, usize), Rc<Leaf>)>>,
    changes: RefCell<BTreeMap<(usize, usize), Rc<BTreeMap<u64, u64>>>>,
}

impl<'a> Map<'a> {
    pub fn new(tables: &'a Tables, names: &'a [&'a str], files: &'a [File<'a>]) -> Self {
        Map { tables, names, files, left: Cell::new(LOOKED), leaf: RefCell::new(None), changes: RefCell::new(BTreeMap::new()) }
    }

    /// Where the byte `at` of an area is, and how many of the next ones, at most `most`, lie behind it.
    fn area(&self, (what, base): Area, at: u64, most: u64, deep: usize) -> Result<(Src, u64), Stop> {
        let to = base.saturating_add(at);
        Ok(match Where::load(what) {
            Where::File(f) => (Src::File(f, to), most),
            Where::Missing(m) => (Src::Missing(ErrorCode::Truncated, format!("these bytes are on the volume {}, which is not here (--volumes gives it)", self.names.get(m).unwrap_or(&""))), most),
            Where::Table(t) => return self.find(t, to, most, deep + 1),
        })
    }

    /// The bytes of an area, as they are read to find others.
    pub fn read(&self, area: Area, at: u64, length: u64, deep: usize) -> Result<Vec<u8>, No> {
        let (mut out, end) = (Vec::new(), at.saturating_add(length));
        let mut at = at;
        while at < end {
            let (from, n) = self.area(area, at, end - at, deep).map_err(No::Wait)?;
            match from {
                Src::File(f, o) => match self.files.get(f).map(|f| f.get(o, n)) {
                    Some(Ok(b)) => out.extend_from_slice(b),
                    Some(Err(Miss::Need)) => return Err(No::Wait(Stop::Miss(Miss::Need))),
                    _ => return Err(No::Is(Src::Missing(ErrorCode::Truncated, LOST.into()))),
                },
                Src::Zeros => out.resize(out.len() + n as usize, 0),
                other => return Err(No::Is(other)),
            }
            at += n;
        }
        Ok(out)
    }

    /// The first of some areas that can be read there.
    fn one_of(&self, s: &Segment, which: impl Iterator<Item = (u64, u64)>, run: u64, deep: usize) -> Result<(Src, u64), Stop> {
        let mut no = None;
        for (i, at) in which {
            let Some(area) = s.areas.get(i as usize) else { continue };
            let until = s.until.get(i as usize).copied().unwrap_or(u64::MAX);
            let found = if at < until { self.area(*area, at, run.min(until - at), deep)? } else { (Src::Missing(ErrorCode::Truncated, OLD_LEG.into()), run) };
            // The next step is shorter if one of them goes on for less.
            let run = no.as_ref().map_or(run, |(_, n): &(Src, u64)| run.min(*n));
            if !matches!(found.0, Src::Missing(..)) {
                return Ok((found.0, found.1.min(run)));
            }
            no = match no {
                Some((src, n)) => Some((src, n.min(found.1))),
                None => Some(found),
            };
        }
        Ok(no.unwrap_or((Src::Missing(ErrorCode::Malformed, PIECES.into()), run)))
    }

    /// Where the byte `at` of a table is, and how many of the next ones, at most `most`, lie behind it.
    pub fn find(&self, table: usize, at: u64, most: u64, deep: usize) -> Result<(Src, u64), Stop> {
        let not = |code, message: &str, n| Ok((Src::Missing(code, message.into()), n));
        let Some(left) = self.left.get().checked_sub(1) else { return not(ErrorCode::Limit, WIDEST, most) };
        self.left.set(left);
        let Some(segments) = self.tables.get(table).filter(|_| deep < DEEP) else { return not(ErrorCode::Malformed, ROUND, most) };
        let i = segments.partition_point(|s| s.start <= at);
        let Some((i, s)) = i.checked_sub(1).map(|i| (i, &segments[i])).filter(|(_, s)| at - s.start < s.length) else {
            return not(ErrorCode::Malformed, PIECES, segments.get(i).map_or(most, |s| (s.start - at).min(most)));
        };
        let inside = at - s.start;
        let run = (s.length - inside).min(most);
        let n = s.areas.len() as u64;
        // The next bytes of a stripe or a chunk.
        let (chunk, rest) = if s.stripe > 0 { (inside / s.stripe, inside % s.stripe) } else { (0, inside) };
        let short = if s.stripe > 0 { run.min(s.stripe - rest) } else { run };
        match s.kind {
            STRIPED if n == 1 => self.area(s.areas[0], inside, run, deep),
            STRIPED if n > 1 && s.stripe > 0 => self.area(s.areas[(chunk % n) as usize], chunk / n * s.stripe + rest, short, deep),
            MIRROR if n > 0 => self.one_of(s, (0..n).map(|i| (i, inside)), run, deep),
            TEN if n > 0 && s.stripe > 0 => self.one_of(s, (0..s.more).map(|j| chunk * s.more + j).map(|k| (k % n, k / n * s.stripe + rest)), short, deep),
            PARITY if s.stripe > 0 && with_data(s.more, n) > 0 => {
                let (disk, row) = parity(s.more, n, chunk);
                self.one_of(s, [(disk, row * s.stripe + rest)].into_iter(), short, deep)
            }
            ZERO => Ok((Src::Zeros, run)),
            ERROR => not(ErrorCode::Malformed, NOTHING, run),
            BROKEN => not(ErrorCode::Malformed, LOST, run),
            THIN if n > 1 && s.stripe > 0 => match self.thin(s, (table, i), chunk, deep) {
                Ok((Some(to), _)) => self.area(s.areas[1], to.saturating_mul(s.stripe).saturating_add(rest), short, deep),
                Ok((None, chunks)) => {
                    let run = run.min(chunks.saturating_mul(s.stripe).saturating_sub(rest));
                    // What was never written is in the volume behind it, if there is one and it is that long.
                    let behind = s.areas.get(2).map(|a| (a, self.length(*a)));
                    match behind {
                        Some((a, length)) if inside < length => self.area(*a, inside, run.min(length - inside), deep),
                        _ => Ok((Src::Zeros, run)),
                    }
                }
                Err(No::Wait(s)) => Err(s),
                Err(No::Is(src)) => Ok((src, short)),
            },
            SNAPSHOT if n == 2 && s.stripe > 0 => match self.changed(s, (table, i), deep) {
                Ok(changes) => match changes.get(&chunk) {
                    Some(to) => self.area(s.areas[1], to.saturating_mul(s.stripe).saturating_add(rest), short, deep),
                    None => {
                        let next = changes.range(chunk..).next().map_or(u64::MAX, |(k, _)| k.saturating_mul(s.stripe));
                        self.area(s.areas[0], inside, run.min(next - inside), deep)
                    }
                },
                Err(No::Wait(s)) => Err(s),
                Err(No::Is(src)) => Ok((src, run)),
            },
            _ => not(ErrorCode::Unsupported, KINDS, run),
        }
    }

    /// How long the volume of an area is.
    pub fn length(&self, (what, _): Area) -> u64 {
        match Where::load(what) {
            Where::Table(t) => self.tables.get(t).and_then(|t| t.last()).map_or(0, |s| s.start + s.length),
            _ => 0,
        }
    }

    /// The place of a chunk in the pool, or for how many chunks there is none.
    fn thin(&self, s: &Segment, key: (usize, usize), chunk: u64, deep: usize) -> Result<(Option<u64>, u64), No> {
        let kept = self.leaf.borrow().as_ref().filter(|(k, l)| *k == key && l.has(chunk)).map(|(_, l)| l.clone());
        let leaf = match kept {
            Some(l) => l,
            None => {
                let l = Rc::new(crate::thin::leaf(self, s.areas[0], s.more, chunk, deep)?);
                *self.leaf.borrow_mut() = Some((key, l.clone()));
                l
            }
        };
        Ok(match leaf.get(chunk) {
            Ok(v) => (Some(v >> 24), 1),
            Err(next) => (None, next - chunk),
        })
    }

    /// The chunks that are not as they were, and where the old ones are.
    fn changed(&self, s: &Segment, key: (usize, usize), deep: usize) -> Result<Rc<BTreeMap<u64, u64>>, No> {
        if let Some(c) = self.changes.borrow().get(&key) {
            return Ok(c.clone());
        }
        let c = Rc::new(crate::thin::changes(self, s, deep)?);
        self.changes.borrow_mut().insert(key, c.clone());
        Ok(c)
    }

    /// Where these bytes of the first table are, in at most so many pieces.
    pub fn places(&self, from: u64, to: u64, most: usize) -> Result<Vec<Place>, Stop> {
        let (mut out, mut at) = (Vec::new(), from);
        let mut left = LOOKED;
        // Stripes that are missing side by side are one place, so the steps are counted as well.
        for _ in 0..16 * MOST {
            if at >= to || out.len() >= most || left < LOOKS {
                break;
            }
            self.left.set(LOOKS);
            let (from, length) = match self.find(0, at, to - at, 0) {
                Ok(p) => p,
                // What is known is an answer. The next question begins behind it.
                Err(_) if !out.is_empty() => break,
                Err(s) => return Err(s),
            };
            left -= LOOKS - self.left.get();
            add_place(&mut out, Place { length, from });
            at += length;
        }
        Ok(out)
    }
}

/// Not a volume, but a part of a RAID that is out of date.
pub const STALE: usize = usize::MAX;

/// How many bytes are on which missing volumes. 0 is an unknown number.
pub type Lacks = Vec<(usize, u64)>;

fn lack(to: &mut Lacks, m: usize, bytes: u64) {
    match to.iter().position(|(n, _)| *n == m) {
        Some(i) => to[i].1 = to[i].1.saturating_add(bytes),
        None if to.len() < NAMED => to.push((m, bytes)),
        None => {}
    }
}

fn of_area(done: &[Option<Lacks>], what: Where0, bytes: u64, out: &mut Lacks) {
    match Where::load(what) {
        Where::Missing(m) => lack(out, m, bytes),
        Where::Table(t) => {
            let some = done[t].as_deref().unwrap_or(&[]);
            let all = some.iter().fold(0u64, |a, (_, n)| a.saturating_add(*n));
            // Of a whole volume it is what that one lacks, and never more than what is used of it.
            some.iter().for_each(|(m, n)| lack(out, *m, if all > bytes { (u128::from(*n) * u128::from(bytes) / u128::from(all)) as u64 } else { *n }));
        }
        Where::File(_) => {}
    }
}

/// What a segment lacks, if those that it is made of are known.
fn lacks(s: &Segment, done: &[Option<Lacks>], out: &mut Lacks) {
    let n = s.areas.len() as u64;
    let old = |i: u64| s.until.get(i as usize).is_some_and(|u| *u < s.length);
    let lost = |i: u64| s.areas.get(i as usize).is_some_and(|(w, _)| match Where::load(*w) {
        _ if old(i) => true,
        Where::Missing(_) => true,
        Where::Table(t) => done[t].as_ref().is_some_and(|l| !l.is_empty()),
        Where::File(_) => false,
    });
    match s.kind {
        STRIPED => s.areas.iter().for_each(|(w, _)| of_area(done, *w, s.length / n, out)),
        MIRROR if (0..n).all(lost) => match (0..n).find(|i| !old(*i)).and_then(|i| s.areas.get(i as usize)) {
            Some((w, _)) => of_area(done, *w, s.length, out),
            None => lack(out, STALE, s.length),
        },
        TEN | PARITY if (0..n).any(lost) => {
            // It is the same again after so many chunks.
            let period = if s.kind == TEN { n } else { with_data(s.more, n) * n };
            let gone: Vec<bool> = (0..n).map(lost).collect();
            let mut chunks = vec![0u64; n as usize];
            for chunk in 0..period {
                let first = if s.kind == TEN { chunk * s.more % n } else { parity(s.more, n, chunk).0 };
                let copies = if s.kind == TEN { s.more } else { 1 };
                if (0..copies).all(|j| gone[((first + j) % n) as usize]) {
                    chunks[first as usize] += 1;
                }
            }
            for (disk, chunks) in chunks.iter().enumerate().filter(|(_, c)| **c > 0) {
                let bytes = (u128::from(s.length) * u128::from(*chunks) / u128::from(period)) as u64;
                if old(disk as u64) { lack(out, STALE, bytes) } else { of_area(done, s.areas[disk].0, bytes, out) }
            }
        }
        // Nobody knows how much of it was used.
        THIN | SNAPSHOT => s.areas.iter().for_each(|(w, _)| of_area(done, *w, 0, out)),
        _ => {}
    }
}

/// Go through all tables, those that others are made of first. `settle` can still change one, when all that it is made of is there. What is `None` in the end is made of itself, or too deep.
pub fn in_order(tables: &mut Tables, mut settle: impl FnMut(&mut Tables, usize)) -> Vec<Option<Lacks>> {
    let mut done: Vec<Option<Lacks>> = vec![None; tables.len()];
    for _ in 0..DEEP {
        let known: Vec<bool> = done.iter().map(Option::is_some).collect();
        for i in 0..tables.len() {
            let ready = |(w, _): &Area| if let Where::Table(t) = Where::load(*w) { known[t] } else { true };
            if known[i] || !tables[i].iter().flat_map(|s| &s.areas).all(ready) {
                continue;
            }
            settle(tables, i);
            let mut out = Vec::new();
            tables[i].iter().for_each(|s| lacks(s, &done, &mut out));
            done[i] = Some(out);
        }
    }
    done
}

/// What the tables of a volume are taken from, as long as there aren't too many pieces.
pub struct Needed {
    /// The number of a table for the volume that is looked at, and which one that is.
    new: Vec<(usize, usize)>,
    round: usize,
    left: usize,
}

impl Needed {
    pub fn new(tables: usize) -> Needed {
        Needed { new: vec![(0, 0); tables], round: 0, left: TOTAL }
    }

    /// The table `first` and those that it is made of, numbered anew.
    pub fn of(&mut self, all: &Tables, first: usize) -> Option<Tables> {
        self.round += 1;
        let (mut order, mut i, mut size) = (vec![first], 0, 0);
        self.new[first] = (self.round, 0);
        while i < order.len() {
            for s in &all[order[i]] {
                size += 1 + s.areas.len();
                if size > WIDE || size > self.left {
                    return None;
                }
                for (what, _) in &s.areas {
                    if let Where::Table(t) = Where::load(*what)
                        && self.new[t].0 != self.round
                    {
                        self.new[t] = (self.round, order.len());
                        order.push(t);
                    }
                }
            }
            i += 1;
        }
        self.left -= size;
        let mut out: Tables = order.iter().map(|i| all[*i].clone()).collect();
        for (what, _) in out.iter_mut().flatten().flat_map(|s| s.areas.iter_mut()) {
            if let Where::Table(t) = Where::load(*what) {
                *what = Where::Table(self.new[t].1).numbers();
            }
        }
        Some(out)
    }
}
