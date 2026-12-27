//! The parser for PE: programs and libraries of Windows.
//! Format notes: `docs/formats/FORMAT-pe.md`.
//!
//! The root is `{format, machine, dll, timestamp, characteristics, entry, image_base, subsystem, headers_size, image_size, name, ordinal_base}`; the last two are those of the exports, if there are any. Its
//! children are arrays:
//!
//! * `"sections"`: `section` `{name, address, memory_size, flags}`;
//! * `"directories"`: `directory` `{name, address, size}`, with a span if it is in the file (the address of `certificate` is one in the file);
//! * `"exports"`: `export` `{name, ordinal, address, kind, forwarder}`, those with a name first, in the order of the names, and those without after them. The kind is `local`, `forwarder`, or `unmapped` if there is
//!   nothing in the file. The file does not say how long what is exported is: the span of a local one goes to the end of its section.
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
const BATCH: u64 = 24;
const MACHINES: [(u64, &str); 8] = [(0x14c, "x86"), (0x1c0, "ARM"), (0x1c4, "ARMNT"), (0x8664, "x86-64"), (0xaa64, "ARM64"), (0xa641, "ARM64EC"), (0xa64e, "ARM64X"), (0x200, "IA64")];
const DIRECTORIES: [&str; 16] = [
    "export", "import", "resource", "exception", "certificate", "base relocation", "debug", "architecture", "global pointer", "TLS", "load configuration", "bound import", "import address", "delay import", "CLR", "reserved",
];

/// What is next: 0 the headers, 1 the exports with a name, 2 the others.
#[derive(Default)]
struct St {
    phase: u64,
    index: u64,
    /// A bit for each export that has a name.
    named: Vec<u8>,
    lists: Lists,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "p")?;
        Some(St { phase: r.u64()?, index: r.u64()?, named: r.chunks()?, lists: Lists::after(r.u64()?) })
    }
    fn encode(&self, pool: &mut Pool) -> PV {
        PV::List(vec![PV::Str("p"), PV::int(self.phase), PV::int(self.index), pool.chunks(&self.named), PV::int(self.lists.count())])
    }
}

struct Section {
    at: u64,
    size: u64,
    address: u64,
    memory: u64,
}

struct Image<'f, 'r> {
    f: &'f File<'r>,
    coff: u64,
    wide: bool,
    headers: u64,
    directories: Vec<(u64, u64)>,
    sections: Vec<Section>,
    table: u64,
}

/// The table of what is exported.
struct Exports {
    at: u64,
    names: u64,
    base: u64,
    count: u64,
    named: u64,
    address: u64,
    size: u64,
    addresses: u64,
    pointers: u64,
    ordinals: u64,
}

impl<'f, 'r> Image<'f, 'r> {
    fn n(&self, at: u64, n: u64) -> Result<u64, Stop> {
        Ok(self.f.number(at, n, false)?)
    }

    fn open(f: &'f File<'r>) -> Result<Self, Stop> {
        if f.around(0, 2)? != b"MZ" {
            return bad("the file does not begin with MZ");
        }
        let coff = f.number(60, 4, false)?;
        if coff < 64 || f.around(coff, 4)? != b"PE\0\0" {
            return bad("there is no PE header after that of DOS");
        }
        let mut i = Image { f, coff, wide: false, headers: 0, directories: Vec::new(), sections: Vec::new(), table: 0 };
        let (sections, size) = (i.n(coff + 6, 2)?, i.n(coff + 20, 2)?);
        let opt = coff + 24;
        i.wide = match i.n(opt, 2)? {
            0x10b => false,
            0x20b => true,
            _ => return bad("the optional header is of no known kind"),
        };
        let fixed = if i.wide { 112 } else { 96 };
        if size < fixed {
            return bad("the optional header is too short");
        }
        i.headers = i.n(opt + 60, 4)?;
        let count = i.n(opt + fixed - 4, 4)?;
        if count > (size - fixed) / 8 {
            return bad("the optional header has fewer directories than it says");
        }
        for d in 0..count {
            i.directories.push((i.n(opt + fixed + 8 * d, 4)?, i.n(opt + fixed + 8 * d + 4, 4)?));
        }
        i.table = opt + size;
        for s in 0..sections {
            let at = i.table + 40 * s;
            i.sections.push(Section { memory: i.n(at + 8, 4)?, address: i.n(at + 12, 4)?, size: i.n(at + 16, 4)?, at: i.n(at + 20, 4)? });
        }
        Ok(i)
    }

    /// Where an address is in the file, and how much of its section follows.
    fn place(&self, address: u64) -> Option<(u64, u64)> {
        if address < self.headers {
            return Some((address, self.headers - address));
        }
        self.sections.iter().find_map(|s| {
            let within = address.checked_sub(s.address)?;
            let there = s.size.min(if s.memory == 0 { s.size } else { s.memory });
            (within < there).then(|| (s.at + within, there - within))
        })
    }

    /// The file has all of `size` bytes at an address.
    fn whole(&self, address: u64, size: u64) -> Result<u64, Stop> {
        match self.place(address) {
            Some((at, room)) if size <= room => {
                self.f.has(at, size)?;
                Ok(at)
            }
            _ => bad("the exports are not in the file"),
        }
    }

    fn text(&self, address: u64) -> Result<Option<&'f [u8]>, Stop> {
        Ok(match self.place(address).filter(|_| address > 0) {
            Some((at, room)) => self.f.string(at, at + room)?,
            None => None,
        })
    }

    fn exports(&self) -> Result<Option<Exports>, Stop> {
        let Some(&(address, size)) = self.directories.first().filter(|d| d.0 > 0 && d.1 > 0) else { return Ok(None) };
        let at = self.whole(address, 40)?;
        let n = |i: u64| self.n(at + 12 + 4 * i, 4);
        let (names, base, count, named) = (n(0)?, n(1)?, n(2)?, n(3)?);
        let table = |address: u64, size: u64| if size == 0 { Ok(0) } else { self.whole(address, size) };
        Ok(Some(Exports { at, names, base, count, named, address, size, addresses: table(n(4)?, 4 * count)?, pointers: table(n(5)?, 4 * named)?, ordinals: table(n(6)?, 2 * named)? }))
    }
}

fn head(f: &File, i: &Image, out: &mut Out, lists: &mut Lists) -> Result<(), Stop> {
    let (coff, opt) = (i.coff, i.coff + 24);
    let machine = i.n(coff + 4, 2)?;
    let flags = i.n(coff + 22, 2)?;
    let mut value = vec![
        ("format", PV::Str(if i.wide { "PE32+" } else { "PE32" })),
        ("machine", MACHINES.iter().find(|m| m.0 == machine).map_or(PV::int(machine), |m| PV::Str(m.1))),
        ("dll", PV::Bool(flags & 0x2000 > 0)),
        ("timestamp", PV::int(i.n(coff + 8, 4)?)),
        ("characteristics", PV::int(flags)),
        ("entry", PV::int(i.n(opt + 16, 4)?)),
        ("image_base", PV::int(if i.wide { i.n(opt + 24, 8)? } else { i.n(opt + 28, 4)? })),
        ("subsystem", PV::int(i.n(opt + 68, 2)?)),
        ("headers_size", PV::int(i.headers)),
        ("image_size", PV::int(i.n(opt + 56, 4)?)),
    ];
    for s in i.sections.iter().filter(|s| s.size > 0) {
        f.has(s.at, s.size)?;
    }
    // Without them the file has all but its exports.
    let exports = match i.exports() {
        Err(Stop::Bad(..)) => None,
        e => e?,
    };
    if let Some(e) = &exports {
        let name = i.text(e.names)?;
        value.extend([("name", name.map_or(PV::Null, |n| out.text(n))), ("ordinal_base", PV::int(e.base))]);
    }
    let mut names = Vec::new();
    for s in 0..i.sections.len() as u64 {
        let at = i.table + 40 * s;
        let raw = f.around(at, 8)?;
        names.push((&raw[..raw.iter().rposition(|c| *c != 0).map_or(0, |n| n + 1)], i.n(at + 36, 4)?));
    }
    out.root(PV::map(value));
    let list = lists.add(out, PV::Str("sections"));
    for (s, (name, flags)) in i.sections.iter().zip(names) {
        let v = vec![("name", out.text(name)), ("address", PV::int(s.address)), ("memory_size", PV::int(s.memory)), ("flags", PV::int(flags))];
        out.add(list, "section", (s.size > 0).then_some((s.at, s.size)), PV::map(v));
    }
    let list = lists.add(out, PV::Str("directories"));
    for (n, (address, size)) in i.directories.iter().enumerate().filter(|d| d.1.1 > 0) {
        let name = DIRECTORIES.get(n).map_or_else(|| out.text(&digits(n as u64)), |s| PV::Str(s));
        let at = if n == 4 { Some((*address, u64::MAX)) } else { i.place(*address) };
        let at = at.filter(|(at, room)| size <= room && f.has(*at, *size).is_ok()).map(|(at, _)| (at, *size));
        out.add(list, "directory", at, PV::map(vec![("name", name), ("address", PV::int(*address)), ("size", PV::int(*size))]));
    }
    Ok(())
}

impl St {
    /// The export with this index; it may have a name.
    fn export(i: &Image, e: &Exports, out: &mut Out, list: NodeTarget, index: u64, name: Option<Option<&[u8]>>) -> Result<(), Stop> {
        let mut address = None;
        if index < e.count {
            address = Some(i.n(e.addresses + 4 * index, 4)?).filter(|a| *a > 0);
        }
        if name.is_none() && address.is_none() {
            return Ok(());
        }
        let forward = address.is_some_and(|a| a >= e.address && a - e.address < e.size);
        let to = if forward { i.text(address.unwrap_or(0))? } else { None };
        let place = address.filter(|_| !forward).and_then(|a| i.place(a));
        let mut v = vec![
            ("name", name.flatten().map_or(PV::Null, |n| out.text(n))),
            ("ordinal", PV::int(e.base + index)),
            ("address", address.map_or(PV::Null, PV::int)),
            ("kind", PV::Str(if forward { "forwarder" } else if place.is_some() { "local" } else { "unmapped" })),
        ];
        if forward {
            v.push(("forwarder", to.map_or(PV::Null, |t| out.text(t))));
        }
        let node = out.add(list, "export", place, PV::map(v));
        if name == Some(None) || forward && to.is_none() {
            out.error(node, ErrorCode::Malformed, "a name of the exports is not in the file");
        } else if address.is_none() {
            out.error(node, ErrorCode::Malformed, "a name is for an export that is not there");
        }
        Ok(())
    }
}

impl Walk for St {
    const CUT: &'static str = "the file ends before what its headers say";

    fn begin(&mut self) {
        self.lists.begin();
    }

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        let i = Image::open(f)?;
        if self.phase == 0 {
            head(f, &i, out, &mut self.lists)?;
            self.phase = 1;
            return Ok(false);
        }
        let Some(e) = i.exports()? else { return Ok(true) };
        f.has(e.at, 40)?;
        if self.lists.count() == 2 {
            self.lists.add(out, PV::Str("exports"));
            self.named = vec![0; (e.count.min(65536) as usize).div_ceil(8)];
            return Ok(false);
        }
        let all = if self.phase == 1 { e.named } else { e.count };
        let end = all.min(self.index + BATCH);
        let list = self.lists.at(out, 2);
        let mut seen = Vec::new();
        for n in self.index..end {
            if self.phase == 1 {
                let index = i.n(e.ordinals + 2 * n, 2)?;
                let name = i.text(i.n(e.pointers + 4 * n, 4)?)?;
                Self::export(&i, &e, out, list, index, Some(name))?;
                seen.push(index);
            } else if self.named.get(n as usize / 8).is_none_or(|b| b >> (n % 8) & 1 == 0) {
                Self::export(&i, &e, out, list, n, None)?;
            }
        }
        for n in seen {
            if let Some(b) = self.named.get_mut(n as usize / 8) {
                *b |= 1 << (n % 8);
            }
        }
        self.index = end;
        if end == all {
            if self.phase == 2 {
                return Ok(true);
            }
            (self.phase, self.index) = (2, 0);
        }
        Ok(false)
    }
}

fn look(b: &[u8], size: u64) -> Probe {
    let Some(at) = b.get(60..64).and_then(|h| h.try_into().ok()).map(u32::from_le_bytes) else { return Probe::Is(false) };
    match b.get(at as usize..at as usize + 4) {
        Some(m) => Probe::Is(b.starts_with(b"MZ") && m == b"PE\0\0"),
        None if u64::from(at) + 4 <= size => Probe::Unknown,
        None => Probe::Is(false),
    }
}

#[derive(Default)]
pub struct Pe(Walker<St>);

impl Plugin for Pe {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "pe",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".dll", ".exe", ".sys", ".ocx", ".scr", ".efi", ".pyd"],
                magic: vec![(0, b"MZ")],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                tags: Some(vec![
                    // `MZ` is two letters. The header that it leads to says more, but not where the file starts.
                    Tag::anywhere("header", b"PE\0\0").required(4, Number::U16Le, Test::In(MACHINES.iter().map(|m| m.0).collect())).supporting(24, Number::U16Le, Test::In(vec![0x10b, 0x20b])),
                ]),
                // IANA has registered it.
                mime: Some("application/vnd.microsoft.portable-executable"),
                judge: Some(pparse_sdk::msg::hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+pe"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Pe::default()
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, 4096, |b| look(b, input.span.length))
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(offset, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_pe, Pe);
