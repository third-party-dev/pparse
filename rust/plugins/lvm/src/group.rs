//! What the root says, and where the bytes of a logical volume are.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::walk::{File, Stop, bad, unsupported};

use crate::map::*;
use crate::text::{Node, Val};
use crate::thin;
use crate::volume::*;

const NONE: &str = "nothing in it says that it is a physical volume";
const OLD: &str = "a volume of LVM 1, which isn't read";
const SHORT: &str = "the volume is longer than what is here";
const MANY: &str = "more logical volumes, or pieces of them, than what is read";
const PAST: &str = "a piece of it is behind the end of a physical volume";
const UNKNOWN: &str = "it is made of something that the group doesn't have";

const NO_BYTES: &str = "it is an old kind of cache, or one whose data isn't in the volume behind it";
const SHAPE: &str = "the RAID was given another shape, which isn't read";
const MERGED: &str = "a snapshot is being merged into it, which isn't read";
/// The disks of a RAID, as LVM has them.
const DISKS: usize = 64;
/// Superblocks and tables that are looked at.
const HEADS: usize = 4096;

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

/// What the names in a segment stand for.
struct Names<'a> {
    physical: &'a [(&'a [u8], Physical)],
    logical: &'a BTreeMap<&'a [u8], usize>,
}

impl Names<'_> {
    fn table(&self, name: &[u8]) -> Result<Area, &'static str> {
        self.logical.get(name).map(|i| (Where::Table(*i).numbers(), 0)).ok_or(UNKNOWN)
    }
    /// `count` extents from the number `from` on.
    fn area(&self, name: &Val, from: &Val, count: u64, extent: u64) -> Result<Area, &'static str> {
        let (Val::Text(name), Val::Int(from)) = (name, from) else { return Err(UNKNOWN) };
        let from = u64::try_from(*from).unwrap_or(u64::MAX);
        match self.physical.iter().find(|(n, _)| n == name) {
            Some((_, p)) if from.checked_add(count).is_none_or(|e| e > p.extents) => Err(PAST),
            Some((_, p)) => Ok((p.here.numbers(), p.start.saturating_add(from * extent))),
            None => Ok((self.table(name)?.0, from.saturating_mul(extent))),
        }
    }
}

/// What kind a segment is, without what LVM adds to the word.
fn word(n: &Node) -> &[u8] {
    n.text("type").split(|c| *c == b'+').next().unwrap_or(&[])
}

/// Fill in what a segment is made of. Of RAID also where the superblocks are.
fn fill(n: &Node, extent: u64, names: &Names, s: &mut Segment, metas: &mut Vec<Area>) -> Result<(), &'static str> {
    let sectors = |key| n.int(key).unwrap_or(0).saturating_mul(SECTOR);
    let table = |key| names.table(n.text(key));
    match word(n) {
        b"striped" => {
            s.stripe = sectors("stripe_size");
            let list = n.list("stripes");
            let count = (list.len() / 2) as u64;
            // Each one has the same number of extents, in whole stripes.
            let each = s.length / count.max(1);
            if count == 0 || n.int("stripe_count") != Some(count) || s.length % (extent * count) != 0 || count > 1 && (s.stripe == 0 || each % s.stripe != 0) {
                return Err(PIECES);
            }
            for pair in list.chunks_exact(2) {
                s.areas.push(names.area(&pair[0], &pair[1], each / extent, extent)?);
            }
            s.kind = STRIPED;
        }
        b"mirror" => {
            for pair in n.list("mirrors").chunks_exact(2) {
                s.areas.push(names.area(&pair[0], &pair[1], s.length / extent, extent)?);
            }
            s.kind = MIRROR;
        }
        b"error" => s.kind = ERROR,
        b"zero" => s.kind = ZERO,
        b"thin-pool" | b"cache-pool" => s.kind = POOL,
        b"thin" => {
            s.kind = THIN;
            s.areas.push(table("thin_pool")?);
            s.more = n.int("device_id").unwrap_or(0);
            if !n.text("external_origin").is_empty() {
                s.areas.push(table("external_origin")?);
            }
        }
        b"cache" | b"writecache" => {
            s.kind = STRIPED;
            s.areas.push(table("origin")?);
        }
        b"integrity" => {
            // Otherwise the checksums are between the data.
            if n.text("meta_dev").is_empty() {
                return Err(NO_BYTES);
            }
            s.kind = STRIPED;
            s.areas.push(table("origin")?);
        }
        raid => {
            let level = layout(raid);
            if level.is_none() && !matches!(raid, b"raid0" | b"raid0_meta" | b"raid1" | b"raid10" | b"raid10_near") {
                return Ok(());
            }
            if n.int("reshape_count").unwrap_or(0) > 0 || n.int("data_offset").unwrap_or(0) > 0 {
                return Err(SHAPE);
            }
            let list = [n.list("raids"), n.list("raid0_lvs")].concat();
            let count = n.int("device_count").or(n.int("stripe_count")).unwrap_or(0) as usize;
            // With or without superblocks.
            let each = if count > 0 && count <= DISKS { list.len() / count } else { 0 };
            if !matches!(each, 1 | 2) || list.len() != each * count {
                return Err(PIECES);
            }
            for (i, name) in list.iter().enumerate() {
                let Val::Text(name) = name else { return Err(UNKNOWN) };
                let to = if each == 2 && i % 2 == 0 { &mut *metas } else { &mut s.areas };
                to.push(names.table(name)?);
            }
            s.stripe = sectors("stripe_size");
            s.kind = match (raid, level) {
                (b"raid1", _) => {
                    s.stripe = 0;
                    MIRROR
                }
                (_, Some(level)) => {
                    s.more = level;
                    PARITY
                }
                (b"raid10" | b"raid10_near", _) => {
                    s.more = n.int("data_copies").unwrap_or(2);
                    TEN
                }
                _ => STRIPED,
            };
            let least = match s.kind {
                PARITY => with_data(s.more, count as u64) > 0,
                TEN => (1..=count as u64).contains(&s.more),
                _ => true,
            };
            if !least || s.kind != MIRROR && s.stripe == 0 {
                return Err(PIECES);
            }
        }
    }
    Ok(())
}

type Metas = Vec<(usize, Vec<Area>)>;

/// The segments of a logical volume, and for RAID the superblocks of each.
fn segments(lv: &Node, extent: u64, names: &Names) -> (Vec<Segment>, Metas, Option<&'static str>) {
    let (mut out, mut all, mut fault, mut end) = (Vec::new(), Vec::new(), None, 0);
    let mut nodes: Vec<&Node> = parts(lv).collect();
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
        let mut metas = Vec::new();
        if let Err(m) = fill(n, extent, names, &mut s, &mut metas) {
            fault = fault.or(Some(m));
            s = Segment { start, length, kind: OTHER, ..Segment::default() };
        } else if !metas.is_empty() {
            all.push((out.len(), metas));
        }
        out.push(s);
    }
    (out, all, fault)
}

fn parts(lv: &Node) -> impl Iterator<Item = &Node> {
    lv.nodes.iter().filter(|n| n.name.starts_with(b"segment"))
}

/// The table that belongs to a snapshot: LVM has a volume of its own for what ties the two together, which nobody sees.
fn tied(lv: &Node) -> Option<&Node> {
    parts(lv).find(|n| word(n) == b"snapshot")
}

/// The tables of all logical volumes of a group.
struct Group<'a> {
    tables: Tables,
    faults: Vec<Option<(ErrorCode, String)>>,
    metas: Vec<Metas>,
    logical: BTreeMap<&'a [u8], usize>,
}

impl<'a> Group<'a> {
    fn new(logical: &'a [Node], extent: u64, physical: &[(&[u8], Physical)]) -> Self {
        let mut by_name = BTreeMap::new();
        for (i, l) in logical.iter().enumerate() {
            by_name.entry(&l.name[..]).or_insert(i);
        }
        let mut out = Group { tables: Vec::new(), faults: Vec::new(), metas: Vec::new(), logical: by_name };
        for v in logical {
            let (table, metas, fault) = segments(v, extent, &Names { physical, logical: &out.logical });
            out.tables.push(table);
            out.metas.push(metas);
            out.faults.push(fault.map(|m| (ErrorCode::Malformed, m.into())));
        }
        // A thin volume is made of the two volumes of its pool.
        for i in 0..logical.len() {
            for (s, n) in out.tables[i].iter_mut().filter(|s| s.kind == THIN).zip(parts(&logical[i])) {
                let pool = out.logical.get(n.text("thin_pool")).and_then(|p| parts(&logical[*p]).find(|n| word(n) == b"thin-pool"));
                let two = pool.map(|p| [p.text("metadata"), p.text("pool")].map(|n| out.logical.get(n)));
                match (pool, two) {
                    (Some(p), Some([Some(tables), Some(data)])) => {
                        s.areas[0] = (Where::Table(*tables).numbers(), 0);
                        s.areas.insert(1, (Where::Table(*data).numbers(), 0));
                        s.stripe = p.int("chunk_size").unwrap_or(0).saturating_mul(SECTOR);
                    }
                    _ => {
                        *s = Segment { start: s.start, length: s.length, kind: OTHER, ..Segment::default() };
                        out.faults[i].get_or_insert((ErrorCode::Malformed, UNKNOWN.into()));
                    }
                }
            }
        }
        out
    }

    /// The table of a snapshot, in place of that of its store, if the store is one.
    fn snapshots(&mut self, logical: &[Node]) -> BTreeMap<usize, (usize, Vec<u8>)> {
        let mut out = BTreeMap::new();
        for lv in logical {
            let Some(n) = tied(lv) else { continue };
            let origin = self.logical.get(n.text("origin")).copied();
            if !n.text("merging_store").is_empty() {
                if let Some(o) = origin {
                    self.faults[o].get_or_insert((ErrorCode::Unsupported, MERGED.into()));
                }
                continue;
            }
            let (Some(o), Some(store)) = (origin, self.logical.get(n.text("cow_store")).copied()) else { continue };
            let length = self.tables[o].last().map_or(0, |s| s.start + s.length);
            let stripe = n.int("chunk_size").unwrap_or(0).saturating_mul(SECTOR);
            let areas = [o, store].map(|t| (Where::Table(t).numbers(), 0)).to_vec();
            out.insert(store, (self.tables.len(), n.text("origin").to_vec()));
            self.tables.push(vec![Segment { length, kind: if stripe > 0 { SNAPSHOT } else { OTHER }, stripe, areas, ..Segment::default() }]);
            self.faults.push(None);
            self.metas.push(Vec::new());
        }
        out
    }

    /// Read what the disks themselves say of RAID, thin volumes and snapshots, and give what each table lacks.
    fn settle(&mut self, names: &[&str], files: &[File]) -> Result<Vec<Option<Lacks>>, Stop> {
        let (mut wait, mut left, mut looks) = (None, HEADS, LOOKED);
        let (faults, metas) = (&mut self.faults, &self.metas);
        let lacks = in_order(&mut self.tables, |tables, t| {
            for i in 0..tables[t].len() {
                let s = tables[t][i].clone();
                let map = Map::new(tables, names, files);
                map.left.set(looks);
                let metas = metas[t].iter().find(|(n, _)| *n == i).map(|(_, m)| m);
                let heads = metas.map_or(usize::from(matches!(s.kind, THIN | SNAPSHOT)), Vec::len);
                if heads == 0 {
                    continue;
                }
                if heads > left {
                    faults[t].get_or_insert((ErrorCode::Limit, MANY.into()));
                    tables[t][i].kind = OTHER;
                    continue;
                }
                left -= heads;
                let said = match (metas, s.kind) {
                    (Some(m), _) => thin::up_to_date(&map, m).map(|until| Segment { until, ..s.clone() }),
                    (_, THIN) => thin::device(&map, s.areas[0], s.more, s.stripe).map(|more| Segment { more, ..s.clone() }),
                    _ => thin::lists(&map, s.areas[1], s.stripe).map(|more| Segment { more, ..s.clone() }),
                };
                looks = map.left.get();
                match said {
                    Ok(s) => tables[t][i] = s,
                    Err(No::Wait(w)) => wait = Some(w),
                    // If the tables are on a volume that isn't here, the entry says that by itself. Nobody knows how many lists a snapshot has, so its bytes are missing, and not those of its origin.
                    Err(No::Is(Src::Missing(ErrorCode::Truncated, _))) => {
                        if s.kind == SNAPSHOT {
                            tables[t][i].more = u64::MAX;
                        }
                    }
                    Err(No::Is(Src::Missing(code, m))) => {
                        tables[t][i].kind = BROKEN;
                        faults[t].get_or_insert((code, m));
                    }
                    Err(No::Is(_)) => {}
                }
            }
        });
        wait.map_or(Ok(lacks), Err)
    }
}

fn kind(lv: &Node) -> Vec<u8> {
    let mut kinds: Vec<Vec<u8>> = Vec::new();
    for n in parts(lv) {
        let k = if word(n) == b"striped" && n.int("stripe_count") == Some(1) { b"linear".to_vec() } else { word(n).to_vec() };
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    if kinds.len() == 1 { kinds.remove(0) } else { b"mixed".to_vec() }
}

/// Can a cache have newer blocks than the volume behind it?
fn stale(logical: &[Node], lv: &Node) -> bool {
    parts(lv).any(|n| match word(n) {
        b"writecache" => true,
        b"cache" => {
            // The mode is in the segment, or in that of the pool.
            let pool = logical.iter().find(|l| l.name == n.text("cache_pool")).and_then(|p| parts(p).next());
            let mode = [Some(n), pool].into_iter().flatten().map(|n| n.text("cache_mode")).find(|m| !m.is_empty());
            !matches!(mode, Some(b"writethrough" | b"passthrough"))
        }
        _ => false,
    })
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
        let names: Vec<&str> = lost.iter().map(String::as_str).collect();
        let mut made = Group::new(logical, extent, &physical);
        let snapshots = made.snapshots(logical);
        let lacks = made.settle(&names, files)?;
        let (tables, mut faults) = (made.tables, made.faults);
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
                faults[*i].get_or_insert((ErrorCode::Malformed, OVERLAPS.into()));
            }
            end = (*w, if end.0 == *w { end.1.max(at + n) } else { at + n });
        }
        let mut needed = Needed::new(tables.len());
        let mut index = 0;
        for (i, v) in logical.iter().enumerate().filter(|(_, v)| tied(v).is_none()) {
            index += 1;
            let snapshot = snapshots.get(&i);
            let t = snapshot.map_or(i, |(t, _)| *t);
            let size = tables[t].last().map_or(0, |s| s.start + s.length);
            let visible = snapshot.is_some() || v.has("status", b"VISIBLE");
            let full = |name: &[u8]| Say::Text([&group.name[..], b"/", name].concat());
            let mut value = vec![("index", Say::Int(index)), ("name", full(&v.name)), ("uuid", text(v.text("id"))), ("size", Say::Int(size)), ("type", if snapshot.is_some() { Say::Word("snapshot") } else { Say::Text(kind(v)) })];
            let whole = lacks[t].as_ref().is_some_and(Vec::is_empty);
            value.push(("complete", if whole { Say::Yes } else { Say::No }));
            value.extend((!visible).then_some(("visible", Say::No)));
            let first = parts(v).next();
            let named = |key| first.map(|n| n.text(key)).filter(|t| !t.is_empty());
            let is_thin = tables[i].iter().any(|s| s.kind == THIN) || first.is_some_and(|n| word(n) == b"thin");
            value.extend(named("thin_pool").map(|p| ("pool", full(p))));
            value.extend(snapshot.map(|(_, o)| &o[..]).or(if is_thin { named("origin").or(named("external_origin")) } else { None }).map(|o| ("origin", full(o))));
            value.extend(stale(logical, v).then_some(("stale", Say::Yes)));
            value.extend(v.int("creation_time").map(|n| ("crtime", Say::Int(n))));
            value.extend((!v.list("tags").is_empty()).then(|| ("tags", Say::Texts(texts_of(v.list("tags"))))));
            let mut item = Item::part(value, None);
            let pool = tables[t].iter().any(|s| s.kind == POOL);
            let mine = if lacks[t].is_none() || size == 0 { None } else { Some(needed.of(&tables, t)) };
            match &mine {
                None if lacks[t].is_none() => item.error(ErrorCode::Malformed, ROUND),
                None => item.error = faults[t].is_none().then_some((ErrorCode::Malformed, PIECES)),
                Some(None) => item.error(ErrorCode::Limit, WIDEST),
                Some(Some(mine)) if visible && !pool => {
                    // In one piece on this volume, it is a range of it. Others can need to read before anybody knows where they are.
                    let plain = mine.iter().flatten().all(|s| s.kind == STRIPED);
                    let one = if plain { Map::new(mine, &names, files).places(0, size, 2)? } else { Vec::new() };
                    match &one[..] {
                        [Place { length, from: Src::File(0, at) }] if *length == size => item.at = Some((*at, size)),
                        _ => {
                            let mut params = vec![("tables", Say::Ints(save(mine)))];
                            params.extend((!lost.is_empty()).then(|| ("lost", Say::Text(lost.join(" ").into_bytes()))));
                            item.made = Some(Made { length: size, name: "lvm", params });
                        }
                    }
                }
                Some(Some(_)) => {}
            }
            // The first of the errors of what it is made of.
            let fault = faults[t].take();
            if let Some(Some(mine)) = &mine
                && fault.is_none()
            {
                if mine.iter().flatten().any(|s| s.kind == OTHER) {
                    item.error(ErrorCode::Unsupported, KINDS);
                } else if mine.iter().flatten().any(|s| s.kind == BROKEN) {
                    item.error(ErrorCode::Malformed, LOST);
                }
            }
            let (old, lacks): (Lacks, Lacks) = lacks[t].iter().flatten().partition(|(m, _)| *m == STALE);
            item.said.extend(old.iter().map(|(_, n)| (ErrorCode::Truncated, format!("{n} of {size} bytes are only on a part of the RAID that was out of date"))));
            if !lacks.is_empty() {
                let bytes = lacks.iter().fold(0u64, |a, (_, n)| a.saturating_add(*n));
                let some = if bytes == 0 { String::from("some of its") } else { format!("{bytes} of {size}") };
                let which: Vec<&str> = lacks.iter().map(|(m, _)| names[*m]).collect();
                let which = if let [one] = which[..] { format!("the volume {one}, which is") } else { format!("the volumes {}, which are", which.join(", ")) };
                item.said.push((ErrorCode::Truncated, format!("{some} bytes are on {which} not here (--volumes gives {})", if lacks.len() == 1 { "it" } else { "them" })));
            }
            item.said.extend(fault);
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

    fn map(ask: &Ask, files: &[File]) -> Result<Vec<Place>, Stop> {
        let Some(tables) = load(ask.ints("tables")) else { return bad(PIECES) };
        let names: Vec<&str> = ask.text("lost").split(' ').collect();
        Map::new(&tables, &names, files).places(ask.offset, ask.size(), MOST)
    }
}
