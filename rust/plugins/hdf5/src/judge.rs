//! Is a hit of the signature a file (spec/hunting.md, "judge")? The superblock says where it ends.

use alloc::vec;
use pparse_sdk::Judged;
use pparse_sdk::look::{Look, Seen, no};
use pparse_sdk::msg::Input;

/// The longest superblock.
const MOST: u64 = 100;

pub fn judge(hit: u64, input: &Input) -> Judged {
    let look = Look::new(input);
    let Some(b) = look.at(0) else { return look.read(&[(hit, MOST)]) };
    let cut = |checked| look.is(Seen { start: hit, end: None, exact: false, checked, evidence: vec!["superblock", "cut"], variant: None });
    let Some(version) = b.get(8) else { return no() };
    // The sizes of addresses and lengths, where the first address is, and which one is the end.
    let (sizes, first, third) = match version {
        0 => (13, 24, 2),
        1 => (13, 28, 2),
        2 | 3 => (9, 12, 2),
        _ => return no(),
    };
    let Some(&[o, l]) = b.get(sizes..sizes + 2) else { return cut(b.len() as u64) };
    if ![o, l].iter().all(|n| matches!(n, 2 | 4 | 8)) {
        return no();
    }
    let o = usize::from(o);
    let address = |n: usize| b.get(first + n * o..first + (n + 1) * o).map(|a| a.iter().rev().fold(0u64, |v, b| v << 8 | u64::from(*b)));
    let (Some(base), Some(end), Some(_)) = (address(0), address(third), address(3)) else { return cut(b.len() as u64) };
    let checked = (first + 4 * o) as u64;
    if end == u64::MAX >> (64 - 8 * o) || end <= checked {
        return look.is(Seen { start: hit, end: None, exact: false, checked, evidence: vec!["superblock"], variant: None });
    }
    // Behind a user block, addresses count from the superblock, and the end from the start of the file.
    let block = base >= 512 && base.is_power_of_two() && end > base && hit - input.span.offset >= base;
    let start = if block { hit - base } else { hit };
    look.is(Seen { start, end: Some(start.saturating_add(end)), exact: false, checked: hit - start + checked, evidence: if block { vec!["superblock", "user-block"] } else { vec!["superblock"] }, variant: None })
}
