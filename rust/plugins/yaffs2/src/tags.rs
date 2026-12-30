//! What a page says about itself: in the spare bytes to whom it belongs, and in a page of its own what a file is.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::flash::PAGES;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

/// The part of a header that has something in it.
pub const HEADER: u64 = 512;
/// The numbers of files, and those of the folders that have a meaning.
const NUMBERS: core::ops::Range<u32> = 1..1 << 18;
pub const ROOT: u32 = 1;
/// Files without a name any more, and those that are deleted.
pub const GONE: [u32; 2] = [3, 4];
/// No page belongs to such a file: it is a list of the others.
const LISTS: [u32; 2] = [0x10, 0x20];
/// The number of a block begins here.
const FIRST: core::ops::Range<u32> = 0x1000..0xefff_ff01;
/// Pages that are looked at to find out how they lie.
const LOOKS: u64 = 32;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Order {
    pub big: bool,
}

impl Order {
    pub fn n32(self, b: &[u8], at: usize) -> u32 {
        let n = b.get(at..at + 4).map_or([0; 4], |b| [b[0], b[1], b[2], b[3]]);
        if self.big { u32::from_be_bytes(n) } else { u32::from_le_bytes(n) }
    }
}

/// How the pages lie. Without spare bytes, `spare` is 0.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Shape {
    pub page: u64,
    pub spare: u64,
    /// Where in the spare bytes the tags are.
    pub tags: u64,
    pub order: Order,
}

impl Shape {
    pub fn step(&self) -> u64 {
        self.page + self.spare
    }
    /// The first version, with small pages.
    pub fn old(&self) -> bool {
        self.page == 512
    }
}

/// To whom a page belongs. The number of the piece is 0 for a header.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tags {
    /// Counts up with each erase block; of the first version, 2 bits that count the copies.
    pub order: u32,
    pub object: u32,
    pub piece: u32,
    pub length: u32,
}

pub enum Page {
    Empty,
    /// It no longer counts, or is of no file.
    Other,
    Bad,
    Of(Tags),
}

pub fn tags(b: &[u8], s: &Shape) -> Page {
    if b.iter().all(|b| *b == 0xff) {
        return Page::Empty;
    }
    if s.old() {
        let word = |at: [usize; 4]| Order::default().n32(&at.map(|i| b[i]), 0);
        let (a, c) = (word([0, 1, 2, 3]), word([6, 7, 11, 12]));
        if b[4].count_ones() < 7 {
            return Page::Other;
        }
        let t = Tags { order: a >> 20 & 3, object: c & 0x3_ffff, piece: a & 0xf_ffff, length: a >> 22 };
        let fits = t.object > 0 && (t.piece == 0 || (1..=512).contains(&t.length));
        return if fits { Page::Of(t) } else { Page::Bad };
    }
    let n = |i: usize| s.order.n32(b, s.tags as usize + 4 * i);
    let (order, mut object, mut piece, length) = (n(0), n(1), n(2), n(3));
    if order == 0x21 {
        return Page::Other;
    }
    // A header can have a part of what it says in here.
    if piece >> 31 != 0 {
        if !(1..=5).contains(&(object >> 28)) {
            return Page::Bad;
        }
        (object, piece) = (object & 0xfff_ffff, 0);
    }
    if LISTS.contains(&object) {
        return Page::Other;
    }
    let fits = FIRST.contains(&order) && NUMBERS.contains(&object) && (piece == 0 || u64::from(length) <= s.page && length > 0) && u64::from(piece) * s.page < 1 << 42;
    if fits { Page::Of(Tags { order, object, piece, length }) } else { Page::Bad }
}

/// What a file is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    File,
    Link,
    Folder,
    /// Another name of the file with this number.
    Hard(u32),
    Special,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub kind: Kind,
    pub parent: u32,
    pub name: Vec<u8>,
    pub size: u64,
    /// The file was made shorter, so older pages behind this don't count.
    pub shrinks: bool,
    /// The number of a file that this one took the name of.
    pub replaces: u32,
}

impl Header {
    pub fn parse(b: &[u8], o: Order) -> Option<Header> {
        if b.len() < HEADER as usize {
            return None;
        }
        let name = b[10..266].split(|c| *c == 0).next()?;
        let parent = o.n32(b, 4);
        let kind = match o.n32(b, 0) {
            1 => Kind::File,
            2 => Kind::Link,
            3 => Kind::Folder,
            4 => Kind::Hard(o.n32(b, 296)),
            5 => Kind::Special,
            _ => return None,
        };
        // A sum of the name that nobody uses any more.
        let sum = [b[8], b[9]];
        if !NUMBERS.contains(&parent) || name.len() > 255 || name.contains(&b'/') || !(sum == [0xff; 2] || sum == [0; 2]) {
            return None;
        }
        let high = o.n32(b, 496);
        let size = u64::from(o.n32(b, 292)) | if high == u32::MAX { 0 } else { u64::from(high) << 32 };
        let yes = |at| !matches!(o.n32(b, at), 0 | u32::MAX);
        let replaces = o.n32(b, 504);
        Some(Header { kind, parent, name: name.to_vec(), size: if kind == Kind::File { size } else { 0 }, shrinks: yes(508), replaces: if NUMBERS.contains(&replaces) { replaces } else { 0 } })
    }
    /// Is the mode one of this kind? Without tags, that is all there is to go by.
    fn sane(&self, b: &[u8], o: Order) -> bool {
        let mode = o.n32(b, 268) >> 12;
        b[8..10] == [0xff; 2] && match self.kind {
            Kind::File => mode == 8,
            Kind::Link => mode == 10,
            Kind::Folder => mode == 4,
            Kind::Hard(n) => NUMBERS.contains(&n),
            Kind::Special => matches!(mode, 1 | 2 | 6 | 12),
        }
    }
}

/// How the pages lie: the first size, and the first place of the tags, that fits all of the first pages.
pub fn shape(f: &File) -> Result<Option<Shape>, Miss> {
    let mut miss = false;
    let first = f.up_to(0, HEADER)?;
    let orders: Vec<Order> = match Header::parse(first, Order { big: true }) {
        Some(_) => vec![true],
        None if Header::parse(first, Order { big: false }).is_some() => vec![false],
        None => vec![false, true],
    }
    .into_iter().map(|big| Order { big }).collect();
    for (page, spare) in PAGES {
        let step = page + spare;
        let mut pages = Vec::new();
        for i in 0..LOOKS.min(f.end() / step) {
            match (f.get(i * step, HEADER), f.get(i * step + page, spare)) {
                (Ok(a), Ok(b)) => pages.push((a, b)),
                (Err(Miss::Need), _) | (_, Err(Miss::Need)) => miss = true,
                _ => {}
            }
            // Two pages say of most sizes that they are wrong.
            if i == 1 && !miss && !(0..=spare - 16).any(|tags| orders.iter().any(|o| fits(&pages, &Shape { page, spare, tags, order: *o }, 1))) {
                break;
            }
        }
        if miss {
            continue;
        }
        for order in &orders {
            for tags in 0..=if page == 512 { 0 } else { spare - 16 } {
                let s = Shape { page, spare, tags, order: *order };
                if fits(&pages, &s, 2) {
                    return Ok(Some(s));
                }
            }
        }
    }
    if miss {
        return Err(Miss::Need);
    }
    bare(f, &orders)
}

/// Do these pages have tags that agree with what is in them? At least `least` of them, one header, and few that are damaged.
fn fits(pages: &[(&[u8], &[u8])], s: &Shape, least: usize) -> bool {
    let (mut headers, mut others, mut wrong) = (0, 0, 0);
    for (b, spare) in pages {
        match tags(spare, s) {
            Page::Bad => wrong += 1,
            Page::Empty if !b.iter().all(|b| *b == 0xff) => wrong += 1,
            Page::Empty | Page::Other => {}
            Page::Of(t) if t.piece == 0 => {
                if Header::parse(b, s.order).is_some() { headers += 1 } else { wrong += 1 }
            }
            Page::Of(_) => others += 1,
        }
    }
    let good = headers + others;
    headers > 0 && good >= least && (wrong * 8 <= good || least == 1 && wrong <= 1)
}

/// Without spare bytes, only the headers can be told from other pages.
fn bare(f: &File, orders: &[Order]) -> Result<Option<Shape>, Miss> {
    const SMALLEST: u64 = 2048;
    let (mut miss, mut found) = (false, None);
    let pages: Vec<_> = (0..2 * LOOKS.min(f.end() / SMALLEST)).map(|i| f.get(i * SMALLEST, HEADER)).collect();
    miss |= pages.iter().any(|p| *p == Err(Miss::Need));
    for order in orders {
        let there: Vec<u64> = pages.iter().zip(0..).filter(|(b, _)| b.as_ref().is_ok_and(|b| Header::parse(b, *order).is_some_and(|h| h.sane(b, *order)))).map(|(_, i)| i).collect();
        if there.len() >= 3 && there[0] == 0 {
            let all = there.iter().fold(0, |a: u64, b| a | b);
            found = found.or(Some(Shape { page: SMALLEST << all.trailing_zeros().min(3), spare: 0, tags: 0, order: *order }));
        }
    }
    if miss { Err(Miss::Need) } else { Ok(found) }
}

/// A header of a file system without spare bytes.
pub fn alone(b: &[u8], o: Order) -> Option<Header> {
    Header::parse(b, o).filter(|h| h.sane(b, o))
}
