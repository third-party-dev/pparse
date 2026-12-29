//! The arsc parser plugin: the table of resources of an Android package. Format notes: docs/formats/FORMAT-android-resources.md.
//!
//! * The root: `{texts}`, how many texts the values share.
//! * `package`: `{id, name}`. A package has a `type` for each type of resources and configuration, `{id, name, config}`, and `form` if its index is `sparse` or `short`. `config` is written as in the name of
//!   a folder of resources, such as `de-rAT` or `night-xhdpi-v26`; an empty one is for every device. `library`: `{id, name}`, a package that is shared.
//! * `resource`: `{id, name}`, `public` if it says so, and `value` as in the parser `axml`; or `parent` and `items`, a list of a name or number and a value each; or `array`, a list of values.
//! * References stay numbers: `id` is what they lead to.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use pparse_android::table::{LIBRARY, PACKAGE, PUBLIC, Package, TYPE, Type, Value as Held};
use pparse_android::{Chunk, POOL, Strings, TABLE, TOO_MUCH, allowance, attribute, config};
use pparse_sdk::cbor::Value;
use pparse_sdk::live::State;
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::walk::{File, Out, Stop, Walk, Walker, bad, probe_head};
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

const MAGIC: &[u8] = &[2, 0, 12, 0];
/// Places of an index that are looked at in one go.
const RUN: u64 = 4096;

#[derive(Default)]
struct Table {
    end: u64,
    /// The next chunk of the file, or of the package if there is one.
    at: u64,
    strings: Strings,
    package: Option<Package>,
    /// The type whose resources are being read, and which place of its index is next.
    kind: Option<Type>,
    next: u64,
    /// Children: packages, and those of the package.
    packages: u64,
    types: u64,
    shown: u64,
    /// In this output.
    nodes: [Option<NodeTarget>; 2],
}

fn chunk(c: Chunk) -> [u64; 4] {
    [c.at, c.kind, c.head, c.size]
}

impl State for Table {
    fn decode(v: &Value, _: Span) -> Option<Self> {
        let mut t = Table::default();
        if *v == Value::Null {
            return Some(t);
        }
        let mut r = StateReader::new(v, "arsc")?;
        for n in [&mut t.end, &mut t.at, &mut t.next, &mut t.packages, &mut t.types, &mut t.shown] {
            *n = r.u64()?;
        }
        t.strings = strings(&mut r)?;
        // Only those that there are.
        if let Some(c) = read_chunk(&mut r) {
            t.package = Some(Package { chunk: c, id: r.u64()?, shift: r.u64()?, types: strings(&mut r)?, keys: strings(&mut r)? });
        }
        if let Some(c) = read_chunk(&mut r) {
            t.kind = Some(Type::from_numbers(c, [r.u64()?, r.u64()?, r.u64()?, r.u64()?]));
        }
        Some(t)
    }

    fn encode(&self, _: &mut Pool) -> PV {
        let mut out = vec![self.end, self.at, self.next, self.packages, self.types, self.shown];
        out.extend(self.strings.numbers());
        if let Some(p) = &self.package {
            out.extend(chunk(p.chunk));
            out.extend([p.id, p.shift]);
            out.extend(p.types.numbers());
            out.extend(p.keys.numbers());
        }
        if let Some(t) = &self.kind {
            out.extend(chunk(t.chunk));
            out.extend(t.numbers());
        }
        PV::List(core::iter::once(PV::Str("arsc")).chain(out.into_iter().map(PV::int)).collect())
    }
}

fn read_chunk(r: &mut StateReader) -> Option<Chunk> {
    Some(Chunk { at: r.u64()?, kind: r.u64()?, head: r.u64()?, size: r.u64()? })
}

fn strings(r: &mut StateReader) -> Option<Strings> {
    let mut n = [0; 7];
    for x in &mut n {
        *x = r.u64()?;
    }
    Some(Strings::from_numbers(n))
}

/// What the number in front of a value of an attribute, a style or a plural is called.
fn item(id: u64) -> Option<(&'static str, &'static str)> {
    const OWN: [&str; 10] = ["type", "min", "max", "l10n", "other", "zero", "one", "two", "few", "many"];
    match id >> 16 {
        0x0100 => OWN.get((id & 0xffff) as usize).map(|n| ("", *n)),
        _ => attribute(id).map(|n| ("android:", n)),
    }
}

/// Are these the values of an array? Their numbers count up. The first values of an attribute can look the same.
fn array(items: &[(u64, pparse_android::Scalar)]) -> bool {
    items.first().is_some_and(|x| matches!(x.0, 0x0100_0000 | 0x0100_0001 | 0x0200_0000 | 0x0200_0001)) && items.iter().enumerate().all(|(i, x)| x.0 == items[0].0 + i as u64)
}

/// A node that gets its children later.
fn open(out: &mut Out, parent: NodeTarget, kind: &'static str, at: (u64, u64), value: PV) -> NodeTarget {
    let node = out.add(parent, kind, Some(at), value);
    if let NodeTarget::Local(local) = node {
        out.cx.ops.push(POp::Open { local });
    }
    node
}

impl Table {
    fn package_node(&mut self, out: &mut Out) -> NodeTarget {
        let n = self.packages - 1;
        *self.nodes[0].get_or_insert_with(|| out.child(NodeTarget::SelfNode, n))
    }

    fn type_node(&mut self, out: &mut Out) -> NodeTarget {
        if let Some(n) = self.nodes[1] {
            return n;
        }
        let package = self.package_node(out);
        *self.nodes[1].insert(out.child(package, self.types - 1))
    }

    fn close_type(&mut self, out: &mut Out, kind: Type) {
        let node = self.type_node(out);
        out.cx.ops.push(POp::Close { node, length: kind.chunk.size });
        (self.kind, self.nodes[1]) = (None, None);
    }

    /// The next resource of a type.
    fn resource(&mut self, f: &File, out: &mut Out, package: &Package, kind: Type) -> Result<(), Stop> {
        let mut i = self.next;
        let last = kind.count.min(i + RUN);
        let place = loop {
            if i == kind.count {
                self.close_type(out, kind);
                return Ok(());
            }
            if i == last {
                self.next = i;
                return Ok(());
            }
            match kind.place(f, i)? {
                Some(Some(place)) => break place,
                Some(None) => i += 1,
                None => {
                    let node = self.type_node(out);
                    out.error(node, ErrorCode::Malformed, "the index of a type is longer than the type");
                    self.close_type(out, kind);
                    return Ok(());
                }
            }
        };
        let Some(e) = kind.entry(f, &self.strings, place)? else {
            let node = self.type_node(out);
            out.error(node, ErrorCode::Malformed, "a resource is not in its type");
            self.next = i + 1;
            return Ok(());
        };
        let name = package.keys.get(f, e.key)?;
        self.shown += e.value.cost() + name.as_ref().map_or(0, |n| n.len() as u64);
        if self.shown > allowance(self.end) {
            return Err(Stop::Bad(ErrorCode::Limit, TOO_MUCH));
        }
        let mut value = vec![("id", PV::int(package.resource(kind.id, e.number))), ("name", name.as_ref().map_or(PV::Null, |n| out.text(n)))];
        if e.flags & PUBLIC != 0 {
            value.push(("public", PV::Bool(true)));
        }
        let mut cut = false;
        match &e.value {
            Held::One(v) => value.push(("value", v.value(&mut out.cx.pool))),
            Held::Many { items, cut: more, .. } if match package.type_name(f, kind.id)?.as_deref() {
                Some(b"attr" | b"^attr-private") => false,
                Some(b"array") if items.is_empty() => true,
                _ => array(items),
            } => {
                cut = *more;
                value.push(("array", PV::List(items.iter().map(|x| x.1.value(&mut out.cx.pool)).collect())));
            }
            Held::Many { parent, items, cut: more } => {
                cut = *more;
                if *parent != 0 {
                    value.push(("parent", PV::int(*parent)));
                }
                let one = |(id, v): &(u64, pparse_android::Scalar)| {
                    let key = match item(*id) {
                        Some((before, name)) => out.cx.pool.text(&[before.as_bytes(), name.as_bytes()].concat()),
                        None => PV::int(*id),
                    };
                    PV::List(vec![key, v.value(&mut out.cx.pool)])
                };
                let items = items.iter().map(one).collect();
                value.push(("items", PV::List(items)));
            }
        }
        let parent = self.type_node(out);
        let node = out.add(parent, "resource", Some((e.at, e.size)), PV::map(value));
        if e.value.lost() || name.is_none() {
            out.error(node, ErrorCode::Malformed, "a text is not in the file");
        }
        if cut {
            out.error(node, ErrorCode::Limit, "the resource has more values than are read");
        }
        self.next = i + 1;
        Ok(())
    }
}

impl Walk for Table {
    const CUT: &'static str = "the file ends in a chunk";

    fn begin(&mut self) {
        self.nodes = [None; 2];
    }

    fn length(&self, whole: u64) -> u64 {
        self.end.min(whole)
    }

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        if self.end == 0 {
            let (head, size) = (f.uint(2, 2)?, f.u32(4)?);
            if head < 12 || size < head {
                return bad("the file is shorter than its header");
            }
            (self.at, self.end) = (head, size);
            return Ok(false);
        }
        if let (Some(p), Some(t)) = (self.package, self.kind) {
            self.resource(f, out, &p, t)?;
            return Ok(false);
        }
        if let Some(p) = self.package {
            if self.at >= p.chunk.end() {
                let node = self.package_node(out);
                out.cx.ops.push(POp::Close { node, length: p.chunk.size });
                (self.package, self.nodes[0]) = (None, None);
                return Ok(false);
            }
        } else if self.at >= self.end {
            return Ok(true);
        }
        let end = self.package.map_or(self.end, |p| p.chunk.end());
        let Some(c) = Chunk::read(f, self.at, end)? else { return bad("a chunk does not have the size that it says") };
        let mut next = c.end();
        // In a file that is cut, what there is of it.
        let there = c.size.min(f.end() - c.at);
        match (self.package, c.kind) {
            (None, POOL) if self.strings == Strings::default() => {
                self.strings = Strings::read(f, c)?;
                out.root(PV::map(vec![("texts", PV::int(self.strings.count))]));
            }
            (None, PACKAGE) => {
                let p = Package::read(f, c)?;
                let name = p.name(f)?;
                let value = PV::map(vec![("id", PV::int(p.id)), ("name", out.text(&name))]);
                self.nodes[0] = Some(open(out, NodeTarget::SelfNode, "package", (c.at, there), value));
                (self.package, self.types) = (Some(p), 0);
                self.packages += 1;
                next = c.at + c.head;
            }
            (Some(p), TYPE) => {
                let Some(t) = Type::read(f, c)? else { return bad("a type has a header that is too short") };
                let name = p.type_name(f, t.id)?;
                let config = config::text(&t.config(f)?);
                let mut value = vec![("id", PV::int(t.id)), ("name", name.as_ref().map_or(PV::Null, |n| out.text(n))), ("config", out.text(config.as_bytes()))];
                value.extend(t.form().map(|n| ("form", PV::Str(n))));
                let parent = self.package_node(out);
                let node = open(out, parent, "type", (c.at, there), PV::map(value));
                if name.is_none() {
                    out.error(node, ErrorCode::Malformed, "a text is not in the file");
                }
                self.nodes[1] = Some(node);
                (self.kind, self.next) = (Some(t), 0);
                self.types += 1;
            }
            (Some(_), LIBRARY) => {
                // One node for the chunk would do, but the names are what matters.
                let count = c.number(f, 8, 4)?.unwrap_or(0).min(c.size.saturating_sub(c.head) / 260).min(255);
                let mut all = Vec::new();
                for i in 0..count {
                    let at = c.at + c.head + 260 * i;
                    let b = f.around(at + 4, 256)?;
                    let name: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|n| *n != 0).collect();
                    all.push((at, f.number(at, 4, false)?, alloc::string::String::from_utf16_lossy(&name)));
                }
                let parent = self.package_node(out);
                for (at, id, name) in all {
                    let value = PV::map(vec![("id", PV::int(id)), ("name", out.text(name.as_bytes()))]);
                    out.add(parent, "library", Some((at, 260)), value);
                    self.types += 1;
                }
            }
            _ => {}
        }
        self.at = next;
        Ok(false)
    }
}

#[derive(Default)]
pub struct Arsc(Walker<Table>);

impl Plugin for Arsc {
    fn manifest() -> Manifest<'static> {
        use pparse_sdk::msg::hunt::{Number, Tag, Test};
        Manifest {
            id: "arsc",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".arsc"],
                magic: vec![(0, MAGIC)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: None,
                // A few packages, and then a pool.
                tags: Some(vec![
                    Tag::at("chunk", 0, MAGIC)
                        .required(12, Number::U32Le, Test::In(vec![0x001c_0001]))
                        .required(8, Number::U32Le, Test::Range(1, 255))
                        .required(4, Number::U32Le, Test::Range(48, 0x3fff_ffff)),
                ]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+arsc"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Arsc::default()
    }

    fn probe(&mut self, _: &str, input: &Input) -> Probe {
        probe_head(input, 16, |b| Probe::Is(b.get(12..16) == Some(&[1, 0, 28, 0]) && u64::from(b[0]) == TABLE))
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _: &str, offset: u64, input: &Input) -> Judged {
        pparse_android::judge::judge(offset, input, 12, &[PACKAGE])
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_arsc, Arsc);
