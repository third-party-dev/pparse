//! Which files belong together (spec/hunting.md, "Relating findings"): the profile `relate` parses a list that the host made of what is in a folder or in a
//! container, and makes a node for each group.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::{Decoder, Limits, Value};
use pparse_sdk::msg::*;

use crate::state::{all, number, text};

const PIECE: u64 = 1 << 20;
/// Nodes in one step.
const STEP: usize = 256;
const MAX_MEMBERS: usize = 1000;
const MAX_NAMES: usize = 100;

#[derive(Clone, Debug)]
struct Claim {
    anchor: String,
    members: Vec<(String, String)>,
    required: Vec<String>,
    by_name: bool,
    parts: Option<String>,
}

#[derive(Clone, Debug)]
struct File {
    path: Vec<u8>,
    formats: Vec<String>,
    names: Vec<(String, String)>,
    ids: Vec<Id>,
}

/// What a finding in a file says of itself and of the group that it is in.
#[derive(Clone, Debug)]
struct Id {
    format: String,
    id: String,
    group: String,
    age: u64,
    needs: Vec<String>,
    /// It is in a part of the file.
    inside: bool,
}

type Names = BTreeSet<(String, String)>;

#[derive(Clone, Debug, Default)]
struct Group {
    format: String,
    anchor: usize,
    by: Vec<&'static str>,
    members: BTreeSet<usize>,
    missing: Names,
    outside: Names,
    /// Missing parts that are not in `missing`, since there are too many.
    more: u64,
    /// What all of them have in common, if they say so themselves.
    group: Option<String>,
    /// Files with an id that another has, too.
    copies: BTreeSet<usize>,
}

/// A list that is being read, and then the groups that are left to say.
#[derive(Clone, Debug, Default)]
pub struct Relate {
    data: Vec<u8>,
    groups: Option<Vec<Group>>,
    said: usize,
}

fn list<'a, 'b>(v: &'b Value<'a>) -> Option<&'b [Value<'a>]> {
    if let Value::List(l) = v { Some(l) } else { None }
}

fn pair(v: &Value) -> Option<(String, String)> {
    match list(v)? {
        [a, b] => Some((text(a)?, text(b)?)),
        _ => None,
    }
}

fn id(v: &Value) -> Option<Id> {
    let [format, id, group, age, needs, Value::Bool(inside)] = list(v)? else { return None };
    Some(Id { format: text(format)?, id: text(id)?, group: text(group)?, age: number(age)?, needs: all(needs, text)?, inside: *inside })
}

fn claim(v: &Value) -> Option<Claim> {
    let [anchor, members, required, Value::Bool(by_name), parts] = list(v)? else { return None };
    Some(Claim { anchor: text(anchor)?, members: all(members, pair)?, required: all(required, text)?, by_name: *by_name, parts: text(parts) })
}

fn read(data: &[u8]) -> Option<(BTreeMap<String, Vec<Claim>>, Vec<File>)> {
    let (mut claims, mut files) = (BTreeMap::new(), Vec::new());
    let mut d = Decoder::new(data, Limits::DEFAULT).ok()?;
    while d.remaining() > 0 {
        let row = d.value().ok()?;
        match list(&row)? {
            [Value::Text("claims"), format, some] => _ = claims.insert(text(format)?, all(some, claim)?),
            [Value::Text("file"), path, formats, names, ids @ ..] => {
                let path = match path {
                    Value::Text(t) => t.as_bytes().to_vec(),
                    Value::Bytes(b) => b.to_vec(),
                    _ => return None,
                };
                let names = if *names == Value::Null { Vec::new() } else { all(names, pair)? };
                let ids = match ids {
                    [] => Vec::new(),
                    [ids] => all(ids, id)?,
                    _ => return None,
                };
                files.push(File { path, formats: all(formats, text)?, names, ids });
            }
            _ => return None,
        }
    }
    Some((claims, files))
}

/// Whether a name fits a pattern: `*` is any text without a `/`, `**` any text, `#` a digit.
fn fits(pattern: &[u8], name: &[u8]) -> bool {
    // The place behind the last wildcard, and where it began to stand for something: only that one has to be tried again, except that a `**`
    // before a `*` is, too, since a `*` ends at a `/`.
    let (mut p, mut n) = (0, 0);
    let mut one: Option<(usize, usize)> = None;
    let mut any: Option<(usize, usize)> = None;
    loop {
        if pattern[p..].starts_with(b"**") {
            p += 2;
            (any, one) = (Some((p, n)), None);
        } else if pattern.get(p) == Some(&b'*') {
            p += 1;
            one = Some((p, n));
        } else if n < name.len() && pattern.get(p).is_some_and(|c| if *c == b'#' { name[n].is_ascii_digit() } else { *c == name[n] }) {
            (p, n) = (p + 1, n + 1);
        } else if n == name.len() && p == pattern.len() {
            return true;
        } else if let Some((back, at)) = one.filter(|(_, at)| name.get(*at).is_some_and(|c| *c != b'/')) {
            (p, n) = (back, at + 1);
            one = Some((back, at + 1));
        } else if let Some((back, at)) = any.filter(|(_, at)| *at < name.len()) {
            (p, n) = (back, at + 1);
            (any, one) = (Some((back, at + 1)), None);
        } else {
            return false;
        }
    }
}

/// What the `*` of an anchor stands for in a name that fits it. An anchor has at most one.
fn stem<'n>(anchor: &str, name: &'n [u8]) -> Option<&'n [u8]> {
    match anchor.split_once('*') {
        Some((before, after)) => name.strip_prefix(before.as_bytes())?.strip_suffix(after.as_bytes()),
        None => (name == anchor.as_bytes()).then_some(&[]),
    }
}

/// The folder of a path, with the `/`, and the name in it.
fn split(path: &[u8]) -> (&[u8], &[u8]) {
    path.split_at(path.iter().rposition(|b| *b == b'/').map_or(0, |i| i + 1))
}

fn leads_out(name: &str) -> bool {
    name.starts_with('/') || name.contains('\\') || name.contains("://") || name.split('/').any(|s| s == "..")
}

/// The text before the first digits of a part's name, the number and the count.
fn part<'n>(pattern: &str, name: &'n [u8]) -> Option<(&'n [u8], u64, u64)> {
    let (at, n) = (name.len().checked_sub(pattern.len())?, pattern.len());
    let tail = &name[at..];
    let mut runs: Vec<Option<u64>> = Vec::new();
    for i in 0..n {
        let digit = pattern.as_bytes()[i] == b'#';
        if !digit {
            if tail[i] != pattern.as_bytes()[i] {
                return None;
            }
            continue;
        }
        if i == 0 || pattern.as_bytes()[i - 1] != b'#' {
            runs.push(Some(0));
        }
        let last = runs.last_mut()?;
        *last = last.and_then(|v| v.checked_mul(10)?.checked_add(u64::from((tail[i] as char).to_digit(10)?)));
    }
    match runs[..] {
        [Some(number), Some(count)] if number >= 1 && number <= count => Some((&name[..at], number, count)),
        _ => None,
    }
}

/// A part's name with another number.
fn numbered(pattern: &str, before: &[u8], number: u64, count: u64) -> String {
    let mut out = String::from_utf8_lossy(before).into_owned();
    let (mut rest, mut values) = (pattern, [number, count].into_iter());
    while let Some(at) = rest.find('#') {
        out.push_str(&rest[..at]);
        let digits = rest[at..].len() - rest[at..].trim_start_matches('#').len();
        out.push_str(&alloc::format!("{:0digits$}", values.next().unwrap_or(0)));
        rest = &rest[at + digits..];
    }
    out.push_str(rest);
    out
}

struct Lookup<'f> {
    files: &'f [File],
    /// Their numbers, by path.
    sorted: Vec<usize>,
}

impl Lookup<'_> {
    fn find(&self, path: &[u8]) -> Option<usize> {
        self.sorted.binary_search_by(|i| self.files[*i].path.as_slice().cmp(path)).ok().map(|at| self.sorted[at])
    }

    /// All files whose paths begin so.
    fn below(&self, start: &[u8]) -> impl Iterator<Item = usize> {
        let from = self.sorted.partition_point(|i| self.files[*i].path.as_slice() < start);
        self.sorted[from..].iter().copied().take_while(move |i| self.files[*i].path.starts_with(start))
    }
}

impl Group {
    fn named(&mut self, claims: &[Claim], f: &File, all: &Lookup) {
        let (folder, own) = split(&f.path);
        // Without its own name, nobody knows where its names begin.
        let fits = claims.iter().any(|c| !c.by_name && stem(&c.anchor, own).is_some());
        for (role, field) in &f.names {
            // The claims of a format say the same about a role, but for the anchor.
            let mut fitting = claims.iter().filter(|c| !c.by_name).flat_map(|c| c.members.iter().map(move |m| (c, m))).filter(|(_, (r, _))| r == role);
            let name = fitting.find_map(|(c, (_, pattern))| match pattern.starts_with("<stem>") {
                false => Some(field.clone()),
                true => Some([core::str::from_utf8(stem(&c.anchor, own)?).ok()?, field].concat()),
            });
            let Some(name) = name.filter(|_| !field.is_empty()) else { continue };
            if leads_out(&name) {
                self.outside.insert((role.clone(), name));
                continue;
            }
            let steps: Vec<&str> = name.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
            match all.find(&[folder, steps.join("/").as_bytes()].concat()) {
                Some(i) if i == self.anchor => continue,
                Some(i) => _ = self.members.insert(i),
                None if fits => _ = self.missing.insert((role.clone(), name)),
                None => {}
            }
        }
        if !(self.members.is_empty() && self.missing.is_empty() && self.outside.is_empty()) {
            self.by.push("names");
        }
    }

    fn fitting(&mut self, c: &Claim, f: &File, all: &Lookup) {
        let (folder, own) = split(&f.path);
        let Some(stem) = stem(&c.anchor, own) else { return };
        let mut some = false;
        for (role, pattern) in &c.members {
            let (stem, rest) = match pattern.strip_prefix("<stem>") {
                Some(rest) => (stem, rest.as_bytes()),
                None => (&[][..], pattern.as_bytes()),
            };
            let plain = rest.iter().position(|b| matches!(b, b'*' | b'#')).unwrap_or(rest.len());
            let start = [folder, stem, &rest[..plain]].concat();
            let mut found = false;
            let mut add = |i: usize| {
                if i != self.anchor {
                    self.members.insert(i);
                    found = true;
                }
            };
            if plain == rest.len() {
                all.find(&start).into_iter().for_each(&mut add);
            } else {
                all.below(&start).filter(|i| fits(&rest[plain..], &all.files[*i].path[start.len()..])).for_each(&mut add);
            }
            some |= found;
            if !found && c.required.contains(role) {
                self.missing.insert((role.clone(), String::from_utf8_lossy(&[stem, rest].concat()).into_owned()));
                some = true;
            }
        }
        if some && !self.by.contains(&"pattern") {
            self.by.push("pattern");
        }
    }

    fn value(&self) -> Value<'_> {
        let int = |n: usize| Value::Int(n as i128);
        fn names(n: &Names) -> Value<'_> {
            Value::List(n.iter().take(MAX_NAMES).map(|(r, n)| Value::List(vec![Value::Text(r), Value::Text(n)])).collect())
        }
        let mut out = vec![
            (Value::Text("format"), Value::Text(&self.format)),
            (Value::Text("anchor"), int(self.anchor)),
            (Value::Text("by"), Value::List(self.by.iter().map(|b| Value::Text(b)).collect())),
            (Value::Text("members"), Value::List(self.members.iter().take(MAX_MEMBERS).map(|i| int(*i)).collect())),
            (Value::Text("missing"), names(&self.missing)),
            (Value::Text("outside"), names(&self.outside)),
        ];
        let left = [self.members.len().saturating_sub(MAX_MEMBERS), self.missing.len().saturating_sub(MAX_NAMES) + self.more as usize, self.outside.len().saturating_sub(MAX_NAMES)];
        if let Some(g) = &self.group {
            out.push((Value::Text("group"), Value::Text(g)));
        }
        if !self.copies.is_empty() {
            out.push((Value::Text("copies"), Value::List(self.copies.iter().take(MAX_MEMBERS).map(|i| int(*i)).collect())));
        }
        let copies = self.copies.len().saturating_sub(MAX_MEMBERS);
        if left != [0; 3] || copies > 0 {
            let copies = Some(("copies", copies)).filter(|(_, n)| *n > 0);
            let left = ["members", "missing", "outside"].into_iter().zip(left).chain(copies).map(|(k, n)| (Value::Text(k), int(n))).collect();
            out.push((Value::Text("left"), Value::Map(left)));
        }
        Value::Map(out)
    }
}

/// The groups of what says itself where it belongs.
fn by_id(files: &[File]) -> Vec<Group> {
    let mut all: BTreeMap<(&str, &str), Vec<(usize, &Id)>> = BTreeMap::new();
    for (i, f) in files.iter().enumerate() {
        for id in &f.ids {
            all.entry((&id.format, &id.group)).or_default().push((i, id));
        }
    }
    let mut out = Vec::new();
    for ((format, group), ids) in all {
        let mut there: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, id) in &ids {
            *there.entry(&id.id).or_default() += 1;
        }
        let once = |id: &Id| there.get(id.id.as_str()) == Some(&1);
        let mut g = Group { format: format.into(), group: Some(group.into()), by: vec!["id"], ..Group::default() };
        g.copies = ids.iter().filter(|(_, id)| !once(id)).map(|(i, _)| *i).collect();
        g.members = ids.iter().filter(|(_, id)| once(id)).map(|(i, _)| *i).collect();
        let Some(first) = g.members.pop_first().or_else(|| g.copies.first().copied()) else { continue };
        g.anchor = first;
        let mut newest = &ids[0].1;
        for (_, id) in &ids {
            if id.age > newest.age {
                newest = id;
            }
        }
        let gone: BTreeSet<&str> = newest.needs.iter().map(String::as_str).filter(|n| !there.contains_key(n)).collect();
        g.missing = gone.iter().take(MAX_NAMES).map(|n| (String::from("id"), String::from(*n))).collect();
        g.more = gone.len().saturating_sub(MAX_NAMES) as u64;
        // The parts of a disk have a list of their own.
        let one = ids.iter().all(|(i, id)| *i == first && id.inside);
        if !one && !(g.members.is_empty() && g.missing.is_empty() && g.copies.is_empty()) {
            out.push(g);
        }
    }
    out
}

fn groups(claims: &BTreeMap<String, Vec<Claim>>, files: &[File]) -> Vec<Group> {
    let mut sorted: Vec<usize> = (0..files.len()).collect();
    sorted.sort_by(|a, b| files[*a].path.cmp(&files[*b].path));
    let all = Lookup { files, sorted };
    // (format, pattern, what is before the number, how many) of the parts, each with its files by number.
    let mut rows: BTreeMap<(&str, &str, &[u8], u64), BTreeMap<u64, usize>> = BTreeMap::new();
    let mut out: BTreeMap<(usize, &str), Group> = BTreeMap::new();
    for (i, f) in files.iter().enumerate() {
        for format in &f.formats {
            let Some(claims) = claims.get(format) else { continue };
            let mut g = Group { format: format.clone(), anchor: i, ..Group::default() };
            g.named(claims, f, &all);
            claims.iter().filter(|c| c.by_name).for_each(|c| g.fitting(c, f, &all));
            if !g.by.is_empty() {
                out.insert((i, format), g);
            }
            for pattern in claims.iter().filter_map(|c| c.parts.as_deref()) {
                if let Some((before, number, count)) = part(pattern, &f.path) {
                    rows.entry((format, pattern, before, count)).or_default().insert(number, i);
                }
            }
        }
    }
    for ((format, pattern, before, count), there) in rows {
        let Some(first) = there.values().next().copied().filter(|_| count > 1) else { continue };
        let g = out.entry((first, format)).or_insert_with(|| Group { format: format.into(), anchor: first, ..Group::default() });
        g.by.push("parts");
        g.members.extend(there.values().filter(|i| **i != first));
        let name = split(before).1;
        let gone = (1..=count).filter(|n| !there.contains_key(n)).take(MAX_NAMES).map(|n| (String::from("part"), numbered(pattern, name, n, count)));
        let before = g.missing.len();
        g.missing.extend(gone);
        g.more += count - there.len() as u64 - (g.missing.len() - before) as u64;
    }
    let mut out: Vec<Group> = out.into_values().chain(by_id(files)).collect();
    out.sort_by(|a, b| (a.anchor, &a.format, &a.group).cmp(&(b.anchor, &b.format, &b.group)));
    out
}

impl Relate {
    /// The state is how many groups have been said; `null` is a list that has not begun.
    pub fn decode(state: &Value) -> Option<Relate> {
        let said = if *state == Value::Null { 0 } else { usize::try_from(number(state)?).ok()? };
        Some(Relate { said, ..Relate::default() })
    }

    pub fn done(&self) -> bool {
        self.groups.as_ref().is_some_and(|g| self.said >= g.len())
    }

    /// Take the next piece of the list, or say the next groups.
    pub fn step<'a>(&'a mut self, input: &Input) -> Output<'a> {
        let span = input.span;
        let out = |live, ops, requests, status| Output { live, state: Value::Null, ops, requests, status };
        if input.save {
            return Output { state: Value::Int(self.said as i128), ..out(false, vec![], vec![], Status::Again) };
        }
        if self.groups.is_none() {
            for w in &input.windows {
                self.data.extend_from_slice(w.data);
            }
            let at = self.data.len() as u64;
            if at < span.length {
                let range = Range { source: span.source, offset: span.offset + at, length: PIECE.min(span.length - at) };
                return out(true, vec![], vec![Request::Bytes { id: at + 1, ranges: vec![range] }], Status::Wait);
            }
            let Some((claims, files)) = read(&core::mem::take(&mut self.data)) else {
                self.groups = Some(Vec::new());
                return out(false, vec![], vec![], Status::Failed(StepError { code: ErrorCode::Malformed, message: "not a list of findings" }));
            };
            self.groups = Some(groups(&claims, &files));
        }
        let groups = self.groups.get_or_insert_default();
        let from = self.said.min(groups.len());
        let to = (from + STEP).min(groups.len());
        self.said = to;
        let ops = groups[from..to].iter().enumerate().map(|(n, g)| Op::Add { local: n as u64, parent: NodeTarget::SelfNode, kind: "group", span: None, value: g.value() }).collect();
        if to == groups.len() { out(false, ops, vec![], Status::Done(span.length)) } else { out(true, ops, vec![], Status::Again) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        for (pattern, name, yes) in [
            ("*.bin", "a.bin", true), ("*.bin", "a/b.bin", false), ("**", "a/b", true), ("c/**", "c/0/1", true), ("c/**", "d/c/0", false),
            ("#**", "0.0", true), ("#**", "10/2", true), ("#**", "x0", false), ("**/a*b", "x/a/b/a1b", true), ("**/a*b", "x/a/b/a1/b", false),
            ("*a*", "bab", true), ("*a*", "b/ab", false), ("", "", true), ("", "a", false), ("*", "", true), ("##.#", "12.3", true), ("##.#", "1.3", false),
        ] {
            assert_eq!(fits(pattern.as_bytes(), name.as_bytes()), yes, "{pattern} {name}");
        }
    }

    #[test]
    fn a_hostile_pattern_ends() {
        let name = [b"a".repeat(60_000), b"b".to_vec()].concat();
        assert!(!fits(b"**a*a**a*a**c", &name));
    }

    #[test]
    fn parts() {
        let p = "-#####-of-#####.gguf";
        assert_eq!(part(p, b"d/m-00002-of-00003.gguf"), Some((&b"d/m"[..], 2, 3)));
        for bad in ["m-00004-of-00003.gguf", "m-00000-of-00003.gguf", "m-0002-of-00003.gguf", "m-0000x-of-00003.gguf", "x"] {
            assert_eq!(part(p, bad.as_bytes()), None, "{bad}");
        }
        assert_eq!(numbered(p, b"m", 3, 12), "m-00003-of-00012.gguf");
    }
}
