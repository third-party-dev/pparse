//! What hunting adds to manifests and messages (spec/hunting.md, cddl/manifest.cddl, cddl/step.cddl).

use crate::codec::*;
use crate::{Error, Result};
use alloc::vec::Vec;
use pparse_cbor::Decoder;

/// Hits that a sweep can ask for.
pub const MAX_HITS: u64 = 65_536;
/// Hits in one `judge` request.
pub const MAX_JUDGED: usize = 256;
/// Tags of an entry.
pub const MAX_TAGS: usize = 16;
/// Checks of a tag.
pub const MAX_CHECKS: usize = 16;

names!(Judge, JUDGES, [Step = "step", Probe = "probe"]);
names!(Need, NEEDS, [Required = "required", Supporting = "supporting"]);
names!(Shape, SHAPES, [Flatbuffer = "flatbuffer"]);
names!(Number, NUMBERS, [U8 = "u8", U16Le = "u16le", U16Be = "u16be", U32Le = "u32le", U32Be = "u32be", U64Le = "u64le", U64Be = "u64be"]);
names!(End, ENDS, [Exact = "exact", Claimed = "claimed", Open = "open"]);

/// A small pattern that says where a format could be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag<'a> {
    pub name: &'a str,
    pub pattern: Pattern<'a>,
    /// Where the pattern is in the format; `None` is anywhere.
    pub at: Option<u64>,
    /// The start of the format is a multiple of this. 1 is not written.
    pub align: u64,
    pub checks: Vec<Check>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern<'a> {
    /// `mask` is as long as `bytes`; without it, all bits count.
    Bytes { bytes: &'a [u8], mask: Option<&'a [u8]> },
    Shape(Shape),
}

/// A number near the first byte of the pattern, and what it has to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub need: Need,
    pub at: i64,
    pub number: Number,
    pub test: Test,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Test {
    Range(u64, u64),
    In(Vec<u64>),
    Mask { mask: u64, value: u64 },
    Multiple(u64),
    Same { at: i64, number: Number },
    /// The number and this many more bytes, from the first byte of the number, end inside the space.
    Fits(u64),
}

impl<'a> Tag<'a> {
    /// A pattern at a fixed place, without checks.
    pub fn at(name: &'a str, at: u64, bytes: &'a [u8]) -> Self {
        Tag { name, pattern: Pattern::Bytes { bytes, mask: None }, at: Some(at), align: 1, checks: Vec::new() }
    }

    /// A pattern that can be anywhere in the format.
    pub fn anywhere(name: &'a str, bytes: &'a [u8]) -> Self {
        Tag { at: None, ..Self::at(name, 0, bytes) }
    }

    pub fn mask(mut self, with: &'a [u8]) -> Self {
        if let Pattern::Bytes { mask, .. } = &mut self.pattern {
            *mask = Some(with);
        }
        self
    }

    pub fn align(mut self, to: u64) -> Self {
        self.align = to;
        self
    }

    /// Without it, a place is no hit.
    pub fn required(mut self, at: i64, number: Number, test: Test) -> Self {
        self.checks.push(Check { need: Need::Required, at, number, test });
        self
    }

    /// It speaks for a hit.
    pub fn supporting(mut self, at: i64, number: Number, test: Test) -> Self {
        self.checks.push(Check { need: Need::Supporting, at, number, test });
        self
    }
}

/// A number from -4096 to 4096.
fn near(d: &mut Decoder) -> Result<i64> {
    let h = d.head()?;
    match (h.major, h.arg) {
        (0, 0..=4096) => Ok(h.arg as i64),
        (1, 0..=4095) => Ok(-1 - h.arg as i64),
        (0 | 1, _) => Err(Error::Value),
        _ => Err(Error::Type),
    }
}

fn dec_check(d: &mut Decoder) -> Result<Check> {
    arr(d, 4)?;
    let (need, at, number) = (Need::read(d)?, near(d)?, Number::read(d)?);
    let (name, n) = variant(d)?;
    want(if matches!(name, "range" | "mask" | "same") { 2 } else { 1 }, n)?;
    let test = match name {
        "range" => Test::Range(u64_(d)?, u64_(d)?),
        "in" => {
            let v = list1(d, u64_)?;
            if v.len() > 64 {
                return Err(Error::Value);
            }
            Test::In(v)
        }
        "mask" => Test::Mask { mask: u64_(d)?, value: u64_(d)? },
        "multiple" => Test::Multiple(within(d, 1, u64::MAX)?),
        "same" => Test::Same { at: near(d)?, number: Number::read(d)? },
        // It never drops a hit, since a cut file fails it, too.
        "fits" if need == Need::Supporting => Test::Fits(u64_(d)?),
        _ => return Err(Error::Variant),
    };
    Ok(Check { need, at, number, test })
}

fn enc_check(out: &mut Vec<u8>, c: &Check) {
    w_arr(out, 4);
    w_text(out, c.need.name());
    w_i64(out, c.at);
    w_text(out, c.number.name());
    let two = |out: &mut Vec<u8>, name, a: u64, b: u64| {
        w_variant(out, name, 2);
        w_u64(out, a);
        w_u64(out, b);
    };
    match &c.test {
        Test::Range(low, high) => two(out, "range", *low, *high),
        Test::Mask { mask, value } => two(out, "mask", *mask, *value),
        Test::In(v) => {
            w_variant(out, "in", 1);
            w_list(out, v, |o, n| w_u64(o, *n));
        }
        Test::Multiple(n) => {
            w_variant(out, "multiple", 1);
            w_u64(out, *n);
        }
        Test::Fits(n) => {
            w_variant(out, "fits", 1);
            w_u64(out, *n);
        }
        Test::Same { at, number } => {
            w_variant(out, "same", 2);
            w_i64(out, *at);
            w_text(out, number.name());
        }
    }
}

fn dec_tag<'a>(d: &mut Decoder<'a>) -> Result<Tag<'a>> {
    let mut k = Keys::open(d, 3, 6)?;
    k.need(d, "at")?;
    let at = if null(d)? { None } else { Some(within(d, 0, 65_536)?) };
    let mask = if k.has(d, "mask")? { Some(d.bytes()?) } else { None };
    k.need(d, "name")?;
    let name = d.text()?;
    let align = if k.has(d, "align")? { within(d, 2, 65_536)? } else { 1 };
    let bytes = if k.has(d, "bytes")? { Some(d.bytes()?) } else { None };
    let shape = if k.has(d, "shape")? { Some(Shape::read(d)?) } else { None };
    let checks = if k.has(d, "checks")? { list1(d, dec_check)? } else { Vec::new() };
    k.end()?;
    let good = (1..=63).contains(&name.len())
        && match (bytes, shape) {
            (Some(b), None) => {
                (2..=64).contains(&b.len())
                    && mask.is_none_or(|m| m.len() == b.len() && m.iter().filter(|x| **x == 255).count() >= 2)
                    && (at.is_some() || align == 1)
                    && checks.len() <= MAX_CHECKS
            }
            (None, Some(Shape::Flatbuffer)) => mask.is_none() && at == Some(0) && align == 4 && checks.is_empty(),
            _ => false,
        };
    let pattern = match (bytes, shape) {
        (Some(bytes), _) => Pattern::Bytes { bytes, mask },
        (None, Some(s)) => Pattern::Shape(s),
        _ => return Err(Error::Field),
    };
    if good { Ok(Tag { name, pattern, at, align, checks }) } else { Err(Error::Value) }
}

pub(crate) fn dec_tags<'a>(d: &mut Decoder<'a>) -> Result<Vec<Tag<'a>>> {
    let v = list(d, dec_tag)?;
    if v.len() > MAX_TAGS || v.iter().enumerate().any(|(n, t)| v[..n].iter().any(|o| o.name == t.name)) { Err(Error::Value) } else { Ok(v) }
}

pub(crate) fn enc_tag(out: &mut Vec<u8>, t: &Tag) {
    let (bytes, mask, shape) = match t.pattern {
        Pattern::Bytes { bytes, mask } => (Some(bytes), mask, None),
        Pattern::Shape(s) => (None, None, Some(s)),
    };
    w_map(out, 3 + usize::from(mask.is_some()) + usize::from(t.align > 1) + usize::from(!t.checks.is_empty()));
    w_key(out, "at");
    w_opt(out, &t.at, |o, n| w_u64(o, *n));
    if let Some(m) = mask {
        w_key(out, "mask");
        w_bytes(out, m);
    }
    w_key(out, "name");
    w_text(out, t.name);
    if t.align > 1 {
        w_key(out, "align");
        w_u64(out, t.align);
    }
    if let Some(b) = bytes {
        w_key(out, "bytes");
        w_bytes(out, b);
    }
    if let Some(s) = shape {
        w_key(out, "shape");
        w_text(out, s.name());
    }
    if !t.checks.is_empty() {
        w_key(out, "checks");
        w_list(out, &t.checks, enc_check);
    }
}

/// `type/subtype` in lower case.
pub(crate) fn dec_mime<'a>(d: &mut Decoder<'a>) -> Result<&'a str> {
    let t = d.text()?;
    let part = |s: &str| !s.is_empty() && s.bytes().all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9') || b"!#$&^_.+-".contains(&c));
    if t.len() <= 127 && t.split_once('/').is_some_and(|(a, b)| part(a) && part(b)) { Ok(t) } else { Err(Error::Value) }
}

/// 1 to 32 of `a-z 0-9 - .`: chosen by a plugin, and never text from a file.
fn word<'a>(d: &mut Decoder<'a>) -> Result<&'a str> {
    let t = d.text()?;
    let good = (1..=32).contains(&t.len()) && t.bytes().all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.'));
    if good { Ok(t) } else { Err(Error::Value) }
}

// ----- requests -----

/// A hit that a plugin is asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JudgeHit<'a> {
    pub entry: &'a str,
    pub tag: &'a str,
    pub offset: u64,
}

/// The tags of a `sweep`.
pub(crate) fn dec_names<'a>(d: &mut Decoder<'a>) -> Result<Option<Vec<(&'a str, &'a str)>>> {
    if null(d)? {
        return Ok(None);
    }
    let names = list1(d, |d| {
        arr(d, 2)?;
        Ok((d.text()?, d.text()?))
    })?;
    Ok(Some(names))
}

pub(crate) fn dec_judged<'a>(d: &mut Decoder<'a>) -> Result<Vec<JudgeHit<'a>>> {
    let hits = list1(d, |d| {
        arr(d, 3)?;
        Ok(JudgeHit { entry: d.text()?, tag: d.text()?, offset: u64_(d)? })
    })?;
    if hits.len() <= MAX_JUDGED { Ok(hits) } else { Err(Error::Value) }
}

pub(crate) fn enc_judged(out: &mut Vec<u8>, h: &JudgeHit) {
    w_arr(out, 3);
    w_text(out, h.entry);
    w_text(out, h.tag);
    w_u64(out, h.offset);
}

// ----- replies -----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SweepHit<'a> {
    pub entry: &'a str,
    pub tag: &'a str,
    pub offset: u64,
    /// A bit for each check that passed, and for each that could not be tried.
    pub passed: u64,
    pub unknown: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict<'a> {
    No,
    Undecided(&'a str),
    Candidate(Candidate<'a>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate<'a> {
    pub start: u64,
    pub length: u64,
    pub end: End,
    pub checked: u64,
    pub part: bool,
    pub evidence: Vec<&'a str>,
    pub variant: Option<&'a str>,
}

pub(crate) fn next(d: &mut Decoder) -> Result<Option<u64>> {
    if null(d)? { Ok(None) } else { Ok(Some(u64_(d)?)) }
}

pub(crate) fn dec_hit<'a>(d: &mut Decoder<'a>) -> Result<SweepHit<'a>> {
    arr(d, 5)?;
    Ok(SweepHit { entry: d.text()?, tag: d.text()?, offset: u64_(d)?, passed: u64_(d)?, unknown: u64_(d)? })
}

pub(crate) fn enc_hit(out: &mut Vec<u8>, h: &SweepHit) {
    w_arr(out, 5);
    w_text(out, h.entry);
    w_text(out, h.tag);
    w_u64(out, h.offset);
    w_u64(out, h.passed);
    w_u64(out, h.unknown);
}

pub(crate) fn dec_verdict<'a>(d: &mut Decoder<'a>) -> Result<Verdict<'a>> {
    let (name, n) = variant(d)?;
    match name {
        "no" => want(0, n).map(|_| Verdict::No),
        "undecided" => {
            want(1, n)?;
            Ok(Verdict::Undecided(word(d)?))
        }
        "candidate" => {
            want(7, n)?;
            let c = Candidate {
                start: u64_(d)?,
                length: u64_(d)?,
                end: End::read(d)?,
                checked: u64_(d)?,
                part: bool_(d)?,
                evidence: list1(d, word)?,
                variant: if null(d)? { None } else { Some(word(d)?) },
            };
            if c.checked <= c.length && c.evidence.len() <= 16 { Ok(Verdict::Candidate(c)) } else { Err(Error::Value) }
        }
        _ => Err(Error::Variant),
    }
}

pub(crate) fn enc_verdict(out: &mut Vec<u8>, v: &Verdict) {
    match v {
        Verdict::No => w_variant(out, "no", 0),
        Verdict::Undecided(why) => {
            w_variant(out, "undecided", 1);
            w_text(out, why);
        }
        Verdict::Candidate(c) => {
            w_variant(out, "candidate", 7);
            w_u64(out, c.start);
            w_u64(out, c.length);
            w_text(out, c.end.name());
            w_u64(out, c.checked);
            w_bool(out, c.part);
            w_list(out, &c.evidence, |o, w| w_text(o, w));
            w_opt(out, &c.variant, |o, w| w_text(o, w));
        }
    }
}
