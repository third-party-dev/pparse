//! What a hunt keeps between steps, and that as a Value for a node that is saved.

use alloc::string::String;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};

/// A candidate, as the judge gave it or joined from its parts.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub entry: String,
    pub start: u64,
    pub length: u64,
    pub end: End,
    pub checked: u64,
    pub evidence: Vec<String>,
    pub variant: Option<String>,
    /// How many parts it is joined from; 0 if it is whole.
    pub parts: u64,
    /// Something is behind its claimed end that begins there, or the space ends there.
    pub confirmed: bool,
    /// Bytes that were not searched because of it.
    pub skipped: u64,
}

impl Found {
    pub fn new(entry: &str, c: &Candidate) -> Found {
        let owned = |s: &&str| String::from(*s);
        Found {
            entry: entry.into(),
            start: c.start,
            length: c.length,
            end: c.end,
            checked: c.checked,
            evidence: c.evidence.iter().map(owned).collect(),
            variant: c.variant.as_ref().map(owned),
            parts: c.part.into(),
            confirmed: false,
            skipped: 0,
        }
    }

    pub fn to(&self) -> u64 {
        self.start.saturating_add(self.length)
    }
}

/// What the judge said to a hit that was not looked at yet.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Waiting,
    No,
    Undecided,
    Yes(Found),
}

impl Said {
    pub fn new(entry: &str, v: &Verdict) -> Said {
        match v {
            Verdict::No => Said::No,
            Verdict::Undecided(_) => Said::Undecided,
            Verdict::Candidate(c) => Said::Yes(Found::new(entry, c)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub entry: String,
    pub tag: String,
    pub offset: u64,
    pub said: Said,
}

/// A name for who wants text: of one that isn't, what is behind the last byte that is wrong, since the extension says something.
pub fn readable(name: &[u8]) -> &str {
    let end = &name[name.len().saturating_sub(64)..];
    core::str::from_utf8(name).ok().or_else(|| (0..end.len()).find_map(|i| core::str::from_utf8(&end[i..]).ok())).unwrap_or("")
}

/// How far a content of a container is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Begin,
    Identify,
    /// It is one format, whose finding is below it.
    Known,
    Hunt,
}
const STAGES: [Stage; 4] = [Stage::Begin, Stage::Identify, Stage::Known, Stage::Hunt];

/// What a hunt is about if it is a content of a container and not a file.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    pub gap: bool,
    /// Bytes, since not all names are text.
    pub name: Option<Vec<u8>>,
    /// Where the entry is in its container, and which one of those with its name.
    pub at: Vec<u64>,
    pub occurrence: Option<u64>,
    /// Those with the extension of the name.
    pub formats: Vec<String>,
    pub error: Option<String>,
    /// The container's format.
    pub own: String,
    pub stage: Stage,
}

impl About {
    pub fn readable(&self) -> &str {
        readable(self.name.as_deref().unwrap_or(&[]))
    }

    pub fn encode(&self) -> Value<'_> {
        let formats = self.formats.iter().map(|f| Value::Text(f)).collect();
        let stage = STAGES.iter().position(|s| *s == self.stage).unwrap_or(0) as u64;
        Value::List(alloc::vec![Value::Text("content"), Value::Bool(self.gap), name(&self.name), Value::List(formats), opt(&self.error), Value::Text(&self.own), int(stage), places(&self.at), self.occurrence.map_or(Value::Null, int)])
    }

    fn decode(v: &Value) -> Option<About> {
        let [Value::Text("content"), Value::Bool(gap), name, formats, error, own, stage, at, occurrence] = list(v)? else { return None };
        let stage = *STAGES.get(number(stage)? as usize)?;
        let name = match name {
            Value::Text(t) => Some(t.as_bytes().to_vec()),
            Value::Bytes(b) => Some(b.to_vec()),
            _ => None,
        };
        Some(About { gap: *gap, name, at: all(at, number)?, occurrence: number(occurrence), formats: all(formats, text)?, error: text(error), own: text(own)?, stage })
    }
}

/// A name as text if it is that.
pub fn name(n: &Option<Vec<u8>>) -> Value<'_> {
    n.as_deref().map_or(Value::Null, |n| core::str::from_utf8(n).map_or(Value::Bytes(n), Value::Text))
}

pub fn places(at: &[u64]) -> Value<'_> {
    Value::List(at.iter().map(|n| int(*n)).collect())
}

pub fn opt(s: &Option<String>) -> Value<'_> {
    s.as_deref().map_or(Value::Null, Value::Text)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct St {
    pub about: Option<About>,
    pub began: bool,
    /// Where the next sweep begins; `None` if all is swept.
    pub at: Option<u64>,
    /// Hits before this are skipped.
    pub skip: u64,
    pub hits: Vec<Hit>,
    /// A candidate whose claimed end is looked at, with the offset of its hit, and the hits there.
    pub confirming: Option<(Found, u64)>,
    pub there: Vec<Hit>,
    /// Joined parts that could still grow.
    pub runs: Vec<Found>,
    /// The last checked range of each entry: its hits in there say nothing new.
    pub covered: Vec<(String, u64)>,
    /// The same for what a parser has read, which holds if all of a finding is searched, too.
    pub read: Vec<(String, u64)>,
    /// Findings that are not requested yet.
    pub ready: Vec<Found>,
    /// The place among those requested, and the start, of one whose end only its parser knows: the hits behind it wait for that.
    pub open: Option<(u64, u64, String)>,
    /// Ranges of findings whose end is right, in no order until the gaps between them are looked at.
    pub explained: Vec<(u64, u64)>,
    /// The gap that is looked at: its start and how far that is. And the last region, which can go on: from, to, and the place of its name.
    pub gap: Option<(u64, u64)>,
    pub region: Option<(u64, u64, usize)>,
    /// Something begins where the space does.
    pub first: bool,
    /// How far the question is what the file is as a whole: not asked, asked, found.
    pub file: u64,
    /// Counted for the root: hits looked at, those that nobody could decide, bytes that were not searched, findings by confidence, and those
    /// that the host did not keep.
    pub counts: [u64; 7],
}

fn int<'a>(n: u64) -> Value<'a> {
    Value::Int(n.into())
}

pub fn number(v: &Value) -> Option<u64> {
    if let Value::Int(n) = v { u64::try_from(*n).ok() } else { None }
}

pub fn text(v: &Value) -> Option<String> {
    if let Value::Text(s) = v { Some(String::from(*s)) } else { None }
}

fn list<'a, 'b>(v: &'b Value<'a>) -> Option<&'b [Value<'a>]> {
    if let Value::List(l) = v { Some(l) } else { None }
}

pub fn all<T>(v: &Value, one: impl Fn(&Value) -> Option<T>) -> Option<Vec<T>> {
    list(v)?.iter().map(one).collect()
}

pub fn found(f: &Found) -> Value<'_> {
    let evidence = f.evidence.iter().map(|w| Value::Text(w)).collect();
    let variant = f.variant.as_deref().map_or(Value::Null, Value::Text);
    let numbers = [f.start, f.length, f.checked, f.parts, f.confirmed.into(), f.skipped].into_iter().map(int);
    let mut out = alloc::vec![Value::Text(&f.entry), Value::Text(f.end.name()), Value::List(evidence), variant];
    out.extend(numbers);
    Value::List(out)
}

pub fn dec_found(v: &Value) -> Option<Found> {
    let [entry, end, evidence, variant, start, length, checked, parts, confirmed, skipped] = list(v)? else { return None };
    let end = text(end)?;
    Some(Found {
        entry: text(entry)?,
        start: number(start)?,
        length: number(length)?,
        end: [End::Exact, End::Claimed, End::Open].into_iter().find(|e| e.name() == end)?,
        checked: number(checked)?,
        evidence: all(evidence, text)?,
        variant: if *variant == Value::Null { None } else { Some(text(variant)?) },
        parts: number(parts)?,
        confirmed: number(confirmed)? != 0,
        skipped: number(skipped)?,
    })
}

fn hit(h: &Hit) -> Value<'_> {
    let said = match &h.said {
        Said::Waiting => Value::Null,
        Said::No => Value::Bool(false),
        Said::Undecided => Value::Text("undecided"),
        Said::Yes(f) => found(f),
    };
    Value::List(alloc::vec![Value::Text(&h.entry), Value::Text(&h.tag), int(h.offset), said])
}

fn dec_hit(v: &Value) -> Option<Hit> {
    let [entry, tag, offset, said] = list(v)? else { return None };
    let said = match said {
        Value::Null => Said::Waiting,
        Value::Bool(false) => Said::No,
        Value::Text(_) => Said::Undecided,
        v => Said::Yes(dec_found(v)?),
    };
    Some(Hit { entry: text(entry)?, tag: text(tag)?, offset: number(offset)?, said })
}

fn ends(v: &[(String, u64)]) -> Value<'_> {
    Value::List(v.iter().map(|(e, to)| Value::List(alloc::vec![Value::Text(e), int(*to)])).collect())
}

/// The entry's hits before `to` say nothing new.
pub fn cover(ends: &mut Vec<(String, u64)>, entry: &str, to: u64) {
    match ends.iter_mut().find(|(e, _)| e == entry) {
        Some((_, old)) => *old = to.max(*old),
        None => ends.push((entry.into(), to)),
    }
}

impl St {
    pub fn encode(&self) -> Value<'_> {
        Value::List(alloc::vec![
            Value::Text("hunt"),
            self.about.as_ref().map_or(Value::Null, About::encode),
            Value::Bool(self.began),
            self.at.map_or(Value::Null, int),
            int(self.skip),
            Value::List(self.hits.iter().map(hit).collect()),
            self.confirming.as_ref().map_or(Value::Null, |(f, at)| Value::List(alloc::vec![found(f), int(*at)])),
            Value::List(self.there.iter().map(hit).collect()),
            Value::List(self.runs.iter().map(found).collect()),
            ends(&self.covered),
            ends(&self.read),
            Value::List(self.ready.iter().map(found).collect()),
            self.open.as_ref().map_or(Value::Null, |(n, start, entry)| Value::List(alloc::vec![int(*n), int(*start), Value::Text(entry)])),
            Value::List(self.explained.iter().map(|(a, b)| Value::List(alloc::vec![int(*a), int(*b)])).collect()),
            self.gap.map_or(Value::Null, |(a, b)| Value::List(alloc::vec![int(a), int(b)])),
            self.region.map_or(Value::Null, |(a, b, n)| Value::List(alloc::vec![int(a), int(b), int(n as u64)])),
            Value::Bool(self.first),
            int(self.file),
            Value::List(self.counts.iter().map(|n| int(*n)).collect()),
        ])
    }

    /// Null is a hunt that has not begun, and one content of a container that has not.
    pub fn decode(v: &Value) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        if let Some(about) = About::decode(v) {
            return Some(St { about: Some(about), ..St::default() });
        }
        let [Value::Text("hunt"), about, Value::Bool(began), at, skip, hits, confirming, there, runs, covered, read, ready, open, explained, gap, region, Value::Bool(first), file, counts] = list(v)? else { return None };
        let pair = |v: &Value| match list(v)? {
            [e, to] => Some((text(e)?, number(to)?)),
            _ => None,
        };
        Some(St {
            about: About::decode(about),
            began: *began,
            at: if *at == Value::Null { None } else { Some(number(at)?) },
            skip: number(skip)?,
            hits: all(hits, dec_hit)?,
            confirming: match confirming {
                Value::Null => None,
                v => {
                    let [f, at] = list(v)? else { return None };
                    Some((dec_found(f)?, number(at)?))
                }
            },
            there: all(there, dec_hit)?,
            runs: all(runs, dec_found)?,
            covered: all(covered, pair)?,
            read: all(read, pair)?,
            ready: all(ready, dec_found)?,
            open: match open {
                Value::Null => None,
                v => {
                    let [n, start, entry] = list(v)? else { return None };
                    Some((number(n)?, number(start)?, text(entry)?))
                }
            },
            explained: all(explained, |v| match list(v)? {
                [a, b] => Some((number(a)?, number(b)?)),
                _ => None,
            })?,
            gap: match all(gap, number).as_deref() {
                Some([a, b]) => Some((*a, *b)),
                _ => None,
            },
            region: match all(region, number).as_deref() {
                Some([a, b, n]) => Some((*a, *b, usize::try_from(*n).ok().filter(|n| *n < crate::region::NAMES.len())?)),
                _ => None,
            },
            first: *first,
            file: number(file)?,
            counts: all(counts, number)?.try_into().ok()?,
        })
    }
}
