//! The cpio parser plugin: the variants `newc`, `crc` and `odc`, and the oldest one in both byte orders.
//!
//! * One `entry` child per member, in order, whose span is its bytes in the archive and whose value has the fields of tar's entries: `{name, size, mode, uid, gid, mtime, typeflag, inode, format,
//!   header_offset, data_offset}`, plus `nlink` (above 1), `linkname`, `rdev`, and `archive` (from the second on). The unipath name of a member is `ns+cpio:/<name>`.
//! * **Hard links.** `newc` and `crc` write each name of a file as a member, and the bytes only with the last one. That one has them here. The others are `hardlink`, with its name, and a path to
//!   them leads to it.
//! * **Several archives.** An initramfs is often an archive, zeros, and another one, which can be compressed. The kernel unpacks them over one another, so the members of all are here, and what is
//!   not cpio is a `trailing` node, opened if one parser fits.
//! * The checksum of `crc` is a sum of the bytes of a file. If it is wrong, that is an error on the entry.
//! * Errors: a header without a mark or with a letter for a number is `malformed` (`unsupported` for the first one). An archive that ends before its last entry, `TRAILER!!!`, is `truncated`.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod fields;
mod head;
mod judge;

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use head::{Head, Kind, LAST, LONGEST, SYMLINK, until_zero};
use pparse_sdk::archive::Opts;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::fields::Asked;
use pparse_sdk::msg::hunt::{Number, Tag, Test};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::walk::probe_head;
use pparse_sdk::{Fields, Judged, Plugin, Probe, export_plugin};

/// The programs fill their output up to a multiple of this.
const BLOCK: u64 = 512;
/// How many zeros can be between two archives.
const MOST_ZEROS: u64 = 1 << 20;
const AHEAD: u64 = 4096;
const KEEP: u64 = 1 << 20;
const MAX_LINK: u64 = 64 << 10;
/// Entries that one step changes.
const FIXES: usize = 256;

const R_BYTES: u64 = 1;
const R_SUM: u64 = 2;
const R_IDENT: u64 = 3;

#[derive(Default)]
pub struct Cpio {
    live: Live<St>,
    opts: Opts,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Head,
    /// Reading the bytes of a member for its checksum.
    Sum,
    Entry,
    /// Telling the names that came before the bytes where these are.
    Links,
    /// Behind the last entry.
    Tail,
    /// Something else is there.
    Rest,
}

/// The names of one file.
#[derive(Default)]
struct Names {
    /// The one with the bytes: its name and size.
    with: Option<(Vec<u8>, u64)>,
    /// The ordinals of those that came before it.
    before: Vec<u64>,
}

struct St {
    reads: Reads,
    phase: Phase,
    pos: u64,
    /// Where the archive starts that is being read, and which one it is.
    start: u64,
    archive: u64,
    count: u64,
    /// The header of the member, and its name.
    head: Vec<u8>,
    sum: u32,
    summed: u64,
    links: BTreeMap<[u64; 4], Names>,
    /// Entries to change, with the name and size to give them.
    fix: (Vec<u64>, Vec<u8>, u64),
}

impl State for St {
    fn decode(v: &Value, span: Span) -> Option<St> {
        let mut st = St {
            reads: Reads::default(), phase: Phase::Head, pos: span.offset, start: span.offset, archive: 1, count: 0, head: Vec::new(), sum: 0, summed: 0, links: BTreeMap::new(),
            fix: Default::default(),
        };
        if *v == Value::Null {
            return Some(st);
        }
        let mut r = StateReader::new(v, "cpio")?;
        st.reads = Reads::read(&mut r)?;
        st.phase = *[Phase::Head, Phase::Sum, Phase::Entry, Phase::Links, Phase::Tail, Phase::Rest].get(r.u64()? as usize)?;
        for n in [&mut st.pos, &mut st.start, &mut st.archive, &mut st.count, &mut st.summed, &mut st.fix.2] {
            *n = r.u64()?;
        }
        st.sum = r.u64()? as u32;
        st.head = r.chunks()?;
        st.fix.1 = r.chunks()?;
        st.fix.0 = numbers(&r.chunks()?);
        while let Some(key) = r.bytes() {
            let mut names = Names { with: None, before: numbers(&r.chunks()?) };
            let (name, size) = (r.chunks()?, r.u64()?);
            if !name.is_empty() {
                names.with = Some((name, size));
            }
            st.links.insert(numbers(key).try_into().ok()?, names);
        }
        Some(st)
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        let bytes = |n: &[u64]| n.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        let mut out = vec![PV::Str("cpio"), self.reads.encode(pool), PV::int(self.phase as u64)];
        out.extend([self.pos, self.start, self.archive, self.count, self.summed, self.fix.2, u64::from(self.sum)].map(PV::int));
        out.extend([pool.chunks(&self.head), pool.chunks(&self.fix.1), pool.chunks(&bytes(&self.fix.0))]);
        for (key, names) in &self.links {
            let (name, size) = names.with.as_ref().map_or((&[][..], 0), |(n, s)| (n, *s));
            out.extend([pool.bytes(&bytes(key)), pool.chunks(&bytes(&names.before)), pool.chunks(name), PV::int(size)]);
        }
        PV::List(out)
    }
}

fn numbers(b: &[u8]) -> Vec<u64> {
    b.chunks_exact(8).filter_map(|c| Some(u64::from_le_bytes(c.try_into().ok()?))).collect()
}

/// A path finds this name, by the rules for links in spec/unipath.md: it has no `./` and nothing else that they take out.
fn clean(name: &[u8]) -> bool {
    !name.split(|c| *c == b'/').any(|s| s.is_empty() || s == b".")
}

fn cut(ops: &mut Vec<POp>, node: NodeTarget, message: &'static str) -> Flow {
    ops.push(POp::Error { node, code: ErrorCode::Truncated, message });
    Flow::Fail(ErrorCode::Truncated, message)
}

impl Cpio {
    fn advance(opts: &Opts, cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        let end = input.span.offset + input.span.length;
        st.reads.take(input, R_BYTES, end);
        let flow = match st.phase {
            Phase::Head => Self::head(opts, cx, st, end),
            Phase::Sum => return Self::sum(cx, st, input),
            Phase::Entry => return Self::entry(opts, cx, st, input),
            Phase::Links => return Self::links(cx, st),
            Phase::Tail => Self::tail(st, input),
            Phase::Rest => return Self::rest(cx, st, input),
        };
        flow.unwrap_or_else(|_| st.reads.ask(input, R_BYTES))
    }

    /// The header of the next member.
    fn head(opts: &Opts, cx: &mut Cx, st: &mut St, end: u64) -> Result<Flow, Miss> {
        let (ops, me) = (&mut cx.ops, NodeTarget::SelfNode);
        if st.reads.size() > KEEP {
            st.reads.clear();
        }
        let b = st.reads.near(st.pos, LONGEST, AHEAD)?;
        let first = st.count == 0 && st.archive == 1;
        let Some(kind) = Kind::of(b) else {
            if b.len() < 6 && !(first && b.is_empty()) && Kind::ALL.iter().any(|k| k.mark().starts_with(b)) {
                return Ok(cut(ops, me, "the archive ends before its last entry"));
            }
            let (code, m) = if first { (ErrorCode::Unsupported, "not a cpio archive") } else { (ErrorCode::Malformed, "there is no header where the next member should be") };
            ops.push(POp::Error { node: me, code, message: m });
            return Ok(Flow::Fail(code, m));
        };
        if (b.len() as u64) < kind.length() {
            return Ok(cut(ops, me, "the archive ends inside a header"));
        }
        let Some(h) = Head::parse(b) else {
            let m = "a header has something else where a number should be, or a name of no possible length";
            ops.push(POp::Error { node: me, code: ErrorCode::Malformed, message: m });
            return Ok(Flow::Fail(ErrorCode::Malformed, m));
        };
        let whole = st.reads.near(st.pos, kind.length() + h.name, AHEAD)?;
        if (whole.len() as u64) < kind.length() + h.name {
            return Ok(cut(ops, me, "the archive ends inside a name"));
        }
        if until_zero(&whole[kind.length() as usize..]) == LAST {
            st.pos += h.data();
            st.phase = Phase::Tail;
            return Ok(Flow::Again);
        }
        // A link says where it leads in place of its bytes, so these are read with the header.
        let link = if h.file_type() == SYMLINK { st.reads.up_to(st.pos + h.data(), h.size.min(MAX_LINK))? } else { &[] };
        st.head = [whole, link].concat();
        (st.sum, st.summed) = (0, 0);
        // Only files have a checksum: the programs write 0 for a symbolic link.
        let file = h.typeflag() == Some("regular");
        st.phase = if kind == Kind::Crc && opts.verify && file && h.size > 0 && st.pos + h.data() + h.size <= end { Phase::Sum } else { Phase::Entry };
        Ok(Flow::Again)
    }

    fn sum(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        let Some(h) = Head::parse(&st.head) else { return Flow::Fail(ErrorCode::Internal, "the header was right before") };
        for w in input.windows.iter().filter(|w| w.request == R_SUM) {
            st.sum = w.data.iter().fold(st.sum, |n, b| n.wrapping_add(u32::from(*b)));
            st.summed += w.data.len() as u64;
            if (w.data.len() as u64) < w.range.length {
                return cut(&mut cx.ops, NodeTarget::SelfNode, "the archive ends inside a member's data");
            }
        }
        let length = (h.size - st.summed.min(h.size)).min(input.budget.bytes.clamp(1, KEEP));
        if length == 0 {
            st.phase = Phase::Entry;
            return Flow::Again;
        }
        let range = Range { source: input.span.source, offset: st.pos + h.data() + st.summed, length };
        Flow::Wait(vec![PReq::Bytes { id: R_SUM, ranges: vec![range] }])
    }

    fn entry(opts: &Opts, cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        let Cx { pool, ops } = cx;
        let (span, end) = (input.span, input.span.offset + input.span.length);
        let Some(h) = Head::parse(&st.head) else { return Flow::Fail(ErrorCode::Internal, "the header was right before") };
        let (name, link) = st.head[h.kind.length() as usize..].split_at(h.name as usize);
        let name = until_zero(name);
        let data = Span { source: span.source, offset: st.pos + h.data(), length: h.size };
        let whole = data.offset + data.length <= end;
        let regular = h.typeflag() == Some("regular");
        if opts.identify && regular && whole && h.size > 0 && !input.replies.iter().any(|r| r.id == R_IDENT) {
            let range = Range { source: data.source, offset: data.offset, length: data.length };
            return Flow::Wait(vec![PReq::Identify { id: R_IDENT, name: pool.file_name(name), range }]);
        }
        let key = [st.archive, h.dev.0, h.dev.1, h.inode];
        let mut size = h.size;
        let mut target = None;
        if regular && h.nlink > 1 {
            let names = st.links.entry(key).or_default();
            match &names.with {
                Some((with, n)) if h.size == 0 => (target, size) = (Some(with.clone()), *n),
                None if h.size == 0 => names.before.push(st.count),
                None => {
                    st.fix = (core::mem::take(&mut names.before), name.to_vec(), h.size);
                    names.with = Some((name.to_vec(), h.size));
                }
                // Each name has the bytes.
                Some(_) => {}
            }
        }
        let mut value = vec![
            ("name", pool.text(name)), ("size", PV::int(size)), ("mode", PV::int(h.mode & 0o7777)), ("uid", PV::int(h.uid)), ("gid", PV::int(h.gid)), ("mtime", PV::int(h.mtime)),
            ("typeflag", PV::Str(if target.is_some() { "hardlink" } else { h.typeflag().unwrap_or("other") })), ("inode", PV::int(h.inode)), ("format", PV::Str(h.kind.name())),
            ("header_offset", PV::int(st.pos)), ("data_offset", PV::int(data.offset)),
        ];
        if h.nlink > 1 {
            value.push(("nlink", PV::int(h.nlink)));
        }
        if h.file_type() == SYMLINK {
            value.push(("linkname", pool.text(until_zero(link))));
        }
        if matches!(h.typeflag(), Some("chardev" | "blockdev")) {
            value.push(("rdev", PV::List(vec![PV::int(h.rdev.0), PV::int(h.rdev.1)])));
        }
        if st.archive > 1 {
            value.push(("archive", PV::int(st.archive)));
        }
        if let Some(t) = target {
            value.push(("linkname", pool.text(&t)));
            if clean(&t) {
                value.extend([("link", PV::Str("hard")), ("target", pool.text(&t))]);
            }
        }
        let entry = ops.len() as u64;
        let stored = Span { length: data.length.min(end.saturating_sub(data.offset)), offset: data.offset.min(end), ..data };
        ops.push(POp::Add { local: entry, parent: NodeTarget::SelfNode, kind: "entry", span: (regular || h.size > 0 && h.file_type() != SYMLINK).then_some(stored), value: PV::map(value) });
        if let Some((parser, fixed)) = pool.identified(input, R_IDENT) {
            ops.push(POp::Thunk { local: entry + 1, parent: NodeTarget::Local(entry), parser, fixed, init: PV::Null, span: data, required: false, kind: None });
        }
        st.count += 1;
        ops.push(POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str("entries")], value: PV::int(st.count) });
        if st.summed > 0 && u64::from(st.sum) != h.checksum {
            ops.push(POp::Error { node: NodeTarget::Local(entry), code: ErrorCode::Malformed, message: "the checksum of the data does not match" });
        }
        if !whole {
            return cut(ops, NodeTarget::Local(entry), "the archive ends inside a member's data");
        }
        st.pos += h.next();
        st.head.clear();
        st.phase = if st.fix.0.is_empty() { Phase::Head } else { Phase::Links };
        Flow::Again
    }

    fn links(cx: &mut Cx, st: &mut St) -> Flow {
        let (at, name, size) = &mut st.fix;
        for ordinal in at.drain(at.len().saturating_sub(FIXES)..) {
            let local = cx.ops.len() as u64;
            cx.ops.push(POp::At { local, parent: NodeTarget::SelfNode, ordinal });
            let mut said = vec![("size", PV::int(*size)), ("typeflag", PV::Str("hardlink")), ("linkname", cx.pool.text(name))];
            if clean(name) {
                said.extend([("link", PV::Str("hard")), ("target", cx.pool.text(name))]);
            }
            cx.ops.extend(said.into_iter().map(|(key, value)| POp::Set { node: NodeTarget::Local(local), path: vec![PV::Str(key)], value }));
        }
        if at.is_empty() {
            st.phase = Phase::Head;
        }
        Flow::Again
    }

    /// Behind the last entry are zeros up to the end of a block, and maybe more, and then perhaps another archive.
    fn tail(st: &mut St, input: &Input) -> Result<Flow, Miss> {
        let (from, end) = (input.span.offset, input.span.offset + input.span.length);
        let block = (st.pos - st.start).next_multiple_of(BLOCK) + st.start;
        let mut at = st.pos.min(end);
        while at < end && at - st.pos < MOST_ZEROS {
            let b = st.reads.near(at, AHEAD, AHEAD)?;
            let Some(n) = b.iter().position(|c| *c != 0) else {
                if b.is_empty() {
                    break;
                }
                at += b.len() as u64;
                continue;
            };
            at += n as u64;
            let h = st.reads.near(at, LONGEST, AHEAD)?;
            // So is one that the file ends in: `Phase::Head` says that it is cut.
            let cut = (h.len() as u64) < LONGEST && Kind::ALL.iter().any(|k| h.starts_with(k.mark()) && (h.len() as u64) < k.length() || k.mark().starts_with(h));
            if cut || Head::parse(h).is_some() {
                (st.start, st.pos, st.phase) = (at, at, Phase::Head);
                st.archive += 1;
            } else {
                (st.pos, st.phase) = (at, Phase::Rest);
            }
            return Ok(Flow::Again);
        }
        Ok(Flow::Done(block.min(end) - from))
    }

    fn rest(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        let end = input.span.offset + input.span.length;
        let span = Span { source: input.span.source, offset: st.pos, length: end - st.pos };
        if input.replies.is_empty() {
            let range = Range { source: span.source, offset: span.offset, length: span.length };
            return Flow::Wait(vec![PReq::Identify { id: R_IDENT, name: cx.pool.file_name(b""), range }]);
        }
        let local = cx.ops.len() as u64;
        cx.ops.push(POp::Add { local, parent: NodeTarget::SelfNode, kind: "trailing", span: Some(span), value: PV::Null });
        if let Some((parser, fixed)) = cx.pool.identified(input, R_IDENT) {
            cx.ops.push(POp::Thunk { local: local + 1, parent: NodeTarget::Local(local), parser, fixed, init: PV::Null, span, required: false, kind: None });
        }
        Flow::Done(input.span.length)
    }
}

impl Plugin for Cpio {
    fn manifest() -> Manifest<'static> {
        // Where nothing but two bytes say what it is, the length of the name and the kind of file have to be possible, too.
        let old = |name, kind: Kind, n| {
            Tag::at(name, 0, kind.mark()).required(6, n, Test::Range(0o010000, 0o147777)).required(20, n, Test::Range(2, 1024)).required(26, Number::U8, Test::Range(0x21, 0xff))
        };
        let digits = |t: Tag<'static>, places: &[i64], last| places.iter().fold(t, |t, at| t.required(*at, Number::U8, Test::Range(48, last)));
        Manifest {
            id: "cpio",
            version: "0.1.0",
            kind: pparse_sdk::msg::Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Fields],
            identification: Identification {
                extensions: vec![".cpio"],
                magic: Kind::ALL.iter().map(|k| (0, k.mark())).collect(),
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                // Not registered, but in wide use: in Debian's media-types and in shared-mime-info.
                mime: Some("application/x-cpio"),
                tags: Some(vec![
                    // The length of a name is below 64 KiB, so its first four digits are zeros.
                    Tag::at("newc", 0, Kind::Newc.mark()).required(94, Number::U32Be, Test::In(vec![0x30303030])),
                    Tag::at("crc", 0, Kind::Crc.mark()).required(94, Number::U32Be, Test::In(vec![0x30303030])),
                    digits(Tag::at("odc", 0, Kind::Odc.mark()), &[6, 23, 58, 59, 64, 75], 55),
                    old("old-little", Kind::Little, Number::U16Le),
                    old("old-big", Kind::Big, Number::U16Be),
                ]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+cpio"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(offset, input)
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, LONGEST, |b| match Kind::of(b) {
            Some(k) if (b.len() as u64) < k.length() => Probe::Unknown,
            Some(_) => Probe::Is(Head::parse(b).is_some_and(|h| h.typeflag().is_some())),
            None => Probe::Is(false),
        })
    }

    fn new() -> Self {
        Cpio::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.opts = Opts::default();
        self.opts.set(value);
        Ok(())
    }

    const FIELDS: bool = true;

    fn fields<'a>(&mut self, asked: &'a Asked<'a>, input: &'a Input<'a>) -> Fields<'a> {
        fields::fields(asked, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        let opts = &self.opts;
        self.live.step(input, |cx, st| Self::advance(opts, cx, st, input))
    }
}

export_plugin!(pparse_plugin_v1_cpio, Cpio);
