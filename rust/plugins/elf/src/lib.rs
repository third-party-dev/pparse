//! The parser for ELF: programs, libraries and object files.
//! Format notes: `docs/formats/FORMAT-elf.md`.
//!
//! The root is `{bits, order, type, machine, version, os_abi, abi_version, entry, flags, interpreter}`. Its children are arrays:
//!
//! * `"segments"`: `segment` `{type, flags, address, physical, memory_size, align}`;
//! * `"sections"`: `section` `{name, type, flags, address, size, link, info, align, entry_size}`, and `compression` if it is compressed. A section `.nv_fatbin` has a child for each bundle of
//!   GPU code in it, which the plugin `cuda_fatbin` reads;
//! * for each table of symbols one with the name of its section as the value: `symbol` `{name, value, size, bind, type, visibility, section}`. Its span is what the symbol stands for, if that is in the file. If the
//!   file has no sections, the symbols that the dynamic linker sees are in `"dynamic symbols"`;
//! * for each dynamic section: `dynamic` `{tag, value, text}`; each section of notes: `note` `{owner, type}`, whose span is the description; and `.comment`: `string`.
//!
//! The names of types are those of the ELF headers, without their prefix; a type without a known name is a number.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod judge;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::State;
use pparse_sdk::msg::*;
use pparse_sdk::msg::hunt::{Number, Tag, Test};
use pparse_sdk::pool::*;
use pparse_sdk::walk::*;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
const MAGIC: [u8; 4] = *b"\x7fELF";
/// Records of a table that one step adds.
const BATCH: u64 = 32;

const SYMTAB: u64 = 2;
const DYNAMIC: u64 = 6;
const NOTE: u64 = 7;
const NOBITS: u64 = 8;
const DYNSYM: u64 = 11;
const COMPRESSED: u64 = 0x800;
const LOAD: u64 = 1;

fn known(n: u64, names: &[(u64, &'static str)]) -> PV {
    names.iter().find(|x| x.0 == n).map_or(PV::int(n), |x| PV::Str(x.1))
}

fn numbered(n: u64, names: &[&'static str], more: &[(u64, &'static str)]) -> PV {
    names.get(n as usize).filter(|s| !s.is_empty()).map_or_else(|| known(n, more), |s| PV::Str(s))
}

const TYPES: [&str; 5] = ["NONE", "REL", "EXEC", "DYN", "CORE"];
const MACHINES: [(u64, &str); 19] = [
    (0, "none"), (2, "SPARC"), (3, "i386"), (8, "MIPS"), (20, "PowerPC"), (21, "PowerPC64"), (22, "s390"), (40, "ARM"), (42, "SuperH"), (43, "SPARC64"), (50, "IA-64"), (62, "x86-64"), (83, "AVR"),
    (183, "AArch64"), (190, "CUDA"), (224, "AMDGPU"), (243, "RISC-V"), (247, "BPF"), (258, "LoongArch"),
];
const SEGMENTS: [&str; 8] = ["NULL", "LOAD", "DYNAMIC", "INTERP", "NOTE", "SHLIB", "PHDR", "TLS"];
const GNU_SEGMENTS: [(u64, &str); 4] = [(0x6474e550, "GNU_EH_FRAME"), (0x6474e551, "GNU_STACK"), (0x6474e552, "GNU_RELRO"), (0x6474e553, "GNU_PROPERTY")];
const SECTIONS: [&str; 20] = [
    "NULL", "PROGBITS", "SYMTAB", "STRTAB", "RELA", "HASH", "DYNAMIC", "NOTE", "NOBITS", "REL", "SHLIB", "DYNSYM", "", "", "INIT_ARRAY", "FINI_ARRAY", "PREINIT_ARRAY", "GROUP", "SYMTAB_SHNDX", "RELR",
];
const GNU_SECTIONS: [(u64, &str); 4] = [(0x6ffffff6, "GNU_HASH"), (0x6ffffffd, "GNU_VERDEF"), (0x6ffffffe, "GNU_VERNEED"), (0x6fffffff, "GNU_VERSYM")];
const TAGS: [&str; 31] = [
    "NULL", "NEEDED", "PLTRELSZ", "PLTGOT", "HASH", "STRTAB", "SYMTAB", "RELA", "RELASZ", "RELAENT", "STRSZ", "SYMENT", "INIT", "FINI", "SONAME", "RPATH", "SYMBOLIC", "REL", "RELSZ", "RELENT", "PLTREL", "DEBUG",
    "TEXTREL", "JMPREL", "BIND_NOW", "INIT_ARRAY", "FINI_ARRAY", "INIT_ARRAYSZ", "FINI_ARRAYSZ", "RUNPATH", "FLAGS",
];
const GNU_TAGS: [(u64, &str); 2] = [(0x6ffffef5, "GNU_HASH"), (0x6ffffffb, "FLAGS_1")];
const BINDS: [(u64, &str); 4] = [(0, "LOCAL"), (1, "GLOBAL"), (2, "WEAK"), (10, "GNU_UNIQUE")];
const SYMBOLS: [&str; 7] = ["NOTYPE", "OBJECT", "FUNC", "SECTION", "FILE", "COMMON", "TLS"];
const VISIBILITIES: [&str; 4] = ["DEFAULT", "INTERNAL", "HIDDEN", "PROTECTED"];

/// A table of symbols without a section: where it is, how many, and where the names are.
#[derive(Clone, Copy)]
struct Loose {
    at: u64,
    count: u64,
    names: u64,
    size: u64,
}

/// What is next: 0 the header, 1 segments, 2 sections, 3 what is in the sections, 4 the symbols of a file without them.
#[derive(Default)]
struct St {
    phase: u64,
    /// Which segment or section, and which record of its table.
    index: u64,
    record: u64,
    /// The list for what is in the section is there.
    open: bool,
    lists: Lists,
    loose: Option<Loose>,
    /// The section, if it was added in this output.
    node: Option<NodeTarget>,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "e")?;
        let mut st = St { phase: r.u64()?, index: r.u64()?, record: r.u64()?, open: r.u64()? == 1, lists: Lists::after(r.u64()?), loose: None, node: None };
        if r.u64()? == 1 {
            st.loose = Some(Loose { at: r.u64()?, count: r.u64()?, names: r.u64()?, size: r.u64()? });
        }
        Some(st)
    }
    fn encode(&self, _: &mut Pool) -> PV {
        let mut out = vec![PV::Str("e")];
        out.extend([self.phase, self.index, self.record, self.open.into(), self.lists.count(), self.loose.is_some().into()].map(PV::int));
        if let Some(l) = self.loose {
            out.extend([l.at, l.count, l.names, l.size].map(PV::int));
        }
        PV::List(out)
    }
}

/// The header, and how the file is written.
struct Reader<'f, 'r> {
    f: &'f File<'r>,
    wide: bool,
    big: bool,
    kind: u64,
    phoff: u64,
    phsize: u64,
    phnum: u64,
    shoff: u64,
    shsize: u64,
    shnum: u64,
    names: u64,
}

struct Section {
    name: u64,
    kind: u64,
    flags: u64,
    address: u64,
    at: u64,
    size: u64,
    link: u64,
    info: u64,
    align: u64,
    entry: u64,
}

struct Segment {
    kind: u64,
    flags: u64,
    at: u64,
    address: u64,
    physical: u64,
    size: u64,
    memory: u64,
    align: u64,
}

impl<'f, 'r> Reader<'f, 'r> {
    fn open(f: &'f File<'r>) -> Result<Self, Stop> {
        let id = f.around(0, 16)?;
        if id[..4] != MAGIC || !matches!(id[4], 1 | 2) || !matches!(id[5], 1 | 2) {
            return bad("the file does not begin as ELF");
        }
        let (wide, big) = (id[4] == 2, id[5] == 2);
        let version = id[6];
        let w = if wide { 8 } else { 4 };
        let n = |at, len| f.number(at, len, big);
        // The code for GPUs of NVIDIA has the version of CUDA there.
        if version != 1 || n(20, 4)? != 1 && n(18, 2)? != 190 {
            return unsupported("a version of ELF other than 1");
        }
        // After the entry point and the two offsets come the flags and the size of the header.
        let small = 24 + 3 * w + 6;
        let mut e = Reader {
            f, wide, big, kind: n(16, 2)?, phoff: n(24 + w, w)?, shoff: n(24 + 2 * w, w)?,
            phsize: n(small, 2)?, phnum: n(small + 2, 2)?, shsize: n(small + 4, 2)?, shnum: n(small + 6, 2)?, names: n(small + 8, 2)?,
        };
        if e.shoff > 0 && (e.phnum == 0xffff || e.names == 0xffff || e.shnum == 0) {
            // More than fit: section 0 has the numbers.
            e.shnum = e.shnum.max(1);
            let zero = e.section(0)?;
            e.phnum = if e.phnum == 0xffff { zero.info } else { e.phnum };
            e.names = if e.names == 0xffff { zero.link } else { e.names };
            e.shnum = if n(small + 6, 2)? == 0 { zero.size } else { e.shnum };
        }
        if e.shoff == 0 {
            e.shnum = 0;
        }
        if e.phnum > 0 && e.phsize < if wide { 56 } else { 32 } || e.shnum > 0 && e.shsize < if wide { 64 } else { 40 } {
            return bad("the entries of a table are smaller than ELF has them");
        }
        f.has(e.phoff, e.place(0, e.phsize, e.phnum)?)?;
        f.has(e.shoff, e.place(0, e.shsize, e.shnum)?)?;
        Ok(e)
    }
    fn words<const N: usize>(&self, mut at: u64, widths: [u64; N]) -> Result<[u64; N], Stop> {
        let mut out = [0; N];
        for (o, w) in out.iter_mut().zip(widths) {
            *o = self.f.number(at, w, self.big)?;
            at = at.checked_add(w).ok_or(Stop::Bad(ErrorCode::Malformed, FAR))?;
        }
        Ok(out)
    }
    fn place(&self, table: u64, size: u64, i: u64) -> Result<u64, Stop> {
        size.checked_mul(i).and_then(|n| n.checked_add(table)).map_or(bad(FAR), Ok)
    }
    fn section(&self, i: u64) -> Result<Section, Stop> {
        let w = if self.wide { 8 } else { 4 };
        let at = self.place(self.shoff, self.shsize, i)?;
        let [name, kind, flags, address, at, size, link, info, align, entry] = self.words(at, [4, 4, w, w, w, w, 4, 4, w, w])?;
        Ok(Section { name, kind, flags, address, at, size, link, info, align, entry })
    }
    fn segment(&self, i: u64) -> Result<Segment, Stop> {
        let at = self.place(self.phoff, self.phsize, i)?;
        Ok(if self.wide {
            let [kind, flags, at, address, physical, size, memory, align] = self.words(at, [4, 4, 8, 8, 8, 8, 8, 8])?;
            Segment { kind, flags, at, address, physical, size, memory, align }
        } else {
            let [kind, at, address, physical, size, memory, flags, align] = self.words(at, [4; 8])?;
            Segment { kind, flags, at, address, physical, size, memory, align }
        })
    }
    /// The text at `offset` in a table of texts.
    fn text(&self, table: Option<(u64, u64)>, offset: u64) -> Result<Option<&'f [u8]>, Stop> {
        Ok(match table {
            Some((at, size)) if offset < size => {
                self.f.has(at, size)?;
                self.f.string(at + offset, at + size)?
            }
            _ if offset == 0 => Some(&[]),
            _ => None,
        })
    }
    /// The table of texts in this section.
    fn texts(&self, i: u64) -> Result<Option<(u64, u64)>, Stop> {
        if i == 0 || i >= self.shnum {
            return Ok(None);
        }
        let s = self.section(i)?;
        Ok((s.kind == 3 && s.flags & COMPRESSED == 0).then_some((s.at, s.size)))
    }
    /// The address of what the threads begin with, if it has `size` bytes at `offset`.
    fn threads(&self, offset: u64, size: u64) -> Result<Option<u64>, Stop> {
        for i in 0..self.phnum.min(1000) {
            let s = self.segment(i)?;
            if s.kind == 7 && offset < s.size && size <= s.size - offset {
                return Ok(Some(s.address));
            }
        }
        Ok(None)
    }
    /// Where in the file `size` bytes at an address are, by the segments.
    fn loaded(&self, address: u64, size: u64) -> Result<Option<u64>, Stop> {
        for i in 0..self.phnum.min(1000) {
            let s = self.segment(i)?;
            if s.kind == LOAD && address >= s.address && address - s.address < s.size && size <= s.size - (address - s.address) {
                return Ok(s.at.checked_add(address - s.address));
            }
        }
        Ok(None)
    }
}

const FAR: &str = "an offset is too large";

fn name(out: &mut Out, text: Option<&[u8]>) -> PV {
    text.map_or(PV::Null, |t| out.text(t))
}

impl St {
    fn header(&mut self, f: &File, e: &Reader, out: &mut Out) -> Result<(), Stop> {
        let w = if e.wide { 8 } else { 4 };
        let [entry, _, _, flags] = e.words(24, [w, w, w, 4])?;
        let machine = f.number(18, 2, e.big)?;
        let mut interpreter = PV::Null;
        for i in 0..e.phnum.min(1000) {
            let s = e.segment(i)?;
            if s.kind == 3 {
                f.has(s.at, s.size)?;
                interpreter = name(out, f.string(s.at, s.at + s.size)?);
            }
        }
        let id = f.around(0, 16)?;
        out.root(PV::map(vec![
            ("bits", PV::int(8 * w)),
            ("order", PV::Str(if e.big { "big" } else { "little" })),
            ("type", numbered(e.kind, &TYPES, &[])),
            ("machine", known(machine, &MACHINES)),
            ("version", PV::int(f.number(20, 4, e.big)?)),
            ("os_abi", PV::int(id[7].into())),
            ("abi_version", PV::int(id[8].into())),
            ("entry", PV::int(entry)),
            ("flags", PV::int(flags)),
            ("interpreter", interpreter),
        ]));
        self.lists.add(out, PV::Str("segments"));
        self.lists.add(out, PV::Str("sections"));
        Ok(())
    }

    fn sections(&mut self, f: &File, e: &Reader, out: &mut Out) -> Result<(), Stop> {
        let i = self.index;
        let s = e.section(i)?;
        let text = e.text(e.texts(e.names)?, s.name)?;
        let there = i > 0 && !matches!(s.kind, 0 | NOBITS);
        if there {
            f.has(s.at, s.size)?;
        }
        let compression = if there && s.flags & COMPRESSED > 0 {
            if e.wide { Some(e.words(s.at, [4, 4, 8, 8]).map(|[a, _, b, c]| [a, b, c])?) } else { Some(e.words(s.at, [4, 4, 4])?) }
        } else {
            None
        };
        let parent = self.lists.at(out, 1);
        let mut value = vec![
            ("name", name(out, text)),
            ("type", numbered(s.kind, &SECTIONS, &GNU_SECTIONS)),
            ("flags", PV::int(s.flags)),
            ("address", PV::int(s.address)),
            ("size", PV::int(s.size)),
            ("link", PV::int(s.link)),
            ("info", PV::int(s.info)),
            ("align", PV::int(s.align)),
            ("entry_size", PV::int(s.entry)),
        ];
        if let Some([kind, size, align]) = compression {
            value.push(("compression", PV::map(vec![("type", known(kind, &[(1, "ZLIB"), (2, "ZSTD")])), ("size", PV::int(size)), ("align", PV::int(align))])));
        }
        let node = out.add(parent, "section", there.then_some((s.at, s.size)), PV::map(value));
        if text.is_none() {
            out.error(node, ErrorCode::Malformed, "the name is not in the table of names");
        }
        // Bundles of GPU code are next.
        self.record = u64::from(there && text == Some(b".nv_fatbin"));
        self.node = Some(node);
        Ok(())
    }

    /// The next bundle of GPU code in a section, a step of its own since they are far from each other: `record` is one more than where it is. True if there are more.
    fn bundle(&mut self, f: &File, e: &Reader, out: &mut Out) -> Result<bool, Stop> {
        let s = e.section(self.index)?;
        let (at, end) = (s.at + self.record - 1, s.at + s.size);
        if end.saturating_sub(at) < 16 || f.number(at, 8, false)? != 0x0010_0001_ba55_ed50 {
            return Ok(false);
        }
        let size = f.number(at + 8, 8, false)?.saturating_add(16);
        if size > end - at {
            return Ok(false);
        }
        let node = match self.node {
            Some(n) => n,
            None => {
                let list = self.lists.at(out, 1);
                *self.node.insert(out.child(list, self.index))
            }
        };
        out.open(node, "cuda_fatbin", "", (at, size));
        self.record += size.next_multiple_of(8);
        Ok(true)
    }

    /// Up to [`BATCH`] symbols; true if there are more.
    fn symbols(&mut self, e: &Reader, out: &mut Out, table: Loose, size: u64, wide_index: Option<u64>) -> Result<bool, Stop> {
        let end = table.count.min(self.record + BATCH);
        let mut found = Vec::new();
        for i in self.record..end {
            let at = e.place(table.at, size, i)?;
            let [text, value, length, info, other, mut section] = if e.wide {
                e.words(at, [4, 1, 1, 2, 8, 8]).map(|[n, i, o, s, v, l]| [n, v, l, i, o, s])?
            } else {
                e.words(at, [4, 4, 4, 1, 1, 2])?
            };
            if let (0xffff, Some(t)) = (section, wide_index) {
                section = e.f.number(t + 4 * i, 4, e.big)?;
            }
            let mut place = None;
            // In a linked file the value of a variable of a thread is relative to the segment they begin with.
            let thread = info & 15 == 6 && e.kind != 1;
            let base = if thread { e.threads(value, length)? } else { Some(0) };
            if let (1.., Some(base)) = (length, base) {
                let value = base.wrapping_add(value);
                if e.shnum == 0 {
                    place = if e.kind == 1 { None } else { e.loaded(value, length)? };
                } else if section > 0 && section < e.shnum && (section < 0xff00 || wide_index.is_some()) {
                    let s = e.section(section)?;
                    let from = if e.kind == 1 { Some(value) } else { value.checked_sub(s.address) };
                    place = from.filter(|v| !matches!(s.kind, 0 | NOBITS) && s.flags & COMPRESSED == 0 && (!thread || s.flags & 0x400 > 0) && *v <= s.size && length <= s.size - v).and_then(|v| v.checked_add(s.at));
                }
            }
            if let Some(at) = place {
                e.f.has(at, length)?;
            }
            found.push((e.text(Some((table.names, table.size)), text)?, value, length, info, other, section, place));
        }
        let parent = self.lists.at(out, self.lists.count() - 1);
        for (text, value, length, info, other, section, place) in found {
            let section = known(section, &[(0, "UNDEF"), (0xfff1, "ABS"), (0xfff2, "COMMON")]);
            let v = vec![
                ("name", name(out, text)),
                ("value", PV::int(value)),
                ("size", PV::int(length)),
                ("bind", known(info >> 4, &BINDS)),
                ("type", numbered(info & 15, &SYMBOLS, &[(10, "GNU_IFUNC")])),
                ("visibility", PV::Str(VISIBILITIES[(other & 3) as usize])),
                ("section", section),
            ];
            let node = out.add(parent, "symbol", place.map(|p| (p, length)), PV::map(v));
            if text.is_none() {
                out.error(node, ErrorCode::Malformed, "the name is not in the table of names");
            }
        }
        self.record = end;
        Ok(end < table.count)
    }

    /// What is in the section `self.index`, a part at a time; true if there is more.
    fn contents(&mut self, f: &File, e: &Reader, out: &mut Out) -> Result<bool, Stop> {
        let s = e.section(self.index)?;
        let text = e.text(e.texts(e.names)?, s.name)?;
        let table = matches!(s.kind, SYMTAB | DYNSYM | DYNAMIC | NOTE);
        if s.flags & COMPRESSED > 0 || !(table || s.kind == 1 && text == Some(b".comment")) {
            return Ok(false);
        }
        f.has(s.at, s.size)?;
        let end = s.at + s.size;
        if !self.open {
            // The list is a step of its own, and a table that is wrong has nothing else.
            let least = match s.kind {
                SYMTAB | DYNSYM if e.wide => 24,
                DYNAMIC if !e.wide => 8,
                SYMTAB | DYNSYM | DYNAMIC => 16,
                _ => 0,
            };
            let value = name(out, text);
            let list = self.lists.add(out, value);
            if least > 0 && (s.entry < least || s.size % s.entry != 0) {
                out.error(list, ErrorCode::Malformed, "the size of the table is not that of its entries");
                return Ok(false);
            }
            self.open = true;
            return Ok(true);
        }
        match s.kind {
            SYMTAB | DYNSYM => {
                let (names, size) = e.texts(s.link)?.unwrap_or((0, 0));
                let table = Loose { at: s.at, count: s.size / s.entry, names, size };
                let mut wide_index = None;
                // A file with that many sections has theirs first or last.
                for i in (0..e.shnum.min(1000)).chain(e.shnum.saturating_sub(1000).max(1000)..e.shnum) {
                    let t = e.section(i)?;
                    if t.kind == 18 && t.link == self.index && t.size == 4 * table.count {
                        wide_index = Some(t.at);
                    }
                }
                self.symbols(e, out, table, s.entry, wide_index)
            }
            DYNAMIC => {
                let (w, names) = (if e.wide { 8 } else { 4 }, e.texts(s.link)?);
                let (mut found, mut more) = (Vec::new(), true);
                for _ in 0..BATCH {
                    let at = s.at + self.record * s.entry;
                    if at >= end {
                        more = false;
                        break;
                    }
                    let [tag, value] = e.words(at, [w, w])?;
                    self.record += 1;
                    let text = if matches!(tag, 1 | 14 | 15 | 29) { e.text(names, value)? } else { None };
                    found.push((tag, value, text));
                    if tag == 0 {
                        more = false;
                        break;
                    }
                }
                let parent = self.lists.at(out, self.lists.count() - 1);
                for (tag, value, text) in found {
                    let mut v = vec![("tag", numbered(tag, &TAGS, &GNU_TAGS)), ("value", PV::int(value))];
                    if let Some(t) = text {
                        v.push(("text", out.text(t)));
                    }
                    out.add(parent, "dynamic", None, PV::map(v));
                }
                Ok(more)
            }
            NOTE => {
                let at = s.at + self.record;
                if at >= end {
                    return Ok(false);
                }
                let align = if s.align == 8 { 8 } else { 4 };
                let parent = self.lists.at(out, self.lists.count() - 1);
                let whole = if end - at < 12 { None } else {
                    let [owner, size, kind] = e.words(at, [4; 3])?;
                    let from = (12 + owner).next_multiple_of(align);
                    let next = (from + size).next_multiple_of(align);
                    (from + size <= end - at).then_some((owner, size, kind, from, next))
                };
                let Some((owner, size, kind, from, next)) = whole else {
                    out.error(parent, ErrorCode::Malformed, "a note is longer than its section");
                    return Ok(false);
                };
                let owner = f.around(at + 12, owner.min(1 << 16))?;
                let cut = owner.iter().rposition(|c| *c != 0).map_or(0, |i| i + 1);
                let names = if owner.starts_with(b"GNU") { &[(1, "ABI_TAG"), (2, "HWCAP"), (3, "BUILD_ID"), (4, "GOLD_VERSION"), (5, "PROPERTY_TYPE_0")][..] } else { &[] };
                let v = vec![("owner", out.text(&owner[..cut])), ("type", known(kind, names))];
                out.add(parent, "note", Some((at + from, size)), PV::map(v));
                self.record += next;
                Ok(at + next < end)
            }
            _ => {
                let at = s.at + self.record;
                if at >= end {
                    return Ok(false);
                }
                let b = f.string(at, end)?;
                let n = b.map_or(end - at, |b| b.len() as u64);
                if n > 0 {
                    let parent = self.lists.at(out, self.lists.count() - 1);
                    let value = b.map_or(PV::Null, |b| out.text(b));
                    out.add(parent, "string", Some((at, n)), value);
                }
                self.record += n + 1;
                Ok(at + n + 1 < end)
            }
        }
    }

    /// The symbols of a file without sections: where the dynamic linker finds them.
    fn loose(&mut self, e: &Reader, out: &mut Out) -> Result<bool, Stop> {
        let w = if e.wide { 8 } else { 4 };
        let mut dynamic = None;
        for i in 0..e.phnum.min(1000) {
            dynamic = Some(e.segment(i)?).filter(|s| s.kind == 2).or(dynamic);
        }
        let Some(d) = dynamic else { return Ok(false) };
        let mut tags = [0; 5];
        for i in 0..(d.size / (2 * w)).min(4096) {
            let [tag, value] = e.words(d.at.saturating_add(i * 2 * w), [w, w])?;
            match tag {
                0 => break,
                4..=6 => tags[tag as usize - 4] = value,
                10 => tags[3] = value,
                0x6fff_fef5 => tags[4] = value,
                _ => {}
            }
        }
        let [hash, names, symbols, size, gnu] = tags;
        if symbols == 0 || names == 0 {
            return Ok(false);
        }
        let mut count = 0;
        if hash > 0 {
            if let Some(at) = e.loaded(hash, 8)? {
                count = e.words(at, [4, 4])?[1];
            }
        } else if let Some(at) = e.loaded(gnu, 16)? {
            let [buckets, first, bloom, _] = e.words(at, [4; 4])?;
            let table = at + 16 + bloom * w;
            let mut last = 0;
            for i in 0..buckets.min(1 << 18) {
                last = last.max(e.f.number(table + 4 * i, 4, e.big)?);
            }
            if last >= first && last > 0 {
                let chain = table + 4 * buckets;
                let most = last.saturating_add(1 << 18);
                while last < most && e.f.number(chain + 4 * (last - first), 4, e.big)? & 1 == 0 {
                    last += 1;
                }
                count = last + 1;
            }
        }
        let entry = if e.wide { 24 } else { 16 };
        let found = (e.loaded(symbols, count.saturating_mul(entry))?, e.loaded(names, size)?);
        let list = self.lists.add(out, PV::Str("dynamic symbols"));
        match found {
            (Some(at), Some(names)) => self.loose = Some(Loose { at, count, names, size }),
            _ => out.error(list, ErrorCode::Malformed, "the symbols are not in the file"),
        }
        Ok(self.loose.is_some())
    }
}

impl Walk for St {
    const CUT: &'static str = "the file ends before what its headers say";

    fn begin(&mut self) {
        self.lists.begin();
        self.node = None;
    }

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        let e = Reader::open(f)?;
        match self.phase {
            0 => {
                self.header(f, &e, out)?;
                self.phase = 1;
            }
            1 if self.index < e.phnum => {
                let s = e.segment(self.index)?;
                if s.kind > 0 {
                    f.has(s.at, s.size)?;
                }
                let parent = self.lists.at(out, 0);
                let v = vec![
                    ("type", numbered(s.kind, &SEGMENTS, &GNU_SEGMENTS)),
                    ("flags", PV::int(s.flags)),
                    ("address", PV::int(s.address)),
                    ("physical", PV::int(s.physical)),
                    ("memory_size", PV::int(s.memory)),
                    ("align", PV::int(s.align)),
                ];
                out.add(parent, "segment", (s.kind > 0).then_some((s.at, s.size)), PV::map(v));
                self.index += 1;
            }
            2 if self.index < e.shnum => {
                if self.record == 0 {
                    self.sections(f, &e, out)?;
                } else if !self.bundle(f, &e, out)? {
                    self.record = 0;
                }
                self.index += u64::from(self.record == 0);
            }
            3 if self.index < e.shnum => {
                if !self.contents(f, &e, out)? {
                    (self.index, self.record, self.open) = (self.index + 1, 0, false);
                }
            }
            1 | 2 => (self.phase, self.index) = (self.phase + 1, 0),
            3 => {
                if e.shnum > 0 || !self.loose(&e, out)? {
                    return Ok(true);
                }
                self.phase = 4;
            }
            _ => {
                let Some(t) = self.loose else { return Ok(true) };
                return Ok(!self.symbols(&e, out, t, if e.wide { 24 } else { 16 }, None)?);
            }
        }
        Ok(false)
    }
}

#[derive(Default)]
pub struct Elf(Walker<St>);

impl Plugin for Elf {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "elf",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".so", ".elf", ".cubin", ".ko"],
                magic: vec![(0, &MAGIC)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                tags: Some(vec![
                    // The class, the byte order and the version.
                    Tag::at("ident", 0, &MAGIC).required(4, Number::U8, Test::Range(1, 2)).required(5, Number::U8, Test::Range(1, 2)).required(6, Number::U8, Test::Range(1, 1)),
                ]),
                judge: Some(pparse_sdk::msg::hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+elf"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Elf::default()
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, 6, |b| Probe::Is(b.len() == 6 && b[..4] == MAGIC && matches!(b[4], 1 | 2) && matches!(b[5], 1 | 2)))
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(offset, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_elf, Elf);
