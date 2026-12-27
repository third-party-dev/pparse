//! Core files of Linux: ELF files whose segments are ranges of memory, with a note that names the files that were mapped there. All numbers in it are hostile.

use super::{Bad, MOST_REGIONS, Name, Region};
use pparse_platform::ReadAt;
use std::fs::File;
use std::sync::Arc;

/// The most bytes of notes that are read. A note of registers for each thread is there, too, so there can be many.
const LONGEST_NOTES: u64 = 64 << 20;

const PT_LOAD: u64 = 1;
const PT_NOTE: u64 = 4;
/// "FILE"
const NT_FILE: u64 = 0x4649_4c45;

struct Numbers {
    big: bool,
    wide: bool,
}

impl Numbers {
    /// The number of `n` bytes at `at`, or `None` behind the end.
    fn get(&self, b: &[u8], at: usize, n: usize) -> Option<u64> {
        let b = b.get(at..at.checked_add(n)?)?;
        let add = |a: u64, b: &u8| a << 8 | u64::from(*b);
        Some(if self.big { b.iter().fold(0, add) } else { b.iter().rev().fold(0, add) })
    }

    /// The size of an address.
    fn word(&self) -> usize {
        if self.wide { 8 } else { 4 }
    }
}

/// Exactly these bytes of the file.
fn part(file: &File, size: u64, at: u64, length: u64) -> Option<Vec<u8>> {
    if at.checked_add(length)? > size {
        return None;
    }
    let mut out = vec![0; usize::try_from(length).ok()?];
    let mut got = 0;
    while got < out.len() {
        match file.read_at(at + got as u64, &mut out[got..]) {
            Ok(n) if n > 0 => got += n,
            _ => return None,
        }
    }
    Some(out)
}

/// A mapped file: from, to, name.
type Mapped = (u64, u64, Arc<[u8]>);

struct Segment {
    kind: u64,
    flags: u64,
    at: u64,
    start: u64,
    there: u64,
    length: u64,
}

pub fn regions(file: &File, size: u64) -> Result<Vec<Region>, Bad> {
    let head = part(file, size, 0, size.min(64)).unwrap_or_default();
    if !head.starts_with(b"\x7fELF") {
        return Err("it is no core file, and there is no list of its regions beside it (NAME.regions)".into());
    }
    let cut = || String::from("the core file is damaged: its header leads out of it");
    let n = Numbers { big: head.get(5) == Some(&2), wide: head.get(4) == Some(&2) };
    if !matches!(head.get(4..6), Some([1 | 2, 1 | 2])) {
        return Err("the core file is damaged: it has no such size or order of numbers".into());
    }
    if n.get(&head, 16, 2) != Some(4) {
        return Err("it is an ELF file and no core file".into());
    }
    // e_phoff, e_shoff, e_phentsize, e_phnum
    let (at, sections, each, count) = if n.wide { (n.get(&head, 32, 8), n.get(&head, 40, 8), n.get(&head, 54, 2), n.get(&head, 56, 2)) } else { (n.get(&head, 28, 4), n.get(&head, 32, 4), n.get(&head, 42, 2), n.get(&head, 44, 2)) };
    let (Some(at), Some(sections), Some(each), Some(mut count)) = (at, sections, each, count) else { return Err(cut()) };
    if count == 0xffff {
        // There are more than fit: the first section has the number, in sh_info.
        let (whole, field) = if n.wide { (64, 44) } else { (40, 28) };
        count = part(file, size, sections, whole).and_then(|s| n.get(&s, field, 4)).ok_or_else(cut)?;
    }
    let least = if n.wide { 56 } else { 32 };
    if !(least..=256).contains(&each) {
        return Err("the core file is damaged: its segments have no such size".into());
    }
    if count > MOST_REGIONS as u64 {
        return Err(format!("it has more than {MOST_REGIONS} regions"));
    }
    let table = part(file, size, at, each * count).ok_or_else(cut)?;
    let segments = table.chunks_exact(each as usize).filter_map(|b| {
        let g = |wide: (usize, usize), narrow: (usize, usize)| if n.wide { n.get(b, wide.0, wide.1) } else { n.get(b, narrow.0, narrow.1) };
        Some(Segment {
            kind: n.get(b, 0, 4)?,
            flags: g((4, 4), (24, 4))?,
            at: g((8, 8), (4, 4))?,
            start: g((16, 8), (8, 4))?,
            there: g((32, 8), (16, 4))?,
            length: g((40, 8), (20, 4))?,
        })
    });
    let (mut files, mut out, mut left) = (Vec::new(), Vec::new(), LONGEST_NOTES);
    let segments: Vec<Segment> = segments.collect();
    for s in segments.iter().filter(|s| s.kind == PT_NOTE) {
        // Without the names of its files a core is still good.
        if let Some(b) = Some(s.there).filter(|l| *l <= left).and_then(|l| part(file, size, s.at, l)) {
            left -= s.there;
            names(&n, &b, &mut files);
        }
    }
    files.sort_by_key(|f| f.0);
    for s in segments.iter().filter(|s| s.kind == PT_LOAD) {
        let label = label(&files, s);
        let there = s.there.min(s.length);
        out.push(Region { start: s.start, length: there, at: Some(s.at), label: label.clone() });
        // The rest was in memory, and wasn't written.
        out.push(Region { start: s.start.checked_add(there).ok_or_else(|| format!("the region at {:#x} goes beyond the addresses there are", s.start))?, length: s.length - there, at: None, label });
    }
    left_out(&files, &mut out);
    Ok(out)
}

/// Many dumps leave out files that were mapped and not changed, gcore's without a segment for them. A model can be one of these, so the map says that they were there.
fn left_out(files: &[Mapped], out: &mut Vec<Region>) {
    let mut there: Vec<(u64, u64)> = out.iter().filter(|r| r.length > 0).map(|r| (r.start, r.start.saturating_add(r.length))).collect();
    there.sort_unstable();
    let (mut n, mut at) = (0, 0);
    for f in files {
        at = f.0.max(at);
        while at < f.1 {
            while there.get(n).is_some_and(|t| t.1 <= at) {
                n += 1;
            }
            let next = there.get(n).map_or(u64::MAX, |t| t.0);
            if next > at {
                let to = next.min(f.1);
                out.push(Region { start: at, length: to - at, at: None, label: Name { rights: None, file: Some(f.2.clone()) } });
                at = to;
            } else {
                at = there[n].1;
            }
        }
    }
}

/// The mapped files: from, to, name. A table that is damaged gives those that can be read.
fn names(n: &Numbers, b: &[u8], out: &mut Vec<Mapped>) {
    let mut at = 0;
    while let (Some(name), Some(size), Some(kind)) = (n.get(b, at, 4), n.get(b, at + 4, 4), n.get(b, at + 8, 4)) {
        let up = |x: u64| (x as usize).next_multiple_of(4);
        let from = at + 12 + up(name);
        let Some(d) = b.get(from..from + size as usize) else { return };
        at = from + up(size);
        if kind != NT_FILE {
            continue;
        }
        let w = n.word();
        let Some(count) = n.get(d, 0, w) else { continue };
        // Each has three numbers, and a name that takes a byte or more.
        let Some(names) = usize::try_from(count).ok().and_then(|c| c.checked_mul(3 * w)).and_then(|t| d.get(2 * w + t..)) else { continue };
        let mut names = names.split(|b| *b == 0);
        for i in 0..count as usize {
            if out.len() == MOST_REGIONS {
                return;
            }
            let row = 2 * w + i * 3 * w;
            let (Some(from), Some(to), Some(name)) = (n.get(d, row, w), n.get(d, row + w, w), names.next()) else { break };
            out.push((from, to, name.into()));
        }
    }
}

/// The file that was mapped at a segment, and what the program could do there.
fn label(files: &[Mapped], s: &Segment) -> Name {
    let n = files.partition_point(|f| f.0 <= s.start);
    let file = n.checked_sub(1).and_then(|n| files.get(n)).filter(|f| s.start < f.1 && !f.2.is_empty()).map(|f| f.2.clone());
    let rights = [(4, b'r'), (2, b'w'), (1, b'x')].map(|(bit, c)| if s.flags & bit != 0 { c } else { b'-' });
    Name { rights: Some(rights), file }
}
