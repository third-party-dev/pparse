//! A catalog: formats that no plugin reads, for a hunt (cddl/catalog.cddl, spec/hunting.md "The catalog").

use crate::codec::*;
use crate::frame::{Frame, dec_frame};
use crate::hunt::{Pattern, Tag, dec_mime, dec_tags};
use crate::manifest::valid_id;
use crate::{Error, Result};
use alloc::vec::Vec;
use pparse_cbor::{Decoder, Limits};

pub const MAX_CATALOG: usize = 16 << 20;
const MAX_ROWS: usize = 65_536;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub mime: Option<&'a str>,
    pub extensions: Vec<&'a str>,
    /// Each has a place and bytes.
    pub tags: Vec<Tag<'a>>,
    /// They are looked for at every place, and not only where something begins.
    pub sweep: bool,
    pub source: u64,
    pub frame: Option<Frame>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog<'a> {
    pub id: &'a str,
    pub version: &'a str,
    pub sources: Vec<&'a str>,
    pub rows: Vec<Row<'a>>,
}

fn dec_row<'a>(d: &mut Decoder<'a>) -> Result<Row<'a>> {
    let mut k = Keys::open(d, 5, 8)?;
    let mime = if k.has(d, "mime")? { Some(dec_mime(d)?) } else { None };
    k.need(d, "name")?;
    let name = d.text()?;
    k.need(d, "tags")?;
    let tags = dec_tags(d)?;
    let frame = if k.has(d, "frame")? { Some(dec_frame(d)?) } else { None };
    k.need(d, "sweep")?;
    let sweep = bool_(d)?;
    k.need(d, "title")?;
    let title = d.text()?;
    k.need(d, "source")?;
    let source = u64_(d)?;
    let extensions = if k.has(d, "extensions")? { list1(d, |d| Ok(d.text()?))? } else { Vec::new() };
    k.end()?;
    let plain = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    let good = (1..=63).contains(&name.len())
        && plain(name.as_bytes()[0])
        && name.bytes().all(|c| plain(c) || b"_.+-".contains(&c))
        && (1..=80).contains(&title.len())
        && title.bytes().all(|c| (0x20..0x7f).contains(&c))
        && tags.iter().all(|t| t.at.is_some() && matches!(t.pattern, Pattern::Bytes { .. }));
    if good { Ok(Row { name, title, mime, extensions, tags, sweep, source, frame }) } else { Err(Error::Value) }
}

impl<'a> Catalog<'a> {
    pub fn decode(buf: &'a [u8]) -> Result<Self> {
        if buf.len() > MAX_CATALOG {
            return Err(Error::Value);
        }
        let mut d = Decoder::new(buf, Limits::DEFAULT)?;
        map(&mut d, 4)?;
        key(&mut d, "id")?;
        let id = d.text()?;
        key(&mut d, "rows")?;
        let rows = list(&mut d, dec_row)?;
        key(&mut d, "sources")?;
        let sources = list1(&mut d, |d| Ok(d.text()?))?;
        key(&mut d, "version")?;
        let version = d.text()?;
        d.finish()?;
        if valid_id(id) && rows.len() <= MAX_ROWS && rows.iter().all(|r| r.source < sources.len() as u64) { Ok(Catalog { id, version, sources, rows }) } else { Err(Error::Value) }
    }
}
