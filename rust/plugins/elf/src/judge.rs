//! Is a hit of the mark an ELF file (spec/hunting.md, "judge")? It ends behind the later of its table of sections and its last segment. What is appended to
//! a program is not a part of it.

use alloc::vec;
use pparse_sdk::Judged;
use pparse_sdk::look::{Look, Seen, no};
use pparse_sdk::msg::Input;

pub fn judge(start: u64, input: &Input) -> Judged {
    let look = Look::new(input);
    let Some(b) = look.at(0) else { return look.read(&[(start, 64)]) };
    let (Some(1 | 2), Some(big)) = (b.get(4), b.get(5).map(|o| *o == 2)) else { return no() };
    let w = usize::from(b[4]) * 4;
    let n = |d: &[u8], at: usize, len: usize| -> Option<u64> {
        let d = d.get(at..at.checked_add(len)?)?;
        let next = |v: u64, b: &u8| v << 8 | u64::from(*b);
        Some(if big { d.iter().fold(0, next) } else { d.iter().rev().fold(0, next) })
    };
    let small = 24 + 3 * w + 4;
    let numbers = || {
        let kind = n(b, 16, 2)?;
        Some((kind, n(b, 20, 4)?, n(b, 24 + w, w)?, n(b, 24 + 2 * w, w)?, [n(b, small, 2)?, n(b, small + 2, 2)?, n(b, small + 4, 2)?, n(b, small + 6, 2)?, n(b, small + 8, 2)?]))
    };
    let seen = |end, checked, evidence| look.is(Seen { start, end, exact: false, checked, evidence, variant: None });
    let Some((kind, version, segments, sections, [head, row, rows, line, lines])) = numbers() else { return seen(None, b.len() as u64, vec!["header", "cut"]) };
    // Kinds from 0xfe00 on belong to systems and processors. The code for GPUs has the version of CUDA in the place of the 1.
    let right = (kind <= 4 || kind >= 0xfe00) && (version == 1 || n(b, 18, 2) == Some(190)) && head == small as u64 + 12;
    // A row can be longer than ELF has it.
    let fits = |row: u64, least: u64| (least..=1024).contains(&row);
    if !right || (rows > 0 && !fits(row, if w == 8 { 56 } else { 32 })) || (sections > 0 && !fits(line, if w == 8 { 64 } else { 40 })) {
        return no();
    }
    // With more than fit, section 0 has the numbers.
    let (mut rows, mut lines, mut parts) = (rows, lines, vec![(start, 64)]);
    if sections > 0 && (rows == 0xffff || lines == 0) {
        parts.push((start.saturating_add(sections), 64));
        let Some(zero) = look.at(1) else { return look.read(&parts) };
        let (size, info) = if w == 8 { (32, 44) } else { (20, 28) };
        let (Some(size), Some(info)) = (n(zero, size, w), n(zero, info, 4)) else { return seen(None, head, vec!["header", "cut"]) };
        lines = if lines == 0 { size } else { lines };
        rows = if rows == 0xffff { info } else { rows };
    }
    let all = row.saturating_mul(rows);
    parts.push((start.saturating_add(segments), all.min(128 << 10)));
    let Some(table) = look.at(parts.len() - 1) else { return look.read(&parts) };
    let mut end = head;
    if lines > 0 {
        end = end.max(sections.saturating_add(line.saturating_mul(lines)));
    }
    end = end.max(if rows > 0 { segments.saturating_add(all) } else { 0 });
    let (at, size) = if w == 8 { (8, 32) } else { (4, 16) };
    for r in table.chunks_exact(row.max(1) as usize).take(rows as usize) {
        let (Some(at), Some(size)) = (n(r, at, w), n(r, size, w)) else { continue };
        // A segment that is only in memory has no bytes in the file, wherever it says that they are.
        if size > 0 {
            end = end.max(at.saturating_add(size));
        }
    }
    let whole = table.len() as u64 == all;
    seen(Some(start.saturating_add(end)), if whole { head + all } else { head }, if whole { vec!["header", "segments"] } else if table.len() < 128 << 10 { vec!["header", "cut"] } else { vec!["header"] })
}
