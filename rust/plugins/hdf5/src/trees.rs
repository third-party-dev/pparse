//! B-trees, heaps, and the links and attributes that are kept in them.

use alloc::collections::BTreeSet;
use alloc::vec::Vec;
use core::cmp::Ordering;

use crate::file::*;
use crate::types::bytes_for;

const MAX_DEPTH: u64 = 16;
/// Of links, attributes or chunks.
const MAX_RECORDS: usize = 1 << 21;

/// The nodes of a tree that were read: none is read twice.
#[derive(Default)]
struct Seen(BTreeSet<u64>);

impl Seen {
    fn add(&mut self, at: u64) -> Res<()> {
        if self.0.insert(at) { Ok(()) } else { bad("a tree has the same node twice") }
    }
}

/// Go on where something still has to be read, so that all of a level is asked for at once.
fn soft<T>(result: Res<T>, waits: &mut bool) -> Res<Option<T>> {
    match result {
        Err(E::Need) => {
            *waits = true;
            Ok(None)
        }
        r => r.map(Some),
    }
}

/// The leaf entries of an old B-tree, as key and address. `place` says where a key is: before, in or after what
/// is looked for.
pub fn old_tree(f: &File, at: u64, kind: u64, key: u64, place: &dyn Fn(&[u8]) -> Ordering) -> Res<Vec<(Vec<u8>, u64)>> {
    let mut out = Vec::new();
    let (mut seen, mut waits) = (Seen::default(), false);
    let mut level = Vec::from([at]);
    let mut depth = None;
    while !level.is_empty() {
        let mut next = Vec::new();
        for at in level {
            seen.add(at)?;
            let o = f.sizes.o;
            let Some(head) = soft(f.near(at, 8 + 2 * o, 2048), &mut waits)? else { continue };
            if !head.starts_with(b"TREE") || head[4] as u64 != kind {
                return bad("a tree does not have its signature");
            }
            let (own, used) = (head[5] as u64, uint(&head[6..8]));
            if depth.replace(own).is_some_and(|d| d != own) {
                return bad("a tree has a node of the wrong level");
            }
            let Some(body) = soft(f.get(at + 8 + 2 * o, used * (key + o) + key), &mut waits)? else { continue };
            let mut c = Cur::new(body);
            let mut from = c.take(key)?;
            for _ in 0..used {
                let to = f.to(&mut c)?;
                let until = c.take(key)?;
                if place(from) != Ordering::Greater && (own == 0 || place(until) != Ordering::Less) {
                    if own == 0 {
                        out.push((from.to_vec(), to));
                    } else {
                        next.push(to);
                    }
                }
                from = until;
            }
            if out.len().max(next.len()) > MAX_RECORDS {
                return limit("a tree has more than 2097152 records");
            }
        }
        depth = match depth {
            Some(0) | None => None,
            Some(d) if d > MAX_DEPTH => return limit("a tree is too deep"),
            Some(d) => Some(d - 1),
        };
        level = next;
        if depth.is_none() && !level.is_empty() {
            return bad("a tree has a node of the wrong level");
        }
    }
    if waits { Err(E::Need) } else { Ok(out) }
}

pub struct NewTree {
    pub kind: u64,
    node: u64,
    pub record: u64,
    depth: u64,
    root: Option<u64>,
    count: u64,
}

impl NewTree {
    pub fn open(f: &File, at: u64) -> Res<NewTree> {
        let mut c = Cur::new(f.sealed(at, 22 + f.sizes.o + f.sizes.l, b"BTHD")?);
        c.take(5)?;
        let t = NewTree {
            kind: c.u(1)?,
            node: c.u(4)?,
            record: c.u(2)?,
            depth: c.u(2)?,
            root: {
                c.take(2)?;
                f.addr(&mut c)?
            },
            count: c.u(2)?,
        };
        if t.depth > MAX_DEPTH || t.record == 0 || t.node < 10 + t.record {
            return bad("a tree has sizes that cannot be");
        }
        Ok(t)
    }

    /// The records, in order, that `place` finds in what is looked for.
    pub fn records(&self, f: &File, place: &dyn Fn(&[u8]) -> Ordering) -> Res<Vec<Vec<u8>>> {
        // How many records a node of each level has room for, and how wide the counts in its pointers are.
        let room = self.node - 10;
        let mut total = room / self.record;
        let few = bytes_for(total);
        // Of the pointers in the nodes of level 1 and up.
        let mut widths = Vec::from([0]);
        for level in 1..=self.depth {
            let many = if level == 1 { 0 } else { bytes_for(total) };
            let pointer = f.sizes.o + few + many;
            let fits = room.saturating_sub(pointer) / (self.record + pointer);
            total = (fits + 1).saturating_mul(total).saturating_add(fits);
            widths.push(many);
        }
        let mut seen = Seen::default();
        let mut out = Vec::new();
        // The records of a level's nodes, to put the leaves' between them: (path, record).
        let mut waits = false;
        let mut level: Vec<(Vec<u32>, u64, u64)> = self.root.map(|r| (Vec::new(), r, self.count)).into_iter().collect();
        for depth in (0..=self.depth).rev() {
            let mut next = Vec::new();
            for (path, at, count) in level {
                seen.add(at)?;
                let many = widths[depth as usize];
                let pointers = if depth == 0 { 0 } else { (count + 1) * (f.sizes.o + few + many) };
                let size = 6 + count * self.record + pointers + 4;
                if size > self.node {
                    return bad("a tree has a node with too many records");
                }
                let Some(body) = soft(f.sealed(at, size, if depth == 0 { b"BTLF" } else { b"BTIN" }), &mut waits)? else { continue };
                let mut c = Cur::new(body);
                c.take(6)?;
                let records: Vec<&[u8]> = c.take(count * self.record)?.chunks_exact(self.record as usize).collect();
                let places: Vec<Ordering> = records.iter().map(|r| place(r)).collect();
                let below = |i: usize, last: u32| {
                    let mut p = path.clone();
                    p.extend([i as u32, last]);
                    p
                };
                for (i, r) in records.iter().enumerate() {
                    if places[i] == Ordering::Equal {
                        out.push((below(i, 1), r.to_vec()));
                    }
                }
                for i in 0..if depth == 0 { 0 } else { count as usize + 1 } {
                    let to = f.to(&mut c)?;
                    let n = c.u(few)?;
                    c.take(many)?;
                    let before = i.checked_sub(1).is_some_and(|k| places[k] == Ordering::Greater);
                    if !before && places.get(i) != Some(&Ordering::Less) {
                        next.push((below(i, 0), to, n));
                    }
                }
                if out.len().max(next.len()) > MAX_RECORDS {
                    return limit("a tree has more than 2097152 records");
                }
            }
            level = next;
        }
        if waits {
            return Err(E::Need);
        }
        out.sort();
        Ok(out.into_iter().map(|(_, r)| r).collect())
    }
}

/// A fractal heap: where the messages of a large group or of many attributes are.
pub struct Heap {
    id: u64,
    largest: u64,
    huge: Option<u64>,
    width: u64,
    start: u64,
    direct: u64,
    bits: u64,
    root: Option<u64>,
    rows: u64,
}

impl Heap {
    pub fn open(f: &File, at: u64) -> Res<Heap> {
        let (o, l) = (f.sizes.o, f.sizes.l);
        let mut c = Cur::new(f.near(at, 26 + 12 * l + 3 * o, 512)?);
        if c.take(4)? != b"FRHP" {
            return bad("a heap does not have its signature");
        }
        c.take(1)?;
        let (id, filters) = (c.u(2)?, c.u(2)?);
        if filters != 0 {
            return unsupported("a heap is compressed");
        }
        f.sealed(at, 26 + 12 * l + 3 * o, b"FRHP")?;
        c.take(1)?;
        let largest = c.u(4)?;
        c.take(l)?;
        let huge = f.addr(&mut c)?;
        c.take(l + o + 8 * l)?;
        let width = c.u(2)?;
        let (start, direct) = (f.len(&mut c)?, f.len(&mut c)?);
        let bits = c.u(2)?;
        c.take(2)?;
        let root = f.addr(&mut c)?;
        let rows = c.u(2)?;
        if !width.is_power_of_two() || !start.is_power_of_two() || !direct.is_power_of_two() || direct < start || bits > 64 || rows > 66 {
            return bad("a heap has sizes that cannot be");
        }
        Ok(Heap { id, largest, huge, width, start, direct, bits, root, rows })
    }

    /// The place and length of an object, from its id.
    pub fn find(&self, f: &File, id: &[u8]) -> Res<(u64, u64)> {
        if id.len() as u64 != self.id || id.is_empty() {
            return bad("the id of an object does not fit its heap");
        }
        let mut c = Cur::new(id);
        match c.u(1)? >> 4 & 3 {
            0 => {
                let offset = c.u(self.bits.div_ceil(8))?;
                let length = c.u((self.direct.ilog2() as u64).div_ceil(8).max(1).min(bytes_for(self.largest)).min(c.left() as u64))?;
                self.managed(f, offset, length)
            }
            1 if c.left() as u64 >= f.sizes.o + f.sizes.l => Ok((f.to(&mut c)?, f.len(&mut c)?)),
            1 => {
                let number = c.u((c.left() as u64).min(8))?;
                let Some(huge) = self.huge else { return bad("a heap has no tree of large objects") };
                let tree = NewTree::open(f, huge)?;
                if tree.kind != 1 {
                    return unsupported("a heap keeps its large objects in an unknown way");
                }
                let own = f.sizes.o + f.sizes.l;
                let found = tree.records(f, &|r| uint(r.get(own as usize..).unwrap_or(&[])).cmp(&number))?;
                let Some(r) = found.first() else { return bad("a large object is not in its heap") };
                let mut c = Cur::new(r);
                Ok((f.to(&mut c)?, f.len(&mut c)?))
            }
            // Messages are longer than their ids: nothing puts them there.
            _ => unsupported("an object is inside its id"),
        }
    }

    fn managed(&self, f: &File, mut offset: u64, length: u64) -> Res<(u64, u64)> {
        let Some(mut at) = self.root else { return bad("a heap is empty") };
        let mut rows = self.rows;
        let mut size = self.start;
        let direct_rows = (self.direct / self.start).ilog2() as u64 + 2;
        let head = 5 + f.sizes.o + self.bits.div_ceil(8);
        // Each block is smaller than the one it is in.
        while rows > 0 {
            // Rows 0 and 1 have blocks of the first size, each later one of twice the size.
            let first = self.start.saturating_mul(self.width);
            let row = if offset < first { 0 } else { (offset / first).ilog2() as u64 + 1 };
            let before = if row == 0 { 0 } else { first << (row - 1) };
            size = self.start.checked_shl(row.saturating_sub(1) as u32).unwrap_or(0);
            if row >= rows || size == 0 {
                return bad("an object is past the end of its heap");
            }
            let column = (offset - before) / size;
            let block = f.sealed(at, head + rows * self.width * f.sizes.o + 4, b"FHIB")?;
            let mut c = Cur::new(block);
            c.take(head + (row * self.width + column) * f.sizes.o)?;
            at = f.to(&mut c)?;
            offset -= before + column * size;
            rows = if row < direct_rows { 0 } else { (size / self.start / self.width).max(1).ilog2() as u64 + 1 };
        }
        if !f.near(at, 4, head)?.starts_with(b"FHDB") {
            return bad("a heap's block does not have its signature");
        }
        if offset.checked_add(length).is_none_or(|end| end > size) {
            return bad("an object reaches past the end of its block");
        }
        Ok((at + offset, length))
    }
}

/// The messages kept in a heap, in the order of the tree that lists them: the place and bytes of each.
pub fn dense(f: &File, heap: u64, tree: u64, kind: u64) -> Res<Vec<(u64, Vec<u8>)>> {
    let heap = Heap::open(f, heap);
    let tree = NewTree::open(f, tree);
    let (heap, tree) = (heap?, tree?);
    if tree.kind != kind {
        return bad("a tree has records of the wrong kind");
    }
    let mut waits = false;
    let mut out = Vec::new();
    for r in tree.records(f, &|_| Ordering::Equal)? {
        // Links: a hash, then the id. Attributes: the id, flags, a number, a hash.
        let id = if kind == 5 { r.get(4..) } else { r.get(..8) };
        if kind == 8 && r.get(8).is_some_and(|flags| flags & 2 != 0) {
            return unsupported("an attribute is in the table of shared messages");
        }
        let found = heap.find(f, id.unwrap_or(&[])).and_then(|(at, n)| Ok((at, f.get(at, n)?)));
        if let Some((at, b)) = soft(found, &mut waits)? {
            out.push((at, b.to_vec()));
        }
    }
    if waits { Err(E::Need) } else { Ok(out) }
}

pub enum To {
    Hard(u64),
    Soft(Vec<u8>),
    External(Vec<u8>, Vec<u8>),
    Other,
}

pub struct Link {
    pub name: Vec<u8>,
    pub to: To,
}

impl Link {
    pub fn parse(f: &File, b: &[u8]) -> Res<Link> {
        let mut c = Cur::new(b);
        if c.u(1)? != 1 {
            return unsupported("a link of an unknown version");
        }
        let flags = c.u(1)?;
        let kind = if flags & 8 != 0 { c.u(1)? } else { 0 };
        c.take(if flags & 4 != 0 { 8 } else { 0 } + if flags & 16 != 0 { 1 } else { 0 })?;
        let n = c.u(1 << (flags & 3))?;
        let name = c.take(n)?.to_vec();
        let to = match kind {
            0 => To::Hard(f.to(&mut c)?),
            1 => {
                let n = c.u(2)?;
                To::Soft(c.take(n)?.to_vec())
            }
            64 => {
                let n = c.u(2)?;
                let mut c = Cur::new(c.take(n)?);
                c.take(1)?;
                To::External(c.text()?.to_vec(), c.text()?.to_vec())
            }
            _ => To::Other,
        };
        Ok(Link { name, to })
    }
}

/// The links of a group in the old way: a tree of tables, and a heap with the names.
pub fn symbols(f: &File, tree: u64, heap: u64) -> Res<Vec<Link>> {
    let (o, l) = (f.sizes.o, f.sizes.l);
    let names = (|| {
        let h = f.near(heap, 8 + 2 * l + o, 1024)?;
        if !h.starts_with(b"HEAP") {
            return bad("a heap does not have its signature");
        }
        let mut c = Cur::new(&h[8..]);
        let size = f.len(&mut c)?;
        c.take(l)?;
        f.get(f.to(&mut c)?, size)
    })();
    let tables = old_tree(f, tree, 0, l, &|_| Ordering::Equal);
    let (names, tables) = (names?, tables?);
    let text = |at: u64| match usize::try_from(at).ok().and_then(|at| names.get(at..)) {
        Some(b) => Ok(b.split(|c| *c == 0).next().unwrap_or(&[]).to_vec()),
        None => bad("a name is not in its heap"),
    };
    let mut waits = false;
    let mut out = Vec::new();
    for (_, at) in tables {
        let entry = 2 * o + 24;
        let Some(h) = soft(f.near(at, 8, 8 + 8 * entry), &mut waits)? else { continue };
        if !h.starts_with(b"SNOD") {
            return bad("a table of names does not have its signature");
        }
        let count = uint(&h[6..8]);
        let Some(b) = soft(f.get(at + 8, count * entry), &mut waits)? else { continue };
        let mut c = Cur::new(b);
        for _ in 0..count {
            let name = text(c.u(o)?)?;
            let to = f.addr(&mut c)?;
            let kind = c.u(8)? as u32;
            let scratch = c.take(16)?;
            let to = if kind == 2 { To::Soft(text(uint(&scratch[..4]))?) } else { To::Hard(to.map_or_else(|| bad("an address is missing"), Ok)?) };
            out.push(Link { name, to });
        }
    }
    if waits { Err(E::Need) } else { Ok(out) }
}
