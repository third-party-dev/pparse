//! The axml parser plugin: Android's binary XML, which `AndroidManifest.xml` and the layouts of an app are. Format notes: docs/formats/FORMAT-android-resources.md.
//!
//! The root has `element` and `text` nodes, as that of the parser of `xml`: an element is `{name, attributes}`, and its children are in the order of the file. Differences:
//! * The value of an attribute has its type: a text, a number, true or false, `{reference: number of a resource}`, `{attribute: number}`, `{color: "#aarrggbb"}`,
//!   `{dimension: 12.5, unit: "dp"}` or `{fraction: 0.5, unit: "own" | "parent"}`.
//! * The names of Android's own attributes are from their numbers, as Android itself does it, whatever the file calls them. `android:` is always their prefix.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use pparse_android::xml::{Context, END, START, TEXT};
use pparse_android::{Chunk, Strings, TOO_MUCH, XML, allowance};
use pparse_sdk::cbor::Value;
use pparse_sdk::live::State;
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::walk::{File, Out, Stop, Walk, Walker, bad, probe_head};
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

const DEEPEST: usize = 1000;
/// The type, the header's size, and behind the size of all the head of a pool.
const MAGIC: &[u8] = &[3, 0, 8, 0];

struct Open {
    at: u64,
    ordinal: u64,
    children: u64,
    node: Option<NodeTarget>,
}

#[derive(Default)]
struct Tree {
    at: u64,
    end: u64,
    context: Context,
    open: Vec<Open>,
    top: u64,
    shown: u64,
}

impl State for Tree {
    fn decode(v: &Value, _: Span) -> Option<Self> {
        let mut t = Tree::default();
        if *v == Value::Null {
            return Some(t);
        }
        let mut r = StateReader::new(v, "axml")?;
        let mut n = [0; 7];
        for x in &mut n {
            *x = r.u64()?;
        }
        t.context.strings = Strings::from_numbers(n);
        let c = &mut t.context.ids;
        for x in [&mut c.at, &mut c.kind, &mut c.head, &mut c.size, &mut t.at, &mut t.end, &mut t.top, &mut t.shown] {
            *x = r.u64()?;
        }
        while let Some(at) = r.u64() {
            t.open.push(Open { at, ordinal: r.u64()?, children: r.u64()?, node: None });
        }
        Some(t)
    }

    fn encode(&self, _: &mut Pool) -> PV {
        let c = &self.context.ids;
        let mut out = vec![PV::Str("axml")];
        out.extend(self.context.strings.numbers().map(PV::int));
        out.extend([c.at, c.kind, c.head, c.size, self.at, self.end, self.top, self.shown].map(PV::int));
        out.extend(self.open.iter().flat_map(|o| [o.at, o.ordinal, o.children]).map(PV::int));
        PV::List(out)
    }
}

impl Tree {
    /// The element that is open.
    fn node(&mut self, out: &mut Out) -> NodeTarget {
        let known = self.open.iter().rposition(|o| o.node.is_some());
        let mut node = known.and_then(|i| self.open[i].node).unwrap_or(NodeTarget::SelfNode);
        for o in self.open.iter_mut().skip(known.map_or(0, |i| i + 1)) {
            node = out.child(node, o.ordinal);
            o.node = Some(node);
        }
        node
    }

    fn child(&mut self, out: &mut Out, kind: &'static str, c: Chunk, size: u64, value: PV) -> (NodeTarget, u64) {
        let parent = self.node(out);
        let n = self.open.last_mut().map_or(&mut self.top, |o| &mut o.children);
        *n += 1;
        let ordinal = *n - 1;
        (out.add(parent, kind, Some((c.at, size)), value), ordinal)
    }
}

impl Walk for Tree {
    const CUT: &'static str = "the file ends in a chunk";

    fn begin(&mut self) {
        self.open.iter_mut().for_each(|o| o.node = None);
    }

    fn length(&self, whole: u64) -> u64 {
        self.end.min(whole)
    }

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        if self.end == 0 {
            let size = f.u32(4)?;
            if size < 8 {
                return bad("the file is shorter than its header");
            }
            (self.at, self.end) = (8, size);
            return Ok(false);
        }
        if self.at >= self.end {
            if !self.open.is_empty() {
                return bad("an element is not closed");
            }
            return Ok(true);
        }
        let Some(c) = Chunk::read(f, self.at, self.end)? else { return bad("a chunk does not have the size that it says") };
        f.has(c.at, c.size)?;
        let mut context = self.context;
        if !context.take(f, c)? {
            match c.kind {
                START => {
                    let e = context.element(f, c)?;
                    if self.open.len() >= DEEPEST {
                        return Err(Stop::Bad(ErrorCode::Limit, "elements are nested more than 1000 deep"));
                    }
                    self.shown += 16 + e.name.len() as u64 + e.attributes.iter().map(|a| a.name.len() as u64 + a.value.cost()).sum::<u64>();
                    if self.shown > allowance(self.end) {
                        return Err(Stop::Bad(ErrorCode::Limit, TOO_MUCH));
                    }
                    let mut twice = false;
                    let mut seen = alloc::collections::BTreeSet::new();
                    let mut attributes = Vec::new();
                    for a in &e.attributes {
                        // The first counts.
                        if seen.insert(&a.name) {
                            attributes.push((out.text(&a.name), a.value.value(&mut out.cx.pool)));
                        } else {
                            twice = true;
                        }
                    }
                    let value = PV::map(vec![("name", out.text(&e.name)), ("attributes", PV::Map(attributes))]);
                    // Up to the end of the file, until its own end is known.
                    let size = self.end.min(f.end()) - c.at;
                    let (node, ordinal) = self.child(out, "element", c, size, value);
                    if let NodeTarget::Local(local) = node {
                        out.cx.ops.push(POp::Open { local });
                    }
                    if e.damaged {
                        out.error(node, ErrorCode::Malformed, "a text or an attribute is not in the file");
                    }
                    if twice {
                        out.error(node, ErrorCode::Malformed, "an attribute is there twice");
                    }
                    self.open.push(Open { at: c.at, ordinal, children: 0, node: Some(node) });
                }
                END => {
                    if self.open.is_empty() {
                        return bad("an element ends that did not begin");
                    }
                    let node = self.node(out);
                    if let Some(o) = self.open.pop() {
                        out.cx.ops.push(POp::Close { node, length: c.end() - o.at });
                    }
                }
                TEXT => {
                    let text = context.text(f, c)?;
                    self.shown += 16 + text.as_ref().map_or(0, |t| t.len() as u64);
                    if self.shown > allowance(self.end) {
                        return Err(Stop::Bad(ErrorCode::Limit, TOO_MUCH));
                    }
                    let value = text.as_ref().map_or(PV::Null, |t| out.text(t));
                    let (node, _) = self.child(out, "text", c, c.size, value);
                    if text.is_none() {
                        out.error(node, ErrorCode::Malformed, "a text or an attribute is not in the file");
                    }
                }
                _ => {}
            }
        }
        self.context = context;
        self.at = c.end();
        Ok(false)
    }
}

#[derive(Default)]
pub struct Axml(Walker<Tree>);

impl Plugin for Axml {
    fn manifest() -> Manifest<'static> {
        use pparse_sdk::msg::hunt::{Number, Tag, Test};
        Manifest {
            id: "axml",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".axml"],
                magic: vec![(0, MAGIC)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: None,
                tags: Some(vec![Tag::at("chunk", 0, MAGIC).required(8, Number::U32Le, Test::In(vec![0x001c_0001])).required(4, Number::U32Le, Test::Range(60, 0x3fff_ffff))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+axml"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Axml::default()
    }

    /// The type alone is too common: a pool has to follow.
    fn probe(&mut self, _: &str, input: &Input) -> Probe {
        probe_head(input, 12, |b| Probe::Is(b.get(8..12) == Some(&[1, 0, 28, 0]) && u64::from(b[0]) == XML))
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _: &str, offset: u64, input: &Input) -> Judged {
        pparse_android::judge::judge(offset, input, 8, &[0x180, 0x100, 0x102])
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_axml, Axml);
