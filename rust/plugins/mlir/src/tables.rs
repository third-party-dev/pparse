//! The sections with tables: strings, dialects, names of operations, attributes, types, resources and properties.
//! What refers to an entry has its number, so all of them are found first, and an entry is decoded when it is shown.

use alloc::vec::Vec;
use pparse_sdk::reads::{Miss, Reads};

pub const STRING: u8 = 0;
pub const DIALECT: u8 = 1;
pub const ENTRIES: u8 = 2;
pub const ENTRY_SIZES: u8 = 3;
pub const IR: u8 = 4;
pub const RESOURCE: u8 = 5;
pub const RESOURCE_SIZES: u8 = 6;
const DIALECT_VERSION: u8 = 7;
pub const PROPERTIES: u8 = 8;
pub const SECTIONS: [&str; 9] = ["string", "dialect", "attr_type", "attr_type_offset", "ir", "resource", "resource_offset", "dialect_version", "properties"];

/// An entry up to this is read whole; of a longer one the start, and the rest if it is not the data of a tensor.
const SMALL: u64 = 1024;
const START: u64 = 64;
const MOST: u64 = 1 << 20;
const RUN: u64 = 64 << 10;
/// A section with tables that is longer is not kept in memory.
const MOST_TABLE: u64 = 1 << 28;

pub enum Stop {
    Miss(Miss),
    Bad(&'static str),
    Limit(&'static str),
}

impl From<Miss> for Stop {
    fn from(m: Miss) -> Stop {
        Stop::Miss(m)
    }
}

/// Reads values that are one after the other. `None`: they end too early.
pub struct R<'a> {
    pub b: &'a [u8],
    pub at: usize,
}

impl<'a> R<'a> {
    pub fn new(b: &'a [u8]) -> R<'a> {
        R { b, at: 0 }
    }

    pub fn left(&self) -> usize {
        self.b.len().saturating_sub(self.at)
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let out = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(out)
    }

    pub fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    /// The zero bits at the end of the first byte say how many bytes follow it. This is not LEB128.
    pub fn varint(&mut self) -> Option<u64> {
        let first = *self.b.get(self.at)?;
        let le = |b: &[u8]| b.iter().rev().fold(0u64, |n, b| n << 8 | u64::from(*b));
        if first == 0 {
            return Some(le(&self.take(9)?[1..]));
        }
        let n = first.trailing_zeros() as usize + 1;
        Some(le(self.take(n)?) >> n)
    }

    pub fn svarint(&mut self) -> Option<i64> {
        let n = self.varint()?;
        Some((n >> 1) as i64 ^ -((n & 1) as i64))
    }

    /// A number with a flag in its lowest bit.
    pub fn flagged(&mut self) -> Option<(u64, bool)> {
        let n = self.varint()?;
        Some((n >> 1, n & 1 == 1))
    }

    /// How many items follow, each of at least `size` bytes.
    pub fn count(&mut self, size: usize) -> Option<usize> {
        let n = usize::try_from(self.varint()?).ok()?;
        (n.checked_mul(size)? <= self.left()).then_some(n)
    }

    pub fn numbers(&mut self) -> Option<Vec<u64>> {
        (0..self.count(1)?).map(|_| self.varint()).collect()
    }

    pub fn signed(&mut self) -> Option<Vec<i64>> {
        (0..self.count(1)?).map(|_| self.svarint()).collect()
    }
}

/// The header of a section in `b`, whose first byte is at `pos` from the start of the module: its number, where what is in it starts in `b`, the
/// length of that, and the alignment.
pub struct Header {
    pub id: u8,
    pub start: usize,
    pub length: u64,
    pub align: Option<u64>,
}

/// `Ok(None)`: `b` ends before the header does.
pub fn header(b: &[u8], pos: u64) -> Result<Option<Header>, &'static str> {
    let mut r = R::new(b);
    let Some(first) = r.byte() else { return Ok(None) };
    let id = first & 0x7F;
    if id as usize >= SECTIONS.len() {
        return Err("a section has a number that is not known");
    }
    let Some(length) = r.varint() else { return Ok(None) };
    if length > 1 << 48 {
        return Err("a section has a length that cannot be");
    }
    let mut align = None;
    if first & 0x80 != 0 {
        let Some(n) = r.varint() else { return Ok(None) };
        if !n.is_power_of_two() || n > 1 << 16 {
            return Err("a section has an alignment that is not valid");
        }
        let fill = (pos + r.at as u64).next_multiple_of(n) - pos - r.at as u64;
        let Some(fill) = r.take(fill as usize) else {
            // What is there of it has to be right.
            return if b[r.at..].iter().all(|b| *b == 0xCB) { Ok(None) } else { Err("the fill before a section is not 0xCB") };
        };
        if fill.iter().any(|b| *b != 0xCB) {
            return Err("the fill before a section is not 0xCB");
        }
        align = Some(n);
    }
    Ok(Some(Header { id, start: r.at, length, align }))
}

pub struct Section {
    pub id: u8,
    /// In the source.
    pub offset: u64,
    pub length: u64,
}

pub struct Dialect {
    pub name: u64,
    pub version: Option<Vec<u8>>,
    pub place: (u64, u64),
}

pub struct OpName {
    pub dialect: u64,
    pub name: u64,
    pub registered: Option<bool>,
    pub place: (u64, u64),
}

/// An attribute or a type.
pub struct Entry {
    pub dialect: u64,
    /// In the form of its dialect, and not as text.
    pub custom: bool,
    pub offset: u64,
    pub size: u64,
    /// Where in `heads` its bytes are, or how it starts.
    head: (usize, usize),
}

pub struct Resource {
    /// A dialect, or the name of a group from outside.
    pub group: Result<u64, u64>,
    pub key: u64,
    pub kind: u8,
    /// Of a blob: where its data is, and the alignment. Else its value.
    pub data: Option<(u64, u64)>,
    pub value: u64,
    pub place: (u64, u64),
}

pub struct Tables {
    pub version: u64,
    text: Vec<u8>,
    pub strings: Vec<(usize, usize)>,
    pub strings_at: u64,
    pub dialects: Vec<Dialect>,
    pub names: Vec<OpName>,
    pub attrs: Vec<Entry>,
    pub types: Vec<Entry>,
    heads: Vec<u8>,
    pub resources: Vec<Resource>,
    /// The places in `resources` of those of dialects: a handle is a number in this.
    pub handles: Vec<usize>,
    property_bytes: Vec<u8>,
    pub properties_at: u64,
    pub properties: Vec<(usize, usize)>,
    pub ir: Vec<u8>,
    /// From the start of the module.
    pub ir_at: u64,
}

const BAD_STRINGS: Stop = Stop::Bad("the strings are damaged");
const BAD_DIALECTS: Stop = Stop::Bad("the dialects are damaged");
const BAD_SIZES: Stop = Stop::Bad("the sizes of the attributes and types are damaged");
const BAD_RESOURCES: Stop = Stop::Bad("the resources are damaged");
const BAD_PROPERTIES: Stop = Stop::Bad("the properties are damaged");

impl Tables {
    /// `base` is where the module starts in the source.
    pub fn read(r: &Reads, version: u64, sections: &[Section], base: u64) -> Result<Tables, Stop> {
        let find = |id: u8| sections.iter().find(|s| s.id == id);
        // All of them, so that they are asked for together.
        let mut missing = None;
        for s in sections.iter().filter(|s| s.id != ENTRIES && s.id != RESOURCE) {
            if s.length > MOST_TABLE {
                return Err(Stop::Limit("a section is longer than is read"));
            }
            missing = r.get(s.offset, s.length).err().or(missing);
        }
        if let Some(m) = missing {
            return Err(m.into());
        }
        let section = |id: u8| find(id).map_or(Ok((&[][..], 0)), |s| r.get(s.offset, s.length).map(|b| (b, s.offset)));
        let mut t = Tables {
            version,
            text: Vec::new(),
            strings: Vec::new(),
            strings_at: 0,
            dialects: Vec::new(),
            names: Vec::new(),
            attrs: Vec::new(),
            types: Vec::new(),
            heads: Vec::new(),
            resources: Vec::new(),
            handles: Vec::new(),
            property_bytes: Vec::new(),
            properties_at: 0,
            properties: Vec::new(),
            ir: Vec::new(),
            ir_at: 0,
        };
        let (b, at) = section(STRING)?;
        t.strings_at = at;
        t.read_strings(b).ok_or(BAD_STRINGS)?;
        let (b, at) = section(DIALECT)?;
        t.read_dialects(b, at).ok_or(BAD_DIALECTS)?;
        if let Some(s) = find(ENTRIES) {
            t.read_sizes(section(ENTRY_SIZES)?.0, s).ok_or(BAD_SIZES)?;
        }
        if let (Some(sizes), Some(s)) = (find(RESOURCE_SIZES), find(RESOURCE)) {
            t.read_resources(r.get(sizes.offset, sizes.length)?, s).ok_or(BAD_RESOURCES)?;
        }
        let (b, at) = section(PROPERTIES)?;
        t.properties_at = at;
        if !b.is_empty() {
            t.read_properties(b).ok_or(BAD_PROPERTIES)?;
        }
        let entries = t.read_heads(r);
        let blobs = t.read_blobs(r, base);
        entries?;
        blobs?;
        let (b, at) = section(IR)?;
        (t.ir, t.ir_at) = (b.to_vec(), at.saturating_sub(base));
        Ok(t)
    }

    /// The lengths are there from the last to the first. Each string ends with a zero byte.
    fn read_strings(&mut self, b: &[u8]) -> Option<()> {
        let mut r = R::new(b);
        let mut sizes = r.numbers()?;
        sizes.reverse();
        for n in sizes {
            let at = r.at;
            let s = r.take(usize::try_from(n).ok()?)?;
            (*s.last()? == 0).then_some(())?;
            self.strings.push((at, s.len() - 1));
        }
        self.text = b.to_vec();
        (r.left() == 0).then_some(())
    }

    fn read_dialects(&mut self, b: &[u8], base: u64) -> Option<()> {
        let mut r = R::new(b);
        let place = |from: usize, r: &R| (base + from as u64, (r.at - from) as u64);
        for _ in 0..r.count(1)? {
            let from = r.at;
            let (name, versioned) = if self.version >= 1 { r.flagged()? } else { (r.varint()?, false) };
            let version = if versioned {
                let h = header(&b[r.at..], 0).ok()??;
                r.at += h.start;
                if h.id != DIALECT_VERSION {
                    return None;
                }
                Some(r.take(usize::try_from(h.length).ok()?)?.to_vec())
            } else {
                None
            };
            self.dialects.push(Dialect { name, version, place: place(from, &r) });
        }
        if self.version >= 4 {
            r.varint()?;
        }
        while r.left() > 0 {
            let dialect = r.varint()?;
            for _ in 0..r.count(1)? {
                let from = r.at;
                let (name, registered) = if self.version >= 5 { r.flagged().map(|(n, f)| (n, Some(f)))? } else { (r.varint()?, None) };
                self.names.push(OpName { dialect, name, registered, place: place(from, &r) });
            }
        }
        Some(())
    }

    fn read_sizes(&mut self, b: &[u8], section: &Section) -> Option<()> {
        let mut r = R::new(b);
        let counts = [r.varint()?, r.varint()?];
        let mut at = 0u64;
        for (types, count) in [(false, counts[0]), (true, counts[1])] {
            let mut n = 0;
            while n < count {
                let dialect = r.varint()?;
                let group = r.count(1)?;
                n += group as u64;
                (n <= count && group > 0).then_some(())?;
                for _ in 0..group {
                    let (size, custom) = r.flagged()?;
                    let e = Entry { dialect, custom, offset: section.offset + at, size, head: (0, 0) };
                    at = at.checked_add(size).filter(|a| *a <= section.length)?;
                    if types { &mut self.types } else { &mut self.attrs }.push(e);
                }
            }
        }
        (at == section.length && r.left() == 0).then_some(())
    }

    /// The bytes of the entries, but not the data of long tensors.
    fn read_heads(&mut self, r: &Reads) -> Result<(), Stop> {
        let mut missing = None;
        let mut heads = Vec::new();
        let dialects: Vec<Option<bool>> = (0..self.dialects.len()).map(|i| self.dialect(i as u64)).map(|d| if d == b"builtin" { Some(true) } else { (d == b"vhlo").then_some(false) }).collect();
        let mut run: Vec<&mut Entry> = Vec::new();
        let mut flush = |run: &mut Vec<&mut Entry>, heads: &mut Vec<u8>| {
            let (Some(from), Some(to)) = (run.first().map(|e| e.offset), run.last().map(|e| e.offset + e.size)) else { return };
            match r.get(from, to - from) {
                Ok(b) => {
                    for e in run.iter_mut() {
                        e.head = (heads.len() + (e.offset - from) as usize, e.size as usize);
                    }
                    heads.extend_from_slice(b);
                }
                Err(m) => missing = Some(m),
            }
            run.clear();
        };
        let mut long = Vec::new();
        for e in self.attrs.iter_mut().chain(&mut self.types) {
            if e.size > SMALL {
                flush(&mut run, &mut heads);
                long.push(e);
                continue;
            }
            if run.first().is_some_and(|f| e.offset + e.size - f.offset > RUN) {
                flush(&mut run, &mut heads);
            }
            run.push(e);
        }
        flush(&mut run, &mut heads);
        for e in long {
            let got = r.get(e.offset, START).and_then(|b| {
                let code = R::new(b).varint();
                let data = match dialects.get(e.dialect as usize) {
                    Some(Some(true)) => matches!(code, Some(17 | 18)),
                    Some(Some(false)) => code == Some(15),
                    _ => e.custom,
                };
                if e.custom && data { Ok(b) } else { r.get(e.offset, e.size.min(if e.custom { MOST } else { 4096 })) }
            });
            match got {
                Ok(b) => {
                    e.head = (heads.len(), b.len());
                    heads.extend_from_slice(b);
                }
                Err(m) => missing = Some(m),
            }
        }
        self.heads = heads;
        missing.map_or(Ok(()), |m| Err(m.into()))
    }

    fn read_resources(&mut self, b: &[u8], section: &Section) -> Option<()> {
        let mut r = R::new(b);
        let outside = r.varint()?;
        let mut at = section.offset;
        let end = section.offset + section.length;
        let mut groups = 0;
        while r.left() > 0 || groups < outside {
            let n = r.varint()?;
            let group = if groups < outside { Err(n) } else { Ok(n) };
            groups += 1;
            for _ in 0..r.count(3)? {
                let (key, size, kind) = (r.varint()?, r.varint()?, r.byte()?);
                let place = (at, size);
                at = at.checked_add(size).filter(|a| *a <= end)?;
                if group.is_ok() {
                    self.handles.push(self.resources.len());
                }
                self.resources.push(Resource { group, key, kind, data: None, value: 0, place });
            }
        }
        (at == end).then_some(())
    }

    /// Where the data of the resources is.
    fn read_blobs(&mut self, r: &Reads, base: u64) -> Result<(), Stop> {
        let mut missing = None;
        for x in &mut self.resources {
            let head = match r.up_to(x.place.0, x.place.1.min(18)) {
                Ok(b) => b,
                Err(m) => {
                    missing = Some(m);
                    continue;
                }
            };
            let mut h = R::new(head);
            if x.kind != 0 {
                x.value = if x.kind == 1 { h.byte().map(u64::from) } else { h.varint() }.unwrap_or(0);
            } else if let (Some(align), Some(size)) = (h.varint(), h.varint()) {
                if align.is_power_of_two() && align <= 1 << 32 {
                    let data = base + (x.place.0 - base + h.at as u64).next_multiple_of(align);
                    if data.checked_add(size) == Some(x.place.0 + x.place.1) {
                        (x.data, x.value) = (Some((data, size)), align);
                    }
                }
            }
        }
        missing.map_or(Ok(()), |m| Err(m.into()))
    }

    fn read_properties(&mut self, b: &[u8]) -> Option<()> {
        let mut r = R::new(b);
        for _ in 0..r.count(1)? {
            let n = usize::try_from(r.varint()?).ok()?;
            self.properties.push((r.at, n));
            r.take(n)?;
        }
        self.property_bytes = b.to_vec();
        (r.left() == 0).then_some(())
    }

    pub fn string(&self, i: u64) -> Option<&[u8]> {
        let (at, n) = *self.strings.get(usize::try_from(i).ok()?)?;
        self.text.get(at..at + n)
    }

    pub fn dialect(&self, i: u64) -> &[u8] {
        usize::try_from(i).ok().and_then(|i| self.dialects.get(i)).and_then(|d| self.string(d.name)).unwrap_or(b"")
    }

    /// `vhlo.add_v1`
    pub fn op_name(&self, i: u64) -> Option<(Vec<u8>, Option<bool>)> {
        let n = self.names.get(usize::try_from(i).ok()?)?;
        self.dialects.get(usize::try_from(n.dialect).ok()?)?;
        Some(([self.dialect(n.dialect), b".", self.string(n.name)?].concat(), n.registered))
    }

    pub fn head(&self, e: &Entry) -> &[u8] {
        self.heads.get(e.head.0..e.head.0 + e.head.1).unwrap_or(&[])
    }

    pub fn property(&self, i: u64) -> Option<&[u8]> {
        let (at, n) = *self.properties.get(usize::try_from(i).ok()?)?;
        self.property_bytes.get(at..at + n)
    }

    pub fn resource(&self, handle: u64) -> Option<&Resource> {
        self.resources.get(*self.handles.get(usize::try_from(handle).ok()?)?)
    }
}
