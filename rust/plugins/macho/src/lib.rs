//! The parser for Mach-O: programs, libraries and object files of Apple's systems.
//! Format notes: `docs/formats/FORMAT-macho.md`.
//!
//! The root of a file for several kinds of processors is `{format: "universal", bits}`, with a `slice` `{name, cpu, subtype, align}` for each, whose child is the file in it. That of another is `{format: "thin", bits,
//! order, cpu, subtype, type, flags}`, and its children are arrays:
//!
//! * `"commands"`: `command` `{type, …}`: a `uuid`, `platform`, `minimum_os` and `sdk`, or the `name` and `version` of a library, for the commands that have them. The span is all of the command;
//! * `"segments"`: `segment` `{name, address, memory_size, flags}`;
//! * `"sections"`: `section` `{name, segment, address, size, align, flags}`, with a span if it is in the file;
//! * `"symbols"`: `symbol` `{name, type, section, description, address}`. The file does not say how long what a symbol stands for is: its span goes to the end of the section;
//! * `"exports"`: `export` `{name, kind, flags, …}`, of the tree for the dynamic linker: `address` for the kinds `regular`, `thread_local` and `absolute`, `ordinal` and `import` for `reexport`, `value` and `resolver` for
//!   `stub_and_resolver`. A regular one has a span as symbols do.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::State;
use pparse_sdk::msg::*;
use pparse_sdk::msg::hunt::{Number, Tag, Test};
use pparse_sdk::pool::*;
use pparse_sdk::walk::*;
use pparse_sdk::{Plugin, Probe, export_plugin};
const BATCH: u64 = 32;
const CPUS: [(u64, &str); 15] = [
    (6, "m68k"), (7, "i386"), (8, "mips"), (10, "m98k"), (11, "hppa"), (12, "arm"), (13, "m88k"), (14, "sparc"), (15, "i860"), (16, "alpha"), (18, "powerpc"), (0x100_0007, "x86_64"), (0x100_000c, "arm64"),
    (0x200_000c, "arm64_32"), (0x100_0012, "powerpc64"),
];
const TYPES: [&str; 14] = ["object", "executable", "fvmlib", "core", "preload", "dylib", "dylinker", "bundle", "dylib stub", "dSYM", "kext", "fileset", "GPU executable", "GPU dylib"];
const COMMANDS: [(u64, &str); 16] = [
    (1, "SEGMENT"), (0x19, "SEGMENT_64"), (2, "SYMTAB"), (0xd, "ID_DYLIB"), (0x1b, "UUID"), (0x32, "BUILD_VERSION"), (0x22, "DYLD_INFO"), (0x8000_0022, "DYLD_INFO_ONLY"), (0x8000_0033, "DYLD_EXPORTS_TRIE"),
    (0xb, "DYSYMTAB"), (0x1d, "CODE_SIGNATURE"), (0x8000_0034, "DYLD_CHAINED_FIXUPS"), (0xc, "LOAD_DYLIB"), (0x26, "FUNCTION_STARTS"), (0x29, "DATA_IN_CODE"), (0x2a, "SOURCE_VERSION"),
];
/// Of a name in the tree of exports.
const LONG: usize = 4096;

struct Section {
    address: u64,
    size: u64,
    at: u64,
    there: bool,
}

/// What is next: 0 the header, 1 the commands, 2 the symbols, 3 the exports; 4 the parts of a universal file.
#[derive(Default)]
struct St {
    lists: Lists,
    phase: u64,
    index: u64,
    at: u64,
    sections: Vec<Section>,
    /// Where the segment with the header is in memory.
    base: Option<u64>,
    /// Symbols: where, how many, and where and how long their names are.
    symbols: Option<[u64; 4]>,
    /// The tree of exports, and what is left of it: where, and the name so far.
    tree: Option<(u64, u64)>,
    left: Vec<(u64, Vec<u8>)>,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "m")?;
        let mut st = St { lists: Lists::after(r.u64()?), phase: r.u64()?, index: r.u64()?, at: r.u64()?, ..St::default() };
        if r.u64()? == 1 {
            st.base = Some(r.u64()?);
        }
        if r.u64()? == 1 {
            st.symbols = Some([r.u64()?, r.u64()?, r.u64()?, r.u64()?]);
        }
        if r.u64()? == 1 {
            st.tree = Some((r.u64()?, r.u64()?));
        }
        for _ in 0..r.u64()? {
            st.sections.push(Section { address: r.u64()?, size: r.u64()?, at: r.u64()?, there: r.u64()? == 1 });
        }
        for _ in 0..r.u64()? {
            st.left.push((r.u64()?, r.chunks()?));
        }
        Some(st)
    }
    fn encode(&self, pool: &mut Pool) -> PV {
        let mut out = vec![PV::Str("m")];
        out.extend([self.lists.count(), self.phase, self.index, self.at, self.base.is_some().into()].map(PV::int));
        out.extend(self.base.map(PV::int));
        out.push(PV::int(self.symbols.is_some().into()));
        out.extend(self.symbols.iter().flatten().map(|n| PV::int(*n)));
        out.push(PV::int(self.tree.is_some().into()));
        out.extend(self.tree.iter().flat_map(|t| [t.0, t.1]).map(PV::int));
        out.push(PV::int(self.sections.len() as u64));
        for s in &self.sections {
            out.extend([s.address, s.size, s.at, s.there.into()].map(PV::int));
        }
        out.push(PV::int(self.left.len() as u64));
        for (at, name) in &self.left {
            out.extend([PV::int(*at), pool.chunks(name)]);
        }
        PV::List(out)
    }
}

fn known(n: u64, names: &[(u64, &'static str)]) -> PV {
    names.iter().find(|x| x.0 == n).map_or(PV::int(n), |x| PV::Str(x.1))
}

fn fixed(b: &[u8]) -> &[u8] {
    &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]
}

/// Is it 64 bits wide, and are its numbers big endian? `None` for a universal file.
fn kind(b: &[u8]) -> Option<Option<(bool, bool)>> {
    Some(match b {
        [0xce, 0xfa, 0xed, 0xfe] => Some((false, false)),
        [0xfe, 0xed, 0xfa, 0xce] => Some((false, true)),
        [0xcf, 0xfa, 0xed, 0xfe] => Some((true, false)),
        [0xfe, 0xed, 0xfa, 0xcf] => Some((true, true)),
        [0xca, 0xfe, 0xba, 0xbe | 0xbf] => None,
        _ => return None,
    })
}

/// A number of the tree of exports, and where it ends.
fn uleb(f: &File, mut at: u64, end: u64) -> Result<(u64, u64), Stop> {
    let mut n = 0u128;
    for i in 0..10 {
        if at >= end {
            break;
        }
        let b = f.around(at, 1)?[0];
        at += 1;
        n |= u128::from(b & 0x7f) << (7 * i);
        if b < 128 {
            return u64::try_from(n).map(|n| (n, at)).or_else(|_| bad("a number of the exports is too large"));
        }
    }
    bad("a number of the exports does not end")
}

impl St {
    fn place(&self, address: u64) -> Option<(u64, u64)> {
        self.sections.iter().find_map(|s| {
            let within = address.checked_sub(s.address)?;
            (s.there && within < s.size).then(|| (s.at + within, s.size - within))
        })
    }

    fn universal(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        let wide = f.around(3, 1)?[0] == 0xbf;
        let count = f.number(4, 4, true)?;
        if self.phase == 0 {
            if count == 0 {
                return bad("a universal file has nothing in it");
            }
            out.root(PV::map(vec![("format", PV::Str("universal")), ("bits", PV::int(if wide { 64 } else { 32 }))]));
            self.phase = 4;
        }
        if self.index == count {
            return Ok(true);
        }
        let at = 8 + self.index * if wide { 32 } else { 20 };
        let w = if wide { 8 } else { 4 };
        let n = |at, w| f.number(at, w, true);
        let (cpu, subtype, from, size, align) = (n(at, 4)?, n(at + 4, 4)?, n(at + 8, w)?, n(at + 8 + w, w)?, n(at + 8 + 2 * w, 4)?);
        f.has(from, size)?;
        let name = known(cpu, &CPUS);
        let node = out.add(NodeTarget::SelfNode, "slice", Some((from, size)), PV::map(vec![("name", name), ("cpu", PV::int(cpu)), ("subtype", PV::int(subtype)), ("align", PV::int(align))]));
        if size >= 28 && kind(f.around(from, 4)?).is_some_and(|k| k.is_some()) {
            out.open(node, "macho", "", (from, size));
        } else {
            out.error(node, ErrorCode::Malformed, "there is no Mach-O file in it");
        }
        self.index += 1;
        Ok(false)
    }

    fn command(&mut self, f: &File, out: &mut Out, wide: bool, big: bool) -> Result<(), Stop> {
        let at = self.at;
        let head = if wide { 32 } else { 28 };
        let end = head + f.number(20, 4, big)?;
        let n = |at, w| f.number(at, w, big);
        let (cmd, size) = (n(at, 4)?, n(at + 4, 4)?);
        if size < 8 || size > end - at.min(end) {
            return bad("a command is longer than all of them");
        }
        let w = if wide { 8 } else { 4 };
        let mut value = vec![("type", known(cmd, &COMMANDS))];
        let long = |n: u64| if size < n { bad("a command is too short") } else { Ok(()) };
        let mut segment = None;
        let mut sections = Vec::new();
        match cmd {
            1 | 0x19 => {
                let (fixed_size, one) = (24 + 4 * w + 16, if wide { 80 } else { 68 });
                long(fixed_size)?;
                let numbers = [n(at + 24, w)?, n(at + 24 + w, w)?, n(at + 24 + 2 * w, w)?, n(at + 24 + 3 * w, w)?];
                let (count, flags) = (n(at + 24 + 4 * w + 8, 4)?, n(at + 24 + 4 * w + 12, 4)?);
                if (cmd == 0x19) != wide || count * one != size - fixed_size {
                    return bad("a segment does not have the sections that it says");
                }
                f.has(numbers[2], numbers[3])?;
                segment = Some((fixed(f.around(at + 8, 16)?), numbers, flags));
                for i in 0..count {
                    let at = at + fixed_size + i * one;
                    let (address, length, from) = (n(at + 32, w)?, n(at + 32 + w, w)?, n(at + 32 + 2 * w, 4)?);
                    let (align, flags) = (n(at + 36 + 2 * w, 4)?, n(at + 48 + 2 * w, 4)?);
                    let there = length > 0 && !matches!(flags & 0xff, 1 | 0xc | 0x12);
                    if there {
                        f.has(from, length)?;
                    }
                    sections.push((fixed(f.around(at, 16)?), fixed(f.around(at + 16, 16)?), Section { address, size: length, at: from, there }, align, flags));
                }
            }
            2 => {
                long(24)?;
                self.symbols = Some([n(at + 8, 4)?, n(at + 12, 4)?, n(at + 16, 4)?, n(at + 20, 4)?]);
            }
            0x22 | 0x8000_0022 => {
                long(48)?;
                let tree = (n(at + 40, 4)?, n(at + 44, 4)?);
                self.tree = self.tree.or((tree.1 > 0).then_some(tree));
            }
            0x8000_0033 => {
                long(16)?;
                let tree = (n(at + 8, 4)?, n(at + 12, 4)?);
                self.tree = if tree.1 > 0 { Some(tree) } else { self.tree };
            }
            0x1b => {
                long(24)?;
                value.push(("uuid", out.cx.pool.bytes(f.around(at + 8, 16)?)));
            }
            0x32 => {
                long(24)?;
                value.extend([("platform", PV::int(n(at + 8, 4)?)), ("minimum_os", PV::int(n(at + 12, 4)?)), ("sdk", PV::int(n(at + 16, 4)?))]);
            }
            0xc | 0xd => {
                long(24)?;
                let from = n(at + 8, 4)?;
                let name = if (24..size).contains(&from) { f.string(at + from, at + size)? } else { None };
                value.extend([("name", name.map_or(PV::Null, |t| out.text(t))), ("version", PV::int(n(at + 16, 4)?)), ("compatibility", PV::int(n(at + 20, 4)?))]);
            }
            _ => {}
        }
        f.has(at, size)?;
        let list = self.lists.at(out, 0);
        out.add(list, "command", Some((at, size)), PV::map(value));
        if let Some((name, [address, memory, from, length], flags)) = segment {
            let list = self.lists.at(out, 1);
            let v = vec![("name", out.text(name)), ("address", PV::int(address)), ("memory_size", PV::int(memory)), ("flags", PV::int(flags))];
            out.add(list, "segment", Some((from, length)), PV::map(v));
            if from == 0 && length > 0 {
                self.base = self.base.or(Some(address));
            }
            let list = self.lists.at(out, 2);
            for (name, segment, s, align, flags) in sections {
                let v = vec![
                    ("name", out.text(name)),
                    ("segment", out.text(segment)),
                    ("address", PV::int(s.address)),
                    ("size", PV::int(s.size)),
                    ("align", PV::int(align)),
                    ("flags", PV::int(flags)),
                ];
                out.add(list, "section", s.there.then_some((s.at, s.size)), PV::map(v));
                self.sections.push(s);
            }
        }
        self.at += size;
        self.index += 1;
        Ok(())
    }

    fn symbol(&mut self, f: &File, out: &mut Out, wide: bool, big: bool) -> Result<bool, Stop> {
        let Some([at, count, names, size]) = self.symbols else { return Ok(false) };
        f.has(names, size)?;
        let one = if wide { 16 } else { 12 };
        f.has(at, count.saturating_mul(one))?;
        if self.lists.count() == 3 {
            self.lists.add(out, PV::Str("symbols"));
            return Ok(true);
        }
        let list = self.lists.at(out, 3);
        let end = count.min(self.index + BATCH);
        for i in self.index..end {
            let at = at + i * one;
            let n = |at, w| f.number(at, w, big);
            let (text, kind, section, description, address) = (n(at, 4)?, n(at + 4, 1)?, n(at + 5, 1)?, n(at + 6, 2)?, n(at + 8, one - 8)?);
            let name = if text == 0 { Some(&[][..]) } else if text < size { f.string(names + text, names + size)? } else { None };
            let mut place = None;
            if kind & 0xe0 == 0 && kind & 0xe == 0xe && section > 0 {
                if let Some(s) = self.sections.get(section as usize - 1).filter(|s| s.there) {
                    place = address.checked_sub(s.address).filter(|w| *w < s.size).map(|w| (s.at + w, s.size - w));
                }
            }
            let v = vec![("name", name.map_or(PV::Null, |t| out.text(t))), ("type", PV::int(kind)), ("section", PV::int(section)), ("description", PV::int(description)), ("address", PV::int(address))];
            let node = out.add(list, "symbol", place, PV::map(v));
            if name.is_none() {
                out.error(node, ErrorCode::Malformed, "the name is not in the table of names");
            }
        }
        self.index = end;
        Ok(end < count)
    }

    /// One node of the tree of exports; true if there are more.
    fn export(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        let Some((from, size)) = self.tree else { return Ok(false) };
        let end = from + size;
        f.has(from, size)?;
        if self.index == 0 {
            self.lists.add(out, PV::Str("exports"));
            self.left.push((0, Vec::new()));
            self.index = 1;
            return Ok(true);
        }
        // No node is there twice, so there are not more of them than bytes.
        if self.index > size {
            return bad("the exports go in a circle");
        }
        let Some((at, prefix)) = self.left.last() else { return Ok(false) };
        let (length, at) = uleb(f, from + at, end)?;
        let after = at.saturating_add(length);
        if after >= end {
            return bad("an export is longer than all of them");
        }
        let mut found = None;
        if length > 0 {
            let (flags, at) = uleb(f, at, after)?;
            let mut v = vec![("name", out.text(prefix))];
            let mut place = None;
            if flags > 31 {
                v.extend([("kind", PV::Str("unknown")), ("flags", PV::int(flags))]);
            } else {
                let (n, at) = uleb(f, at, after)?;
                let kind = match flags {
                    _ if flags & 8 > 0 => "reexport",
                    _ if flags & 16 > 0 => "stub_and_resolver",
                    _ => ["regular", "thread_local", "absolute", "unknown"][(flags & 3) as usize],
                };
                v.extend([("kind", PV::Str(kind)), ("flags", PV::int(flags))]);
                if flags & 8 > 0 {
                    let Some(name) = f.string(at, after)? else { return bad("a name of the exports does not end") };
                    v.extend([("ordinal", PV::int(n)), ("import", out.text(name))]);
                } else if flags & 16 > 0 {
                    v.extend([("value", PV::int(n)), ("resolver", PV::int(uleb(f, at, after)?.0))]);
                } else {
                    let address = if flags & 3 == 2 { Some(n) } else { self.base.and_then(|b| b.checked_add(n)) };
                    v.push(("address", address.map_or(PV::Null, PV::int)));
                    place = address.filter(|_| flags & 3 == 0).and_then(|a| self.place(a));
                }
            }
            found = Some((v, place));
        }
        let count = f.around(after, 1)?[0];
        let (mut at, mut next) = (after + 1, Vec::new());
        for _ in 0..count {
            let Some(label) = f.string(at, end)? else { return bad("a name of the exports does not end") };
            let name = [&prefix[..], label].concat();
            let (to, past) = uleb(f, at + label.len() as u64 + 1, end)?;
            if name.len() > LONG || to >= size {
                return bad("the exports lead out of their table, or a name is over 4 KiB");
            }
            next.push((to, name));
            at = past;
        }
        if let Some((v, place)) = found {
            let list = self.lists.at(out, self.lists.count() - 1);
            out.add(list, "export", place, PV::map(v));
        }
        self.index += 1;
        self.left.pop();
        self.left.extend(next.into_iter().rev());
        if self.left.len() > 1 << 16 {
            return bad("the exports go in a circle");
        }
        Ok(!self.left.is_empty())
    }
}

impl Walk for St {
    const CUT: &'static str = "the file ends before what its headers say";

    fn begin(&mut self) {
        self.lists.begin();
    }

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        let (wide, big) = match kind(f.around(0, 4)?) {
            Some(Some(k)) => k,
            Some(None) => return self.universal(f, out),
            None => return bad("the file does not begin as Mach-O"),
        };
        match self.phase {
            0 => {
                let n = |i: u64| f.number(4 + 4 * i, 4, big);
                let (cpu, subtype, file, flags) = (n(0)?, n(1)?, n(2)?, n(5)?);
                out.root(PV::map(vec![
                    ("format", PV::Str("thin")),
                    ("bits", PV::int(if wide { 64 } else { 32 })),
                    ("order", PV::Str(if big { "big" } else { "little" })),
                    ("cpu", known(cpu, &CPUS)),
                    ("subtype", PV::int(subtype)),
                    ("type", (file as usize).checked_sub(1).and_then(|i| TYPES.get(i)).map_or(PV::int(file), |t| PV::Str(t))),
                    ("flags", PV::int(flags)),
                ]));
                for name in ["commands", "segments", "sections"] {
                    self.lists.add(out, PV::Str(name));
                }
                (self.phase, self.at) = (1, if wide { 32 } else { 28 });
            }
            1 if self.index < f.number(16, 4, big)? => self.command(f, out, wide, big)?,
            2 => {
                if !self.symbol(f, out, wide, big)? {
                    (self.phase, self.index) = (3, 0);
                }
            }
            3 => return Ok(!self.export(f, out)?),
            _ => (self.phase, self.index) = (self.phase + 1, 0),
        }
        Ok(false)
    }
}

/// A universal file begins as a class of Java does; that has its version where the number of parts is, which is 45 or more.
fn look(b: &[u8]) -> Probe {
    Probe::Is(b.len() == 8 && kind(&b[..4]).is_some_and(|k| k.is_some() || b[4..7] == [0; 3] && (1..45).contains(&b[7])))
}

#[derive(Default)]
pub struct Macho(Walker<St>);

impl Plugin for Macho {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "macho",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".dylib", ".bundle", ".macho"],
                magic: vec![(0, &[0xce, 0xfa, 0xed, 0xfe]), (0, &[0xcf, 0xfa, 0xed, 0xfe]), (0, &[0xfe, 0xed, 0xfa, 0xce]), (0, &[0xfe, 0xed, 0xfa, 0xcf]), (0, &[0xca, 0xfe, 0xba, 0xbe]), (0, &[0xca, 0xfe, 0xba, 0xbf])],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                tags: Some(vec![
                    // 32 and 64 bits differ in one bit. Then the type of the file, or the number of parts: Java's classes have a version of 45 or more there.
                    Tag::at("little", 0, &[0xce, 0xfa, 0xed, 0xfe]).mask(&[0xfe, 0xff, 0xff, 0xff]).required(12, Number::U32Le, Test::Range(1, 15)),
                    Tag::at("big", 0, &[0xfe, 0xed, 0xfa, 0xce]).mask(&[0xff, 0xff, 0xff, 0xfe]).required(12, Number::U32Be, Test::Range(1, 15)),
                    Tag::at("universal", 0, &[0xca, 0xfe, 0xba, 0xbe]).mask(&[0xff, 0xff, 0xff, 0xfe]).required(4, Number::U32Be, Test::Range(1, 30)),
                ]),
                judge: Some(pparse_sdk::msg::hunt::Judge::Probe),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+macho"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Macho::default()
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, 8, |b| look(b))
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_macho, Macho);
