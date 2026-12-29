//! The table and its copy at the end of the disk. The first one that is right is used, and what is wrong with the other is an error of the root.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use pparse_digest::crc32;
use pparse_sdk::disk::{Item, Layout, Say, Table};
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, unsupported};

use crate::guid;

pub const MARK: &[u8] = b"EFI PART";
/// Sizes of a sector. The header is in sector 1, so its place says which it is.
pub const SECTORS: [u64; 2] = [512, 4096];
/// What a header has at least.
pub const HEADER: usize = 92;
/// Tables that are longer are not read. Usual are 16 KiB.
const LONGEST: u64 = 1 << 20;

#[derive(Clone, Debug)]
pub struct Head {
    /// The checksum of the header is right.
    pub right: bool,
    /// Where this header and the other one are, in sectors, as is all that follows but the last three.
    pub here: u64,
    pub other: u64,
    pub first: u64,
    pub last: u64,
    pub disk: Vec<u8>,
    pub rows: u64,
    pub count: u64,
    pub size: u64,
    pub crc: u32,
}

impl Head {
    /// `None` if the bytes are no header.
    pub fn parse(b: &[u8]) -> Option<Head> {
        let u32_at = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
        let u64_at = |at: usize| Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?));
        let length = u32_at(12)? as usize;
        if !b.starts_with(MARK) || length < HEADER {
            return None;
        }
        // The checksum was made with zeros in its own place. A header that is longer than what is there can't be right.
        let mut whole = b.get(..length.min(b.len()))?.to_vec();
        whole.get_mut(16..20)?.fill(0);
        let (count, size) = (u64::from(u32_at(80)?), u64::from(u32_at(84)?));
        if count == 0 || size < 128 || size % 8 != 0 {
            return None;
        }
        Some(Head { right: length <= b.len() && crc32(&whole) == u32_at(16)?, here: u64_at(24)?, other: u64_at(32)?, first: u64_at(40)?, last: u64_at(48)?, disk: b.get(56..72)?.to_vec(), rows: u64_at(72)?, count, size, crc: u32_at(88)? })
    }
    pub fn length(&self) -> u64 {
        self.count * self.size
    }
}

/// What is at one of the two places.
enum Copy {
    Right(Head, Vec<u8>),
    /// With what can be read of it.
    Damaged(Option<(Head, Vec<u8>)>),
    Missing,
    /// The disk ends before it.
    Cut,
    TooLong,
}

fn look(f: &File, sector: u64, size: u64) -> Result<Copy, Miss> {
    let Some(at) = sector.checked_mul(size) else { return Ok(Copy::Cut) };
    let b = match f.get(at, size) {
        Err(Miss::Cut) => return Ok(Copy::Cut),
        b => b?,
    };
    if !b.starts_with(MARK) {
        return Ok(Copy::Missing);
    }
    let Some(h) = Head::parse(b) else { return Ok(Copy::Damaged(None)) };
    if h.length() > LONGEST {
        return Ok(if h.right { Copy::TooLong } else { Copy::Damaged(None) });
    }
    let rows = match h.rows.checked_mul(size).ok_or(Miss::Cut).and_then(|at| f.get(at, h.length())) {
        Err(Miss::Cut) => return Ok(if h.right { Copy::Cut } else { Copy::Damaged(None) }),
        b => b?.to_vec(),
    };
    Ok(if h.right && h.here == sector && crc32(&rows) == h.crc { Copy::Right(h, rows) } else { Copy::Damaged(Some((h, rows))) })
}

/// A name in UTF-16, up to a zero.
fn label(b: &[u8]) -> Vec<u8> {
    let units = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0);
    char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect::<String>().into_bytes()
}

fn part(index: u64, row: &[u8], h: &Head, size: u64) -> Item {
    let n = |at: usize| row.get(at..at + 8).map_or(0, |b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]));
    let (first, last, bits) = (n(32), n(40), n(48));
    let kind = guid::text(&row[..16]);
    let name = guid::type_name(&kind);
    let mut v = vec![("index", Say::Int(index)), ("guid", Say::Text(guid::text(&row[16..32]))), ("type", Say::Text(kind))];
    v.extend(name.map(|n| ("type_name", Say::Word(n))));
    let label = label(&row[56..128]);
    if !label.is_empty() {
        v.push(("label", Say::Text(label)));
    }
    if bits != 0 {
        v.push(("attributes", Say::Int(bits)));
    }
    let at = last.checked_add(1).and_then(|end| Some((first.checked_mul(size)?, end.checked_sub(first)?.checked_mul(size)?))).filter(|(o, n)| *n > 0 && o.checked_add(*n).is_some());
    let mut item = Item::part(v, at);
    if at.is_none() {
        item.error(ErrorCode::Malformed, "it ends before it begins, or on no disk of any size");
    } else if first < h.first || last > h.last {
        item.error(ErrorCode::Malformed, "it is outside of the place for partitions");
    }
    item
}

pub struct Gpt;

impl Table for Gpt {
    fn read(f: &File) -> Result<Layout, Stop> {
        let mut size = SECTORS[0];
        let mut first = look(f, 1, size)?;
        if matches!(first, Copy::Missing | Copy::Cut) {
            let other = look(f, 1, SECTORS[1])?;
            if !matches!(other, Copy::Missing | Copy::Cut) {
                (size, first) = (SECTORS[1], other);
            }
        }
        // Where the first one says that the other is, and otherwise in the last sector.
        let mut second = Copy::Missing;
        let known = match &first {
            Copy::Right(h, _) | Copy::Damaged(Some((h, _))) => Some(h.other),
            _ => None,
        };
        if let Some(at) = known {
            second = look(f, at, size)?;
        }
        if !matches!(first, Copy::Right(..)) && !matches!(second, Copy::Right(..)) {
            for s in SECTORS {
                let last = look(f, (f.end() / s).saturating_sub(1), s)?;
                if matches!(last, Copy::Right(..)) {
                    (size, second) = (s, last);
                }
            }
        }
        let mut l = Layout::default();
        let mut word = |key: &'static str, c: &Copy, differs: bool| {
            let word = match c {
                Copy::Right(..) if differs => "differs",
                Copy::Right(..) => "right",
                Copy::Damaged(_) => "damaged",
                Copy::Missing => "missing",
                Copy::Cut => "cut",
                Copy::TooLong => "too-long",
            };
            l.root.push((key, Say::Word(word)));
        };
        let differs = match (&first, &second) {
            (Copy::Right(a, x), Copy::Right(b, y)) => a.disk != b.disk || x != y,
            _ => false,
        };
        word("first", &first, false);
        word("second", &second, differs);
        if differs {
            l.errors.push((ErrorCode::Malformed, "the two tables of the disk differ: this is the first one"));
        }
        let (h, rows, copy) = match (first, second) {
            (Copy::TooLong, _) | (_, Copy::TooLong) => return Err(Stop::Bad(ErrorCode::Limit, "the table is longer than what is read")),
            (Copy::Right(h, rows), second) => {
                match second {
                    Copy::Right(..) => {}
                    Copy::Cut => l.errors.push((ErrorCode::Truncated, "the disk ends before the second table")),
                    Copy::Missing => l.errors.push((ErrorCode::Malformed, "the second table is missing")),
                    _ => l.errors.push((ErrorCode::Malformed, "the second table is damaged")),
                }
                (h, rows, false)
            }
            (_, Copy::Right(h, rows)) => {
                l.errors.push((ErrorCode::Malformed, "the first table is damaged or missing: this is the one at the end"));
                (h, rows, true)
            }
            (Copy::Damaged(Some((h, rows))), _) => {
                l.errors.push((ErrorCode::Malformed, "both tables are damaged: this is what the first one says"));
                (h, rows, false)
            }
            (Copy::Damaged(None), _) => return Err(Stop::Bad(ErrorCode::Malformed, "the header of the table is damaged, and there is no second one")),
            (Copy::Cut, _) => return Err(Stop::Miss(Miss::Cut)),
            (Copy::Missing, _) => return unsupported("there is no table where it should be, nor at the end"),
        };
        // The first sector is that of the table for old programs.
        let place = |h: &Head| {
            let (at, n) = (h.rows * size, h.length().next_multiple_of(size));
            if h.here < h.rows { (h.here * size, at + n - h.here * size) } else { (at, (h.here + 1) * size - at) }
        };
        // Where the rows are is what a header says that can be damaged. Only what is next to the header is one area with it.
        let near = |h: &Head| h.rows == h.here.wrapping_add(1) || h.rows.checked_add(h.length().div_ceil(size)) == Some(h.here);
        let mut table = if near(&h) { Item::area("table", place(&h)) } else { Item::area("table", (h.here.saturating_mul(size), size)) };
        if copy {
            table.value.push(("copy", Say::Yes));
        }
        l.items.push(table);
        let used = |r: &&[u8]| r[..16].iter().any(|b| *b != 0);
        let rows: Vec<&[u8]> = rows.chunks_exact(h.size as usize).collect();
        let last = rows.iter().rposition(|r| used(&r)).map_or(0, |n| n + 1);
        for (i, r) in rows[..last].iter().enumerate() {
            let index = i as u64 + 1;
            l.items.push(if used(&r) { part(index, r, &h, size) } else { Item::unused(index) });
        }
        l.overlaps(|_| false);
        let parts = l.items.iter().filter(|i| i.part).count() as u64;
        l.root.splice(0..0, [("guid", Say::Text(guid::text(&h.disk))), ("sector_size", Say::Int(size)), ("parts", Say::Int(parts))]);
        let cut = l.errors.iter().any(|e| e.0 == ErrorCode::Truncated) || l.items.iter().any(|i| i.at.is_some_and(|(o, n)| o + n > f.end()));
        if cut {
            return Ok(l);
        }
        if !near(&h) {
            l.items.push(Item::area("table", (h.rows * size, h.length())));
        }
        if !copy {
            l.items.push(Item::area("table", (0, size)));
            if let Copy::Right(other, _) = look(f, h.other, size)? {
                if near(&other) {
                    let mut area = Item::area("table", place(&other));
                    area.value.push(("copy", Say::Yes));
                    l.items.push(area);
                }
            }
        }
        l.gaps(f.end());
        Ok(l)
    }
}
