//! The headers, and the parts behind them.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad, digits};

pub const BOOT: &[u8] = b"ANDROID!";
pub const VENDOR: &[u8] = b"VNDRBOOT";
pub const TREES: &[u8] = &[0xd7, 0xb7, 0xab, 0x1e];
/// The longest header, which is that of a vendor's image of version 4.
pub const HEAD: u64 = 2128;
/// Pages are from 512 bytes to 1 MiB.
const PAGES: core::ops::RangeInclusive<u64> = 512..=1 << 20;
/// Ramdisks or device trees of one image.
const PARTS: u64 = 1024;

const HEADER: &str = "the header is damaged";
const VERSION: &str = "the header has a version that is not known: the parts are those that every version has had before version 3";
const OUTSIDE: &str = "a part is outside of its place in the image";
const MANY: &str = "it has more parts than are read";
const PACKED: &str = "it is compressed in a way that is not known";

fn n32(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 4).map_or(0, |b| u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])))
}
fn n64(b: &[u8], at: usize) -> u64 {
    n32(b, at) | n32(b, at + 4) << 32
}
fn b32(b: &[u8], at: usize) -> u64 {
    (n32(b, at) as u32).swap_bytes().into()
}
fn text(b: &[u8], at: usize, n: usize) -> Vec<u8> {
    b.get(at..at + n).and_then(|b| b.split(|c| *c == 0).next()).unwrap_or(&[]).to_vec()
}

/// One part, with its place.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    name: &'static str,
    at: u64,
    size: u64,
}

/// What the header says.
#[derive(Default)]
pub struct Head {
    value: Fields,
    parts: Vec<Part>,
    header: u64,
    /// The table of a vendor's ramdisks, or of device trees: place, number and size of its rows.
    table: Option<(u64, u64, u64)>,
    /// Where the ramdisks of that table are.
    ramdisks: (u64, u64),
    /// Version 1 of a table of device trees says how each is compressed.
    flags: bool,
    trees: bool,
    unknown: bool,
    /// The end of the last page.
    pub end: u64,
}

impl Head {
    /// `None` if its numbers can't be right.
    pub fn parse(b: &[u8]) -> Option<Head> {
        let h = match () {
            _ if b.starts_with(BOOT) => Head::boot(b),
            _ if b.starts_with(VENDOR) => Head::vendor(b),
            _ if b.starts_with(TREES) => Head::trees(b),
            _ => None,
        }?;
        (h.end < 1 << 40).then_some(h)
    }

    /// Add a part at the end, up to the next page.
    fn part(&mut self, name: &'static str, size: u64, page: u64) {
        if size > 0 {
            self.parts.push(Part { name, at: self.end, size });
            self.end = (self.end + size).next_multiple_of(page);
        }
    }

    fn boot(b: &[u8]) -> Option<Head> {
        let (version, new) = (n32(b, 40), matches!(n32(b, 40), 3 | 4));
        // Before there were versions, some vendors had the size of their device trees in this place.
        let old = !new && version > 4;
        let page = if new { 4096 } else { n32(b, 36) };
        let length = if new { 1580 } else { 608 };
        if b.len() < length || !page.is_power_of_two() || !PAGES.contains(&page) {
            return None;
        }
        let (kernel, ramdisk) = if new { (n32(b, 8), n32(b, 12)) } else { (n32(b, 8), n32(b, 16)) };
        let size = n32(b, 20);
        if kernel == 0 && ramdisk == 0 || new && (!(1580..=4096).contains(&size) || b[24..40].iter().any(|c| *c != 0)) {
            return None;
        }
        let mut h = Head { header: page, end: page, unknown: old, ..Head::default() };
        let system = if new { n32(b, 16) } else { n32(b, 44) };
        h.value = vec![("variant", Say::Word("boot"))];
        if !old {
            h.value.push(("version", Say::Int(version)));
        }
        h.value.push(("page_size", Say::Int(page)));
        let mut line = if new { text(b, 44, 1536) } else { text(b, 64, 512) };
        if !new {
            // What doesn't fit is behind the number of the image.
            line.extend(text(b, 608, 1024));
            h.value.push(("board", Say::Text(text(b, 48, 16))));
        }
        h.value.push(("cmdline", Say::Text(line)));
        if system != 0 {
            h.value.extend(released(system));
        }
        h.part("kernel", kernel, page);
        h.part("ramdisk", ramdisk, page);
        if new {
            h.part("boot_signature", if version == 4 { n32(b, 1580) } else { 0 }, page);
            return Some(h);
        }
        h.part("second", n32(b, 24), page);
        h.value.extend([("kernel_addr", Say::Int(n32(b, 12))), ("ramdisk_addr", Say::Int(n32(b, 20))), ("second_addr", Say::Int(n32(b, 28))), ("tags_addr", Say::Int(n32(b, 32)))]);
        if old {
            h.part("dt", version, page);
        } else if version > 0 {
            // Its place is in the header, too.
            let (size, at) = (n32(b, 1632), n64(b, 1636));
            if size > 0 {
                h.part("recovery_dtbo", size, page);
                if let Some(p) = h.parts.last_mut() {
                    p.at = at;
                }
            }
            if version == 2 {
                h.part("dtb", n32(b, 1648), page);
                h.value.push(("dtb_addr", Say::Int(n64(b, 1652))));
            }
        }
        h.value.push(("id", Say::Bytes(b[576..608].to_vec())));
        Some(h)
    }

    fn vendor(b: &[u8]) -> Option<Head> {
        let (version, page, length) = (n32(b, 8), n32(b, 12), n32(b, 2096));
        if b.len() < 2112 || !page.is_power_of_two() || !PAGES.contains(&page) || !(3..=16).contains(&version) || !(2112..=1 << 16).contains(&length) {
            return None;
        }
        let first = length.next_multiple_of(page);
        let mut h = Head { header: first, end: first, unknown: version > 4, ..Head::default() };
        h.value = vec![
            ("variant", Say::Word("vendor_boot")),
            ("version", Say::Int(version)),
            ("page_size", Say::Int(page)),
            ("board", Say::Text(text(b, 2080, 16))),
            ("cmdline", Say::Text(text(b, 28, 2048))),
            ("kernel_addr", Say::Int(n32(b, 16))),
            ("ramdisk_addr", Say::Int(n32(b, 20))),
            ("tags_addr", Say::Int(n32(b, 2076))),
            ("dtb_addr", Say::Int(n64(b, 2104))),
        ];
        let ramdisks = n32(b, 24);
        h.ramdisks = (h.end, ramdisks);
        h.part("vendor_ramdisk", ramdisks, page);
        h.part("dtb", n32(b, 2100), page);
        if version == 4 {
            let (size, count, row) = (n32(b, 2112), n32(b, 2116), n32(b, 2120));
            if count > 0 && (row < 108 || count * row > size) {
                return None;
            }
            if count > 0 {
                // They are the parts, and not all of them together.
                h.parts.retain(|p| p.name != "vendor_ramdisk");
                h.table = Some((h.end, count, row));
            }
            h.part("table", size, page);
            h.parts.retain(|p| p.name != "table");
            h.part("bootconfig", n32(b, 2124), page);
        }
        Some(h)
    }

    fn trees(b: &[u8]) -> Option<Head> {
        let [size, header, row, count, first, page, version] = [4, 8, 12, 16, 20, 24, 28].map(|at| b32(b, at));
        if b.len() < 32 || header < 32 || row < 32 || first < header || row > 4096 || count > 1 << 16 || first + count * row > size {
            return None;
        }
        let value = vec![("variant", Say::Word("dtbo")), ("version", Say::Int(version)), ("page_size", Say::Int(page))];
        Some(Head { value, header: first, table: Some((first, count, row)), flags: version == 1, trees: true, end: size, ..Head::default() })
    }

    /// The first bytes of the parts say whether this is an image, and not only a text with the same mark: some of them begin with something known.
    pub fn confirmed(&self, f: &File) -> Result<bool, Miss> {
        if let Some((at, count, row)) = self.table.filter(|_| self.trees) {
            if count == 0 {
                return Ok(false);
            }
            let place = b32(f.get(at, row.min(32))?, 4);
            return Ok(known(f.up_to(place, 64)?));
        }
        let first = self.parts.iter().map(|p| p.at).chain([self.ramdisks.0]).filter(|at| *at >= self.header);
        for at in first {
            if known(f.up_to(at, 64)?) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Does a kernel, a ramdisk or a device tree begin like this?
fn known(b: &[u8]) -> bool {
    const FIRST: [&[u8]; 11] = [b"\x1f\x8b\x08", b"\x02\x21\x4c\x18", b"\x04\x22\x4d\x18", b"0707", b"\x28\xb5\x2f\xfd", b"\xfd7zXZ", b"BZh", b"\x89LZO", b"\xd0\x0d\xfe\xed", b"QCDT", b"\x88\x16\x88\x58"];
    FIRST.iter().any(|m| b.starts_with(m)) || b.get(56..60) == Some(b"ARM\x64") || b.get(36..40) == Some(b"\x18\x28\x6f\x01")
}

/// The version of Android, and the month of its last repairs.
fn released(n: u64) -> Fields {
    let (year, month) = (2000 + (n >> 4 & 0x7f), n & 0xf);
    let version = [digits(n >> 25), digits(n >> 18 & 0x7f), digits(n >> 11 & 0x7f)].join(&b"."[..]);
    let mut day = digits(year);
    day.extend(if month < 10 { &b"-0"[..] } else { b"-" });
    day.extend(digits(month));
    vec![("os_version", Say::Text(version)), ("os_patch_level", Say::Text(day))]
}

/// Numbers whose meaning only the vendor knows, without the zeros at the end.
fn numbers(name: &'static str, mut n: Vec<u64>) -> Option<(&'static str, Say)> {
    n.truncate(n.iter().rposition(|n| *n != 0).map_or(0, |i| i + 1));
    (!n.is_empty()).then_some((name, Say::Ints(n)))
}

#[derive(Default)]
pub struct Image {
    /// Where it ends, once all was read.
    end: u64,
}

impl Image {
    /// The rows of the table, as entries, and whether all of them are there.
    fn rows(h: &Head, f: &File, out: &mut Vec<Give>) -> Result<bool, Miss> {
        let Some((at, count, row)) = h.table else { return Ok(true) };
        if count > PARTS {
            out.push(Give::Error(ErrorCode::Limit, MANY));
        }
        for i in 0..count.min(PARTS) {
            let b = match f.around(at + i * row, row.min(108)) {
                Err(Miss::Cut) => return Ok(false),
                b => b?,
            };
            let n = if h.trees {
                let [size, place, id, rev] = [0, 4, 8, 12].map(|at| b32(b, at));
                let mut value = vec![("name", Say::Text(digits(i))), ("size", Say::Int(size)), ("id", Say::Int(id)), ("rev", Say::Int(rev))];
                let packed = if h.flags { b32(b, 16) & 15 } else { 0 };
                if packed > 0 {
                    value.push(("compression", ["zlib", "gzip"].get(packed as usize - 1).map_or(Say::Int(packed), |w| Say::Word(w))));
                }
                value.extend(numbers("custom", [16, 20, 24, 28].iter().skip(h.flags.into()).map(|at| b32(b, *at)).collect()));
                let mut n = Node { value, ..Node::default() };
                if packed > 2 {
                    n.error(ErrorCode::Unsupported, PACKED);
                }
                Self::place(&mut n, place, size, (h.header, h.end));
                n
            } else {
                let [size, place, kind] = [0, 4, 8].map(|at| n32(b, at));
                let mut name = b"vendor_ramdisk".to_vec();
                name.extend(if i < 10 { &b"0"[..] } else { b"" });
                name.extend(digits(i));
                let kind = ["none", "platform", "recovery", "dlkm"].get(kind as usize).map_or(Say::Int(kind), |w| Say::Word(w));
                let mut value = vec![("name", Say::Text(name)), ("size", Say::Int(size)), ("type", kind), ("label", Say::Text(text(b, 12, 32)))];
                value.extend(numbers("board_id", (0..16).map(|i| n32(b, 44 + i * 4)).collect()));
                let mut n = Node { value, ..Node::default() };
                Self::place(&mut n, h.ramdisks.0 + place, size, (h.ramdisks.0, h.ramdisks.0 + h.ramdisks.1));
                n
            };
            out.push(Give::Node(n));
        }
        Ok(true)
    }

    fn entry(h: &Head, p: &Part, f: &File) -> Result<Give, Miss> {
        let mut value = vec![("name", Say::Word(p.name)), ("size", Say::Int(p.size))];
        // MediaTek has 512 bytes in front of a kernel or a ramdisk.
        if f.up_to(p.at, 4)? == b"\x88\x16\x88\x58" {
            value.push(("wrapper", Say::Word("mediatek")));
        }
        let mut n = Node { value, ..Node::default() };
        Self::place(&mut n, p.at, p.size, (h.header, u64::MAX));
        Ok(Give::Node(n))
    }

    fn place(n: &mut Node, at: u64, size: u64, room: (u64, u64)) {
        if at < room.0 || at + size > room.1 {
            n.error(ErrorCode::Malformed, OUTSIDE);
        } else {
            n.data = Some(vec![Piece::Disk(at, size)]);
        }
    }
}

impl Volume for Image {
    const ID: &'static str = "android_boot";
    const MESSAGES: &'static [&'static str] = &[HEADER, VERSION, OUTSIDE, MANY, PACKED];
    const CUT: &'static str = "the file ends before the image does";

    fn new() -> Self {
        Image::default()
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        if self.end > 0 {
            return if self.end > f.end() { Err(Stop::Miss(Miss::Cut)) } else { Ok(None) };
        }
        let b = f.up_to(0, HEAD)?;
        let Some(h) = Head::parse(b) else {
            // A part of a header is no damaged one.
            return if f.end() < HEAD && [BOOT, VENDOR, TREES].iter().any(|m| b.starts_with(m) || m.starts_with(b)) { Err(Stop::Miss(Miss::Cut)) } else { bad(HEADER) };
        };
        let foot = match f.end().checked_sub(64).filter(|at| *at >= h.end) {
            Some(at) => Some((at, f.up_to(at, 64)?)),
            None => None,
        };
        let mut out: Vec<Give> = Vec::new();
        if h.unknown {
            out.push(Give::Error(ErrorCode::Unsupported, VERSION));
        }
        out.extend(h.value.iter().map(|(k, v)| Give::Set(k, v.clone())));
        // Without all of the table, what comes behind it has no number yet.
        let mut whole = false;
        let (front, behind) = h.parts.split_at(h.parts.iter().position(|p| h.table.is_some_and(|t| p.at > t.0)).unwrap_or(h.parts.len()));
        for p in front {
            out.push(Self::entry(&h, p, f)?);
        }
        if Self::rows(&h, f, &mut out)? {
            for p in behind {
                out.push(Self::entry(&h, p, f)?);
            }
            let table = h.table.map(|(at, count, row)| ("table", at, count * row));
            whole = true;
            for (word, at, n) in [Some(("header", 0, h.header)), table].into_iter().flatten() {
                whole &= at + n <= f.end();
                if whole {
                    out.push(Give::Node(Node::area(word, at, n)));
                }
            }
        }
        self.end = h.end;
        // The data for verified boot, whose place is said at the end of the partition.
        if let (true, Some((at, b))) = (whole, foot) {
            let number = |at: usize| b32(b, at) << 32 | b32(b, at + 4);
            let (place, size) = (number(20), number(28));
            if b.starts_with(b"AVBf") && place >= h.end && place.checked_add(size).is_some_and(|e| e <= at) {
                out.push(Give::Node(Node { data: Some(vec![Piece::Disk(place, size)]), ..Node::entry(vec![("name", Say::Word("vbmeta")), ("size", Say::Int(size))]) }));
                out.push(Give::Node(Node::area("footer", at, 64)));
                self.end = f.end();
            }
        }
        Ok(Some(out))
    }

    fn used(&self, _: u64) -> u64 {
        self.end
    }

    fn save(&self, to: &mut Saver) {
        to.int(self.end);
    }

    fn load(from: &mut Loader) -> Option<Self> {
        Some(Image { end: from.int()? })
    }
}
