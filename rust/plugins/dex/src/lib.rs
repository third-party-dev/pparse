//! The dex parser plugin: the code of an Android app. Format notes: docs/formats/FORMAT-dex.md. Nothing is run, and instructions are not shown.
//!
//! The children of the root `{version, strings, types, prototypes, fields, methods, classes, checksum, signature}`:
//! * the first is an `array` `"strings"` with a `string` for each text. A text above 1 MiB is not read.
//! * `class`: `{name, access, super, interfaces, source}`. Names of types are as in the file: `Lorg/example/Model;`. Its children are each `field`, `{name, type, access}`, with a `value` if the class
//!   gives it a simple one, and each `method`, `{name, type, access}`, with a node `code`, `{registers, ins, outs, units}`, if it has code.
//! * `block`: `{name, width, count}`, an array of [`SMALLEST`] bytes or more that is written in the code. Its `data` can be a file, which a hunt looks for. The name is that of the method.
//!
//! `checksum` and `signature` say whether the Adler-32 and the SHA-1 of the header are right; a wrong one is an error, too.
//! Files of version 041, which can be several in one, are not read.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod judge;
mod sums;
mod tables;

use alloc::vec;
use alloc::vec::Vec;
use pparse_android::{TOO_MUCH, allowance};
use pparse_sdk::cbor::Value;
use pparse_sdk::live::State;
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Out, Stop, Walk, Walker, bad, probe_head, unsupported};
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use tables::{Constant, HEADER, Tables, constant};

const MAGIC: &[u8] = b"dex\n0";
const NONE: u64 = 0xffff_ffff;
/// An array in the code that is shorter is not shown.
const SMALLEST: usize = 256;
/// Code that is longer is not looked through for arrays.
const LONGEST: u64 = 2 << 20;
const PIECE: u64 = 64 << 10;
const LOST: &str = "it refers to something that is not in the file";

const ACCESS: [&str; 18] = [
    "public", "private", "protected", "static", "final", "synchronized", "volatile", "transient", "native", "interface", "abstract", "strict", "synthetic", "annotation", "enum", "mandated", "constructor",
    "declared-synchronized",
];

fn is(b: &[u8]) -> bool {
    b.len() >= 8 && b.starts_with(MAGIC) && matches!(b[5], b'3' | b'4') && b[6].is_ascii_digit() && b[7] == 0
}

/// `method`: two bits mean something else there.
fn access(bits: u64, method: bool) -> PV {
    let name = |i: usize| match i {
        6 if method => "bridge",
        7 if method => "varargs",
        _ => ACCESS[i],
    };
    PV::List((0..ACCESS.len()).filter(|i| bits >> i & 1 == 1).map(|i| PV::Str(name(i))).collect())
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Head,
    Strings,
    Classes,
    Members,
    Sums,
}

const PHASES: [Phase; 5] = [Phase::Head, Phase::Strings, Phase::Classes, Phase::Members, Phase::Sums];

#[derive(Default)]
struct Dex {
    phase: Phase,
    head: Vec<u8>,
    t: Tables,
    /// The next string or class, or the place in the file for the sums.
    i: u64,
    /// Children of the root.
    top: u64,
    /// Of the class that is read: its place under the root, the next member, how many of each kind are left (static and other fields, direct and virtual methods), and the last number of a kind.
    class: u64,
    at: u64,
    left: [u64; 4],
    last: u64,
    /// The values of its static fields: the next one, and how many there are.
    value_at: u64,
    values: u64,
    shown: u64,
    scanned: u64,
    adler: u32,
    sha1: [u32; 5],
    /// The list of strings, and the class, in this output.
    node: Option<NodeTarget>,
}

impl Dex {
    fn numbers(&mut self) -> [&mut u64; 14] {
        let [a, b, c, d] = &mut self.left;
        [&mut self.i, &mut self.top, &mut self.class, &mut self.at, a, b, c, d, &mut self.last, &mut self.value_at, &mut self.values, &mut self.shown, &mut self.scanned, &mut self.t.size]
    }
}

impl State for Dex {
    fn decode(v: &Value, _: Span) -> Option<Self> {
        let mut d = Dex { sha1: sums::SEED, ..Dex::default() };
        if *v == Value::Null {
            return Some(d);
        }
        let mut r = StateReader::new(v, "dex")?;
        d.phase = *PHASES.get(r.u64()? as usize)?;
        d.head = r.bytes()?.to_vec();
        d.t = Tables::read(&d.head);
        for n in d.numbers() {
            *n = r.u64()?;
        }
        d.adler = r.u64()? as u32;
        for h in &mut d.sha1 {
            *h = r.u64()? as u32;
        }
        Some(d)
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        let mut out = vec![PV::Str("dex"), PV::int(self.phase as u64), pool.bytes(&self.head)];
        let [a, b, c, d] = self.left;
        out.extend([self.i, self.top, self.class, self.at, a, b, c, d, self.last, self.value_at, self.values, self.shown, self.scanned, self.t.size].map(PV::int));
        out.push(PV::int(self.adler.into()));
        out.extend(self.sha1.map(|h| PV::int(h.into())));
        PV::List(out)
    }
}

fn hex(b: &[u8]) -> Vec<u8> {
    b.iter().flat_map(|b| [b >> 4, b & 15]).map(|n| b"0123456789abcdef"[usize::from(n)]).collect()
}

fn set(out: &mut Out, key: &'static str, value: PV) {
    out.cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str(key)], value });
}

impl Dex {
    fn node(&mut self, out: &mut Out, ordinal: u64) -> NodeTarget {
        *self.node.get_or_insert_with(|| out.child(NodeTarget::SelfNode, ordinal))
    }

    fn cost(&mut self, n: usize) -> Result<(), Stop> {
        self.shown += 16 + n as u64;
        if self.shown > allowance(self.t.size) { Err(Stop::Bad(ErrorCode::Limit, TOO_MUCH)) } else { Ok(()) }
    }

    fn begin_file(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        let b = f.get(0, 8)?;
        if !is(b) {
            return bad("the file does not begin as one with bytecode does");
        }
        let version = b[4..7].to_vec();
        let head = f.get(0, HEADER)?.to_vec();
        let n = |at: usize| u64::from(u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]));
        let version = out.text(&version);
        out.root(PV::map(vec![("version", version)]));
        if n(40) == 0x7856_3412 {
            return unsupported("files with big-endian numbers are not read");
        }
        if &head[4..7] >= b"041" {
            return unsupported("files of version 041, which can be several in one, are not read");
        }
        if n(40) != 0x1234_5678 || n(36) != HEADER || n(32) < HEADER {
            return bad("the header is damaged");
        }
        self.t = Tables::read(&head);
        let t = &self.t;
        for (key, table) in [("strings", t.strings), ("types", t.types), ("prototypes", t.protos), ("fields", t.fields), ("methods", t.methods), ("classes", t.classes)] {
            set(out, key, PV::int(table.count));
        }
        out.add(NodeTarget::SelfNode, "array", None, PV::Str("strings"));
        self.top = 1;
        self.adler = sums::adler(1, &head[12..32]);
        (self.head, self.phase) = (head, Phase::Strings);
        Ok(false)
    }

    fn string(&mut self, f: &File, out: &mut Out) -> Result<(), Stop> {
        if self.i >= self.t.strings.count {
            (self.i, self.node, self.phase) = (0, None, Phase::Classes);
            return Ok(());
        }
        if self.t.number(f, self.t.strings.at + 4 * self.i, 4)?.is_none() {
            return bad("the list of strings is longer than the file");
        }
        let text = self.t.text_at(f, self.i)?;
        self.cost(text.as_ref().map_or(0, |t| t.0.len()))?;
        let parent = self.node(out, 0);
        match text {
            Some((text, at, length)) => {
                let value = out.text(&text);
                out.add(parent, "string", Some((at, length)), value);
            }
            None => {
                let node = out.add(parent, "string", None, PV::Null);
                out.error(node, ErrorCode::Malformed, "the text is not in the file, or it is longer than what is read");
            }
        }
        self.i += 1;
        Ok(())
    }

    fn class(&mut self, f: &File, out: &mut Out) -> Result<(), Stop> {
        let t = self.t;
        if self.i >= t.classes.count {
            (self.i, self.phase) = (32, Phase::Sums);
            return Ok(());
        }
        let at = t.classes.at + 32 * self.i;
        let mut n = [0; 8];
        for (i, n) in n.iter_mut().enumerate() {
            match t.number(f, at + 4 * i as u64, 4)? {
                Some(x) => *n = x,
                None => return bad("the list of classes is longer than the file"),
            }
        }
        let [name, flags, above, interfaces, source, _, data, values] = n;
        let mut lost = false;
        let mut take = |v: Result<Option<Vec<u8>>, Miss>| -> Result<Option<Vec<u8>>, Miss> {
            let v = v?;
            lost |= v.is_none();
            Ok(v)
        };
        let name = take(t.kind(f, name))?;
        let above = if above & 0xffff == 0xffff { None } else { take(t.kind(f, above))? };
        let source = if source == NONE { None } else { take(t.text(f, source))? };
        let interfaces = t.list(f, interfaces)?;
        lost |= interfaces.is_none();
        let interfaces = interfaces.unwrap_or_default();
        // What its members are.
        let mut left = [0; 4];
        let mut next = data;
        if data != 0 {
            for n in &mut left {
                match t.leb(f, next)? {
                    Some((x, at)) => (*n, next) = (x, at),
                    None => {
                        lost = true;
                        break;
                    }
                }
            }
        }
        let first = if values == 0 { Some((0, 0)) } else { t.leb(f, values)? };
        lost |= first.is_none();
        let (count, value_at) = first.unwrap_or_default();
        let long = |t: &Option<Vec<u8>>| t.as_ref().map_or(0, Vec::len);
        self.cost(long(&name) + long(&above) + long(&source) + interfaces.iter().map(Vec::len).sum::<usize>())?;
        let mut value = vec![("name", name.map_or(PV::Null, |n| out.text(&n))), ("access", access(flags, false))];
        value.extend(above.map(|n| ("super", out.text(&n))));
        if !interfaces.is_empty() {
            value.push(("interfaces", PV::List(interfaces.iter().map(|n| out.text(n)).collect())));
        }
        value.extend(source.map(|n| ("source", out.text(&n))));
        let node = out.add(NodeTarget::SelfNode, "class", None, PV::map(value));
        if lost {
            out.error(node, ErrorCode::Malformed, LOST);
        }
        (self.class, self.node) = (self.top, Some(node));
        self.top += 1;
        self.i += 1;
        (self.left, self.at, self.last, self.values, self.value_at) = (left, next, 0, count, value_at);
        self.phase = Phase::Members;
        Ok(())
    }

    /// The next field or method of the class.
    fn member(&mut self, f: &File, out: &mut Out) -> Result<(), Stop> {
        let t = self.t;
        let Some(kind) = self.left.iter().position(|n| *n > 0) else {
            (self.phase, self.node) = (Phase::Classes, None);
            return Ok(());
        };
        let mut n = [0; 3];
        let mut at = self.at;
        let method = kind > 1;
        for n in n.iter_mut().take(if method { 3 } else { 2 }) {
            match t.leb(f, at)? {
                Some((x, next)) => (*n, at) = (x, next),
                None => {
                    let node = self.node(out, self.class);
                    out.error(node, ErrorCode::Malformed, "the members of the class are not in the file");
                    self.left = [0; 4];
                    return Ok(());
                }
            }
        }
        // The numbers of a kind go up, and what is written is the difference.
        let [more, flags, code] = n;
        let number = self.last + more;
        let found = if method { t.method(f, number)? } else { t.field(f, number)? };
        let first = if kind == 0 && self.values > 0 { constant(&t, f, self.value_at, 0)? } else { None };
        let head = if method && code != 0 { Some(Self::code(&t, f, code)?) } else { None };
        // Its arrays.
        let mut blocks = Vec::new();
        let mut unseen = false;
        if let Some(Some((_, size))) = head {
            unseen = size > LONGEST || self.scanned + size > (1 << 20) + 4 * t.size;
            if !unseen {
                blocks = tables::arrays(f.around(code + 16, size)?).into_iter().filter(|(_, width, count)| width * count >= SMALLEST).collect();
                self.scanned += size;
            }
        }
        // From here on everything is there.
        let text = if let Some((Constant::Text(t) | Constant::Type(t), _)) = &first { t.len() } else { 0 };
        self.cost(text + found.as_ref().map_or(0, |(a, b)| a.len() + b.len()))?;
        let parent = self.node(out, self.class);
        let lost = found.is_none() || matches!(head, Some(None)) || kind == 0 && self.values > 0 && first.is_none();
        let (name, sort) = found.unwrap_or_default();
        let mut value = vec![("name", out.text(&name)), ("type", out.text(&sort)), ("access", access(flags, method))];
        if kind == 0 && self.values > 0 {
            match first {
                Some((c, next)) => {
                    let v = match c {
                        // The number of a boolean is its own.
                        Constant::Null => Some(PV::Null),
                        Constant::Bool(b) => Some(PV::Bool(b)),
                        Constant::Int(n) => Some(PV::Int(n.into())),
                        Constant::Float(n) => Some(PV::Float32(n)),
                        Constant::Double(n) => Some(PV::Float64(n)),
                        Constant::Text(t) => Some(out.text(&t)),
                        Constant::Type(t) => Some(PV::map(vec![("type", out.text(&t))])),
                        Constant::Other => None,
                    };
                    value.extend(v.map(|v| ("value", v)));
                    (self.value_at, self.values) = (next, self.values - 1);
                }
                None => self.values = 0,
            }
        }
        let node = out.add(parent, if method { "method" } else { "field" }, None, PV::map(value));
        if lost {
            out.error(node, ErrorCode::Malformed, LOST);
        }
        if let Some(Some((words, size))) = head {
            let value = PV::map(vec![("registers", PV::int(words[0])), ("ins", PV::int(words[1])), ("outs", PV::int(words[2])), ("units", PV::int(size / 2))]);
            let node = out.add(node, "code", Some((code, 16 + size)), value);
            if unseen {
                out.error(node, ErrorCode::Limit, "the code was not looked through for arrays");
            }
        }
        for (at, width, count) in blocks {
            let place = Some((code + 16 + at as u64, (width * count) as u64));
            let value = PV::map(vec![("name", out.text(&[&name[..], &sort].concat())), ("width", PV::int(width as u64)), ("count", PV::int(count as u64))]);
            let node = out.add(NodeTarget::SelfNode, "block", place, value);
            out.add(node, "data", place, PV::Null);
            self.top += 1;
        }
        (self.at, self.last) = (at, number);
        self.left[kind] -= 1;
        if self.left[kind] == 0 {
            self.last = 0;
        }
        Ok(())
    }

    /// The numbers of a method's code, and how many bytes of instructions it has.
    fn code(t: &Tables, f: &File, at: u64) -> Result<Option<([u64; 3], u64)>, Miss> {
        let mut words = [0; 3];
        for (i, n) in words.iter_mut().enumerate() {
            *n = tables::some!(t.number(f, at + 2 * i as u64, 2)?);
        }
        let size = 2 * tables::some!(t.number(f, at + 12, 4)?);
        if at + 16 + size > t.size {
            return Ok(None);
        }
        f.has(at, 16 + size)?;
        Ok(Some((words, size)))
    }

    fn sums(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        let n = PIECE.min(self.t.size - self.i);
        let b = f.get(self.i, n)?;
        let last = self.i + n == self.t.size;
        self.adler = sums::adler(self.adler, b);
        sums::sha1(&mut self.sha1, b, last.then_some(self.t.size - 32));
        self.i += n;
        if last {
            let sum: Vec<u8> = self.sha1.iter().flat_map(|h| h.to_be_bytes()).collect();
            let right = [self.head[8..12] == self.adler.to_le_bytes(), self.head[12..32] == sum[..]];
            set(out, "checksum", PV::Bool(right[0]));
            set(out, "signature", PV::Bool(right[1]));
            let said = out.text(&hex(&self.head[12..32]));
            set(out, "sha1", said);
            for (right, message) in right.into_iter().zip(["the Adler-32 of the header is not that of the file", "the SHA-1 of the header is not that of the file"]) {
                if !right {
                    out.error(NodeTarget::SelfNode, ErrorCode::Malformed, message);
                }
            }
        }
        Ok(last)
    }
}

impl Walk for Dex {
    const CUT: &'static str = "the file is shorter than it says";

    fn begin(&mut self) {
        self.node = None;
    }

    fn length(&self, whole: u64) -> u64 {
        self.t.size.min(whole)
    }

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        match self.phase {
            Phase::Head => return self.begin_file(f, out),
            Phase::Strings => self.string(f, out)?,
            Phase::Classes => self.class(f, out)?,
            Phase::Members => self.member(f, out)?,
            Phase::Sums => return self.sums(f, out),
        }
        Ok(false)
    }
}

#[derive(Default)]
pub struct Plugged(Walker<Dex>);

impl Plugin for Plugged {
    fn manifest() -> Manifest<'static> {
        use pparse_sdk::msg::hunt::{Number, Tag, Test};
        Manifest {
            id: "dex",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".dex"],
                magic: vec![(0, MAGIC)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                mime: Some("application/vnd.android.dex"),
                tags: Some(vec![Tag::at("header", 0, MAGIC).required(36, Number::U32Le, Test::In(vec![112, 120])).required(7, Number::U8, Test::Range(0, 0))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+dex"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Plugged::default()
    }

    fn probe(&mut self, _: &str, input: &Input) -> Probe {
        probe_head(input, 8, |b| Probe::Is(is(b)))
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(offset, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_dex, Plugged);
