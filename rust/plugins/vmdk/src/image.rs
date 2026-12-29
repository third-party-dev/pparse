//! What the root says, and where the bytes of the disk are.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::walk::{File, Stop, unsupported};

use crate::head::*;
use crate::text::*;

/// Images one under another.
const LAYERS: usize = 16;
/// Pieces of one answer, and grains that a question looks at before the first of them is known.
const MOST: usize = 4096;
const AHEAD: usize = 256;
/// Names of files that are missing in one message.
const NAMED: usize = 8;
/// Tables that are read to know where the file ends.
const TABLES: u64 = 1024;
/// Numbers of a [`Row`] in the params.
const NUMBERS: usize = 11;

const NO_EXTENTS: &str = "nothing in it says where the disk is";
const LINES: &str = "the descriptor has a line for sectors that can't be understood";
const NO_FOOT: &str = "the image ends before its tables do: the place of the first one is said at the end";
const CUT: &str = "the image ends before its last grain does";
const DEEP: &str = "more images under one another than what is read";
const SERVER: &str = "a format of VMware's servers that isn't read";

const FLAT: u64 = 0;
const SPARSE: u64 = 1;
const ZERO: u64 = 2;
/// Its file isn't here. The offset is the number of its name, as for the next one.
const ABSENT: u64 = 3;
const UNREAD: u64 = 4;
/// Its file isn't what the descriptor says.
const OTHER: u64 = 5;

/// Some bytes of the disk in a row, and the file that has them.
#[derive(Clone, Copy, Debug, Default)]
struct Row {
    layer: u64,
    start: u64,
    length: u64,
    kind: u64,
    file: u64,
    offset: u64,
    head: Head,
}

impl Row {
    fn numbers(&self) -> [u64; NUMBERS] {
        let h = &self.head;
        [self.layer, self.start, self.length, self.kind, self.file, self.offset, h.grain, h.entries, h.first, h.copy, u64::from(h.zeros) | u64::from(h.packed) << 1 | u64::from(h.marks) << 2]
    }
    fn load(n: &[u64]) -> Option<Row> {
        let [layer, start, length, kind, file, offset, grain, entries, first, copy, bits] = *n else { return None };
        let right = kind != SPARSE || grain > 0 && (1..=4096).contains(&entries);
        let head = Head { grain, entries, first, copy, zeros: bits & 1 != 0, packed: bits & 2 != 0, marks: bits & 4 != 0, ..Head::default() };
        right.then_some(Row { layer, start, length, kind, file, offset, head })
    }
}

/// What the tables say of a place.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Is {
    /// Nobody wrote it here: the image under this one has it.
    Under,
    Zeros,
    At(u64),
    Packed(u64, u64),
    Wrong(&'static str),
}

impl Row {
    /// The byte `at` of the extent, and for how many bytes from there on the same is true.
    fn is(&self, f: &File, at: u64) -> Result<(Is, u64), Miss> {
        const TABLE: Is = Is::Wrong("the image ends before its tables do");
        let h = &self.head;
        let (table, within) = (at / h.covers(), at % h.grain);
        let (i, left) = ((at / h.grain % h.entries) as usize, h.grain - within);
        // The rest of what this table is for.
        let rest = h.covers() - at % h.covers();
        let mut found = None;
        for first in [h.first, h.copy].into_iter().filter(|n| *n > 0) {
            let from = first.saturating_add(table * 4) / SECTOR * SECTOR;
            let b = f.up_to(from, SECTOR)?;
            let k = (first.saturating_add(table * 4) - from) as usize;
            let Some(b) = b.get(k..).filter(|b| b.len() >= 4) else { continue };
            let t = u32_(b, 0) * SECTOR;
            if t == 0 {
                let more = b.chunks_exact(4).take_while(|e| u32_(e, 0) == 0).count() as u64 - 1;
                return Ok((Is::Under, rest + more * h.covers()));
            }
            if t.saturating_add(h.entries * 4) <= f.end() {
                found = Some(t);
                break;
            }
        }
        let Some(t) = found else { return Ok((TABLE, rest)) };
        let b = f.up_to(t, h.entries * 4)?;
        let e = u32_(b, i * 4);
        Ok(match e {
            0 => {
                let same = b[i * 4..].chunks_exact(4).take_while(|e| u32_(e, 0) == 0).count() as u64;
                (Is::Under, same * h.grain - within)
            }
            1 if h.zeros => (Is::Zeros, left),
            1 => (Is::Wrong("a grain lies where none can be"), left),
            e if !h.packed => (Is::At(e * SECTOR + within), left),
            // A packed grain says which one it is, and how long.
            e if h.marks => {
                let m = f.up_to(e * SECTOR, 12)?;
                let (sector, n) = (u64_(m, 0), u32_(m, 8));
                let right = m.len() == 12 && sector == (at - within) / SECTOR && (1..=2 * h.grain).contains(&n);
                (if right { Is::Packed(e * SECTOR + 12, n) } else { Is::Wrong("there is no packed grain where the table says") }, left)
            }
            e => (Is::Packed(e * SECTOR, 2 * h.grain), left),
        })
    }
}

/// An image and what it says of itself.
#[derive(Default)]
struct Image {
    head: Option<Head>,
    text: Text,
    /// It has a descriptor.
    said: bool,
    /// The place of the tables is known.
    placed: bool,
}

impl Image {
    /// `None`: it is none.
    fn read(f: &File) -> Result<Option<Image>, Stop> {
        let b = f.up_to(0, SECTOR)?;
        if b.starts_with(COWD) || b.starts_with(SESPARSE) {
            return unsupported(SERVER);
        }
        if b.starts_with(TITLE) {
            return Ok(Some(Image { text: Text::parse(f.up_to(0, LONGEST)?), said: true, placed: true, head: None }));
        }
        let Some((head, placed)) = Head::read(f)? else { return Ok(None) };
        let b = if head.text.0 > 0 { f.up_to(head.text.0, head.text.1.min(LONGEST))? } else { &[] };
        Ok(Some(Image { text: Text::parse(b), said: b.starts_with(TITLE), head: Some(head), placed }))
    }

    /// Is this extent in the same file as the descriptor? The name there is that of the day when it was made.
    fn own(&self, i: usize) -> bool {
        self.head.is_some() && self.text.extents.iter().position(|e| e.kind == b"SPARSE") == Some(i)
    }
    /// The disk is in other files.
    fn outside(&self) -> bool {
        (0..self.text.extents.len()).any(|i| !self.own(i) && !self.text.extents[i].file.is_empty())
    }
}

/// The disk, layer by layer.
#[derive(Default)]
struct Build {
    rows: Vec<Row>,
    /// Of files that aren't here, or can't be read.
    names: Vec<Vec<u8>>,
    /// The next one of the files that the user gave.
    next: usize,
    said: Vec<(ErrorCode, String)>,
    need: bool,
}

fn shown(name: &[u8]) -> String {
    String::from_utf8_lossy(name).replace(char::is_control, "\u{fffd}")
}

impl Build {
    fn name(&mut self, name: &[u8]) -> u64 {
        self.names.push(name.to_vec());
        self.names.len() as u64 - 1
    }

    /// Add the rows of an image that is file number `file`; the length of its disk.
    fn layer(&mut self, files: &[File], im: &Image, file: usize, layer: u64) -> Result<u64, Stop> {
        let mut at = 0u64;
        if im.text.extents.is_empty() {
            let Some(head) = im.head else { return Ok(0) };
            self.rows.push(Row { layer, start: 0, length: head.size, kind: SPARSE, file: file as u64, offset: 0, head });
            return Ok(head.size);
        }
        // The files of its extents come in the order in which it names them, each one once.
        let mut known: Vec<(&[u8], usize)> = Vec::new();
        for (i, e) in im.text.extents.iter().enumerate() {
            let mut row = Row { layer, start: at, length: e.size, kind: ZERO, ..Row::default() };
            at = at.checked_add(e.size).filter(|n| *n <= i64::MAX as u64).ok_or(Stop::Bad(ErrorCode::Malformed, LINES))?;
            let (flat, sparse) = (matches!(&e.kind[..], b"FLAT" | b"VMFS"), e.kind == b"SPARSE");
            if e.kind != b"ZERO" {
                let n = match known.iter().find(|(n, _)| *n == &e.file[..]) {
                    _ if im.own(i) => file,
                    Some((_, n)) => *n,
                    None => {
                        self.next += 1;
                        known.push((&e.file, self.next - 1));
                        self.next - 1
                    }
                };
                row.file = n as u64;
                // An empty file is there in place of one that isn't.
                let f = files.get(n).filter(|f| f.end() > 0);
                (row.kind, row.offset) = match f {
                    _ if !flat && !sparse => (UNREAD, self.name(&e.kind)),
                    None => (ABSENT, self.name(&e.file)),
                    Some(_) if flat => (FLAT, e.offset),
                    Some(f) => match Head::read(f) {
                        Ok(Some((h, true))) if h.size == e.size => {
                            row.head = h;
                            (SPARSE, 0)
                        }
                        Err(Miss::Need) => {
                            self.need = true;
                            (ZERO, 0)
                        }
                        Err(Miss::Cut) | Ok(_) => {
                            self.said.push((ErrorCode::Malformed, format!("what is given for {} isn't the extent of {} sectors that belongs there: the order is that of the descriptor", shown(&e.file), e.size / SECTOR)));
                            (OTHER, self.name(&e.file))
                        }
                    },
                };
                if row.kind == FLAT && f.is_some_and(|f| f.end() < e.offset.saturating_add(e.size)) {
                    self.said.push((ErrorCode::Truncated, format!("the file {} ends before what the descriptor says of it", shown(&e.file))));
                }
            }
            self.rows.push(row);
        }
        Ok(at)
    }
}

pub struct Vmdk;

impl Table for Vmdk {
    const ID: &'static str = "vmdk";

    fn read_all(files: &[File]) -> Result<Layout, Stop> {
        let f = &files[0];
        let Some(im) = Image::read(f)? else {
            return if f.end() < SECTOR && f.up_to(0, 4)? == MARK { Err(Stop::Miss(Miss::Cut)) } else { Err(Stop::Bad(ErrorCode::Malformed, "no VMDK, or one with a damaged header")) };
        };
        let mut l = Layout::default();
        let mut b = Build { next: 1, ..Build::default() };
        let size = b.layer(files, &im, 0, 0)?;
        // What the images under it are, as far as they are given.
        let mut under = im.text.clone();
        let mut lost = None;
        let mut layers = 1;
        while !under.under.is_empty() && !under.parent.is_empty() && !b.need {
            let Some(f) = files.get(b.next).filter(|f| f.end() > 0) else {
                lost = Some(under.under);
                break;
            };
            if layers >= LAYERS {
                return Err(Stop::Bad(ErrorCode::Limit, DEEP));
            }
            let Some(next) = Image::read(f)?.filter(|n| n.placed) else {
                b.said.push((ErrorCode::Malformed, format!("what is given for {} is no VMDK that can be read", shown(&under.under))));
                lost = Some(under.under);
                break;
            };
            if next.text.cid != under.parent {
                b.said.push((ErrorCode::Malformed, format!("{} was changed after this image was put over it, or is another one: its CID is {} and not {}", shown(&under.under), shown(&next.text.cid), shown(&under.parent))));
            }
            let own = b.next;
            b.next += 1;
            b.layer(files, &next, own, layers as u64)?;
            under = next.text;
            layers += 1;
        }
        if b.need {
            return Err(Miss::Need.into());
        }

        let text = |t: &[u8]| (!t.is_empty()).then(|| Say::Text(t.to_vec()));
        l.root.push(("variant", Say::Word(if im.head.is_some() { "sparse" } else { "descriptor" })));
        l.root.extend(text(&im.text.kind).map(|v| ("type", v)));
        l.root.extend(im.head.map(|h| ("version", Say::Int(h.version))));
        l.root.push(("size", Say::Int(size)));
        l.root.extend(im.head.map(|h| ("grain_size", Say::Int(h.grain))));
        l.root.extend(im.head.filter(|h| h.packed).map(|_| ("compression", Say::Word("deflate"))));
        for (key, v) in [("cid", &im.text.cid), ("parent_cid", &im.text.parent), ("backing_file", &im.text.under)] {
            l.root.extend(text(v).map(|v| (key, v)));
        }
        l.root.extend(im.head.map(|h| ("state", Say::Word(if h.dirty { "dirty" } else { "clean" }))));
        if !im.said {
            l.root.push(("part", Say::Yes));
        }
        if im.outside() {
            l.root.push(("extents", Say::Int(im.text.extents.len() as u64)));
        }
        if let Some(h) = im.head {
            if !im.placed {
                l.errors.push((ErrorCode::Truncated, NO_FOOT));
            } else if !h.at_end && let Some(end) = h.end(f, 0, TABLES)? {
                if end > f.end() {
                    l.errors.push((ErrorCode::Truncated, CUT));
                } else if f.end() - end > h.grain || f.up_to(end, 1 << 20)?.iter().any(|b| *b != 0) {
                    // Zeros are the room of the last grain.
                    l.end = Some(end);
                }
            }
        }
        if im.text.damaged {
            l.errors.push((ErrorCode::Malformed, LINES));
        }
        if size == 0 || b.rows.is_empty() {
            l.errors.push((ErrorCode::Malformed, NO_EXTENTS));
            return Ok(l);
        }
        l.said.append(&mut b.said);
        let mut disk = None;
        if im.placed {
            let mut params = vec![("rows", Say::Ints(b.rows.iter().flat_map(Row::numbers).collect()))];
            params.extend((!b.names.is_empty()).then(|| ("names", Say::Text(b.names.iter().map(|n| shown(n)).collect::<Vec<_>>().join("\n").into_bytes()))));
            params.extend(lost.as_ref().map(|n| ("under", Say::Text(shown(n).into_bytes()))));
            disk = Some(Made { length: size, name: "vmdk", params });
        }
        let mut first = Item::part(vec![("index", Say::Int(0)), ("size", Say::Int(size))], None);
        first.made = disk.clone();
        // What a reader won't get, said before anybody tries.
        let absent: Vec<&Row> = b.rows.iter().filter(|r| r.kind == ABSENT).collect();
        let mut names: Vec<String> = Vec::new();
        for r in &absent {
            let n = shown(&b.names[r.offset as usize]);
            if !names.contains(&n) && names.len() < NAMED {
                names.push(n);
            }
        }
        if !absent.is_empty() {
            let bytes = absent.iter().fold(0u64, |a, r| a.saturating_add(r.length));
            let (is, it) = if names.len() == 1 { ("is", "it") } else { ("are", "them") };
            let more = if names.len() == NAMED { " and others" } else { "" };
            first.said.push((ErrorCode::Truncated, format!("{bytes} of {size} bytes are in {}{more}, which {is} not here (--volumes gives {it})", names.join(", "))));
        }
        if let Some(name) = &lost {
            first.said.push((ErrorCode::Truncated, format!("what this image doesn't have is in {}, which is not here (--volumes gives it)", shown(name))));
        }
        l.items.push(first);
        if im.outside() {
            for (e, i) in im.text.extents.iter().zip(0..) {
                let mut item = Item::area("extent", (0, 0));
                item.at = None;
                item.value.extend([("index", Say::Int(i as u64)), ("type", Say::Text(e.kind.clone())), ("access", Say::Text(e.access.clone())), ("size", Say::Int(e.size))]);
                if !im.own(i) && !e.file.is_empty() {
                    item.value.push(("file", Say::Text(e.file.clone())));
                }
                if matches!(&e.kind[..], b"FLAT" | b"VMFS") {
                    item.value.extend([("offset", Say::Int(e.offset)), ("length", Say::Int(e.size))]);
                }
                l.items.push(item);
            }
        }
        l.items.extend(disk.map(Item::whole));
        Ok(l)
    }

    fn map(ask: &Ask, files: &[File]) -> Result<Vec<Place>, Stop> {
        let rows = ask.ints("rows").chunks(NUMBERS).map(Row::load).collect::<Option<Vec<_>>>().unwrap_or_default();
        let layers: Vec<&[Row]> = rows.chunk_by(|a, b| a.layer == b.layer).collect();
        let nothing = Reads::default();
        let none = File::new(&nothing, 0, 0);
        let named = |n: u64| ask.text("names").split('\n').nth(n as usize).unwrap_or("another file");
        let mut out: Vec<Place> = Vec::new();
        let (mut at, to) = (ask.offset, ask.size());
        let mut ahead = 0;
        while at < to && out.len() < MOST && ahead < AHEAD {
            let mut run = to - at;
            let (mut src, mut need) = (None, false);
            for rows in &layers {
                let Some(r) = rows.partition_point(|r| r.start <= at).checked_sub(1).map(|i| &rows[i]).filter(|r| at - r.start < r.length) else {
                    // Under a disk that has grown there is nothing.
                    src = Some(Src::Zeros);
                    break;
                };
                let inside = at - r.start;
                run = run.min(r.length - inside);
                src = match r.kind {
                    FLAT => Some(Src::File(r.file as usize, r.offset + inside)),
                    ZERO => Some(Src::Zeros),
                    ABSENT => Some(Src::Missing(ErrorCode::Truncated, missing(named(r.offset)))),
                    OTHER => Some(Src::Missing(ErrorCode::Malformed, format!("these bytes are in {}, and another file was given for it", named(r.offset)))),
                    SPARSE => match r.is(files.get(r.file as usize).unwrap_or(&none), inside) {
                        // The next layers are asked for in the same step.
                        Err(Miss::Need) => {
                            need = true;
                            run = run.min(r.head.grain - inside % r.head.grain);
                            continue;
                        }
                        is => {
                            let (is, n) = is?;
                            run = run.min(n);
                            match is {
                                Is::Under => continue,
                                Is::Zeros => Some(Src::Zeros),
                                Is::At(n) => Some(Src::File(r.file as usize, n)),
                                Is::Packed(offset, length) => Some(Src::Packed { codec: "deflate", format: Some("zlib"), file: r.file as usize, offset, length, skip: inside % r.head.grain }),
                                Is::Wrong(m) => Some(Src::Missing(ErrorCode::Malformed, m.into())),
                            }
                        }
                    },
                    _ => Some(Src::Missing(ErrorCode::Unsupported, format!("these bytes are in an extent of the type {}, which isn't read", named(r.offset)))),
                };
                break;
            }
            if need || ahead > 0 {
                // What is known is an answer. The next question begins behind it.
                if !out.is_empty() {
                    return Ok(out);
                }
                ahead += 1;
            } else {
                let from = src.unwrap_or_else(|| match ask.text("under") {
                    "" => Src::Zeros,
                    name => Src::Missing(ErrorCode::Truncated, missing(name)),
                });
                add_place(&mut out, Place { length: run, from });
            }
            at += run;
        }
        if ahead > 0 { Err(Miss::Need.into()) } else { Ok(out) }
    }
}

fn missing(name: &str) -> String {
    format!("these bytes are in {name}, which is not here (--volumes gives it)")
}
