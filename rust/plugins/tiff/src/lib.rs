//! The tiff parser plugin: TIFF 6.0 and BigTIFF, in both byte orders. Format notes: docs/formats/FORMAT-tiff.md.
//!
//! The root is `{version, order}`. Its children are the directories: a `page` `{width, height, compression, bits, samples, pieces}` for each picture of the chain, and a `directory` `{tag}` below another one's tag.
//! Nothing says how long the file is, so its end is that of what lies last among all that the directories point at.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeSet;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::State;
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::*;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

const DIRECTORIES: usize = 65536;
/// Pieces of one picture, for whose places and lengths 2 MiB are read in a big file.
const PIECES: u64 = 128 << 10;

const NOT_ONE: &str = "this is not a TIFF file";
const EMPTY: &str = "a directory has no entries, or too many";
const AGAIN: &str = "a directory comes twice";
const TOO_MANY: &str = "there are more than 65536 directories";
const MANY_PIECES: &str = "a picture has more than 131072 pieces";
const PAIRS: &str = "a picture has not as many places as lengths";

/// The byte order, and whether it is a BigTIFF.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Form {
    be: bool,
    big: bool,
}

/// An entry of a directory: how many values it has, how long one is, and where they are.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry {
    tag: u64,
    width: u64,
    count: u64,
    at: u64,
}

impl Entry {
    fn end(&self) -> u64 {
        self.at.saturating_add(self.width.saturating_mul(self.count))
    }
}

impl Form {
    /// The form, and where the first directory is.
    fn parse(b: &[u8]) -> Option<(Form, u64)> {
        let be = match b.get(..2)? {
            b"II" => false,
            b"MM" => true,
            _ => return None,
        };
        let n = |at: usize, n: usize| b.get(at..at + n).map(|b| number(b, be));
        let (big, at) = match n(2, 2)? {
            42 => (false, n(4, 4)?),
            43 if n(4, 2)? == 8 && n(6, 2)? == 0 => (true, n(8, 8)?),
            _ => return None,
        };
        (at >= 8).then_some((Form { be, big }, at))
    }
    /// The bytes of a place, and of an entry.
    fn place(self) -> u64 {
        if self.big { 8 } else { 4 }
    }
    fn entry(self) -> u64 {
        if self.big { 20 } else { 12 }
    }
    /// The entries of the directory at `at`, and where the next one is, which is 0 behind the last. `None`: it can't be one.
    fn directory(self, f: &File, at: u64) -> Result<Option<(Vec<Entry>, u64, u64)>, Miss> {
        let head = if self.big { 8 } else { 2 };
        let count = f.number(at, head, self.be)?;
        if count == 0 || count > 0xffff {
            return Ok(None);
        }
        let (size, place) = (self.entry(), self.place());
        let from = at + head;
        let b = f.get(from, count * size + place)?;
        let (all, next) = b.split_at((count * size) as usize);
        let entries = all.chunks_exact(size as usize).enumerate().map(|(i, e)| {
            let (width, count) = (width(number(&e[2..4], self.be)), number(&e[4..4 + place as usize], self.be));
            let here = from + i as u64 * size + 4 + place;
            let at = if width.saturating_mul(count) <= place { here } else { number(&e[4 + place as usize..], self.be) };
            Entry { tag: number(&e[..2], self.be), width, count, at }
        });
        Ok(Some((entries.collect(), number(next, self.be), from + b.len() as u64)))
    }
    /// The first values of an entry, which are whole numbers.
    fn values(self, f: &File, e: &Entry, most: u64) -> Result<Vec<u64>, Miss> {
        let n = e.count.min(most);
        if e.width == 0 || n == 0 {
            return Ok(Vec::new());
        }
        // Few are near to others, and many are read once.
        let b = if n * e.width <= 4096 { f.around(e.at, n * e.width)? } else { f.get(e.at, n * e.width)? };
        Ok(b.chunks_exact(e.width as usize).map(|v| number(v, self.be)).collect())
    }
}

fn number(b: &[u8], be: bool) -> u64 {
    let add = |n: u64, x: &u8| n << 8 | u64::from(*x);
    if be { b.iter().fold(0, add) } else { b.iter().rev().fold(0, add) }
}

/// How many bytes a value of this type has; 0 for one that nobody knows.
fn width(kind: u64) -> u64 {
    match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 | 16..=18 => 8,
        _ => 0,
    }
}

#[derive(Default)]
struct St {
    form: Option<Form>,
    end: u64,
    /// Something that is pointed at is behind the end of the file.
    cut: bool,
    /// Directories that are still to be read, the next one last, each with the tag that led to it: 0 in the chain.
    todo: Vec<(u64, u64)>,
    seen: BTreeSet<u64>,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "tiff")?;
        let form = r.u64()?;
        let mut st = St { form: (form < 4).then_some(Form { be: form & 1 != 0, big: form & 2 != 0 }), end: r.u64()?, cut: r.u64()? == 1, ..St::default() };
        for _ in 0..r.u64()? {
            st.todo.push((r.u64()?, r.u64()?));
        }
        for _ in 0..r.u64()? {
            st.seen.insert(r.u64()?);
        }
        Some(st)
    }
    fn encode(&self, _: &mut Pool) -> PV {
        let form = self.form.map_or(4, |f| u64::from(f.be) + 2 * u64::from(f.big));
        let mut out = vec![PV::Str("tiff"), PV::int(form), PV::int(self.end), PV::int(self.cut.into()), PV::int(self.todo.len() as u64)];
        out.extend(self.todo.iter().flat_map(|(a, b)| [PV::int(*a), PV::int(*b)]));
        out.push(PV::int(self.seen.len() as u64));
        out.extend(self.seen.iter().map(|n| PV::int(*n)));
        PV::List(out)
    }
}

impl St {
    fn directory(&mut self, f: &File, out: &mut Out, form: Form, at: u64, tag: u64) -> Result<(), Stop> {
        let me = NodeTarget::SelfNode;
        if self.seen.contains(&at) {
            out.error(me, ErrorCode::Malformed, AGAIN);
            return Ok(());
        }
        let found = match form.directory(f, at) {
            Err(Miss::Cut) => {
                self.cut = true;
                return Ok(());
            }
            found => found?,
        };
        let Some((entries, next, behind)) = found else {
            // The first one is all that says that this is a TIFF.
            if self.seen.is_empty() {
                return bad(EMPTY);
            }
            out.error(me, ErrorCode::Malformed, EMPTY);
            return Ok(());
        };
        // All is read before anything is changed.
        let find = |tag: u64| entries.iter().find(|e| e.tag == tag);
        let first = |tag: u64| -> Result<Option<u64>, Miss> {
            match find(tag).map(|e| form.values(f, e, 1)) {
                None | Some(Err(Miss::Cut)) => Ok(None),
                Some(v) => Ok(v?.first().copied()),
            }
        };
        let mut value = Vec::new();
        for (key, tag) in [("width", 256), ("height", 257), ("compression", 259), ("bits", 258), ("samples", 277)] {
            if let Some(n) = first(tag)? {
                value.push((key, PV::int(n)));
            }
        }
        let mut end = behind;
        let (mut odd, mut many, mut pieces) = (false, false, 0);
        // Strips, tiles, and the JPEG file of an old picture or a thumbnail.
        for (places, lengths) in [(273, 279), (324, 325), (513, 514)] {
            let (Some(a), Some(b)) = (find(places), find(lengths)) else { continue };
            odd |= a.count != b.count;
            many |= a.count.max(b.count) > PIECES;
            pieces += a.count;
            if a.end().max(b.end()) > f.end() {
                continue;
            }
            let (a, b) = (form.values(f, a, PIECES)?, form.values(f, b, PIECES)?);
            end = a.iter().zip(&b).filter(|(_, n)| **n > 0).fold(end, |end, (at, n)| end.max(at.saturating_add(*n)));
        }
        let mut below = Vec::new();
        for e in &entries {
            if e.width.saturating_mul(e.count) > form.place() {
                end = end.max(e.end());
            }
            // More pictures of this one, and what cameras say.
            if matches!(e.tag, 330 | 34665 | 34853 | 40965) && e.end() <= f.end() {
                // A damaged file can name the same places again and again.
                let room = (DIRECTORIES - below.len()) as u64;
                below.extend(form.values(f, e, room)?.into_iter().map(|at| (at, e.tag)));
            }
        }
        self.seen.insert(at);
        let node = if tag == 0 {
            if pieces > 0 {
                value.push(("pieces", PV::int(pieces)));
            }
            out.add(me, "page", Some((at, behind - at)), PV::map(value))
        } else {
            value.insert(0, ("tag", PV::int(tag)));
            out.add(me, "directory", Some((at, behind - at)), PV::map(value))
        };
        if odd {
            out.error(node, ErrorCode::Malformed, PAIRS);
        }
        if many {
            out.error(node, ErrorCode::Limit, MANY_PIECES);
        }
        if end > f.end() {
            out.error(node, ErrorCode::Truncated, Self::CUT);
            self.cut = true;
        }
        self.end = self.end.max(end.min(f.end()));
        if tag == 0 && next != 0 {
            self.todo.push((next, 0));
        }
        below.retain(|(at, _)| *at != 0);
        self.todo.extend(below.into_iter().rev());
        Ok(())
    }
}

impl Walk for St {
    const CUT: &'static str = "the file ends before what a directory points at";

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        let Some(form) = self.form else {
            let Some((form, at)) = Form::parse(f.up_to(0, 16)?) else { return bad(NOT_ONE) };
            out.root(PV::map(vec![("version", PV::Str(if form.big { "BigTIFF" } else { "6.0" })), ("order", PV::Str(if form.be { "big" } else { "little" }))]));
            (self.form, self.end) = (Some(form), if form.big { 16 } else { 8 });
            self.todo.push((at, 0));
            return Ok(false);
        };
        let Some((at, tag)) = self.todo.last().copied() else {
            return if self.cut { Err(Miss::Cut.into()) } else { Ok(true) };
        };
        if self.seen.len() >= DIRECTORIES || self.todo.len() > 2 * DIRECTORIES {
            return Err(Stop::Bad(ErrorCode::Limit, TOO_MANY));
        }
        let left = self.todo.len() - 1;
        self.directory(f, out, form, at, tag)?;
        self.todo.remove(left);
        Ok(false)
    }

    fn length(&self, _: u64) -> u64 {
        self.end
    }
}

/// Does a picture begin here? The directory has to have one, or each JPEG file with data of a camera would be a TIFF, too.
fn picture(f: &File) -> Result<Option<&'static str>, Miss> {
    let Some((form, at)) = Form::parse(f.up_to(0, 16)?) else { return Ok(None) };
    let Some((entries, _, _)) = form.directory(f, at)? else { return Ok(None) };
    let has = |tag| entries.iter().any(|e| e.tag == tag && e.width > 0 && e.count > 0);
    let known = entries.iter().filter(|e| e.width > 0).count();
    let good = has(256) && has(257) && (has(273) || has(324) || has(330) || has(513)) && known * 2 > entries.len();
    Ok(good.then_some(if form.big { "bigtiff" } else { "6.0" }))
}

#[derive(Default)]
struct Plug {
    walker: Walker<St>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        let near = |name, mark, n| Tag::at(name, 0, mark).required(4, n, Test::Range(8, u32::MAX.into()));
        Manifest {
            id: "tiff",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".tif", ".tiff"],
                magic: vec![(0, b"II*\0"), (0, b"MM\0*"), (0, b"II+\0\x08\0\0\0"), (0, b"MM\0+\0\x08\0\0")],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: None,
                mime: Some("image/tiff"),
                tags: Some(vec![
                    near("little", b"II*\0", Number::U32Le),
                    near("big", b"MM\0*", Number::U32Be),
                    Tag::at("bigtiff-little", 0, b"II+\0\x08\0\0\0"),
                    Tag::at("bigtiff-big", 0, b"MM\0+\0\x08\0\0"),
                ]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+tiff"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let at = offset - input.span.offset;
        judge_file(input, |f| {
            let f = f.from(at);
            let Some(variant) = picture(&f)? else { return Ok(Verdict::No) };
            Ok(Verdict::Candidate(Candidate { start: offset, length: f.end(), end: End::Open, checked: 16.min(f.end()), part: false, evidence: vec!["header", "directory"], variant: Some(variant) }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, 16, |b| Probe::Is(Form::parse(b).is_some()))
    }

    fn new() -> Self {
        Plug::default()
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.walker.step(input)
    }
}

export_plugin!(pparse_plugin_v1_tiff, Plug);
