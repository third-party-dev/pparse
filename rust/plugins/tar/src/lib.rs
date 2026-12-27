//! The tar parser plugin (M3 stage 2): v7, ustar, GNU (long names and links, sparse entries recorded)
//! and pax (per-entry and global extended headers).
//!
//! * One `entry` child per archive member, in order, whose span is the member's stored bytes (never
//!   read) and whose value is `{name, size, mode, uid, gid, mtime, typeflag, format, header_offset,
//!   data_offset}` plus `linkname`, `uname`, `gname`, `sparse` and the `pax` records that apply.
//!   The unipath name of a member is `ns+tar:/<name>`.
//! * A member of the same name seen again supersedes the earlier one (overlay `supersedes`, the later
//!   entry `by`, the earlier the target; the target is found with `child_at`).
//! * Extended and long-name headers (`x`, `g`, `L`, `K`) are not entries: they set the name and
//!   attributes of the next member.
//! * A `.safetensors`, `.tar`, `.gz` or `.zip` regular file gets a thunk of that parser under its
//!   entry.
//! * Each header's checksum is verified (unsigned and signed sums). A block that is not a header ends
//!   the walk as `malformed` (or `unsupported` for the first block); the archive ending inside a header
//!   or inside a member's data is `truncated` and the partial entry is kept. The end marker is two
//!   zero blocks; zero padding after it is not part of the archive.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod fields;

mod judge;

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::msg::fields::Asked;
use pparse_sdk::msg::hunt::Tag;
use pparse_sdk::msg::*;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::names::hash;
use pparse_sdk::pool::*;
use pparse_sdk::{Fields, Judged, Plugin, export_plugin};

const BLOCK: u64 = 512;
/// What programs write at once, unless they are told otherwise.
const RECORD: u64 = 20 * BLOCK;
const MAX_META: u64 = 1 << 20;

const HDR: u64 = 0;
const META: u64 = 1;
const ENTRY: u64 = 2;
const REF: u64 = 4;

const R_HDR: u64 = 1;
const R_META: u64 = 2;
const R_REF: u64 = 3;
const R_IDENT: u64 = 4;

#[derive(Default)]
pub struct Tar {
    live: Live<St>,
}

/// Metadata that applies to the next entry (and, for `global`, to all later ones).
#[derive(Default, Clone)]
struct Meta {
    long_name: Option<Vec<u8>>,
    long_link: Option<Vec<u8>>,
    /// pax records (key, value).
    pax: Vec<(Vec<u8>, Vec<u8>)>,
}

struct St {
    phase: u64,
    pos: u64,
    /// Entries added (the next entry's ordinal).
    count: u64,
    /// The header block being handled (phase META, ENTRY, REF), its typeflag.
    hdr: Vec<u8>,
    /// The ordinal of the earlier entry of the same name, or u64::MAX.
    dup: u64,
    local: Meta,
    global: Meta,
    /// The names seen (as two hashes), and the ordinal of the last entry with each.
    names: BTreeMap<(u64, u64), u64>,
    blocks_zero: u64,
}

fn put_meta(pool: &mut Pool, m: &Meta) -> PV {
    let opt = |pool: &mut Pool, o: &Option<Vec<u8>>| match o {
        Some(v) => PV::List(vec![pool.bytes(v)]),
        None => PV::List(vec![]),
    };
    let pax = m.pax.iter().map(|(k, v)| PV::List(vec![pool.bytes(k), pool.bytes(v)])).collect();
    PV::List(vec![opt(pool, &m.long_name), opt(pool, &m.long_link), PV::List(pax)])
}

fn get_meta(v: &Value) -> Option<Meta> {
    let Value::List(items) = v else { return None };
    let opt = |v: &Value| match v {
        Value::List(l) if l.is_empty() => Some(None),
        Value::List(l) => match l.first() {
            Some(Value::Bytes(b)) => Some(Some(b.to_vec())),
            _ => None,
        },
        _ => None,
    };
    let Value::List(pax) = items.get(2)? else { return None };
    let mut m = Meta { long_name: opt(items.first()?)?, long_link: opt(items.get(1)?)?, pax: Vec::new() };
    for p in pax {
        let Value::List(kv) = p else { return None };
        match (kv.first()?, kv.get(1)?) {
            (Value::Bytes(k), Value::Bytes(v)) => m.pax.push((k.to_vec(), v.to_vec())),
            _ => return None,
        }
    }
    Some(m)
}

impl St {
    fn new(pos: u64) -> St {
        St { phase: HDR, pos, count: 0, hdr: Vec::new(), dup: u64::MAX, local: Meta::default(), global: Meta::default(), names: BTreeMap::new(), blocks_zero: 0 }
    }
}

impl State for St {

    fn decode(v: &Value, span: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::new(span.offset));
        }
        let mut r = StateReader::new(v, "t")?;
        let phase = r.u64()?;
        let pos = r.u64()?;
        let count = r.u64()?;
        let hdr = r.bytes()?.to_vec();
        let dup = r.u64()?;
        let blocks_zero = r.u64()?;
        let local = get_meta(r.list_value()?)?;
        let global = get_meta(r.list_value()?)?;
        let mut names = BTreeMap::new();
        for n in r.chunks()?.chunks_exact(24) {
            let at = |i: usize| Some(u64::from_le_bytes(n.get(i..i + 8)?.try_into().ok()?));
            names.insert((at(0)?, at(8)?), at(16)?);
        }
        Some(St { phase, pos, count, hdr, dup, local, global, names, blocks_zero })
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        let lm = put_meta(pool, &self.local);
        let gm = put_meta(pool, &self.global);
        let names: Vec<u8> = self.names.iter().flat_map(|((a, b), n)| [*a, *b, *n]).flat_map(u64::to_le_bytes).collect();
        PV::List(vec![
            PV::Str("t"),
            PV::int(self.phase),
            PV::int(self.pos),
            PV::int(self.count),
            pool.bytes(&self.hdr),
            PV::int(self.dup),
            PV::int(self.blocks_zero),
            lm,
            gm,
            pool.chunks(&names),
        ])
    }
}

fn octal(f: &[u8]) -> Option<u64> {
    if f.first().is_some_and(|b| b & 0x80 != 0) {
        // Base-256: the high bit marks it; the rest is a big-endian number.
        let mut n: u64 = (f[0] & 0x7f) as u64;
        for &b in &f[1..] {
            n = n.checked_mul(256)?.checked_add(b as u64)?;
        }
        return Some(n);
    }
    let mut n: u64 = 0;
    let mut seen = false;
    for &b in f {
        match b {
            b'0'..=b'7' => {
                n = n.checked_mul(8)?.checked_add((b - b'0') as u64)?;
                seen = true;
            }
            b' ' | 0 => {
                if seen {
                    break;
                }
            }
            _ => return None,
        }
    }
    Some(n)
}

fn cstr(f: &[u8]) -> &[u8] {
    let n = f.iter().position(|b| *b == 0).unwrap_or(f.len());
    &f[..n]
}

fn checksum_ok(h: &[u8]) -> bool {
    let Some(stored) = octal(&h[148..156]) else { return false };
    let mut unsigned: u64 = 0;
    let mut signed: i64 = 0;
    for (i, &b) in h.iter().enumerate() {
        let b = if (148..156).contains(&i) { b' ' } else { b };
        unsigned += b as u64;
        signed += b as i8 as i64;
    }
    stored == unsigned || stored as i64 == signed
}

fn parse_pax(data: &[u8], out: &mut Vec<(Vec<u8>, Vec<u8>)>) -> bool {
    let mut i = 0;
    while i < data.len() {
        let Some(sp) = data[i..].iter().position(|b| *b == b' ') else { return false };
        let Ok(len) = core::str::from_utf8(&data[i..i + sp]).unwrap_or("x").parse::<usize>() else { return false };
        if len <= sp + 1 || i + len > data.len() || data[i + len - 1] != b'\n' {
            return false;
        }
        let rec = &data[i + sp + 1..i + len - 1];
        let Some(eq) = rec.iter().position(|b| *b == b'=') else { return false };
        out.retain(|(k, _)| k != &rec[..eq]);
        out.push((rec[..eq].to_vec(), rec[eq + 1..].to_vec()));
        i += len;
    }
    true
}

fn round_up(n: u64) -> u64 {
    n.div_ceil(BLOCK) * BLOCK
}

fn window<'a, 'b>(input: &'b Input<'a>, id: u64) -> Option<&'b Window<'a>> {
    input.windows.iter().find(|w| w.request == id)
}

impl Tar {
    fn advance(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        let ops = &mut cx.ops;
        let span = input.span;
        let end = span.offset + span.length;
        match st.phase {
            HDR => {
                if st.pos >= end {
                    if st.count == 0 && st.blocks_zero == 0 {
                        ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Truncated, message: "the file is empty" });
                        return Flow::Fail(ErrorCode::Truncated, "the file is empty");
                    }
                    return Flow::Done(span.length);
                }
                let Some(w) = window(input, R_HDR) else {
                    let length = BLOCK.min(end - st.pos);
                    return Flow::Wait(vec![PReq::Bytes { id: R_HDR, ranges: vec![Range { source: span.source, offset: st.pos, length }] }]);
                };
                if st.blocks_zero >= 2 && (w.data.len() as u64) < BLOCK {
                    return Flow::Done(st.pos - span.offset);
                }
                if (w.data.len() as u64) < BLOCK {
                    ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Truncated, message: "the archive ends inside a header block" });
                    return Flow::Fail(ErrorCode::Truncated, "the archive ends inside a header block");
                }
                let h = w.data;
                if h.iter().all(|b| *b == 0) {
                    st.pos += BLOCK;
                    st.blocks_zero += 1;
                    // Two blocks end the archive, and more of them fill its last record.
                    if st.pos >= end || (st.blocks_zero >= 2 && (st.pos - span.offset) % RECORD == 0) {
                        return Flow::Done(st.pos - span.offset);
                    }
                    return Flow::Again;
                }
                if st.blocks_zero >= 2 {
                    return Flow::Done(st.pos - span.offset);
                }
                st.blocks_zero = 0;
                if !checksum_ok(h) {
                    let m = if st.count == 0 { "not a tar archive (bad header checksum)" } else { "a tar header has a bad checksum" };
                    ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Malformed, message: m });
                    return Flow::Fail(if st.count == 0 { ErrorCode::Unsupported } else { ErrorCode::Malformed }, m);
                }
                st.hdr = h.to_vec();
                let flag = h[156];
                if matches!(flag, b'x' | b'g' | b'L' | b'K') {
                    st.phase = META;
                } else {
                    st.phase = ENTRY;
                }
                Flow::Again
            }
            META => {
                let size = octal(&st.hdr[124..136]).unwrap_or(0);
                if size > MAX_META {
                    return Flow::Fail(ErrorCode::Limit, "an extended header is larger than 1 MiB");
                }
                let data_at = st.pos + BLOCK;
                let Some(w) = window(input, R_META) else {
                    if size == 0 {
                        // Nothing to read.
                    } else {
                        return Flow::Wait(vec![PReq::Bytes { id: R_META, ranges: vec![Range { source: span.source, offset: data_at, length: size }] }]);
                    }
                    return Self::meta_done(st, &[]);
                };
                if (w.data.len() as u64) < size {
                    ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Truncated, message: "the archive ends inside an extended header" });
                    return Flow::Fail(ErrorCode::Truncated, "the archive ends inside an extended header");
                }
                let data = w.data.to_vec();
                Self::meta_done(st, &data)
            }
            ENTRY => Self::entry(cx, st, input),
            REF => Self::entry(cx, st, input),
            _ => Flow::Fail(ErrorCode::Internal, "unknown state"),
        }
    }

    fn meta_done(st: &mut St, data: &[u8]) -> Flow {
        let size = octal(&st.hdr[124..136]).unwrap_or(0);
        match st.hdr[156] {
            b'L' => st.local.long_name = Some(cstr(data).to_vec()),
            b'K' => st.local.long_link = Some(cstr(data).to_vec()),
            b'x' => {
                if !parse_pax(data, &mut st.local.pax) {
                    return Flow::Fail(ErrorCode::Malformed, "a pax extended header is malformed");
                }
            }
            _ => {
                if !parse_pax(data, &mut st.global.pax) {
                    return Flow::Fail(ErrorCode::Malformed, "a pax global header is malformed");
                }
            }
        }
        st.pos += BLOCK + round_up(size);
        st.hdr.clear();
        st.phase = HDR;
        Flow::Again
    }

    fn entry(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        let Cx { pool, ops } = cx;
        let span = input.span;
        let end = span.offset + span.length;
        let h = st.hdr.clone();
        let flag = h[156];
        let ustar = &h[257..263] == b"ustar\0";
        let gnu = &h[257..265] == b"ustar  \0";
        let mut pax: Vec<(Vec<u8>, Vec<u8>)> = st.global.pax.clone();
        for (k, v) in &st.local.pax {
            pax.retain(|(k2, _)| k2 != k);
            pax.push((k.clone(), v.clone()));
        }
        let pget = |k: &[u8]| pax.iter().find(|(k2, _)| k2 == k).map(|(_, v)| v.clone());
        // Name.
        let mut name = cstr(&h[0..100]).to_vec();
        if ustar && !gnu {
            let prefix = cstr(&h[345..500]);
            if !prefix.is_empty() {
                let mut n = prefix.to_vec();
                n.push(b'/');
                n.extend_from_slice(&name);
                name = n;
            }
        }
        if let Some(n) = &st.local.long_name {
            name = n.clone();
        }
        if let Some(n) = pget(b"path") {
            name = n;
        }
        let mut link = cstr(&h[157..257]).to_vec();
        if let Some(n) = &st.local.long_link {
            link = n.clone();
        }
        if let Some(n) = pget(b"linkpath") {
            link = n;
        }
        let mut size = octal(&h[124..136]).unwrap_or(0);
        if let Some(n) = pget(b"size") {
            if let Some(v) = core::str::from_utf8(&n).ok().and_then(|s| s.parse::<u64>().ok()) {
                size = v;
            }
        }
        let sparse = flag == b'S';
        let data_len = if matches!(flag, b'1' | b'2' | b'3' | b'4' | b'5' | b'6') { 0 } else { size };
        let header_at = st.pos;
        let data_at = st.pos + BLOCK;
        let in_file = data_at.saturating_add(data_len) <= end;
        let stored = if in_file { data_len } else { end.saturating_sub(data_at) };
        let opens = in_file && data_len > 0 && matches!(flag, 0 | b'0' | b'7');
        // First ask for an earlier entry of the same name, and what the data is.
        let (h1, h2) = hash(&name);
        if st.phase == ENTRY {
            st.dup = st.names.get(&(h1, h2)).copied().unwrap_or(u64::MAX);
            st.phase = REF;
        }
        let mut ask = Vec::new();
        if st.dup != u64::MAX {
            ask.push(PReq::ChildAt { id: R_REF, ordinal: st.dup });
        }
        if opens {
            ask.push(PReq::Identify { id: R_IDENT, name: pool.file_name(&name), range: Range { source: span.source, offset: data_at, length: data_len } });
        }
        if !ask.is_empty() && input.replies.is_empty() {
            return Flow::Wait(ask);
        }
        let prev = match input.replies.iter().find(|r| r.id == R_REF) {
            Some(Reply { result: ReplyResult::Value(Value::NodeRef { id, generation }), .. }) => Some(NodeRef { id: *id, generation: *generation }),
            _ => None,
        };
        let mut m: Vec<(&'static str, PV)> = vec![
            ("name", pool.text(&name)),
            ("size", PV::int(size)),
            ("mode", PV::int(octal(&h[100..108]).unwrap_or(0))),
            ("uid", PV::int(octal(&h[108..116]).unwrap_or(0))),
            ("gid", PV::int(octal(&h[116..124]).unwrap_or(0))),
            ("mtime", PV::int(octal(&h[136..148]).unwrap_or(0))),
            ("typeflag", PV::Str(match flag {
                0 | b'0' => "regular",
                b'1' => "hardlink",
                b'2' => "symlink",
                b'3' => "chardev",
                b'4' => "blockdev",
                b'5' => "directory",
                b'6' => "fifo",
                b'7' => "contiguous",
                b'S' => "sparse",
                _ => "other",
            })),
            ("format", PV::Str(if !pax.is_empty() {
                "pax"
            } else if gnu {
                "gnu"
            } else if ustar {
                "ustar"
            } else {
                "v7"
            })),
            ("header_offset", PV::int(header_at)),
            ("data_offset", PV::int(data_at)),
        ];
        if !link.is_empty() {
            m.push(("linkname", pool.text(&link)));
        }
        if ustar || gnu {
            let (u, g) = (pget(b"uname").unwrap_or_else(|| cstr(&h[265..297]).to_vec()), pget(b"gname").unwrap_or_else(|| cstr(&h[297..329]).to_vec()));
            if !u.is_empty() {
                m.push(("uname", pool.text(&u)));
            }
            if !g.is_empty() {
                m.push(("gname", pool.text(&g)));
            }
        }
        if sparse {
            m.push(("sparse", PV::Bool(true)));
        }
        if !pax.is_empty() {
            let recs = pax.iter().map(|(k, v)| (pool.text(k), pool.text(v))).collect();
            m.push(("pax", PV::Map(recs)));
        }
        let entry = ops.len() as u64;
        ops.push(POp::Add { local: entry, parent: NodeTarget::SelfNode, kind: "entry", span: Some(Span { source: span.source, offset: data_at, length: stored }), value: PV::map(m) });
        if let Some(p) = prev {
            ops.push(POp::Overlay { kind: OverlayKind::Supersedes, target: NodeTarget::Node(p), by: NodeTarget::Local(entry), detail: PV::Null });
        }
        if opens {
            if let Some((parser, fixed)) = pool.identified(input, R_IDENT) {
                let local = ops.len() as u64;
                ops.push(POp::Thunk {
                    local,
                    parent: NodeTarget::Local(entry),
                    parser,
                    fixed,
                    init: PV::Null,
                    span: Span { source: span.source, offset: data_at, length: data_len },
                    required: false,
                    kind: None,
                });
            }
        }
        // Remember the name; the next entry is this one's successor.
        st.names.insert((h1, h2), st.count);
        st.count += 1;
        ops.push(POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str("entries")], value: PV::int(st.count) });
        st.local = Meta::default();
        st.hdr.clear();
        st.dup = u64::MAX;
        if !in_file {
            ops.push(POp::Error { node: NodeTarget::Local(entry), code: ErrorCode::Truncated, message: "the archive ends inside this member's data" });
            return Flow::Fail(ErrorCode::Truncated, "the archive ends inside a member's data");
        }
        st.pos = data_at + round_up(data_len);
        st.phase = HDR;
        if st.pos > end {
            // The data is whole but its padding is cut off: the archive is truncated.
            ops.push(POp::Error { node: NodeTarget::SelfNode, code: ErrorCode::Truncated, message: "the archive ends inside a member's padding" });
            return Flow::Fail(ErrorCode::Truncated, "the archive ends inside a member's padding");
        }
        Flow::Again
    }
}

impl Plugin for Tar {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "tar",
            version: "0.1.1",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Fields],
            identification: Identification {
                extensions: vec![".tar"],
                magic: vec![(257, b"ustar")],
                rank: Rank::Magic,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                // Not registered, but in wide use: in Debian's media-types and in shared-mime-info.
                mime: Some("application/x-tar"),
                tags: Some(vec![Tag::at("header", 257, b"ustar")]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+tar"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        // The mark is at 257, and the host only asks if that is inside.
        judge::judge(offset.saturating_sub(257), input)
    }

    fn new() -> Self {
        Tar::default()
    }

    const FIELDS: bool = true;

    fn fields<'a>(&mut self, asked: &'a Asked<'a>, input: &'a Input<'a>) -> Fields<'a> {
        fields::fields(asked, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.live.step(input, |cx, st| Self::advance(cx, st, input))
    }
}

export_plugin!(pparse_plugin_v1_tar, Tar);
