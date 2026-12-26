//! The headers of RAR archives. Version 5:
//!
//! ```text
//! u32 crc32 | vint size | size bytes: vint type, vint flags, [vint extra size], [vint data size], fields, extra | data
//! ```
//!
//! and version 4 (since RAR 1.5):
//!
//! ```text
//! u16 low half of the crc32 | u8 type | u16 flags | u16 size, of all of the header | [u32 data size] fields | data
//! ```

use alloc::string::String;
use alloc::vec::Vec;
use pparse_codec::Reader;
use pparse_digest::crc32;

pub type Res<T> = Result<T, &'static str>;

const SHORT: &str = "a header is too short for what is in it";

/// What kind of block it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Main,
    File,
    Service,
    /// The headers that follow are encrypted.
    Crypt,
    End,
    Other,
}

pub struct Block {
    pub kind: Kind,
    /// Of the data behind the header.
    pub data: u64,
    pub main: Main,
    pub file: File,
}

#[derive(Default)]
pub struct Main {
    pub solid: bool,
    pub volume: bool,
    pub number: u64,
    pub encrypted: bool,
}

#[derive(Default, Clone)]
pub struct File {
    pub name: Vec<u8>,
    pub size: Option<u64>,
    pub packed: u64,
    pub crc: Option<u32>,
    pub blake2: Option<Vec<u8>>,
    /// Seconds since 1970.
    pub mtime: Option<i64>,
    pub attributes: u64,
    pub host: &'static str,
    /// 0 is stored.
    pub method: u64,
    /// Of the packing: 5 and 3 can be undone.
    pub version: u64,
    pub dictionary: u64,
    pub is_dir: bool,
    pub solid: bool,
    pub encrypted: bool,
    pub before: bool,
    pub after: bool,
    /// What it is a link to.
    pub target: Option<Vec<u8>>,
}

/// How long a header is, from its first bytes, and how many of them are before what is counted. `None` if there are too few.
pub fn frame(b: &[u8], five: bool) -> Res<Option<(usize, usize)>> {
    if !five {
        return match b.get(5..7) {
            None => Ok(None),
            Some(n) => match u16::from_le_bytes([n[0], n[1]]) {
                0..7 => Err("a header has a size that cannot be"),
                n => Ok(Some((n.into(), 0))),
            },
        };
    }
    let mut r = Reader { data: b, pos: 4.min(b.len()) };
    match r.varint(21) {
        Ok(Some(n)) if n > 0 => Ok(Some((r.pos + n as usize, r.pos))),
        Ok(None) => Ok(None),
        _ => Err("a header has a size that cannot be"),
    }
}

fn vint(r: &mut Reader) -> Res<u64> {
    r.varint(64).ok().flatten().ok_or(SHORT)
}

fn sized<'a>(r: &mut Reader<'a>) -> Res<&'a [u8]> {
    let n = vint(r)?;
    r.take(usize::try_from(n).map_err(|_| SHORT)?).ok_or(SHORT)
}

/// `b` is all of the header.
pub fn parse(b: &[u8], five: bool) -> Res<Block> {
    let crc = if five { crc32(&b[4..]).to_le_bytes().to_vec() } else { crc32(&b[2..]).to_le_bytes()[..2].to_vec() };
    // Of the old version, not every kind of block has it.
    if !b.starts_with(&crc) && (five || matches!(b[2], 0x73 | 0x74 | 0x7a | 0x7b)) {
        return Err("a header does not have the checksum that is stored with it");
    }
    if five { new(b) } else { old(b) }
}

fn new(b: &[u8]) -> Res<Block> {
    let Some((_, pos)) = frame(b, true)? else { return Err(SHORT) };
    let mut r = Reader { data: b, pos };
    let (kind, flags) = (vint(&mut r)?, vint(&mut r)?);
    let extra = if flags & 1 != 0 { vint(&mut r)? } else { 0 };
    let data = if flags & 2 != 0 { vint(&mut r)? } else { 0 };
    let split = usize::try_from(extra).ok().and_then(|n| b.len().checked_sub(n)).filter(|n| *n >= r.pos).ok_or(SHORT)?;
    r.data = &b[..split];
    let mut out = Block { kind: Kind::Other, data, main: Main::default(), file: File::default() };
    match kind {
        1 => {
            out.kind = Kind::Main;
            let flags = vint(&mut r)?;
            let number = if flags & 2 != 0 { vint(&mut r)? } else { 0 };
            out.main = Main { solid: flags & 4 != 0, volume: flags & 1 != 0, number, encrypted: false };
        }
        2 | 3 => {
            out.kind = if kind == 2 { Kind::File } else { Kind::Service };
            let f = &mut out.file;
            let has = vint(&mut r)?;
            let size = vint(&mut r)?;
            f.attributes = vint(&mut r)?;
            f.mtime = if has & 2 != 0 { Some(r.u32().ok_or(SHORT)?.into()) } else { None };
            f.crc = if has & 4 != 0 { Some(r.u32().ok_or(SHORT)?) } else { None };
            let info = vint(&mut r)?;
            f.host = match vint(&mut r)? {
                0 => "windows",
                1 => "unix",
                _ => "unknown",
            };
            f.name = sized(&mut r)?.to_vec();
            (f.packed, f.is_dir) = (data, has & 1 != 0);
            f.size = Some(size).filter(|_| has & 8 == 0);
            f.version = if info & 0x3f == 0 { 5 } else { 7 };
            (f.solid, f.method) = (info & 0x40 != 0, info >> 7 & 7);
            f.dictionary = (128 << 10) << (info >> 10 & 15);
            (f.before, f.after) = (flags & 8 != 0, flags & 16 != 0);
            let mut r = Reader { data: b, pos: split };
            while r.left() > 0 {
                let mut x = Reader::new(sized(&mut r)?);
                // A record that is not as it should be is left out.
                let _ = record(f, &mut x);
            }
        }
        4 => out.kind = Kind::Crypt,
        5 => out.kind = Kind::End,
        _ => {}
    }
    Ok(out)
}

fn record(f: &mut File, r: &mut Reader) -> Res<()> {
    match vint(r)? {
        1 => f.encrypted = true,
        2 if vint(r)? == 0 => f.blake2 = Some(r.take(32).ok_or(SHORT)?.to_vec()),
        3 => {
            let flags = vint(r)?;
            if flags & 3 == 3 {
                f.mtime = Some(r.u32().ok_or(SHORT)?.into());
            } else if flags & 2 != 0 {
                // 100 ns since 1601.
                f.mtime = Some((r.u64().ok_or(SHORT)? / 10_000_000) as i64 - 11_644_473_600);
            }
        }
        5 => {
            vint(r)?;
            vint(r)?;
            f.target = Some(sized(r)?.to_vec());
        }
        _ => {}
    }
    Ok(())
}

fn old(b: &[u8]) -> Res<Block> {
    let flags = u32::from(u16::from_le_bytes([b[3], b[4]]));
    let mut r = Reader { data: b, pos: 7 };
    let mut out = Block { kind: Kind::Other, data: 0, main: Main::default(), file: File::default() };
    match b[2] {
        0x73 => {
            out.kind = Kind::Main;
            out.main = Main { solid: flags & 8 != 0, volume: flags & 1 != 0, number: 0, encrypted: flags & 0x80 != 0 };
        }
        0x74 | 0x7a => {
            out.kind = if b[2] == 0x74 { Kind::File } else { Kind::Service };
            out.file = old_file(&mut r, flags).ok_or(SHORT)?;
            out.data = out.file.packed;
        }
        0x7b => out.kind = Kind::End,
        _ if flags & 0x8000 != 0 => out.data = r.u32().ok_or(SHORT)?.into(),
        _ => {}
    }
    Ok(out)
}

fn old_file(r: &mut Reader, flags: u32) -> Option<File> {
    let (mut packed, mut size) = (u64::from(r.u32()?), u64::from(r.u32()?));
    let host = match r.u8()? {
        0 => "msdos",
        1 => "os2",
        2 => "windows",
        3 => "unix",
        4 => "macos",
        5 => "beos",
        _ => "unknown",
    };
    let (crc, time, version, method) = (r.u32()?, r.u32()?, r.u8()?, r.u8()?);
    let (length, attributes) = (r.u16()?, r.u32()?);
    if flags & 0x100 != 0 {
        packed |= u64::from(r.u32()?) << 32;
        size |= u64::from(r.u32()?) << 32;
    }
    let raw = r.take(length.into())?;
    let mut name = if flags & 0x200 != 0 { unicode(raw) } else { raw.to_vec() };
    // The old versions have the separators of DOS.
    name.iter_mut().filter(|c| **c == b'\\').for_each(|c| *c = b'/');
    if flags & 0x400 != 0 {
        r.take(8)?;
    }
    let mut mtime = dos(time);
    if flags & 0x1000 != 0 && r.u16().is_some_and(|t| t >> 12 & 12 == 12) {
        // The second that DOS cannot say.
        mtime = mtime.map(|t| t + 1);
    }
    let dictionary = flags >> 5 & 7;
    Some(File {
        name,
        size: Some(size),
        packed,
        crc: Some(crc),
        blake2: None,
        mtime,
        attributes: attributes.into(),
        host,
        method: u64::from(method).saturating_sub(0x30),
        version: if matches!(version, 29 | 36) { 3 } else { 2 },
        dictionary: (64 << 10) << dictionary,
        is_dir: dictionary == 7,
        solid: flags & 0x10 != 0,
        encrypted: flags & 4 != 0,
        before: flags & 1 != 0,
        after: flags & 2 != 0,
        target: None,
    })
}

/// Seconds since 1970 of a DOS date and time, as if it were UTC.
fn dos(t: u32) -> Option<i64> {
    let (s, m, h) = ((t & 31) * 2, t >> 5 & 63, t >> 11 & 31);
    let (day, month, year) = (t >> 16 & 31, t >> 21 & 15, i64::from(t >> 25) + 1980);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if !(1..=days).contains(&day) || s > 59 || m > 59 || h > 23 {
        return None;
    }
    // Years that begin in March.
    let (y, m0) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let of_year = i64::from((153 * m0 + 2) / 5 + day - 1);
    let days = y * 365 + y / 4 - y / 100 + y / 400 + of_year - 719_468;
    Some(days * 86400 + i64::from(h * 3600 + m * 60 + s))
}

/// A name that is stored as itself, a 0, and what makes UTF-16 of it.
fn unicode(raw: &[u8]) -> Vec<u8> {
    let Some(zero) = raw.iter().position(|b| *b == 0) else { return raw.to_vec() };
    let plain = &raw[..zero];
    let mut r = Reader { data: raw, pos: zero + 1 };
    let mut out: Vec<u16> = Vec::new();
    if units(&mut r, plain, &mut out).is_none() && out.is_empty() {
        return plain.to_vec();
    }
    char::decode_utf16(out).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect::<String>().into_bytes()
}

/// `None` where the data ends.
fn units(r: &mut Reader, plain: &[u8], out: &mut Vec<u16>) -> Option<()> {
    let high = u16::from(r.u8()?) << 8;
    loop {
        let flags = r.u8()?;
        for shift in [6, 4, 2, 0] {
            match flags >> shift & 3 {
                0 => out.push(r.u8()?.into()),
                1 => out.push(high | u16::from(r.u8()?)),
                2 => out.push(r.u16()?),
                _ => {
                    // As in the plain name.
                    let n = r.u8()?;
                    let add = if n & 0x80 != 0 { Some(r.u8()?) } else { None };
                    for c in plain.iter().skip(out.len()).take(usize::from(n & 0x7f) + 2) {
                        out.push(add.map_or(u16::from(*c), |a| high | u16::from(c.wrapping_add(a))));
                    }
                }
            }
        }
    }
}
