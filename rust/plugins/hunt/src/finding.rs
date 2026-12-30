//! One finding: what its range is, by the rules that a file is identified with, what the parser of that makes of it, and how sure all this is.
//!
//! Its value is `{format, confidence, end, checked, evidence}`, and where they say something: `on` (the format that it is built on, such as zip),
//! `variant`, `parts` (joined from so many), `confirmed` (something begins at the claimed end, or the space ends there), `skipped` (bytes that
//! the hunt passed over), `error` (why the parser failed), `contents` (how many things the container holds that were looked at) and `not_examined`
//! (how many were not: they are encrypted or damaged, or a limit was reached).
//!
//! | `confidence` | |
//! |---|---|
//! | `sure` | the parser reads it to its end, and that end is exact or confirmed |
//! | `likely` | the parser reads it, or as much as gives the root a value; the end is claimed or open, or what comes later is damaged |
//! | `weak` | the parser gets nothing out of it, or fails where the judge saw `damaged` in its evidence, or fails without an end and nothing that it holds can be read |

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::msg::hunt::End;
use pparse_sdk::msg::*;

use crate::state::{About, Found, Stage, all, dec_found, found, number, opt, text};

/// What a judge says if nothing in the format tells where it ends: a parser that takes everything up to the end of the space does so with any space. A
/// probe never knows.
const ENDLESS: [&str; 3] = ["no-end", "probe", DAMAGED];

/// And one that is damaged hides nothing, whatever a parser makes of it.
const DAMAGED: &str = "damaged";

pub const LEVELS: [&str; 3] = ["sure", "likely", "weak"];
const SURE: usize = 0;
const LIKELY: usize = 1;
pub const WEAK: usize = 2;

const IDENTIFY: u64 = 1;
const PARSE: u64 = 2;
const CHILD: u64 = 3;
const LOOK: u64 = 4;
const LIST: u64 = 5;
/// The first of the contents.
const CONTENT: u64 = 1 << 32;
/// Contents that are asked for at once.
const PAGE: u64 = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    Begin,
    /// Its format is known already.
    Known,
    Identify,
    /// The plugin, and the profile if it is one.
    Parse,
    Child,
    Look,
    /// What it holds, if it is a container.
    List,
    /// The contents that were listed.
    Contents,
    Done,
}
const ASKS: [Ask; 9] = [Ask::Begin, Ask::Known, Ask::Identify, Ask::Parse, Ask::Child, Ask::Look, Ask::List, Ask::Contents, Ask::Done];

/// Something that the container holds.
#[derive(Clone, Debug, PartialEq)]
struct Content {
    about: About,
    range: Option<Range>,
    same: Option<Range>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    found: Found,
    ask: Ask,
    parser: Option<String>,
    profile: Option<String>,
    /// The formats, if several fit.
    several: Vec<String>,
    level: usize,
    error: Option<String>,
    /// What the parser made.
    node: Option<NodeRef>,
    /// The next contents to list, and how many of those before have not ended.
    after: Option<u64>,
    open: u64,
    contents: u64,
    not_examined: u64,
    /// If there is something in it with bytes, as far as the host has said.
    read: bool,
    /// Its end was not known when it began, and the hunt goes on behind it.
    skip: bool,
    /// Its parser read all of the range; a content has an error; where the last content ends that says it.
    all: bool,
    broken: bool,
    reached: u64,
    /// Those that this step makes nodes for.
    new: Vec<Content>,
}

/// The request for the node of a finding, from the hunt that found it.
pub fn request<'a>(id: u64, f: &'a Found, source: u64) -> Request<'a> {
    let span = Span { source, offset: f.start, length: f.length };
    let init_state = Value::List(vec![Value::Text("finding"), found(f)]);
    Request::Child { id, parser: "hunt", fixed: FixedSource::Inherit, init_state, span, required: true, want_value: true, kind: Some("finding") }
}

/// The place in [`LEVELS`] from the value of a finding.
pub fn level(v: &Value) -> Option<usize> {
    let Value::Map(pairs) = v else { return None };
    let (_, v) = pairs.iter().find(|(k, _)| *k == Value::Text("confidence"))?;
    LEVELS.iter().position(|l| *v == Value::Text(l))
}

/// Bytes that the hunt passes over since a finding is there, from its value; `None` if nobody knows where it ends.
pub fn ended(v: &Value) -> Option<u64> {
    let Value::Map(pairs) = v else { return None };
    let get = |name| pairs.iter().find(|(k, _)| *k == Value::Text(name)).map(|(_, v)| v);
    let endless = matches!(get("evidence"), Some(Value::List(words)) if words.iter().any(|w| matches!(w, Value::Text(w) if ENDLESS.contains(w))));
    let known = get("end").is_some_and(|e| *e != Value::Text("open")) || get("error").is_none() && !endless;
    let damaged = matches!(get("evidence"), Some(Value::List(words)) if words.contains(&Value::Text(DAMAGED)));
    (known && !damaged).then(|| get("skipped").and_then(number).unwrap_or(0))
}

impl Finding {
    fn new(found: Found) -> Finding {
        let (parser, profile, error) = (None, None, None);
        Finding { found, ask: Ask::Begin, parser, profile, several: Vec::new(), level: WEAK, error, node: None, after: None, open: 0, contents: 0, not_examined: 0, read: false, skip: false, all: false, broken: false, reached: 0, new: Vec::new() }
    }

    /// One for a whole file; `alone` if nothing else was found in it.
    pub fn file(formats: &[String], alone: bool, parser: String, profile: Option<String>, span: Span) -> Finding {
        let about = About { gap: false, name: None, at: Vec::new(), occurrence: None, formats: formats.to_vec(), error: None, own: String::new(), stage: Stage::Known };
        let mut out = Finding::known(&about, parser, profile, span);
        out.found.evidence[0] = "file".into();
        if !alone || !out.found.evidence.iter().any(|w| w == "name") {
            out.found.end = End::Claimed;
        }
        out
    }

    /// That of a content whose format is known. What it is built on counts for its name, too.
    pub fn known(about: &About, parser: String, profile: Option<String>, span: Span) -> Finding {
        let mut evidence = vec![String::from("contents")];
        if !about.formats.is_empty() {
            let one = |f: &String| *f == parser || Some(f) == profile.as_ref();
            evidence.push(if about.formats.iter().any(one) { "name" } else { "name-disagrees" }.into());
        }
        if about.error.is_some() {
            evidence.push("cut-contents".into());
        }
        let end = if about.error.is_some() { End::Claimed } else { End::Exact };
        let entry = profile.clone().unwrap_or_else(|| parser.clone());
        let found = Found { entry, start: span.offset, length: span.length, end, checked: 0, evidence, variant: None, parts: 0, confirmed: false, skipped: 0 };
        Finding { ask: Ask::Known, parser: Some(parser), profile, ..Finding::new(found) }
    }

    /// The request for its node.
    pub fn request(&self, id: u64, span: Span) -> Request<'_> {
        Request::Child { id, parser: "hunt", fixed: FixedSource::Inherit, init_state: self.state(), span, required: true, want_value: true, kind: Some("finding") }
    }

    /// `["finding", found]` is one that has not begun; more items are how far it got.
    pub fn decode(v: &Value) -> Option<Finding> {
        let Value::List(items) = v else { return None };
        let (Value::Text("finding"), rest) = items.split_first()? else { return None };
        let (f, more) = rest.split_first()?;
        let mut out = Finding::new(dec_found(f)?);
        if let [ask, parser, profile, several, error, node, after, numbers] = more {
            out.ask = *ASKS.get(number(ask)? as usize)?;
            (out.parser, out.profile, out.several, out.error) = (text(parser), text(profile), all(several, text)?, text(error));
            out.node = if let Value::NodeRef { id, generation } = node { Some(NodeRef { id: *id, generation: *generation }) } else { None };
            out.after = number(after);
            let Value::List(numbers) = numbers else { return None };
            let [level, open, contents, not_examined, read, skip, all, broken, reached] = numbers.as_slice() else { return None };
            out.level = number(level).filter(|l| *l <= WEAK as u64)? as usize;
            (out.open, out.contents, out.not_examined) = (number(open)?, number(contents)?, number(not_examined)?);
            (out.read, out.skip, out.all, out.broken) = (number(read)? > 0, number(skip)? > 0, number(all)? > 0, number(broken)? > 0);
            out.reached = number(reached)?;
        }
        Some(out)
    }

    fn state(&self) -> Value<'_> {
        let int = |n: u64| Value::Int(n.into());
        let ask = ASKS.iter().position(|a| *a == self.ask).unwrap_or(0) as u64;
        let node = self.node.map_or(Value::Null, |r| Value::NodeRef { id: r.id, generation: r.generation });
        let numbers = [self.level as u64, self.open, self.contents, self.not_examined, self.read as u64, self.skip as u64, self.all as u64, self.broken as u64, self.reached].map(int).to_vec();
        let mut out = vec![Value::Text("finding"), found(&self.found)];
        out.extend([int(ask), opt(&self.parser), opt(&self.profile), Value::List(self.several.iter().map(|s| Value::Text(s)).collect()), opt(&self.error), node, self.after.map_or(Value::Null, int), Value::List(numbers)]);
        Value::List(out)
    }

    /// Take the replies and go on; false at the end. `skip`: the hunt doesn't look into findings that are right.
    pub fn advance(&mut self, input: &Input, skip: bool) -> bool {
        let reply = input.replies.first().map(|r| &r.result);
        self.new.clear();
        self.ask = match self.ask {
            // Such as a chip that begins with a U-Boot environment, which says how all of the chip is divided.
            Ask::Begin if self.found.evidence.iter().any(|w| w == "whole") => Ask::Parse,
            Ask::Begin => Ask::Identify,
            Ask::Known => Ask::Parse,
            Ask::Identify if self.found.end == End::Open => {
                // An end that is not known could make a format that looks at it say no, so only a profile of the same plugin counts here: it says more, and reads the same.
                if let Some(ReplyResult::Value(Value::List(names))) = reply {
                    if let [Value::List(one)] = names.as_slice() {
                        let parser = one.first().and_then(text).filter(|p| *p == self.found.entry);
                        self.profile = parser.as_ref().and_then(|_| one.get(1).and_then(text));
                        self.parser = parser.filter(|_| self.profile.is_some());
                    }
                }
                Ask::Parse
            }
            Ask::Identify => {
                if let Some(ReplyResult::Value(Value::List(names))) = reply {
                    if let [Value::List(one)] = names.as_slice() {
                        self.parser = one.first().and_then(text);
                        self.profile = one.get(1).and_then(text);
                    }
                    let name = |v: &Value| if let Value::List(one) = v { one.get(1).and_then(text).or_else(|| one.first().and_then(text)) } else { None };
                    self.several = if names.len() > 1 { names.iter().take(16).filter_map(name).collect() } else { Vec::new() };
                }
                Ask::Parse
            }
            Ask::Parse => match reply {
                Some(ReplyResult::Child { consumed, .. }) => {
                    let f = &mut self.found;
                    self.skip = skip && f.end == End::Open;
                    self.all = *consumed == f.length && !f.evidence.iter().any(|w| ENDLESS.contains(&w.as_str()));
                    if f.end == End::Open && *consumed > 0 && *consumed < f.length {
                        // The parser says where it ends.
                        (f.length, f.end) = (*consumed, End::Claimed);
                        f.checked = f.length;
                    }
                    self.level = if f.end == End::Exact || f.confirmed { SURE } else { LIKELY };
                    Ask::Child
                }
                Some(ReplyResult::Error(e)) => {
                    self.skip = skip && self.found.end == End::Open;
                    self.error = Some(e.message.into());
                    // It stopped at a limit and not at a byte that is wrong.
                    if e.code == ErrorCode::Limit && !self.found.evidence.iter().any(|w| w == "damaged") {
                        (self.level, self.read) = (LIKELY, true);
                    }
                    Ask::Child
                }
                _ => Ask::Done,
            },
            Ask::Child => match reply {
                Some(ReplyResult::Value(Value::NodeRef { id, generation })) => {
                    self.node = Some(NodeRef { id: *id, generation: *generation });
                    self.after = Some(0);
                    if self.error.is_some() { Ask::Look } else { Ask::List }
                }
                _ => Ask::Done,
            },
            Ask::Look => {
                // Many parsers fail at the first foreign byte behind a file that is right.
                let some = match reply {
                    Some(ReplyResult::Deref(DerefResult::Item(DerefItem::Scalar(v)))) => *v != Value::Null,
                    Some(ReplyResult::Deref(DerefResult::Item(DerefItem::Array { len, value, .. } | DerefItem::Object { len, value, .. }))) => *len > 0 || *value != Value::Null,
                    _ => false,
                };
                // If the judge saw it break, too, a value that the parser gave before it failed says nothing more.
                if some && !self.found.evidence.iter().any(|w| w == "damaged") {
                    self.level = LIKELY;
                }
                Ask::List
            }
            Ask::List => {
                self.after = None;
                if let Some(ReplyResult::Contents { items, next, left }) = reply {
                    self.reached = items.iter().filter_map(|i| i.to).fold(self.reached, u64::max);
                    self.listed(input.span.source, items, *next, *left);
                    self.broken |= *left > 0 || items.iter().any(|i| i.error.is_some());
                    if self.after.is_none() {
                        self.settle(*left);
                    }
                    self.read |= *left > 0 || items.iter().any(|i| i.range.is_some());
                }
                // Bytes that begin like a stream by chance.
                if self.after.is_none() && !self.read && self.error.is_some() && self.found.end == End::Open {
                    self.level = WEAK;
                }
                self.more()
            }
            Ask::Contents => {
                self.open = self.open.saturating_sub(input.replies.len() as u64);
                // Those that the host had no room for.
                let refused = input.replies.iter().filter(|r| matches!(&r.result, ReplyResult::Error(e) if e.code == ErrorCode::Limit)).count() as u64;
                self.not_examined += refused;
                self.contents = self.contents.saturating_sub(refused);
                self.more()
            }
            Ask::Done => Ask::Done,
        };
        self.ask != Ask::Done
    }

    /// All contents are listed: what they say about an end that is open.
    fn settle(&mut self, left: u64) {
        let f = &mut self.found;
        if f.end != End::Open {
            return;
        }
        if self.error.is_none() && self.all && !self.broken {
            (f.end, f.confirmed, f.checked) = (End::Claimed, true, f.length);
            self.level = SURE;
        } else if self.error.is_some() && left == 0 && self.reached > f.start && self.reached - f.start <= f.length {
            if self.reached - f.start == f.length && !f.evidence.iter().any(|w| w == "cut") {
                f.evidence.push("cut".into());
            }
            (f.end, f.length) = (End::Claimed, self.reached - f.start);
            f.checked = f.length;
        }
    }

    /// After contents were listed, or some of them ended.
    fn more(&self) -> Ask {
        match self.after {
            _ if self.open > 0 => Ask::Contents,
            Some(_) => Ask::List,
            None => Ask::Done,
        }
    }

    fn listed(&mut self, source: u64, items: &[hunt::ContentItem], next: Option<u64>, left: u64) {
        let mut items = items;
        if let [hunt::ContentItem { kind: hunt::ContentKind::Rest, range: Some(r), .. }, others @ ..] = items {
            let f = &mut self.found;
            if f.end == End::Open && r.offset > f.start {
                (f.length, f.end) = (r.offset - f.start, End::Claimed);
                f.checked = f.length;
                // It read all of the format, and what it failed at is behind that.
                if self.error.is_some() && !f.evidence.iter().any(|w| w == DAMAGED) {
                    self.level = LIKELY;
                }
                items = others;
            }
        }
        let own = self.parser.as_deref().unwrap_or(&self.found.entry);
        let owned = |s: &&str| String::from(*s);
        // Behind the last entry that a parser could read before it failed, the hunt goes on by itself.
        let ends = self.error.is_some() && self.found.end == End::Open && self.reached > self.found.start && left == 0;
        let behind = |i: &&hunt::ContentItem| ends && i.kind == hunt::ContentKind::Gap && i.range.is_some_and(|r| r.offset >= self.reached);
        // An entry that is all of the format would be this finding again, and so on without an end.
        let whole = |r: &Range| (r.offset, r.length) == (self.found.start, self.found.length) && r.source == source;
        self.new = items
            .iter()
            .filter(|i| !behind(i))
            .map(|i| {
                let gap = i.kind != hunt::ContentKind::Entry;
                let about = About { gap, name: i.name.map(|n| n.bytes().to_vec()), at: i.at.clone(), occurrence: i.occurrence, formats: i.formats.iter().map(owned).collect(), error: i.error.as_ref().map(owned), own: own.into(), stage: Stage::Begin };
                Content { about, range: i.range.filter(|r| !whole(r)), same: i.same }
            })
            .collect();
        self.open = self.new.iter().filter(|c| c.range.is_some() && c.same.is_none()).count() as u64;
        let none = self.new.iter().filter(|c| c.range.is_none()).count() as u64;
        self.contents += self.new.len() as u64 - none;
        self.not_examined += none;
        self.after = next;
        if next.is_none() {
            self.not_examined += left;
        }
    }

    /// The format's name: that of the profile, or of the plugin.
    fn format(&self) -> &str {
        self.profile.as_deref().or(self.parser.as_deref()).unwrap_or(&self.found.entry)
    }

    pub fn output<'a>(&'a self, input: &Input) -> Output<'a> {
        if input.save {
            return Output { live: false, state: self.state(), ops: vec![], requests: vec![], status: Status::Again };
        }
        let span = Span { length: self.found.length, ..input.span };
        let requests = match self.ask {
            Ask::Identify => vec![Request::Identify { id: IDENTIFY, name: "", range: span }],
            Ask::Parse => {
                let fixed = self.profile.as_deref().map_or(FixedSource::Empty, FixedSource::Profile);
                let parser = self.parser.as_deref().unwrap_or(&self.found.entry);
                vec![Request::Child { id: PARSE, parser, fixed, init_state: Value::Null, span, required: true, want_value: true, kind: None }]
            }
            Ask::Child => vec![Request::ChildAt { id: CHILD, ordinal: 0 }],
            Ask::Look => self.node.map(|node| Request::Deref { id: LOOK, node, path: vec![], op: DerefOp::Value, load: false }).into_iter().collect(),
            Ask::List => self.node.zip(self.after).map(|(node, after)| Request::Contents { id: LIST, node, after, max: PAGE }).into_iter().collect(),
            Ask::Contents => self.new.iter().enumerate().filter_map(|(n, c)| c.request(CONTENT + n as u64)).collect(),
            Ask::Begin | Ask::Known | Ask::Done => vec![],
        };
        let mut ops: Vec<Op> = self.new.iter().enumerate().filter_map(|(n, c)| c.add(n as u64)).collect();
        if self.ask != Ask::Done {
            return Output { live: true, state: Value::Null, ops, requests, status: Status::Wait };
        }
        ops.push(Op::Set { node: NodeTarget::SelfNode, path: vec![], value: self.value() });
        Output { live: false, state: Value::Null, ops, requests, status: Status::Done(span.length) }
    }

    fn value(&self) -> Value<'_> {
        let f = &self.found;
        let int = |n: u64| Value::Int(n.into());
        let mut evidence: Vec<Value> = f.evidence.iter().map(|w| Value::Text(w)).collect();
        if !self.several.is_empty() {
            evidence.push(Value::Text("several-formats"));
        }
        let mut value = vec![
            (Value::Text("format"), Value::Text(self.format())),
            (Value::Text("confidence"), Value::Text(LEVELS[self.level])),
            (Value::Text("end"), Value::Text(f.end.name())),
            (Value::Text("checked"), int(f.checked)),
            (Value::Text("evidence"), Value::List(evidence)),
        ];
        if self.format() != f.entry {
            value.push((Value::Text("on"), Value::Text(&f.entry)));
        }
        for (name, word) in [("variant", &f.variant), ("error", &self.error)] {
            if let Some(w) = word {
                value.push((Value::Text(name), Value::Text(w)));
            }
        }
        if !self.several.is_empty() {
            value.push((Value::Text("also"), Value::List(self.several.iter().map(|s| Value::Text(s)).collect())));
        }
        if f.confirmed {
            value.push((Value::Text("confirmed"), Value::Bool(true)));
        }
        for (name, n) in [("parts", f.parts), ("skipped", if self.skip && !f.evidence.iter().any(|w| w == DAMAGED) && (f.end != End::Open || self.error.is_none() && !f.evidence.iter().any(|w| ENDLESS.contains(&w.as_str()))) { f.length } else { f.skipped }), ("contents", self.contents), ("not_examined", self.not_examined)] {
            if n > 0 {
                value.push((Value::Text(name), int(n)));
            }
        }
        Value::Map(value)
    }
}

impl Content {
    fn request(&self, id: u64) -> Option<Request<'_>> {
        let span = self.range.filter(|_| self.same.is_none())?;
        Some(Request::Child { id, parser: "hunt", fixed: FixedSource::Inherit, init_state: self.about.encode(), span, required: true, want_value: false, kind: Some("content") })
    }

    /// The node of one that is not looked at: nothing can be read, or it is there already.
    fn add(&self, local: u64) -> Option<Op<'_>> {
        let mut value = crate::named(&self.about);
        match (&self.range, &self.same) {
            (None, _) => value.push((Value::Text("not_examined"), Value::Bool(true))),
            (_, Some(s)) => value.push((Value::Text("same"), Value::List([s.source, s.offset, s.length].map(|n| Value::Int(n.into())).to_vec()))),
            _ => return None,
        }
        Some(Op::Add { local, parent: NodeTarget::SelfNode, kind: "content", span: self.range, value: Value::Map(value) })
    }
}
