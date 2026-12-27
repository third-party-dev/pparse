//! Is a hit of the signature an archive (spec/hunting.md, "judge")? The first 32 bytes have a checksum and say where the header at the end is, which has one, too.

use alloc::vec;
use pparse_digest::crc32;
use pparse_sdk::Judged;
use pparse_sdk::look::{Look, Seen, no, u32_le, u64_le};
use pparse_sdk::msg::Input;

use crate::START;

/// A header that is longer is not read.
const NEAR: u64 = 200 << 10;

pub fn judge(start: u64, input: &Input) -> Judged {
    let look = Look::new(input);
    let Some(b) = look.at(0) else { return look.read(&[(start, START)]) };
    let seen = |end, exact, checked, evidence| look.is(Seen { start, end, exact, checked, evidence, variant: None });
    let (Some(crc), Some(offset), Some(length), Some(behind)) = (u32_le(b, 8), u64_le(b, 12), u64_le(b, 20), u32_le(b, 28)) else {
        return if b.get(6).is_none_or(|v| *v == 0) { seen(None, false, b.len() as u64, vec!["signature", "cut"]) } else { no() };
    };
    if b[6] != 0 || crc32(&b[12..]) != crc {
        return no();
    }
    let from = start.saturating_add(START).saturating_add(offset);
    let end = from.saturating_add(length);
    if length == 0 || length > NEAR || end > look.to {
        return seen(Some(end), length == 0, START, vec!["start-header"]);
    }
    let Some(h) = look.at(1) else { return look.read(&[(start, START), (from, length)]) };
    if crc32(h) == behind { seen(Some(end), true, end - start, vec!["start-header", "end-header"]) } else { seen(Some(end), false, START, vec!["start-header", "damaged"]) }
}
