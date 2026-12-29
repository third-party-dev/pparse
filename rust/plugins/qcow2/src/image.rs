//! What the root says, and where the bytes of the disk are.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::walk::{File, Stop};

use crate::head::*;

/// Images one under another.
const LAYERS: usize = 16;
/// Entries of the second level that one question looks at, and of the first one.
const ENTRIES: u64 = 4096;
const FIRST: u64 = 512;
/// Of one question.
const MOST: usize = 4096;
/// Snapshots that were cut off and are named all the same.
const LOST: u64 = 256;
/// Numbers of a layer in the params.
const NUMBERS: usize = 9;

const ENCRYPTED: &str = "the disk is encrypted";
const CORRUPTED: &str = "the image is marked as corrupt: whoever wrote it found something wrong";
const DEEP: &str = "more images under one another than what is read";

/// A layer of the disk: what the image says itself, or an image under it.
#[derive(Clone, Copy, Debug, Default)]
struct Layer {
    /// The number of its file, and that with the bytes of its clusters.
    file: u64,
    data: u64,
    /// 0 for a disk as it is.
    version: u64,
    size: u64,
    cluster_bits: u64,
    entry: u64,
    l1: u64,
    l1_count: u64,
    zstd: u64,
}

/// The number of a file that isn't here.
const NOWHERE: u64 = u32::MAX as u64;

impl Layer {
    fn new(h: &Head, file: u64, data: u64) -> Layer {
        Layer { file, data, version: h.version, size: h.size, cluster_bits: h.cluster_bits | h.l2_bits << 8, entry: h.entry, l1: h.l1, l1_count: h.l1_count, zstd: h.zstd.into() }
    }
    fn numbers(&self) -> [u64; NUMBERS] {
        [self.file, self.data, self.version, self.size, self.cluster_bits, self.entry, self.l1, self.l1_count, self.zstd]
    }
    fn load(n: &[u64]) -> Option<Layer> {
        let [file, data, version, size, cluster_bits, entry, l1, l1_count, zstd] = *n else { return None };
        let right = version == 0 || (9..=21).contains(&(cluster_bits & 255)) && cluster_bits >> 8 <= 21 && matches!(entry, 8 | 16);
        right.then_some(Layer { file, data, version, size, cluster_bits, entry, l1, l1_count, zstd })
    }
    fn bits(&self) -> u64 {
        self.cluster_bits & 255
    }
    fn cluster(&self) -> u64 {
        1 << self.bits()
    }
    /// How much of the disk one table of the second level is for.
    fn covers(&self) -> u64 {
        1 << (self.bits() + (self.cluster_bits >> 8))
    }
}

/// What an entry of the second level says of a place.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Is {
    /// Nobody wrote it here: the image under this one has it.
    Under,
    Zeros,
    /// The offset of the byte.
    At(u64),
    /// Offset and length of the cluster when it is packed.
    Packed(u64, u64),
    Wrong(&'static str),
}

impl Layer {
    /// The place `at`, by the bytes of its entry, and how many bytes from there on are the same.
    fn is(&self, e: &[u8], at: u64) -> (Is, u64) {
        let (n, cluster) = (b64(e, 0), self.cluster());
        let within = at % cluster;
        let left = cluster - within;
        if self.version == 1 {
            let bits = 63 - self.bits();
            return match n {
                0 => (Is::Under, left),
                n if n >> 63 == 1 => (Is::Packed(n & ((1 << bits) - 1), n >> bits & (cluster - 1)), left),
                n => (Is::At(n + within), left),
            };
        }
        if n >> 62 & 1 == 1 {
            let bits = 62 - (self.bits() - 8);
            let (at, sectors) = (n & ((1 << bits) - 1), (n & ((1 << 62) - 1)) >> bits);
            return (Is::Packed(at, (sectors + 1) * 512 - at % 512), left);
        }
        let place = n & PLACE;
        // In a file of its own, a cluster can begin at 0.
        let there = place != 0 || self.data != self.file && n >> 63 == 1;
        let aligned = place % cluster == 0;
        let at_place = if aligned { Is::At(place + within) } else { Is::Wrong("a cluster that doesn't begin where one can") };
        if self.entry == 16 {
            // Thirty-two parts, each with a bit for "it is here" and one for "it is all zeros".
            let (map, part) = (b64(e, 8), cluster / 32);
            let one = |i: u64| match (map >> (32 + i) & 1, map >> i & 1) {
                (1, _) => 1,
                (_, 1) if there => 2,
                _ => 0,
            };
            let first = within / part;
            let kind = one(first);
            let same = (first..32).take_while(|i| one(*i) == kind).count() as u64;
            return ([Is::Under, Is::Zeros, at_place][kind], (first + same) * part - within);
        }
        if self.version == 3 && n & 1 == 1 {
            return (Is::Zeros, left);
        }
        (if there { at_place } else { Is::Under }, left)
    }

    /// Where the table for `at` is; `Under` if there is none, and then for how many bytes.
    fn table(&self, f: &File, at: u64) -> Result<(Is, u64), Miss> {
        let (i, covers) = (at / self.covers(), self.covers());
        if i >= self.l1_count {
            return Ok((Is::Under, u64::MAX));
        }
        let n = FIRST.min(self.l1_count - i);
        let b = f.up_to(self.l1.saturating_add(i * 8), n * 8)?;
        if b.len() < 8 {
            return Ok((Is::Wrong("the image ends before its first table does"), covers - at % covers));
        }
        let mask = if self.version == 1 { u64::MAX } else { PLACE };
        let e = b64(b, 0) & mask;
        let none = b.chunks_exact(8).take_while(|e| b64(e, 0) & mask == 0).count() as u64;
        if none > 0 {
            return Ok((Is::Under, none * covers - at % covers));
        }
        // A table can't be where the header or the first table is.
        let own = e < self.cluster() && self.version != 1 || (self.l1..self.l1.saturating_add(self.l1_count * 8)).contains(&e) || self.version != 1 && e % self.cluster() != 0;
        Ok((if own { Is::Wrong("a table lies where none can be") } else { Is::At(e) }, covers - at % covers))
    }
}

pub struct Qcow;

/// The layers under the image, from the volumes that the user gave.
fn under(files: &[File], head: &Head, data: u64, next: usize) -> Result<(Vec<Layer>, Option<Vec<u8>>), Stop> {
    let mut out = vec![Layer::new(head, 0, data)];
    let mut above = head.clone();
    let mut next = next;
    while let Some(name) = above.backing.take() {
        let Some(f) = files.get(next) else { return Ok((out, Some(name))) };
        if out.len() >= LAYERS {
            return Err(Stop::Bad(ErrorCode::Limit, DEEP));
        }
        let raw = above.backing_format.as_deref() == Some(b"raw");
        let plain = Layer { file: next as u64, data: next as u64, size: f.end(), ..Layer::default() };
        if raw || f.up_to(0, 4)? != MARK {
            out.push(plain);
            break;
        }
        let h = Head::read(f)?;
        h.check()?;
        if h.encryption().is_some() {
            return Err(Stop::Bad(ErrorCode::Unsupported, ENCRYPTED));
        }
        let mut own = next as u64;
        if h.incompatible & DATA_FILE != 0 {
            next += 1;
            own = if next < files.len() { next as u64 } else { NOWHERE };
        }
        out.push(Layer::new(&h, plain.file, own));
        next += 1;
        above = h;
    }
    Ok((out, None))
}

impl Table for Qcow {
    const ID: &'static str = "qcow2";

    fn read_all(files: &[File]) -> Result<Layout, Stop> {
        let f = &files[0];
        let h = Head::read(f)?;
        let mut l = Layout::default();
        l.root.extend([("variant", Say::Word(if h.version == 1 { "qcow" } else { "qcow2" })), ("version", Say::Int(h.version)), ("size", Say::Int(h.size)), ("cluster_size", Say::Int(1 << h.cluster_bits))]);
        let text = |t: &Option<Vec<u8>>| t.clone().map(Say::Text);
        for (key, v) in [("backing_file", text(&h.backing)), ("backing_format", text(&h.backing_format)), ("data_file", text(&h.data_file)), ("encryption", h.encryption().map(Say::Word))] {
            l.root.extend(v.map(|v| (key, v)));
        }
        if h.version > 1 {
            l.root.push(("compression", Say::Word(if h.zstd { "zstd" } else { "deflate" })));
            l.root.push(("state", Say::Word(if h.incompatible & (DIRTY | CORRUPT) == 0 { "clean" } else { "dirty" })));
        }
        let names = [(h.incompatible, EXTENDED, "extended-l2"), (h.incompatible, DATA_FILE, "data-file"), (h.compatible, 1, "lazy-refcounts"), (h.autoclear, 1, "bitmaps"), (h.autoclear, 2, "data-file-raw")];
        let features = names.iter().filter(|(bits, bit, _)| bits & bit != 0).map(|(.., n)| *n).collect::<Vec<_>>();
        l.root.extend((!features.is_empty()).then_some(("features", Say::Words(features))));
        let (snapshots, fault) = snapshots(f, &h)?;
        l.root.extend((h.snapshots.1 > 0).then_some(("snapshots", Say::Int(h.snapshots.1))));
        if h.incompatible & CORRUPT != 0 {
            l.errors.push((ErrorCode::Malformed, CORRUPTED));
        }
        // The last cluster can be shorter, as nothing fills it up.
        let tables = (h.l1.saturating_add(h.l1_count * 8)).max(h.counts.0.saturating_add(8));
        if h.end(f)?.is_some_and(|end| end >= f.end().saturating_add(1 << h.cluster_bits)) || h.check().is_ok() && tables > f.end() {
            l.errors.push((ErrorCode::Truncated, CUT));
        } else {
            l.errors.extend(fault);
        }
        let shut = match h.check() {
            Err(Stop::Bad(code, m)) => Some((code, m)),
            _ => h.encryption().map(|_| (ErrorCode::Unsupported, ENCRYPTED)),
        };
        if let Some(e) = shut {
            l.errors.push(e);
            return Ok(l);
        }
        // Given are first the file with the clusters, if there is one, and then what is under the image, from the top.
        let outside = h.incompatible & DATA_FILE != 0;
        let data = if !outside { 0 } else if files.len() > 1 { 1 } else { NOWHERE };
        let (layers, lost) = under(files, &h, data, 1 + usize::from(outside))?;
        let made = |l1: u64, count: u64, size: u64| {
            let mut own = layers.clone();
            (own[0].l1, own[0].l1_count, own[0].size) = (l1, count, size);
            let mut params = vec![("layers", Say::Ints(own.iter().flat_map(Layer::numbers).collect()))];
            params.extend(lost.clone().map(|n| ("under", Say::Text(n))));
            params.extend(h.data_file.clone().filter(|_| data == NOWHERE).map(|n| ("data_file", Say::Text(n))));
            Made { length: size, name: "qcow2", params }
        };
        let disk = made(h.l1, h.l1_count, h.size);
        l.items.push(Item::made(vec![("index", Say::Int(0)), ("size", Say::Int(h.size))], disk.clone()));
        for (s, i) in snapshots.iter().zip(1..) {
            let size = s.size.unwrap_or(h.size);
            let mut value = vec![("index", Say::Int(i)), ("id", Say::Text(s.id.clone())), ("name", Say::Text(s.name.clone())), ("size", Say::Int(size)), ("crtime", Say::Int(s.seconds))];
            value.extend((s.nanoseconds > 0).then_some(("crtime_ns", Say::Int(s.nanoseconds))));
            value.extend((s.state > 0).then_some(("state_size", Say::Int(s.state))));
            // The disk can have grown since then.
            let mut item = if h.fits(s.l1, s.l1_count, size) { Item::made(value, made(s.l1, s.l1_count, size)) } else { Item::part(value, None) };
            if item.made.is_none() {
                item.error(ErrorCode::Malformed, TABLE);
            }
            l.items.push(item);
        }
        if fault.is_some_and(|(code, _)| code == ErrorCode::Truncated) {
            // Those that were cut off keep their numbers.
            for i in (snapshots.len() as u64..h.snapshots.1.min(LOST)).map(|i| i + 1) {
                let mut item = Item::part(vec![("index", Say::Int(i))], None);
                item.error = Some((ErrorCode::Truncated, CUT));
                l.items.push(item);
            }
        }
        l.items.push(Item::whole(disk));
        Ok(l)
    }

    fn map(ask: &Ask, files: &[File]) -> Result<Vec<Place>, Stop> {
        let layers = ask.ints("layers").chunks(NUMBERS).map(Layer::load).collect::<Option<Vec<_>>>().unwrap_or_default();
        let from = ask.offset;
        let nothing = Reads::default();
        let none = File::new(&nothing, 0, 0);
        let file = |n: u64| files.get(n as usize).unwrap_or(&none);
        // First the tables of all layers, so that all is asked for at once. They say how far this question can look.
        let mut to = ask.size();
        let mut need = false;
        let mut tables = Vec::new();
        for l in &layers {
            let t = if l.version == 0 || from >= l.size { (Is::Under, u64::MAX) } else { match l.table(file(l.file), from) {
                Err(Miss::Need) => {
                    need = true;
                    (Is::Under, u64::MAX)
                }
                t => t?,
            } };
            to = to.min(from.saturating_add(t.1));
            tables.push(t.0);
        }
        if need {
            return Err(Miss::Need.into());
        }
        for (l, t) in layers.iter().zip(&tables) {
            if matches!(t, Is::At(_)) {
                to = to.min((from / l.cluster()).saturating_add(ENTRIES) * l.cluster());
            }
        }
        let mut rows: Vec<&[u8]> = Vec::new();
        for (l, t) in layers.iter().zip(&tables) {
            let mut b = &[][..];
            if let Is::At(at) = t {
                let first = from % l.covers() / l.cluster();
                let count = (to.min(l.size).div_ceil(l.cluster())).saturating_sub(from / l.cluster());
                match file(l.file).up_to(at.saturating_add(first * l.entry), count * l.entry) {
                    Err(Miss::Need) => need = true,
                    r => b = r?,
                }
            }
            rows.push(b);
        }
        if need {
            return Err(Miss::Need.into());
        }
        let mut out = Vec::new();
        let mut at = from;
        while at < to && out.len() < MOST {
            let mut run = to - at;
            let mut src = None;
            for ((l, t), b) in layers.iter().zip(&tables).zip(&rows) {
                if at >= l.size {
                    // Under a disk that has grown there is nothing.
                    src = Some(Src::Zeros);
                    break;
                }
                run = run.min(l.size - at);
                if l.version == 0 {
                    src = Some(Src::File(l.file as usize, at));
                    break;
                }
                let is = match t {
                    Is::At(_) => {
                        let i = ((at / l.cluster() - from / l.cluster()) * l.entry) as usize;
                        match b.get(i..i + l.entry as usize) {
                            Some(e) => l.is(e, at),
                            None => (Is::Wrong("the image ends before its tables do"), l.cluster() - at % l.cluster()),
                        }
                    }
                    t => (*t, u64::MAX),
                };
                run = run.min(is.1);
                src = match is.0 {
                    Is::Under => continue,
                    Is::Zeros => Some(Src::Zeros),
                    Is::At(_) | Is::Packed(..) if l.data == NOWHERE => Some(Src::Missing(ErrorCode::Truncated, missing(ask.text("data_file")))),
                    Is::At(n) => Some(Src::File(l.data as usize, n)),
                    Is::Packed(offset, length) => {
                        let (codec, format) = if l.zstd != 0 { ("zstd", None) } else { ("deflate", Some("raw")) };
                        Some(Src::Packed { codec, format, file: l.file as usize, offset, length, skip: at % l.cluster() })
                    }
                    Is::Wrong(m) => Some(Src::Missing(ErrorCode::Malformed, m.into())),
                };
                break;
            }
            let src = src.unwrap_or_else(|| match ask.text("under") {
                "" => Src::Zeros,
                name => Src::Missing(ErrorCode::Truncated, missing(name)),
            });
            add_place(&mut out, Place { length: run, from: src });
            at += run;
        }
        Ok(out)
    }
}

fn missing(name: &str) -> String {
    let name = if name.is_empty() { "another file" } else { name };
    alloc::format!("these bytes are in {name}, which is not here (--volumes gives it)")
}
