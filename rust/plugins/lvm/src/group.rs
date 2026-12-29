//! What the root says, and where the bytes of a logical volume are.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::walk::{File, Stop, bad, unsupported};

use crate::text::{Node, Val};
use crate::volume::*;

const SECTOR: u64 = 512;
/// Logical volumes, and pieces of them, in a group.
const LOGICAL: usize = 4096;
const SEGMENTS: usize = 65536;
/// How deep a volume can be made of others, and the pieces of one answer.
const DEEP: usize = 8;
const MOST: usize = 4096;

const NONE: &str = "nothing in it says that it is a physical volume";
const OLD: &str = "a volume of LVM 1, which isn't read";
const SHORT: &str = "the volume is longer than what is here";
const MANY: &str = "more logical volumes, or pieces of them, than what is read";
const PIECES: &str = "its pieces don't lie side by side";
const PAST: &str = "a piece of it is behind the end of a physical volume";
const UNKNOWN: &str = "it is made of something that the group doesn't have";
const KINDS: &str = "it has pieces of a kind that isn't read";
const ROUND: &str = "it is made of itself, or of too many others";

/// Where a piece of a segment is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Where {
    /// Of a file, by its number.
    File(usize),
    /// Of a physical volume that isn't here, by its number among those.
    Missing(usize),
    /// Of another logical volume, by the number of its table.
    Table(usize),
}

/// Some extents of a logical volume in a row, in bytes.
#[derive(Clone, Debug, Default)]
struct Segment {
    start: u64,
    length: u64,
    kind: u64,
    /// The bytes of a stripe.
    stripe: u64,
    areas: Vec<(Where0, u64)>,
}

/// [`Where`] as numbers.
type Where0 = (u64, u64);

const STRIPED: u64 = 0;
const OTHER: u64 = 1;

impl Where {
    fn load((kind, n): Where0) -> Where {
        match kind {
            0 => Where::File(n as usize),
            1 => Where::Missing(n as usize),
            _ => Where::Table(n as usize),
        }
    }
    fn numbers(self) -> Where0 {
        match self {
            Where::File(n) => (0, n as u64),
            Where::Missing(n) => (1, n as u64),
            Where::Table(n) => (2, n as u64),
        }
    }
}

/// The segments of each logical volume that is needed for one.
type Tables = Vec<Vec<Segment>>;

fn save(t: &Tables) -> Vec<u64> {
    let mut out = vec![t.len() as u64];
    for segments in t {
        out.push(segments.len() as u64);
        for s in segments {
            out.extend([s.start, s.length, s.kind, s.stripe, s.areas.len() as u64]);
            out.extend(s.areas.iter().flat_map(|((k, n), at)| [*k, *n, *at]));
        }
    }
    out
}

fn load(numbers: &[u64]) -> Option<Tables> {
    let mut i = numbers.iter().copied();
    let mut next = || i.next();
    let mut out = Vec::new();
    for _ in 0..next()?.min(LOGICAL as u64) {
        let mut segments = Vec::new();
        for _ in 0..next()?.min(SEGMENTS as u64) {
            let mut s = Segment { start: next()?, length: next()?, kind: next()?, stripe: next()?, areas: Vec::new() };
            for _ in 0..next()? {
                s.areas.push(((next()?, next()?), next()?));
            }
            segments.push(s);
        }
        out.push(segments);
    }
    Some(out)
}

/// Where the byte `at` of a table is, and how many of the next ones, at most `most`, lie behind it.
fn find(tables: &Tables, table: usize, at: u64, most: u64, names: &[&str], deep: usize) -> (Src, u64) {
    let Some(segments) = tables.get(table).filter(|_| deep < DEEP) else { return (Src::Missing(ErrorCode::Malformed, ROUND.into()), most) };
    let i = segments.partition_point(|s| s.start <= at);
    let Some(s) = i.checked_sub(1).map(|i| &segments[i]).filter(|s| at - s.start < s.length) else {
        return (Src::Missing(ErrorCode::Malformed, PIECES.into()), segments.get(i).map_or(most, |s| (s.start - at).min(most)));
    };
    let inside = at - s.start;
    let mut run = (s.length - inside).min(most);
    if s.kind != STRIPED || s.areas.is_empty() {
        return (Src::Missing(ErrorCode::Unsupported, KINDS.into()), run);
    }
    let n = s.areas.len() as u64;
    let (area, inner) = if n == 1 {
        (0, inside)
    } else {
        run = run.min(s.stripe - inside % s.stripe);
        let stripe = inside / s.stripe;
        (stripe % n, stripe / n * s.stripe + inside % s.stripe)
    };
    let (what, base) = s.areas[area as usize];
    let to = base.saturating_add(inner);
    match Where::load(what) {
        Where::File(f) => (Src::File(f, to), run),
        Where::Missing(m) => (Src::Missing(ErrorCode::Truncated, format!("these bytes are on the volume {}, which is not here (--volumes gives it)", names.get(m).unwrap_or(&""))), run),
        Where::Table(t) => find(tables, t, to, run, names, deep + 1),
    }
}

/// Where these bytes are, in at most so many pieces.
fn places(tables: &Tables, from: u64, to: u64, names: &[&str], most: usize) -> Vec<Place> {
    let (mut out, mut at) = (Vec::new(), from);
    // Stripes that are missing side by side are one place, so the steps are counted as well.
    for _ in 0..16 * MOST {
        if at >= to || out.len() >= most {
            break;
        }
        let (from, length) = find(tables, 0, at, to - at, names, 0);
        add_place(&mut out, Place { length, from });
        at += length;
    }
    out
}

/// How many bytes are on which missing volumes.
fn missing(tables: &Tables, table: usize, parts: u64, deep: usize, out: &mut Vec<(usize, u64)>) {
    for s in tables.get(table).filter(|_| deep < DEEP).into_iter().flatten().filter(|s| s.kind == STRIPED) {
        let each = s.length / s.areas.len().max(1) as u64 / parts;
        for (what, _) in &s.areas {
            match Where::load(*what) {
                Where::Missing(m) => match out.iter_mut().find(|(n, _)| *n == m) {
                    Some((_, n)) => *n = n.saturating_add(each),
                    None => out.push((m, each)),
                },
                Where::Table(t) => missing(tables, t, parts, deep + 1, out),
                Where::File(_) => {}
            }
        }
    }
}

struct Physical {
    uuid: String,
    /// Where the first extent begins, and how many there are.
    start: u64,
    extents: u64,
    here: Where,
}

pub struct Lvm;

/// All that is known of the files: which volume each is, and its texts.
struct Volumes {
    volumes: Vec<Option<(Volume, Found)>>,
}

fn group_id(t: &Text) -> &[u8] {
    t.group().text("id")
}

impl Volumes {
    fn read(files: &[File]) -> Result<Self, Stop> {
        let mut volumes = Vec::new();
        for (i, f) in files.iter().enumerate() {
            volumes.push(match Volume::find(f)? {
                Some(v) => {
                    let t = texts(f, &v, i == 0)?;
                    Some((v, t))
                }
                None => None,
            });
        }
        Ok(Volumes { volumes })
    }
    /// Take out those that can't be used, and say why.
    fn sort_out(&mut self, l: &mut Layout) {
        let mut wrong = |text: String| l.said.push((ErrorCode::Malformed, text));
        let own = self.volumes[0].as_ref().map(|(v, t)| (v.uuid.clone(), t.text.as_ref().map(|t| group_id(t).to_vec()))).unwrap_or_default();
        let ids: Vec<Option<String>> = self.volumes.iter().map(|v| v.as_ref().map(|(v, _)| v.uuid.clone())).collect();
        for i in 1..ids.len() {
            let Some(id) = &ids[i] else {
                wrong(format!("number {i} of the volumes given isn't one"));
                continue;
            };
            if let Some(other) = ids.iter().enumerate().position(|(j, x)| j != i && x.as_ref() == Some(id)) {
                // Nobody knows which one of them has the right bytes.
                if other > i || other == 0 {
                    wrong(format!("the volume {id} is there twice: one is a copy, and has to be left out"));
                }
                self.volumes[i] = None;
            }
        }
        let knows = |t: &Text, id: &str| t.group().all("physical_volumes").iter().any(|p| p.text("id") == id.as_bytes());
        // Without a text of its own, the volume is in the group that knows it.
        let group = own.1.or_else(|| self.volumes.iter().flatten().filter_map(|(_, t)| t.text.as_ref()).find(|t| knows(t, &own.0)).map(|t| group_id(t).to_vec()));
        let known: Vec<bool> = self.volumes.iter().map(|v| v.as_ref().is_some_and(|(v, t)| match &t.text {
            Some(t) => Some(group_id(t)) == group.as_deref(),
            None => self.volumes.iter().flatten().filter_map(|(_, t)| t.text.as_ref()).any(|t| Some(group_id(t)) == group.as_deref() && knows(t, &v.uuid)),
        })).collect();
        for i in 1..self.volumes.len() {
            if let Some((v, _)) = self.volumes[i].as_ref().filter(|_| !known[i]) {
                wrong(format!("the volume {} is of another group", v.uuid));
                self.volumes[i] = None;
            }
        }
    }
    fn newest(&self) -> Option<&Text> {
        self.volumes.iter().flatten().filter_map(|(_, t)| t.text.as_ref()).reduce(|a, b| if b.seqno > a.seqno { b } else { a })
    }
}

/// The segments of a logical volume.
fn segments(lv: &Node, extent: u64, physical: &[(&[u8], Physical)], logical: &[Node]) -> (Vec<Segment>, Option<&'static str>) {
    let (mut out, mut fault, mut end) = (Vec::new(), None, 0);
    let mut nodes: Vec<&Node> = lv.nodes.iter().filter(|n| n.name.starts_with(b"segment")).collect();
    nodes.sort_by_key(|n| n.int("start_extent"));
    for n in nodes {
        let bytes = |key| n.int(key).and_then(|v| v.checked_mul(extent));
        let (Some(start), Some(length)) = (bytes("start_extent"), bytes("extent_count").filter(|n| *n > 0)) else {
            fault = fault.or(Some(PIECES));
            continue;
        };
        if start != end || start.checked_add(length).is_none_or(|e| e > i64::MAX as u64) {
            fault = fault.or(Some(PIECES));
            if start < end || start > i64::MAX as u64 - length.min(i64::MAX as u64) {
                continue;
            }
        }
        end = start + length;
        let mut s = Segment { start, length, kind: OTHER, ..Segment::default() };
        if n.text("type") == b"striped" {
            s.kind = STRIPED;
            s.stripe = n.int("stripe_size").unwrap_or(0).saturating_mul(SECTOR);
            let list = n.list("stripes");
            let count = list.len() / 2;
            // Each one has the same number of extents, in whole stripes.
            let each = length / count.max(1) as u64;
            let right = count > 0 && n.int("stripe_count") == Some(count as u64) && length % (extent * count as u64) == 0 && (count == 1 || s.stripe > 0 && each % s.stripe == 0);
            if !right {
                (s.kind, fault) = (OTHER, fault.or(Some(PIECES)));
            }
            for pair in list.chunks_exact(2).filter(|_| right) {
                let [Val::Text(name), Val::Int(from)] = pair else {
                    (s.kind, fault) = (OTHER, fault.or(Some(UNKNOWN)));
                    break;
                };
                let from = u64::try_from(*from).unwrap_or(u64::MAX);
                if let Some((_, p)) = physical.iter().find(|(n, _)| n == name) {
                    if from.checked_add(each / extent).is_none_or(|e| e > p.extents) {
                        (s.kind, fault) = (OTHER, fault.or(Some(PAST)));
                        break;
                    }
                    s.areas.push((p.here.numbers(), p.start.saturating_add(from * extent)));
                } else if let Some(i) = logical.iter().position(|l| l.name == *name) {
                    s.areas.push((Where::Table(i).numbers(), from.saturating_mul(extent)));
                } else {
                    (s.kind, fault) = (OTHER, fault.or(Some(UNKNOWN)));
                    break;
                }
            }
        }
        out.push(s);
    }
    (out, fault)
}

/// The table `first` and those that it is made of, numbered anew.
fn needed(all: &Tables, first: usize) -> Tables {
    let mut order = vec![first];
    let mut i = 0;
    while i < order.len() {
        for s in &all[order[i]] {
            for (what, _) in &s.areas {
                if let Where::Table(t) = Where::load(*what) && !order.contains(&t) {
                    order.push(t);
                }
            }
        }
        i += 1;
    }
    let mut out: Tables = order.iter().map(|i| all[*i].clone()).collect();
    for (what, _) in out.iter_mut().flatten().flat_map(|s| s.areas.iter_mut()) {
        if let Where::Table(t) = Where::load(*what) {
            *what = Where::Table(order.iter().position(|o| *o == t).unwrap_or(0)).numbers();
        }
    }
    out
}

/// Is a table made of itself?
fn deep(all: &Tables, table: usize, level: usize) -> bool {
    level >= DEEP || all[table].iter().flat_map(|s| &s.areas).any(|(what, _)| matches!(Where::load(*what), Where::Table(t) if deep(all, t, level + 1)))
}

fn kind(lv: &Node) -> Vec<u8> {
    let mut kinds: Vec<Vec<u8>> = Vec::new();
    for n in lv.nodes.iter().filter(|n| n.name.starts_with(b"segment")) {
        let k = if n.text("type") == b"striped" && n.int("stripe_count") == Some(1) { b"linear".to_vec() } else { n.text("type").to_vec() };
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    if kinds.len() == 1 { kinds.remove(0) } else { b"mixed".to_vec() }
}

fn texts_of(list: &[Val]) -> Vec<Vec<u8>> {
    list.iter().filter_map(|v| if let Val::Text(t) = v { Some(t.clone()) } else { None }).collect()
}

impl Table for Lvm {
    const ID: &'static str = "lvm";

    fn read_all(files: &[File]) -> Result<Layout, Stop> {
        let f = &files[0];
        if f.up_to(0, 4)? == FIRST {
            return unsupported(OLD);
        }
        let mut l = Layout::default();
        let mut all = Volumes::read(files)?;
        let Some((own, found)) = &all.volumes[0] else { return bad(NONE) };
        let (own, older) = (own.clone(), found.older.clone());
        l.root.extend([("uuid", Say::Text(own.uuid.clone().into_bytes())), ("size", Say::Int(own.size))]);
        if !own.right {
            l.errors.push((ErrorCode::Malformed, LABEL));
        }
        l.errors.extend(found.error);
        if own.size > f.end() && found.error.is_none_or(|(c, _)| c != ErrorCode::Truncated) {
            l.errors.push((ErrorCode::Truncated, SHORT));
        }
        all.sort_out(&mut l);
        // The label, and the header of the first metadata.
        let head = own.areas.first().map_or(own.start, |(at, _)| at.saturating_add(SECTOR).min(own.start)).max(4 * SECTOR);
        // Of a volume that ends in it, nothing else is known than that.
        if head <= f.end() || all.newest().is_some() {
            l.items.push(Item::area("table", (0, head)));
        }
        let Some(newest) = all.newest() else { return Ok(l) };
        let group = newest.group();
        let text = |b: &[u8]| Say::Text(b.to_vec());
        l.root.extend([("group", text(&group.name)), ("group_uuid", text(group.text("id"))), ("seqno", Say::Int(newest.seqno))]);
        let extent = group.int("extent_size").and_then(|n| n.checked_mul(SECTOR)).filter(|n| *n > 0 && *n <= 1 << 44);
        l.root.extend(extent.map(|n| ("extent_size", Say::Int(n))));
        for (v, t) in all.volumes.iter().flatten() {
            if let Some(t) = t.text.as_ref().filter(|t| t.seqno < newest.seqno) {
                l.said.push((ErrorCode::Malformed, format!("the metadata of the volume {} is older: {}, the newest is {}", v.uuid, t.seqno, newest.seqno)));
            }
        }
        // Which of its volumes are here.
        let (mut physical, mut lost) = (Vec::new(), Vec::new());
        for p in group.all("physical_volumes").iter().take(LOGICAL) {
            let uuid = String::from_utf8_lossy(p.text("id")).to_string();
            let here = match all.volumes.iter().position(|v| v.as_ref().is_some_and(|(v, _)| v.uuid == uuid)) {
                Some(i) => Where::File(i),
                None => {
                    lost.push(uuid.clone());
                    Where::Missing(lost.len() - 1)
                }
            };
            physical.push((&p.name[..], Physical { uuid, start: p.int("pe_start").unwrap_or(0).saturating_mul(SECTOR), extents: p.int("pe_count").unwrap_or(0), here }));
        }
        let ids = |v: &mut dyn Iterator<Item = &String>| Say::Texts(v.map(|s| s.clone().into_bytes()).collect());
        l.root.push(("volumes", ids(&mut physical.iter().map(|(_, p)| &p.uuid))));
        l.root.extend((!lost.is_empty()).then(|| ("missing", ids(&mut lost.iter()))));
        let history = older.iter().map(|t| {
            let mut m = vec![(b"seqno".to_vec(), Say::Int(t.seqno))];
            m.extend(t.all.int("creation_time").map(|n| (b"time".to_vec(), Say::Int(n))));
            m.extend((!t.all.text("description").is_empty()).then(|| (b"description".to_vec(), text(t.all.text("description")))));
            m.push((b"offset".to_vec(), Say::Int(t.at)));
            Say::Map(m)
        });
        let history: Vec<Say> = history.collect();
        l.root.extend((!history.is_empty()).then_some(("history", Say::All(history))));
        let logical = group.all("logical_volumes");
        let (Some(extent), true) = (extent, logical.len() <= LOGICAL && logical.iter().map(|v| v.nodes.len()).sum::<usize>() <= SEGMENTS) else {
            l.errors.push((ErrorCode::Limit, MANY));
            return Ok(l);
        };
        let (tables, mut faults): (Tables, Vec<_>) = logical.iter().map(|v| segments(v, extent, &physical, logical)).unzip();
        // Two pieces on the same extents.
        let mut used: Vec<(Where0, u64, u64, usize)> = Vec::new();
        for (i, t) in tables.iter().enumerate() {
            for s in t.iter().filter(|s| s.kind == STRIPED) {
                used.extend(s.areas.iter().filter(|(w, _)| w.0 < 2).map(|(w, at)| (*w, *at, s.length / s.areas.len() as u64, i)));
            }
        }
        used.sort_unstable();
        let mut end = ((9, 0), 0);
        for (w, at, n, i) in &used {
            if end.0 == *w && *at < end.1 {
                faults[*i] = faults[*i].or(Some(OVERLAPS));
            }
            end = (*w, if end.0 == *w { end.1.max(at + n) } else { at + n });
        }
        let names: Vec<&str> = lost.iter().map(String::as_str).collect();
        for (i, v) in logical.iter().enumerate() {
            let size = tables[i].last().map_or(0, |s| s.start + s.length);
            let round = deep(&tables, i, 0);
            let mine = if round { vec![Vec::new()] } else { needed(&tables, i) };
            let mut lacks = Vec::new();
            missing(&mine, 0, 1, 0, &mut lacks);
            let visible = v.has("status", b"VISIBLE");
            let mut value = vec![("index", Say::Int(i as u64 + 1)), ("name", Say::Text([&group.name[..], b"/", &v.name[..]].concat())), ("uuid", text(v.text("id"))), ("size", Say::Int(size)), ("type", Say::Text(kind(v)))];
            value.push(("complete", if lacks.is_empty() { Say::Yes } else { Say::No }));
            value.extend((!visible).then_some(("visible", Say::No)));
            value.extend(v.int("creation_time").map(|n| ("crtime", Say::Int(n))));
            value.extend((!v.list("tags").is_empty()).then(|| ("tags", Say::Texts(texts_of(v.list("tags"))))));
            let mut item = Item::part(value, None);
            if round || size == 0 {
                item.error(ErrorCode::Malformed, if round { ROUND } else { PIECES });
            } else if visible {
                // In one piece on this volume, it is a range of it.
                match &places(&mine, 0, size, &names, 2)[..] {
                    [Place { length, from: Src::File(0, at) }] if *length == size => item.at = Some((*at, size)),
                    _ => {
                        let mut params = vec![("tables", Say::Ints(save(&mine)))];
                        params.extend((!lost.is_empty()).then(|| ("lost", Say::Text(lost.join(" ").into_bytes()))));
                        item.made = Some(Made { length: size, name: "lvm", params });
                    }
                }
            }
            if let Some(m) = faults[i] {
                item.error(ErrorCode::Malformed, m);
            } else if mine.iter().flatten().any(|s| s.kind == OTHER) {
                item.error(ErrorCode::Unsupported, KINDS);
            }
            if !lacks.is_empty() {
                let bytes = lacks.iter().fold(0u64, |a, (_, n)| a.saturating_add(*n));
                let which: Vec<&str> = lacks.iter().map(|(m, _)| names[*m]).collect();
                let which = if let [one] = which[..] { format!("the volume {one}, which is") } else { format!("the volumes {}, which are", which.join(", ")) };
                item.said = Some((ErrorCode::Truncated, format!("{bytes} of {size} bytes are on {which} not here (--volumes gives {})", if lacks.len() == 1 { "it" } else { "them" })));
            }
            l.items.push(item);
        }
        // What no logical volume has, of the volume itself.
        if own.size <= f.end() {
            let mut at = head;
            let mut mine: Vec<(u64, u64)> = used.iter().filter(|(w, ..)| *w == Where::File(0).numbers()).map(|(_, from, n, _)| (*from, *n)).collect();
            for (from, n) in own.areas.iter().take(8).map(|(at, n)| (at.saturating_add(SECTOR), n.saturating_sub(SECTOR))) {
                if from.checked_add(n).is_some_and(|e| n > 0 && e <= f.end()) {
                    l.items.push(Item::area("metadata", (from, n)));
                    mine.push((from, n));
                }
            }
            mine.sort_unstable();
            for (from, n) in &mine {
                if *from > at {
                    l.items.push(Item::area("gap", (at, from - at)));
                }
                at = at.max(from.saturating_add(*n));
            }
            if f.end() > at {
                l.items.push(Item::area("gap", (at, f.end() - at)));
            }
        }
        Ok(l)
    }

    fn map(ask: &Ask, _: &[File]) -> Result<Vec<Place>, Stop> {
        let Some(tables) = load(ask.ints("tables")) else { return bad(PIECES) };
        let names: Vec<&str> = ask.text("lost").split(' ').collect();
        Ok(places(&tables, ask.offset, ask.size(), &names, MOST))
    }
}
