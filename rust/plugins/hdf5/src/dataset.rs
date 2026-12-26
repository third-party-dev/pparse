//! Datasets: how their elements are stored, and where each chunk of them is.

use alloc::vec::Vec;
use core::cmp::Ordering;
use pparse_sdk::msg::ErrorCode;

use crate::file::*;
use crate::trees::{NewTree, old_tree};
use crate::types::{Space, Type};

/// The chunks that are listed, or that one row of chunks can have.
const MAX_CHUNKS: u64 = 1 << 21;

pub struct Filter {
    pub id: u64,
    pub values: Vec<u64>,
}

impl Filter {
    pub fn name(&self) -> Option<&'static str> {
        Some(match self.id {
            1 => "deflate",
            2 => "shuffle",
            3 => "fletcher32",
            4 => "szip",
            5 => "nbit",
            6 => "scaleoffset",
            32000 => "lzf",
            32001 => "blosc",
            32004 => "lz4",
            32008 => "bitshuffle",
            32013 => "zfp",
            32015 => "zstd",
            _ => return None,
        })
    }
}

pub enum Index {
    OldTree(u64),
    NewTree(u64),
    Single { at: u64, size: Option<u64>, mask: u64 },
    Implicit(u64),
    Fixed(u64),
    Extensible(u64),
}

/// A piece of the data in another file: its name, and where in it; `None`: to the end of it.
pub struct Part {
    pub file: Vec<u8>,
    pub offset: u64,
    pub size: Option<u64>,
}

/// A selection of elements of a dataset: every one, none, some points, or blocks.
pub enum Selection {
    All,
    None,
    Points(Vec<Vec<u64>>),
    /// `start, stride, count, block` for each dimension; `None` has no end.
    Regular(Vec<[Option<u64>; 4]>),
    /// The first and the last element of each block.
    Blocks(Vec<(Vec<u64>, Vec<u64>)>),
}

/// A part of a virtual dataset: what of which dataset in which file (`.` is this one) it is.
pub struct Mapping {
    pub file: Vec<u8>,
    pub dataset: Vec<u8>,
    pub source: Selection,
    pub selection: Selection,
}

pub enum Layout {
    Compact { at: u64, length: u64 },
    /// Parts of other datasets.
    Virtual(Vec<Mapping>),
    /// In other files, one piece after another.
    External(Vec<Part>),
    Contiguous { at: Option<u64>, length: u64 },
    /// The shape of a chunk, and where they are: `None` if none was written.
    Chunked { shape: Vec<u64>, index: Option<Index>, whole_edges: bool },
}

pub struct Dataset {
    pub ty: Type,
    pub space: Space,
    pub layout: Layout,
    pub filters: Vec<Filter>,
    pub fill: Vec<u8>,
    /// Of all elements, decoded.
    pub length: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Chunk {
    /// Its place in the grid of chunks.
    pub index: Vec<u64>,
    pub at: u64,
    pub size: u64,
    /// The filters that were left out, a bit for each.
    pub mask: u64,
}

fn layout(f: &File, at: u64, b: &[u8]) -> Res<Layout> {
    let mut c = Cur::new(b);
    let version = c.u(1)?;
    if !(3..=5).contains(&version) {
        return unsupported("the data is stored in an unknown way");
    }
    let class = c.u(1)?;
    Ok(match class {
        0 => {
            let length = c.u(2)?;
            let at = at + c.at as u64;
            c.take(length)?;
            Layout::Compact { at, length }
        }
        1 => Layout::Contiguous { at: f.addr(&mut c)?, length: f.len(&mut c)? },
        2 if version == 3 => {
            let rank = c.u(1)?;
            let to = f.addr(&mut c)?;
            // The last one is the size of an element.
            let shape = (1..rank).map(|_| c.u(4)).collect::<Res<_>>()?;
            Layout::Chunked { shape, index: to.map(Index::OldTree), whole_edges: true }
        }
        2 => {
            let (flags, rank, width) = (c.u(1)?, c.u(1)?, c.u(1)?);
            if !(1..=8).contains(&width) || rank == 0 {
                return bad("the data is stored in an unknown way");
            }
            let shape = (1..rank).map(|_| c.u(width)).collect::<Res<_>>()?;
            c.take(width)?;
            let kind = c.u(1)?;
            let single = if kind == 1 && flags & 2 != 0 { (Some(f.len(&mut c)?), c.u(4)?) } else { (None, 0) };
            c.take(match kind {
                1 | 2 => 0,
                3 => 1,
                4 => 5,
                5 => 6,
                _ => return unsupported("the chunks are listed in an unknown way"),
            })?;
            let index = f.addr(&mut c)?.map(|at| match kind {
                1 => Index::Single { at, size: single.0, mask: single.1 },
                2 => Index::Implicit(at),
                3 => Index::Fixed(at),
                4 => Index::Extensible(at),
                _ => Index::NewTree(at),
            });
            Layout::Chunked { shape, index, whole_edges: flags & 1 == 0 }
        }
        3 if version >= 4 => {
            let heap = f.to(&mut c)?;
            let index = c.u(4)?;
            Layout::Virtual(mappings(heap_object(f, heap, index)?)?)
        }
        _ => return unsupported("the data is stored in an unknown way"),
    })
}

fn filters(b: &[u8]) -> Res<Vec<Filter>> {
    let mut c = Cur::new(b);
    let (version, count) = (c.u(1)?, c.u(1)?);
    if version == 1 {
        c.take(6)?;
    } else if version != 2 {
        return unsupported("the filters are listed in an unknown way");
    }
    let mut out = Vec::new();
    for _ in 0..count {
        let id = c.u(2)?;
        let name = if version == 1 || id >= 256 { c.u(2)? } else { 0 };
        c.take(2)?;
        let n = c.u(2)?;
        c.take(name)?;
        let values = (0..n).map(|_| c.u(4)).collect::<Res<_>>()?;
        if version == 1 && n % 2 == 1 {
            c.take(4)?;
        }
        out.push(Filter { id, values });
    }
    Ok(out)
}

/// An object of a global heap.
fn heap_object<'r>(f: &File<'r>, to: u64, index: u64) -> Res<&'r [u8]> {
    let l = f.sizes.l;
    let head = f.near(to, 8 + l, 4096)?;
    if !head.starts_with(b"GCOL") {
        return bad("there is no global heap");
    }
    let end = to.saturating_add(uint(&head[8..]));
    let mut at = to + 8 + l;
    while at + 8 + l <= end {
        let h = f.near(at, 8 + l, 64 << 10)?;
        let (number, size) = (uint(&h[..2]), uint(&h[8..]));
        if number == 0 {
            break;
        }
        let from = at + 8 + l;
        if number == index {
            return f.get(from, size);
        }
        let Some(next) = size.checked_next_multiple_of(8).and_then(|n| from.checked_add(n)) else { break };
        at = next;
    }
    bad("the parts of a virtual dataset are not in their global heap")
}

const MAX_MAPPINGS: u64 = 1 << 16;
const MAX_RANK: u64 = 32;
const MAX_POINTS: u64 = 1 << 20;

/// The list of what a virtual dataset is made of (version 0, as HDF5 1.10 and 1.12 write it).
fn mappings(b: &[u8]) -> Res<Vec<Mapping>> {
    let mut c = Cur::new(b);
    if c.u(1)? != 0 {
        return unsupported("the parts of a virtual dataset are listed in an unknown way");
    }
    let n = c.u(8)?;
    if n > MAX_MAPPINGS {
        return bad("a virtual dataset has too many parts");
    }
    let mut out = Vec::new();
    for _ in 0..n {
        let file = c.text()?.to_vec();
        let dataset = c.text()?.to_vec();
        let source = selection(&mut c)?;
        let selection = selection(&mut c)?;
        out.push(Mapping { file, dataset, source, selection });
    }
    Ok(out)
}

fn selection(c: &mut Cur) -> Res<Selection> {
    let kind = c.u(4)?;
    let version = c.u(4)?;
    let unknown = || unsupported("a selection is written in an unknown way");
    let rank = |c: &mut Cur| -> Res<usize> {
        let r = c.u(4)?;
        if r == 0 || r > MAX_RANK { bad("a selection has a rank that it cannot have") } else { Ok(r as usize) }
    };
    match kind {
        0 | 3 => {
            if version != 1 {
                return unknown();
            }
            c.take(8)?;
            Ok(if kind == 0 { Selection::None } else { Selection::All })
        }
        1 => {
            let (size, rank, count) = match version {
                1 => {
                    c.take(8)?;
                    let r = rank(c)?;
                    (4, r, c.u(4)?)
                }
                2 => {
                    let size = c.u(1)?;
                    if !matches!(size, 2 | 4 | 8) {
                        return unknown();
                    }
                    let r = rank(c)?;
                    (size, r, c.u(size)?)
                }
                _ => return unknown(),
            };
            if count > MAX_POINTS {
                return bad("a selection has too many points");
            }
            let points = (0..count).map(|_| (0..rank).map(|_| c.u(size)).collect::<Res<Vec<_>>>()).collect::<Res<_>>()?;
            Ok(Selection::Points(points))
        }
        2 => {
            let (size, regular) = match version {
                1 => {
                    c.take(8)?;
                    (4, false)
                }
                2 => {
                    let flags = c.u(1)?;
                    c.take(4)?;
                    (8, flags & 1 != 0)
                }
                3 => {
                    let flags = c.u(1)?;
                    let size = c.u(1)?;
                    if !matches!(size, 2 | 4 | 8) {
                        return unknown();
                    }
                    (size, flags & 1 != 0)
                }
                _ => return unknown(),
            };
            let r = rank(c)?;
            let all = if size >= 8 { u64::MAX } else { (1u64 << (8 * size)) - 1 };
            if regular {
                let dims = (0..r)
                    .map(|_| {
                        let mut d = [None; 4];
                        for x in &mut d {
                            let v = c.u(size)?;
                            *x = (v != all).then_some(v);
                        }
                        Ok(d)
                    })
                    .collect::<Res<_>>()?;
                return Ok(Selection::Regular(dims));
            }
            let count = c.u(if version == 1 { 4 } else { size })?;
            if count > MAX_POINTS {
                return bad("a selection has too many blocks");
            }
            let blocks = (0..count)
                .map(|_| {
                    let start = (0..r).map(|_| c.u(size)).collect::<Res<Vec<_>>>()?;
                    let end = (0..r).map(|_| c.u(size)).collect::<Res<Vec<_>>>()?;
                    Ok((start, end))
                })
                .collect::<Res<_>>()?;
            Ok(Selection::Blocks(blocks))
        }
        _ => unknown(),
    }
}

/// The External Data Files message: the pieces, with their names in a local heap.
fn external(f: &File, b: &[u8]) -> Res<Vec<Part>> {
    let (o, l) = (f.sizes.o, f.sizes.l);
    let mut c = Cur::new(b);
    if c.u(1)? != 1 {
        return unsupported("the list of other files is of an unknown version");
    }
    c.take(3)?;
    let (_, used) = (c.u(2)?, c.u(2)?);
    let heap = f.to(&mut c)?;
    let h = f.near(heap, 8 + 2 * l + o, 1024)?;
    if !h.starts_with(b"HEAP") {
        return bad("a heap does not have its signature");
    }
    let mut hc = Cur::new(&h[8..]);
    let size = f.len(&mut hc)?;
    hc.take(l)?;
    let names = f.get(f.to(&mut hc)?, size)?;
    let all = if l >= 8 { u64::MAX } else { (1u64 << (8 * l)) - 1 };
    let mut out = Vec::new();
    for _ in 0..used {
        let (name, offset, size) = (c.u(l)?, c.u(l)?, c.u(l)?);
        let Some(file) = usize::try_from(name).ok().and_then(|at| names.get(at..)).map(|b| b.split(|x| *x == 0).next().unwrap_or(&[]).to_vec()) else {
            return bad("a name is not in its heap");
        };
        out.push(Part { file, offset, size: (size != all).then_some(size) });
    }
    Ok(out)
}

/// The value of elements that were never written, empty for zeros.
fn fill(kind: u64, b: &[u8]) -> Res<Vec<u8>> {
    let mut c = Cur::new(b);
    if kind == 5 {
        let version = c.u(1)?;
        let has = match version {
            1 | 2 => {
                c.take(2)?;
                c.u(1)? != 0 || version == 1
            }
            3 => c.u(1)? & 0x20 != 0,
            _ => return unsupported("a fill value of an unknown version"),
        };
        if !has {
            return Ok(Vec::new());
        }
    }
    let n = c.u(4)?;
    // A size of -1 is a value that is not defined.
    Ok(if n >= 0x8000_0000 { Vec::new() } else { c.take(n)?.to_vec() })
}

impl Dataset {
    pub fn is(messages: &[Message]) -> bool {
        messages.iter().any(|m| m.kind == 8)
    }

    pub fn parse(f: &File, messages: &[Message]) -> Res<Dataset> {
        let find = |kind| messages.iter().find(|m| m.kind == kind);
        let (Some(ty), Some(space), Some(l)) = (find(3), find(1), find(8)) else { return bad("a dataset has no type, no shape or no data") };
        let ty = Type::parse(&mut Cur::new(&ty.body), 0)?;
        let space = Space::parse(f, &space.body)?;
        if ty.size() == 0 {
            return bad("the elements of a dataset have no size");
        }
        let Some(length) = space.count()?.checked_mul(ty.size()).filter(|n| *n < 1 << 62) else { return bad("a dataset is too large") };
        let layout = match find(7) {
            Some(m) => Layout::External(external(f, &m.body)?),
            None => layout(f, l.at, &l.body)?,
        };
        if let Layout::Chunked { shape, .. } = &layout {
            if shape.len() != space.dims.len() || shape.is_empty() || shape.contains(&0) {
                return bad("the chunks of a dataset do not have its shape");
            }
        }
        let filters = find(0xb).map_or(Ok(Vec::new()), |m| filters(&m.body))?;
        let fill = match find(5).or(find(4)) {
            Some(m) => fill(m.kind, &m.body)?,
            None => Vec::new(),
        };
        let fill = if fill.len() as u64 == ty.size() { fill } else { Vec::new() };
        Ok(Dataset { ty, space, layout, filters, fill, length })
    }

    pub fn chunk_shape(&self) -> &[u64] {
        if let Layout::Chunked { shape, .. } = &self.layout { shape } else { &[] }
    }

    /// The size of a chunk that is not compressed.
    pub fn chunk_size(&self) -> Res<u64> {
        match self.chunk_shape().iter().try_fold(self.ty.size(), |n, d| n.checked_mul(*d)) {
            Some(n) => Ok(n),
            None => bad("a chunk is too large"),
        }
    }

    /// A chunk that reaches past the shape was stored without filters.
    pub fn is_raw(&self, chunk: &Chunk) -> bool {
        let Layout::Chunked { shape, whole_edges: false, .. } = &self.layout else { return false };
        shape.iter().zip(&chunk.index).zip(&self.space.dims).any(|((c, i), d)| (i + 1).saturating_mul(*c) > *d)
    }

    /// The chunks that were written whose first index is from `lo` to `hi`, in the order of their indexes.
    pub fn chunks(&self, f: &File, lo: u64, hi: u64) -> Res<Vec<Chunk>> {
        let Layout::Chunked { shape, index: Some(index), .. } = &self.layout else { return Ok(Vec::new()) };
        let grid: Vec<u64> = self.space.dims.iter().zip(shape).map(|(d, c)| d.div_ceil(*c)).collect();
        if grid.contains(&0) {
            return Ok(Vec::new());
        }
        // The arrays count the chunks of the largest shape, not of the one there is now.
        let most: Vec<Option<u64>> = match &self.space.most[..] {
            [] => grid.iter().map(|n| Some(*n)).collect(),
            m => m.iter().zip(shape).map(|(d, c)| d.map(|d| d.div_ceil(*c))).collect(),
        };
        let hi = hi.min(grid[0] - 1);
        let within = |n: u64| if n < lo { Ordering::Less } else if n > hi { Ordering::Greater } else { Ordering::Equal };
        let rank = shape.len() as u64;
        let whole = self.chunk_size()?;
        let mut out = Vec::new();
        match index {
            Index::OldTree(at) => {
                let first = |key: &[u8]| within(uint(key.get(8..).unwrap_or(&[])) / shape[0]);
                for (key, at) in old_tree(f, *at, 1, 8 + 8 * (rank + 1), &first)? {
                    let mut c = Cur::new(&key);
                    let (size, mask) = (c.u(4)?, c.u(4)?);
                    let index = shape.iter().map(|d| Ok(c.u(8)? / d)).collect::<Res<_>>()?;
                    out.push(Chunk { index, at, size, mask });
                }
            }
            Index::NewTree(at) => {
                let t = NewTree::open(f, *at)?;
                let own = f.sizes.o + 8 * rank;
                let wide = match t.kind {
                    10 if t.record == own => 0,
                    11 if (own + 5..=own + 12).contains(&t.record) => t.record - own - 4,
                    _ => return bad("a tree of chunks has records of the wrong kind"),
                };
                let skip = f.sizes.o + if wide > 0 { wide + 4 } else { 0 };
                for r in t.records(f, &|r| within(uint(r.get(skip as usize..).unwrap_or(&[]))))? {
                    let mut c = Cur::new(&r);
                    let at = f.to(&mut c)?;
                    let (size, mask) = if wide > 0 { (c.u(wide)?, c.u(4)?) } else { (whole, 0) };
                    let index = (0..rank).map(|_| c.u(8)).collect::<Res<_>>()?;
                    out.push(Chunk { index, at, size, mask });
                }
            }
            Index::Single { at, size, mask } => {
                if lo == 0 {
                    out.push(Chunk { index: grid.iter().map(|_| 0).collect(), at: *at, size: size.unwrap_or(whole), mask: *mask });
                }
            }
            Index::Implicit(_) | Index::Fixed(_) | Index::Extensible(_) => {
                // The dimension without a limit is counted first; the others have the sizes of the largest shape.
                let open = if let Index::Extensible(_) = index { most.iter().position(Option::is_none).unwrap_or(0) } else { 0 };
                let mut order: Vec<usize> = (0..shape.len()).collect();
                order.remove(open);
                order.insert(0, open);
                let mut steps: Vec<u64> = shape.iter().map(|_| 1).collect();
                let mut step = 1u64;
                for d in order[1..].iter().rev() {
                    steps[*d] = step;
                    step = step.saturating_mul(most[*d].unwrap_or(grid[*d]));
                }
                steps[open] = step;
                let array = match index {
                    Index::Fixed(at) => Some(Array::fixed(f, *at)?),
                    Index::Extensible(at) => Some(Array::extensible(f, *at)?),
                    _ => None,
                };
                let count = grid[1..].iter().try_fold(hi - lo + 1, |n, d| n.checked_mul(*d)).filter(|n| *n <= MAX_CHUNKS);
                let Some(count) = count else { return limit("a dataset has more than 2097152 chunks") };
                let mut waits = false;
                let mut at_index: Vec<u64> = grid.iter().map(|_| 0).collect();
                at_index[0] = lo;
                for _ in 0..count {
                    let number = at_index.iter().zip(&steps).fold(0u64, |n, (i, s)| n.saturating_add(i.saturating_mul(*s)));
                    let found = match (&array, index) {
                        (Some(a), _) => a.get(f, number, whole),
                        (None, Index::Implicit(at)) => Ok(number.checked_mul(whole).and_then(|n| n.checked_add(*at)).map(|at| (at, whole, 0))),
                        _ => Ok(None),
                    };
                    match found {
                        Ok(Some((at, size, mask))) => out.push(Chunk { index: at_index.clone(), at, size, mask }),
                        Ok(None) => {}
                        Err(E::Need) => waits = true,
                        Err(e) => return Err(e),
                    }
                    for d in (0..grid.len()).rev() {
                        at_index[d] += 1;
                        if d == 0 || at_index[d] < grid[d] {
                            break;
                        }
                        at_index[d] = 0;
                    }
                }
                if waits {
                    return Err(E::Need);
                }
            }
        }
        // What the dataset was shrunk by may still be there.
        out.retain(|c| c.index.iter().zip(&grid).all(|(i, n)| i < n) && within(c.index[0]) == Ordering::Equal);
        out.sort();
        if out.windows(2).any(|w| w[0].index == w[1].index) {
            return Err(E::Bad(ErrorCode::Malformed, "a dataset has the same chunk twice"));
        }
        Ok(out)
    }
}

/// An array of chunk addresses.
struct Array {
    entry: u64,
    filtered: bool,
    /// Entries of a page, in blocks that have more.
    page: u64,
    count: u64,
    data: Option<u64>,
    grows: Option<Grows>,
}

/// How an array that grows is cut into blocks.
struct Grows {
    bits: u64,
    /// In the index block.
    own: u64,
    /// In the smallest data block.
    least: u64,
    pointers: u64,
}

type Entry = Option<(u64, u64, u64)>;

impl Array {
    fn check(self, f: &File) -> Res<Array> {
        let least = f.sizes.o + if self.filtered { 5 } else { 0 };
        let fits = if self.filtered { (least..=least + 7).contains(&self.entry) } else { self.entry == least };
        if fits && self.page < 32 { Ok(Array { page: 1 << self.page, ..self }) } else { bad("an array of chunks has sizes that cannot be") }
    }

    fn fixed(f: &File, at: u64) -> Res<Array> {
        let mut c = Cur::new(f.sealed(at, 12 + f.sizes.l + f.sizes.o, b"FAHD")?);
        c.take(5)?;
        let (filtered, entry, page) = (c.u(1)? == 1, c.u(1)?, c.u(1)?);
        Array { filtered, entry, page, count: f.len(&mut c)?, data: f.addr(&mut c)?, grows: None }.check(f)
    }

    fn extensible(f: &File, at: u64) -> Res<Array> {
        let mut c = Cur::new(f.sealed(at, 16 + 6 * f.sizes.l + f.sizes.o, b"EAHD")?);
        c.take(5)?;
        let (filtered, entry) = (c.u(1)? == 1, c.u(1)?);
        let grows = Grows { bits: c.u(1)?, own: c.u(1)?, least: c.u(1)?, pointers: c.u(1)? };
        let page = c.u(1)?;
        if !grows.least.is_power_of_two() || !grows.pointers.is_power_of_two() || grows.bits > 64 || grows.bits < grows.least.ilog2() as u64 {
            return bad("an array of chunks has sizes that cannot be");
        }
        c.take(4 * f.sizes.l)?;
        let count = f.len(&mut c)?;
        c.take(f.sizes.l)?;
        Array { filtered, entry, page, count, data: f.addr(&mut c)?, grows: Some(grows) }.check(f)
    }

    fn entry(&self, f: &File, b: &[u8], i: u64, whole: u64) -> Res<Entry> {
        let mut c = Cur::new(b);
        c.take(i * self.entry)?;
        let Some(at) = f.addr(&mut c)? else { return Ok(None) };
        Ok(Some(if self.filtered { (at, c.u(self.entry - f.sizes.o - 4)?, c.u(4)?) } else { (at, whole, 0) }))
    }

    /// Entry `i` of a page: `n` entries, then a checksum.
    fn paged(&self, f: &File, at: u64, n: u64, i: u64, whole: u64) -> Res<Entry> {
        self.entry(f, f.sealed(at, n * self.entry + 4, b"")?, i, whole)
    }

    fn get(&self, f: &File, i: u64, whole: u64) -> Res<Entry> {
        let Some(data) = self.data.filter(|_| i < self.count) else { return Ok(None) };
        let head = 6 + f.sizes.o;
        let Some(g) = &self.grows else {
            if self.count <= self.page {
                let b = f.sealed(data, head + self.count * self.entry + 4, b"FADB")?;
                return self.entry(f, &b[head as usize..], i, whole);
            }
            let pages = self.count.div_ceil(self.page);
            let top = head + pages.div_ceil(8) + 4;
            let (page, i) = (i / self.page, i % self.page);
            if !bit(&f.sealed(data, top, b"FADB")?[head as usize..], page) {
                return Ok(None);
            }
            let n = self.page.min(self.count - page * self.page);
            return self.paged(f, data + top + page * (self.page * self.entry + 4), n, i, whole);
        };
        // The super blocks: number u has 2^(u / 2) data blocks, each of the least size times 2^((u + 1) / 2).
        let supers = 1 + g.bits - g.least.ilog2() as u64;
        let listed = 2 * g.pointers.ilog2() as u64;
        let blocks = 2 * (g.pointers - 1);
        let top = f.sealed(data, head + g.own * self.entry + (blocks + supers.saturating_sub(listed)) * f.sizes.o + 4, b"EAIB")?;
        if i < g.own {
            return self.entry(f, &top[head as usize..], i, whole);
        }
        let i = i - g.own;
        let u = (i / g.least + 1).ilog2() as u64;
        let i = i - ((1 << u) - 1) * g.least;
        let size = g.least << u.div_ceil(2);
        let (block, i) = (i / size, i % size);
        let pages = if size > self.page { size / self.page } else { 0 };
        let mut c = Cur::new(top);
        c.take(head + g.own * self.entry)?;
        let inner = head + g.bits.div_ceil(8);
        let mut written = true;
        let data = if u < listed {
            // The data blocks of the super blocks before it.
            let before: u64 = (0..u).map(|v| 1u64 << (v / 2)).sum();
            c.take((before + block) * f.sizes.o)?;
            f.addr(&mut c)?
        } else {
            c.take((blocks + u - listed) * f.sizes.o)?;
            let Some(at) = f.addr(&mut c)? else { return Ok(None) };
            let n = 1u64 << (u / 2);
            let marks = n * pages.div_ceil(8);
            let b = f.sealed(at, inner + marks + n * f.sizes.o + 4, b"EASB")?;
            if pages > 0 {
                written = bit(&b[inner as usize..], block * pages + i / self.page);
            }
            let mut c = Cur::new(b);
            c.take(inner + marks + block * f.sizes.o)?;
            f.addr(&mut c)?
        };
        let Some(data) = data.filter(|_| written) else { return Ok(None) };
        if pages == 0 {
            let b = f.sealed(data, inner + size * self.entry + 4, b"EADB")?;
            return self.entry(f, &b[inner as usize..], i, whole);
        }
        let (page, i) = (i / self.page, i % self.page);
        self.paged(f, data + inner + 4 + page * (self.page * self.entry + 4), self.page, i, whole)
    }
}

fn bit(b: &[u8], n: u64) -> bool {
    usize::try_from(n / 8).ok().and_then(|i| b.get(i)).is_some_and(|b| b & (0x80 >> (n % 8)) != 0)
}
