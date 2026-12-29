//! The descriptor: a text that says which files the disk is in.

use alloc::vec::Vec;

pub const TITLE: &[u8] = b"# Disk DescriptorFile";
/// It is read up to here, in a file of its own or in an extent.
pub const LONGEST: u64 = 1 << 20;
pub const EXTENTS: usize = 4096;

/// A line for some sectors of the disk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extent {
    pub access: Vec<u8>,
    pub kind: Vec<u8>,
    /// In bytes, as is the offset.
    pub size: u64,
    pub file: Vec<u8>,
    pub offset: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Text {
    pub kind: Vec<u8>,
    pub cid: Vec<u8>,
    pub parent: Vec<u8>,
    pub under: Vec<u8>,
    pub extents: Vec<Extent>,
    /// A line for sectors that can't be understood, or too many of them.
    pub damaged: bool,
}

/// The words of a line. What is in quotation marks is one.
fn words(line: &[u8]) -> Vec<&[u8]> {
    let (mut b, mut out) = (line, Vec::new());
    while out.len() < 6 {
        b = b.trim_ascii_start();
        let Some(first) = b.first() else { break };
        let (from, end) = if *first == b'"' { (1, b[1..].iter().position(|c| *c == b'"').map_or(b.len(), |i| i + 1)) } else { (0, b.iter().position(u8::is_ascii_whitespace).unwrap_or(b.len())) };
        out.push(&b[from..end]);
        b = b.get(end + from..).unwrap_or(&[]);
    }
    out
}

/// So many sectors, as bytes.
fn sectors(b: &[u8]) -> Option<u64> {
    core::str::from_utf8(b).ok()?.parse::<u64>().ok()?.checked_mul(512).filter(|n| *n <= i64::MAX as u64)
}

fn extent(line: &[u8]) -> Option<Extent> {
    let w = words(line);
    let text = |i: usize| w.get(i).map_or(Vec::new(), |w| w.to_vec());
    let offset = match w.get(4) {
        Some(n) => sectors(n)?,
        None => 0,
    };
    Some(Extent { access: text(0).to_ascii_uppercase(), size: sectors(w.get(1)?).filter(|n| *n > 0)?, kind: w.get(2)?.to_ascii_uppercase(), file: text(3), offset })
}

impl Text {
    pub fn parse(b: &[u8]) -> Text {
        let mut out = Text::default();
        let b = &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())];
        for line in b.split(|c| matches!(c, b'\n' | b'\r')).map(<[u8]>::trim_ascii).filter(|l| !l.is_empty() && l[0] != b'#') {
            let first = line.split(u8::is_ascii_whitespace).next().unwrap_or(line).to_ascii_uppercase();
            if matches!(&first[..], b"RW" | b"RDONLY" | b"NOACCESS") {
                match extent(line) {
                    Some(e) if out.extents.len() < EXTENTS => out.extents.push(e),
                    _ => out.damaged = true,
                }
                continue;
            }
            let Some(i) = line.iter().position(|c| *c == b'=') else { continue };
            let value = line[i + 1..].trim_ascii();
            let value = value.strip_prefix(b"\"").map_or(value, |v| v.strip_suffix(b"\"").unwrap_or(v));
            let to = match &line[..i].trim_ascii().to_ascii_lowercase()[..] {
                b"createtype" => &mut out.kind,
                b"cid" => &mut out.cid,
                b"parentcid" => &mut out.parent,
                b"parentfilenamehint" => &mut out.under,
                _ => continue,
            };
            *to = value[..value.len().min(1024)].to_vec();
        }
        // There is nothing under it.
        if out.parent.eq_ignore_ascii_case(b"ffffffff") {
            out.parent.clear();
        }
        out.cid.make_ascii_lowercase();
        out.parent.make_ascii_lowercase();
        out
    }
}
