//! The apk parser plugin: Android packages, on top of the parser of `pparse-zip`. Format notes: docs/formats/FORMAT-apk.md.
//!
//! * The entries are those of `zip`, with the same values, and `ns+apk:/assets/x` leads to one. A native library also has `abi`, and `align` if it is stored: 16384 or 4096
//!   if its data begins at a multiple of that, so that Android can map it.
//! * They are read as Android reads them, which some packages use to mislead tools: the flag for encryption means nothing, and what isn't deflated is stored. What is odd about
//!   an entry is in its `irregular`, a list of texts. It isn't an error.
//! * Behind the entries there is a `signing_block` with a `signature` for each pair of the APK Signing Block, `{id, name}`, and one for each signature of the kind that JAR files have,
//!   `{name: "v1", file}`. Those that say who signed have `signer` nodes with `certificate` nodes: `{subject, issuer, serial, not_before, not_after, key, bits, sha256}`.
//!   **Nothing is verified,** and the root says so.
//! * The root: `{entries, layout, signatures, verified: false, abis, dex}`, and of its manifest `package`, `version_code`, `version_name`, `label`, `min_sdk`, `target_sdk`, `permissions` and
//!   `features`, as far as it says them. What the manifest refers to is looked up in the table of resources: the value for every device, or else the first. `layout` is `apk`, `apex`, `aab` (an app bundle), `apks` or `xapk` (an archive of packages) or `aar` (a library).
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod der;
mod signing;

use alloc::collections::BTreeSet;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::{Cx, Flow, Live, State};
use pparse_sdk::msg::fields::Asked;
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_android::package::{self, Package};
use pparse_android::{Scalar, table};
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::walk::File;
use pparse_sdk::{Fields, Plugin, Probe, export_plugin, zip};
use pparse_zip::{Entry, Opts, St as ZipSt, Zip};
use signing::{FOOTER, MAGIC};

// Those of the archive's parser are below 100.
const R_FILE: u64 = 100;
const R_DERIVED: u64 = 102;
/// And the number of the certificate.
const R_DIGEST: u64 = 200;

/// A value with signatures, or a signature file, that is longer is not read.
const MOST: u64 = 1 << 20;
const MAX_PAIRS: u64 = 256;
const MAX_CERTIFICATES: usize = 64;
/// Files with signatures of the first kind.
const MAX_FILES: usize = 32;
const MAX_ABIS: usize = 16;
/// Names that are remembered to tell when one comes again.
const MAX_NAMES: usize = 1 << 18;

/// What the probe reads of a directory, from its start and from its end.
const PROBE: u64 = 64 << 10;

/// Which of the names that say what an archive is were seen.
const MARKS: [(&[u8], u64); 11] = [
    (b"AndroidManifest.xml", MANIFEST), (b"classes.dex", CODE), (b"resources.arsc", TABLE), (b"BundleConfig.pb", BUNDLE), (b"base/manifest/AndroidManifest.xml", BASE), (b"toc.pb", TOC),
    (b"manifest.json", XAPK), (b"apex_manifest.pb", APEX), (b"apex_manifest.json", APEX), (b"apex_payload.img", PAYLOAD), (b"classes.jar", JAR),
];
const MANIFEST: u64 = 1;
const CODE: u64 = 2;
const TABLE: u64 = 4;
const BUNDLE: u64 = 8;
const BASE: u64 = 16;
const TOC: u64 = 32;
const XAPK: u64 = 64;
const APEX: u64 = 128;
const PAYLOAD: u64 = 256;
const JAR: u64 = 512;
/// A package in the archive.
const INNER: u64 = 1024;

fn marks(name: &[u8]) -> u64 {
    MARKS.iter().find(|m| m.0 == name).map_or(0, |m| m.1) | if name.ends_with(b".apk") { INNER } else { 0 }
}

fn layout(seen: u64) -> Option<&'static str> {
    let has = |m| seen & m == m;
    Some(match () {
        _ if has(APEX | PAYLOAD) => "apex",
        _ if has(BUNDLE | BASE) => "aab",
        _ if has(TOC | INNER) => "apks",
        _ if has(XAPK | INNER) && !has(MANIFEST) => "xapk",
        _ if has(MANIFEST | JAR) && !has(CODE) && !has(TABLE) => "aar",
        _ if has(MANIFEST) => "apk",
        _ => return None,
    })
}

#[derive(Default)]
pub struct Apk {
    live: Live<St>,
    opts: Opts,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Zip,
    /// What the manifest says, and what that refers to.
    Manifest,
    /// The signature files. They come first, so that an archive that is cut before its signing block has the same nodes in the same order.
    File,
    /// The end of the signing block, and its beginning.
    Block,
    Pair,
    End,
}

/// A file with signatures: its data, and its name.
struct SignatureFile {
    data: Span,
    name: Vec<u8>,
}

struct St {
    zip: ZipSt,
    phase: Phase,
    reads: Reads,
    directory: u64,
    seen: u64,
    dex: u64,
    abis: BTreeSet<Vec<u8>>,
    names: BTreeSet<u64>,
    files: Vec<SignatureFile>,
    /// The names of the signatures that were found.
    signatures: Vec<u8>,
    /// Pairs: where the next one is, where they end, and how many there were.
    at: u64,
    to: u64,
    pairs: u64,
    /// Nodes below the root.
    nodes: u64,
    /// The data of the manifest and of the table of resources.
    manifest: Option<Span>,
    table: Option<Span>,
    /// References of the manifest that are still to be looked up: which value it is, and the number of the resource.
    links: Vec<(u64, u64)>,
}

/// Keys of the root whose values can be in the table.
const LINKED: [&str; 3] = ["version_code", "version_name", "label"];
/// A manifest that is longer is not read.
const LONGEST: u64 = 16 << 20;

impl State for St {
    fn decode(v: &Value, span: Span) -> Option<St> {
        let zip = |v: &Value| ZipSt::decode(v, span);
        let mut st = St {
            zip: zip(&Value::Null)?, phase: Phase::Zip, reads: Reads::default(), directory: 0, seen: 0, dex: 0, abis: BTreeSet::new(), names: BTreeSet::new(), files: Vec::new(), signatures: Vec::new(),
            at: 0, to: 0, pairs: 0, nodes: 0, manifest: None, table: None, links: Vec::new(),
        };
        if *v == Value::Null {
            return Some(st);
        }
        let mut r = StateReader::new(v, "apk")?;
        st.zip = zip(r.list_value()?)?;
        st.reads = Reads::read(&mut r)?;
        st.phase = *[Phase::Zip, Phase::Manifest, Phase::File, Phase::Block, Phase::Pair, Phase::End].get(r.u64()? as usize)?;
        for n in [&mut st.directory, &mut st.seen, &mut st.dex, &mut st.at, &mut st.to, &mut st.pairs, &mut st.nodes] {
            *n = r.u64()?;
        }
        st.signatures = r.chunks()?;
        st.names = r.chunks()?.chunks_exact(8).filter_map(|c| Some(u64::from_le_bytes(c.try_into().ok()?))).collect();
        for to in [&mut st.manifest, &mut st.table] {
            let span = Span { source: r.u64()?, offset: r.u64()?, length: r.u64()? };
            *to = (span.length > 0).then_some(span);
        }
        for _ in 0..r.u64()? {
            st.links.push((r.u64()?, r.u64()?));
        }
        for _ in 0..r.u64()? {
            st.abis.insert(r.bytes()?.to_vec());
        }
        while let Some(name) = r.bytes() {
            st.files.push(SignatureFile { name: name.to_vec(), data: Span { source: r.u64()?, offset: r.u64()?, length: r.u64()? } });
        }
        Some(st)
    }

    fn encode(&self, pool: &mut Pool) -> PV {
        let mut out = vec![PV::Str("apk"), self.zip.encode(pool), self.reads.encode(pool), PV::int(self.phase as u64)];
        out.extend([self.directory, self.seen, self.dex, self.at, self.to, self.pairs, self.nodes].map(PV::int));
        out.push(pool.chunks(&self.signatures));
        let names: Vec<u8> = self.names.iter().flat_map(|n| n.to_le_bytes()).collect();
        out.push(pool.chunks(&names));
        for span in [self.manifest, self.table] {
            let s = span.unwrap_or(Span { source: 0, offset: 0, length: 0 });
            out.extend([s.source, s.offset, s.length].map(PV::int));
        }
        out.push(PV::int(self.links.len() as u64));
        out.extend(self.links.iter().flat_map(|l| [PV::int(l.0), PV::int(l.1)]));
        out.push(PV::int(self.abis.len() as u64));
        out.extend(self.abis.iter().map(|a| pool.bytes(a)));
        for f in &self.files {
            out.extend([pool.bytes(&f.name), PV::int(f.data.source), PV::int(f.data.offset), PV::int(f.data.length)]);
        }
        PV::List(out)
    }
}

impl St {
    fn signature(&mut self, name: &str) {
        if !self.signatures.split(|c| *c == b' ').any(|n| n == name.as_bytes()) {
            self.signatures.extend_from_slice(name.as_bytes());
            self.signatures.push(b' ');
        }
    }
}

/// The part of a path that says for which processor a library is.
fn abi(name: &[u8]) -> Option<&[u8]> {
    // In a bundle the folder of the module is in front.
    let rest = name.strip_prefix(b"lib/").or_else(|| name.strip_prefix(b"base/lib/"))?;
    let slash = rest.iter().position(|c| *c == b'/')?;
    (slash > 0 && slash <= 32 && rest.ends_with(b".so")).then(|| &rest[..slash])
}

/// `META-INF/NAME.RSA`, `.DSA` or `.EC`
fn signs(name: &[u8]) -> bool {
    let Some(file) = name.strip_prefix(b"META-INF/") else { return false };
    !file.contains(&b'/') && [&b".RSA"[..], b".DSA", b".EC"].iter().any(|e| file.len() > e.len() && file[file.len() - e.len()..].eq_ignore_ascii_case(e))
}

/// What is known of an entry besides what every archive says.
fn entry(cx: &mut Cx, st: &mut St, e: Entry, base: u64) {
    st.seen |= marks(&e.name);
    let me = NodeTarget::Local(e.local);
    let mut set = |key, value| cx.ops.push(POp::Set { node: me, path: vec![PV::Str(key)], value });
    if e.name.starts_with(b"classes") && e.name.ends_with(b".dex") {
        st.dex += 1;
    }
    let mut irregular = Vec::new();
    if e.encrypted {
        irregular.push(PV::Str("it says that it is encrypted"));
    }
    if e.method != 0 && e.method != 8 {
        irregular.push(PV::Str("it has a method that Android does not know"));
    }
    if st.names.len() < MAX_NAMES && !st.names.insert(pparse_sdk::names::hash(&e.name).0) {
        irregular.push(PV::Str("another entry has the same name"));
    }
    if !irregular.is_empty() {
        set("irregular", PV::List(irregular));
    }
    if e.whole {
        // The first of a name is the one that counts.
        match &e.name[..] {
            b"AndroidManifest.xml" => st.manifest = st.manifest.or(e.data),
            b"resources.arsc" => st.table = st.table.or(e.data),
            _ => {}
        }
    }
    if e.whole && signs(&e.name) && st.files.len() < MAX_FILES {
        if let Some(data) = e.data {
            st.files.push(SignatureFile { data, name: e.name.clone() });
        }
    }
    if let Some(a) = abi(&e.name) {
        set("abi", cx.pool.text(a));
        let at = base + e.data_offset;
        if e.method == 0 {
            if let Some(n) = [16384u64, 4096].into_iter().find(|n| at % n == 0) {
                cx.ops.push(POp::Set { node: me, path: vec![PV::Str("align")], value: PV::int(n) });
            }
        }
        if st.abis.len() < MAX_ABIS {
            st.abis.insert(a.to_vec());
        }
    }
}

/// A certificate: where it is, and its bytes.
type Found<'a> = (Span, &'a [u8]);

/// The requests for the digests of certificates, if they are not there yet.
fn digests(input: &Input, all: &[Found]) -> Option<Flow> {
    let all = &all[..all.len().min(MAX_CERTIFICATES)];
    if all.is_empty() || input.replies.iter().any(|r| r.id >= R_DIGEST) {
        return None;
    }
    let ask = |(i, (s, _)): (usize, &Found)| PReq::Digest { id: R_DIGEST + i as u64, algorithm: Algorithm::Sha256, range: Range { source: s.source, offset: s.offset, length: s.length } };
    Some(Flow::Wait(all.iter().enumerate().map(ask).collect()))
}

fn add(cx: &mut Cx, parent: NodeTarget, kind: &'static str, span: Option<Span>, value: Vec<(&'static str, PV)>) -> NodeTarget {
    let local = cx.ops.len() as u64;
    cx.ops.push(POp::Add { local, parent, kind, span, value: PV::map(value) });
    NodeTarget::Local(local)
}

/// `number`: which one it is of those that were asked for.
fn certificate(cx: &mut Cx, input: &Input, parent: NodeTarget, number: usize, (span, b): &Found) {
    let mut value = Vec::new();
    let read = der::certificate(b);
    if let Some(c) = &read {
        for (key, text) in [("subject", &c.subject), ("issuer", &c.issuer), ("serial", &c.serial), ("not_before", &c.not_before), ("not_after", &c.not_after)] {
            value.push((key, cx.pool.text(text.as_bytes())));
        }
        value.push(("key", PV::Str(c.key)));
        value.extend(c.bits.map(|n| ("bits", PV::int(n))));
    }
    if let Some(ReplyResult::Digest(d)) = input.replies.iter().find(|r| r.id == R_DIGEST + number as u64).map(|r| &r.result) {
        let hex: Vec<u8> = d.iter().flat_map(|b| [b >> 4, b & 15]).map(|n| b"0123456789abcdef"[usize::from(n)]).collect();
        value.push(("sha256", cx.pool.text(&hex)));
    }
    let node = add(cx, parent, "certificate", Some(*span), value);
    if read.is_none() {
        cx.ops.push(POp::Error { node, code: ErrorCode::Malformed, message: "the certificate can't be read" });
    }
}

impl Apk {
    fn advance(opts: &Opts, cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        let span = input.span;
        let end = span.offset + span.length;
        match st.phase {
            Phase::Zip => {
                let flow = Zip::advance(cx, &mut st.zip, input, opts);
                if let Some(at) = st.zip.directory() {
                    st.directory = at;
                }
                if let Some(e) = st.zip.last.take() {
                    st.nodes += 1;
                    entry(cx, st, e, span.offset);
                }
                match flow {
                    Flow::Done(_) => {
                        st.phase = Phase::Manifest;
                        Flow::Again
                    }
                    f => f,
                }
            }
            Phase::Manifest => Self::says(cx, st, input),
            Phase::Block | Phase::Pair => {
                st.reads.take(input, R_FILE, end);
                let flow = if st.phase == Phase::Block { Self::block(cx, st, span) } else { Self::pair(cx, st, input) };
                flow.unwrap_or_else(|_| st.reads.ask(input, R_FILE))
            }
            Phase::File => Self::file(cx, st, input),
            Phase::End => {
                let mut value = vec![("verified", PV::Bool(false)), ("dex", PV::int(st.dex))];
                // An archive that is cut may not have shown yet what it is.
                value.extend(layout(st.seen).map(|l| ("layout", PV::Str(l))));
                let text = |cx: &mut Cx, all: &mut dyn Iterator<Item = &[u8]>| PV::List(all.map(|n| cx.pool.text(n)).collect());
                let mut names: Vec<&[u8]> = st.signatures.split(|c| *c == b' ').filter(|n| !n.is_empty()).collect();
                names.sort();
                value.push(("signatures", text(cx, &mut names.into_iter())));
                value.push(("abis", text(cx, &mut st.abis.iter().map(Vec::as_slice))));
                cx.ops.extend(value.into_iter().map(|(key, value)| POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str(key)], value }));
                Flow::Done(span.length)
            }
        }
    }

    fn says(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        // The manifest first, and then the table for each reference.
        let link = st.links.last().copied();
        let Some(data) = (if link.is_some() { st.table } else { st.manifest }) else {
            (st.phase, st.reads) = (Phase::File, Reads::default());
            return Flow::Again;
        };
        st.reads.take_from(input, R_DERIVED, data.offset + data.length, data.source);
        let f = File::new(&st.reads, data.offset, if link.is_some() { data.length } else { data.length.min(LONGEST) });
        let set = |cx: &mut Cx, key: &'static str, value| cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: vec![PV::Str(key)], value });
        if let Some((what, id)) = link {
            match table::resolve(&f, id) {
                Err(Miss::Need) if st.reads.size() > 2 * LONGEST => {}
                Err(Miss::Need) => return Flow::Wait(vec![st.reads.request_from(input, R_DERIVED, data.source)]),
                Ok(Some(v)) => {
                    let value = v.value(&mut cx.pool);
                    set(cx, LINKED[(what as usize).min(2)], value);
                }
                _ => {}
            }
            st.links.pop();
            return Flow::Again;
        }
        let read = match package::read(&f) {
            Err(Miss::Need) => return Flow::Wait(vec![st.reads.request_from(input, R_DERIVED, data.source)]),
            Ok(p) => p,
            Err(Miss::Cut) => None,
        };
        (st.manifest, st.reads) = (None, Reads::default());
        if let Some(p) = read {
            let Package { name, version_code, version_name, label, min_sdk, target_sdk, permissions, features } = p;
            for (key, v) in [("package", name), ("version_code", version_code), ("version_name", version_name), ("label", label), ("min_sdk", min_sdk), ("target_sdk", target_sdk)] {
                let Some(v) = v else { continue };
                if let (Scalar::Link("reference", id), Some(i)) = (&v, LINKED.iter().position(|k| *k == key)) {
                    st.links.push((i as u64, *id));
                }
                let value = v.value(&mut cx.pool);
                set(cx, key, value);
            }
            for (key, all) in [("permissions", permissions), ("features", features)] {
                let list = all.iter().map(|t| cx.pool.text(t)).collect();
                set(cx, key, PV::List(list));
            }
        }
        Flow::Again
    }

    /// Is there a signing block before the directory?
    fn block(cx: &mut Cx, st: &mut St, span: Span) -> Result<Flow, Miss> {
        let to = st.directory - FOOTER;
        let b = st.reads.up_to(to, FOOTER)?;
        if b.get(8..) != Some(MAGIC) {
            st.phase = Phase::End;
            return Ok(Flow::Again);
        }
        // The size doesn't count itself.
        let size = u64::from_le_bytes(b[..8].try_into().unwrap_or_default());
        let start = st.directory.checked_sub(size).and_then(|n| n.checked_sub(8)).filter(|n| *n >= span.offset && size >= FOOTER);
        let first = match start {
            Some(at) => st.reads.uint(at, 8)?,
            None => 0,
        };
        let place = |from: u64| Some(Span { source: span.source, offset: from, length: st.directory - from });
        let node = add(cx, NodeTarget::SelfNode, "signing_block", place(start.unwrap_or(to)), vec![("size", PV::int(size))]);
        match start {
            Some(at) if first == size => (st.at, st.to, st.phase) = (at + 8, to, Phase::Pair),
            _ => {
                cx.ops.push(POp::Error { node, code: ErrorCode::Malformed, message: "the signing block does not have the size that it says" });
                st.phase = Phase::End;
            }
        }
        st.nodes += 1;
        Ok(Flow::Again)
    }

    /// The next pair of the signing block.
    fn pair(cx: &mut Cx, st: &mut St, input: &Input) -> Result<Flow, Miss> {
        let source = input.span.source;
        if st.at >= st.to {
            st.phase = Phase::End;
            st.reads.clear();
            return Ok(Flow::Again);
        }
        let head = st.reads.up_to(st.at, 12.min(st.to - st.at))?;
        let number = |b: &[u8]| b.iter().rev().fold(0, |n, b| n << 8 | u64::from(*b));
        let size = head.get(..8).map(number).filter(|n| head.len() == 12 && *n >= 4 && *n <= st.to - st.at - 8);
        let me = |cx: &mut Cx| {
            let local = cx.ops.len() as u64;
            cx.ops.push(POp::At { local, parent: NodeTarget::SelfNode, ordinal: st.nodes - 1 });
            NodeTarget::Local(local)
        };
        let Some(size) = size.filter(|_| st.pairs < MAX_PAIRS) else {
            let block = me(cx);
            let (code, message) = if st.pairs < MAX_PAIRS { (ErrorCode::Malformed, "a pair of the signing block does not have the size that it says") } else { (ErrorCode::Limit, "the signing block has more pairs than are read") };
            cx.ops.push(POp::Error { node: block, code, message });
            (st.at, st.phase) = (st.to, Phase::End);
            return Ok(Flow::Again);
        };
        let id = number(&head[8..]);
        let (at, length) = (st.at + 12, size - 4);
        let known = signing::known(id);
        let signed = known.filter(|k| k.1).map(|k| k.0);
        let value = if signed.is_some() && length <= MOST { st.reads.get(at, length)? } else { &[] };
        let signers = signing::signers(value, signed != Some("v2"));
        let found = |s: &signing::Signer<'_>| -> Vec<(u64, usize)> { s.certificates.iter().map(|(from, c)| (*from, c.len())).collect() };
        let all: Vec<Vec<(u64, usize)>> = signers.iter().flatten().map(found).collect();
        let of = |(from, n): &(u64, usize)| (Span { source, offset: at + from, length: *n as u64 }, &value[*from as usize..*from as usize + n]);
        let flat: Vec<Found> = all.iter().flatten().map(of).collect();
        if let Some(flow) = digests(input, &flat) {
            return Ok(flow);
        }
        let block = me(cx);
        let mut said = vec![("id", PV::int(id))];
        said.extend(known.map(|k| ("name", PV::Str(k.0))));
        let node = add(cx, block, "signature", Some(Span { source, offset: at, length }), said);
        if let Some(name) = signed {
            let mut n = 0;
            for s in signers.iter().flatten() {
                let mut said = vec![("algorithms", PV::List(s.algorithms.iter().map(|a| PV::Str(signing::algorithm(*a))).collect()))];
                said.extend(s.sdk.into_iter().flat_map(|(from, to)| [("min_sdk", PV::int(from)), ("max_sdk", PV::int(to))]));
                let signer = add(cx, node, "signer", None, said);
                for _ in &s.certificates {
                    if n < MAX_CERTIFICATES {
                        certificate(cx, input, signer, n, &flat[n]);
                    }
                    n += 1;
                }
            }
            let wrong = match () {
                _ if length > MOST => Some((ErrorCode::Limit, "the signature is longer than what is read")),
                _ if signers.is_none() => Some((ErrorCode::Malformed, "a length in the signature is not right")),
                _ if n > MAX_CERTIFICATES => Some((ErrorCode::Limit, "the signature has more certificates than are read")),
                _ => None,
            };
            cx.ops.extend(wrong.map(|(code, message)| POp::Error { node, code, message }));
            drop(signers);
            st.signature(name);
        }
        st.at = at + length;
        st.pairs += 1;
        if st.reads.size() > MOST {
            st.reads.clear();
        }
        Ok(Flow::Again)
    }

    /// The next signature of the kind that JAR files have.
    fn file(cx: &mut Cx, st: &mut St, input: &Input) -> Flow {
        let Some(f) = st.files.first() else {
            let span = input.span;
            let block = st.zip.fwd == 0 && st.directory >= span.offset + FOOTER + 8 && st.directory <= span.offset + span.length;
            st.phase = if block { Phase::Block } else { Phase::End };
            return Flow::Again;
        };
        let data = f.data;
        st.reads.take_from(input, R_DERIVED, data.offset + data.length, data.source);
        let b = match st.reads.up_to(data.offset, data.length.min(MOST)) {
            Ok(b) => b,
            Err(_) => return Flow::Wait(vec![st.reads.request_from(input, R_DERIVED, data.source)]),
        };
        let list = der::certificates(b);
        let found: Vec<Found> = list
            .iter()
            .flatten()
            .map(|c| (Span { source: data.source, offset: data.offset + (c.as_ptr() as u64 - b.as_ptr() as u64), length: c.len() as u64 }, *c))
            .collect();
        if let Some(flow) = digests(input, &found) {
            return flow;
        }
        let file = cx.pool.text(&f.name);
        let node = add(cx, NodeTarget::SelfNode, "signature", Some(data), vec![("name", PV::Str("v1")), ("file", file)]);
        let signer = add(cx, node, "signer", None, vec![]);
        for (n, c) in found.iter().take(MAX_CERTIFICATES).enumerate() {
            certificate(cx, input, signer, n, c);
        }
        if list.is_none() {
            cx.ops.push(POp::Error { node, code: ErrorCode::Malformed, message: "the signature file can't be read" });
        }
        drop(found);
        drop(list);
        st.nodes += 1;
        st.signature("v1");
        st.files.remove(0);
        st.reads = Reads::default();
        Flow::Again
    }
}

impl Plugin for Apk {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "apk",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Fields],
            identification: Identification {
                extensions: vec![".apk", ".aab", ".apks", ".xapk", ".apex", ".aar"],
                magic: vec![(0, b"PK\x03\x04")],
                rank: Rank::Structure,
                supersedes: vec!["zip"],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                // IANA has registered it.
                mime: Some("application/vnd.android.package-archive"),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+apk"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Apk { live: Live::default(), opts: Opts::android() }
    }

    /// The names in the directory say what it is. In a long one, names from both of its ends. In an archive without one, only the first name and that of the file.
    fn probe(&mut self, name: &str, input: &Input) -> Probe {
        let span = input.span;
        let range = |offset, length| Range { source: span.source, offset, length };
        let window = |id| input.windows.iter().find(|w| w.request == id);
        let named = || Self::manifest().identification.extensions.iter().any(|e| name.len() > e.len() && name.is_char_boundary(name.len() - e.len()) && name[name.len() - e.len()..].eq_ignore_ascii_case(e));
        let of = |names: &[&[u8]]| layout(names.iter().fold(0, |n, name| n | marks(name)));
        if let Some(w) = window(3) {
            let last = window(4).map_or(&[][..], |w| w.data);
            let mut names = zip::names(w.data);
            // The window begins somewhere in a record.
            let from = last.windows(4).position(|b| b == b"PK\x01\x02").unwrap_or(last.len());
            names.extend(zip::names(&last[from..]));
            return match of(&names) {
                Some(_) => Probe::Is(true),
                None if window(4).is_some() && named() => Probe::Unknown,
                None => Probe::Is(false),
            };
        }
        let want = zip::TAIL.min(span.length);
        let Some(tail) = window(2) else {
            return Probe::Read(vec![(1, range(span.offset, 256.min(span.length))), (2, range(span.offset + span.length - want, want))]);
        };
        let Some((at, size)) = zip::directory(tail.data, tail.range.offset) else {
            let head = window(1).map_or(&[][..], |w| w.data);
            let first = zip::u16_at(head, 26).and_then(|n| head.get(30..30 + n as usize));
            return Probe::Is(first.is_some_and(|n| marks(n) & MANIFEST != 0) || first.is_some() && named());
        };
        if at < span.offset {
            return Probe::Is(false);
        }
        let mut reads = vec![(3, range(at, size.min(PROBE)))];
        if size > PROBE {
            let rest = (size - PROBE).min(PROBE);
            reads.push((4, range(at + size - rest, rest)));
        }
        Probe::Read(reads)
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.opts = Opts::android();
        self.opts.read(value);
        Ok(())
    }

    const FIELDS: bool = true;

    fn fields<'a>(&mut self, asked: &'a Asked<'a>, input: &'a Input<'a>) -> Fields<'a> {
        pparse_zip::fields(asked, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        let opts = &self.opts;
        self.live.step(input, |cx, st| Self::advance(opts, cx, st, input))
    }
}

export_plugin!(pparse_plugin_v1_apk, Apk);
