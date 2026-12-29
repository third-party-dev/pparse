//! A physical volume: its label, its header, and the areas with the metadata.

use alloc::string::String;
use alloc::vec::Vec;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::text::{Node, parse};

pub const MARK: &[u8] = b"LABELONE";
pub const KIND: &[u8] = b"LVM2 001";
/// Of the volumes of LVM 1, with the version behind it.
pub const FIRST: &[u8] = b"HM\x01\0";
const AREA: &[u8] = b" LVM2 x[5A%r0N*>";
/// The longest text, and how much of a ring is searched for older ones.
const LONGEST: u64 = 16 << 20;
const RING: u64 = 4 << 20;
const OLDER: usize = 256;

pub const LABEL: &str = "the checksum of the label is wrong";
pub const DAMAGED: &str = "the metadata is damaged";
pub const CUT: &str = "the volume ends before its metadata does";

pub fn u32_(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
pub fn u64_(b: &[u8], at: usize) -> u64 {
    u64::from(u32_(b, at)) | u64::from(u32_(b, at + 4)) << 32
}

/// LVM's checksum: a CRC-32 that begins with a number of its own and isn't turned around at the end.
pub fn crc(parts: &[&[u8]]) -> u32 {
    let mut c = 0xf597_a6cf_u32;
    for b in parts.iter().flat_map(|p| p.iter()) {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = c >> 1 ^ (0xedb8_8320 & 0u32.wrapping_sub(c & 1));
        }
    }
    c
}

/// A UUID as LVM prints it.
pub fn uuid(b: &[u8]) -> Option<String> {
    let mut out = String::new();
    for (i, c) in b.get(..32)?.iter().enumerate() {
        if !(c.is_ascii_alphanumeric() || matches!(c, b'!' | b'#')) {
            return None;
        }
        if i >= 6 && i <= 26 && (i - 6) % 4 == 0 {
            out.push('-');
        }
        out.push(char::from(*c));
    }
    Some(out)
}

#[derive(Clone, Debug, Default)]
pub struct Volume {
    pub uuid: String,
    pub size: u64,
    /// Is the label's checksum right?
    pub right: bool,
    /// Where the metadata can be: offset and length.
    pub areas: Vec<(u64, u64)>,
    /// What comes before the data, as far as the header says it.
    pub start: u64,
}

impl Volume {
    /// The label in a sector: `n` is its number.
    pub fn parse(b: &[u8], n: u64) -> Option<Volume> {
        if !b.starts_with(MARK) || b.get(24..32)? != KIND || u64_(b, 8) != n {
            return None;
        }
        let at = u32_(b, 20) as usize;
        let head = b.get(at..).filter(|h| at >= 32 && h.len() >= 40)?;
        let mut v = Volume { uuid: uuid(head)?, size: u64_(head, 32), right: b.get(20..512).is_some_and(|x| crc(&[x]) == u32_(b, 16)), ..Volume::default() };
        let mut rows = head[40..].chunks_exact(16).map(|r| (u64_(r, 0), u64_(r, 8)));
        v.start = rows.by_ref().take_while(|r| r.0 != 0).map(|r| r.0).min().unwrap_or(0);
        v.areas = rows.take_while(|r| r.0 != 0).collect();
        Some(v)
    }
    /// The volume in this file, if it is one.
    pub fn find(f: &File) -> Result<Option<Volume>, Miss> {
        let b = f.up_to(0, 2048)?;
        Ok(b.chunks(512).zip(0..).find_map(|(s, n)| Volume::parse(s, n)))
    }
}

/// A text of the metadata.
#[derive(Clone, Debug)]
pub struct Text {
    pub all: Node,
    pub seqno: u64,
    /// Where it begins.
    pub at: u64,
}

impl Text {
    fn new(b: &[u8], at: u64) -> Option<Text> {
        let all = parse(b)?;
        let seqno = all.nodes.first()?.int("seqno")?;
        Some(Text { all, seqno, at })
    }
    pub fn group(&self) -> &Node {
        &self.all.nodes[0]
    }
}

#[derive(Default)]
pub struct Found {
    /// The newest one.
    pub text: Option<Text>,
    pub older: Vec<Text>,
    pub error: Option<(ErrorCode, &'static str)>,
}

/// What the areas of a volume say.
pub fn texts(f: &File, v: &Volume, history: bool) -> Result<Found, Miss> {
    let mut out = Found::default();
    for (at, n) in v.areas.iter().copied().take(8) {
        match one(f, at, n) {
            Ok(Ok(t)) => {
                if t.as_ref().is_some_and(|t| out.text.as_ref().is_none_or(|have| t.seqno > have.seqno)) {
                    out.text = t;
                }
            }
            Ok(Err(e)) => out.error = Some(e),
            Err(Miss::Cut) => out.error = Some((ErrorCode::Truncated, CUT)),
            Err(e) => return Err(e),
        }
    }
    let Some((now, (at, n))) = out.text.as_ref().zip(v.areas.first().copied()).filter(|_| history) else { return Ok(out) };
    let (seqno, now) = (now.seqno, now.at);
    let from = at.saturating_add(512);
    let ring = f.up_to(from, n.saturating_sub(512).min(RING))?;
    // On a volume that is cut, some are missing: then nothing is said of them.
    if (ring.len() as u64) < n.saturating_sub(512).min(RING) {
        return Ok(out);
    }
    for (i, s) in ring.chunks(512).enumerate() {
        let brace = s.iter().position(|c| !(c.is_ascii_alphanumeric() || b"_-+.".contains(c))).unwrap_or(0);
        let place = from + i as u64 * 512;
        if brace == 0 || !s[brace..].starts_with(b" {") || place == now || out.older.len() >= OLDER {
            continue;
        }
        let rest = &ring[i * 512..];
        let text = match rest.iter().position(|c| *c == 0) {
            Some(n) => Text::new(&rest[..n], place),
            None => Text::new(&[rest, &ring[..ring.iter().position(|c| *c == 0).unwrap_or(0)]].concat(), place),
        };
        out.older.extend(text.filter(|t| t.seqno < seqno && t.all.nodes[0].node("physical_volumes").is_some()));
    }
    out.older.sort_by_key(|t| core::cmp::Reverse(t.seqno));
    out.older.dedup_by_key(|t| t.seqno);
    Ok(out)
}

type Fault = (ErrorCode, &'static str);

fn one(f: &File, at: u64, n: u64) -> Result<Result<Option<Text>, Fault>, Miss> {
    let damaged = Ok(Err((ErrorCode::Malformed, DAMAGED)));
    let h = f.get(at, 512)?;
    if &h[4..20] != AREA || crc(&[&h[4..]]) != u32_(h, 0) {
        return damaged;
    }
    let (from, size, sum, flags) = (u64_(h, 40), u64_(h, 48), u32_(h, 56), u32_(h, 60));
    // No group yet, or an area that LVM doesn't use.
    if from == 0 || size == 0 || flags & 1 != 0 {
        return Ok(Ok(None));
    }
    if from < 512 || from >= n || size > LONGEST || size > n - 512 {
        return damaged;
    }
    let first = size.min(n - from);
    let a = f.get(at.saturating_add(from), first)?;
    // It goes on at the beginning of the ring.
    let b = if size > first { f.get(at + 512, size - first)? } else { &[] };
    if crc(&[a, b]) != sum {
        return damaged;
    }
    let text = if b.is_empty() { Text::new(a, at + from) } else { Text::new(&[a, b].concat(), at + from) };
    Ok(text.map(Some).ok_or((ErrorCode::Malformed, DAMAGED)))
}
