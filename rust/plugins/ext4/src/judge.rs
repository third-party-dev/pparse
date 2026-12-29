//! Is there a file system at a hit (spec/hunting.md, "judge")? The mark is two bytes in a superblock, of which there are copies. The first group's descriptor and the inode of the root directory tell the first one from them.

use alloc::vec;
use pparse_sdk::Judged;
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::msg::*;

use crate::sb::{AT, LENGTH, Sb, n16, n32};

pub fn judge(hit: u64, input: &Input) -> Judged {
    let span = input.span;
    let no = Judged::Is(Verdict::No);
    let Some(start) = hit.checked_sub(AT + 0x38).filter(|s| *s >= span.offset) else { return no };
    let space = span.offset.saturating_add(span.length).saturating_sub(start);
    let window = |id| input.windows.iter().find(|w| w.request == id).map(|w| w.data);
    let ask = |id, at: u64, n: u64| (id, Range { source: span.source, offset: start + at.min(space), length: n.min(space - at.min(space)) });
    let head = ask(1, AT, LENGTH);
    let Some(b) = window(1) else { return Judged::Read(vec![head]) };
    let Some(sb) = Sb::parse(b, u64::from(n32(b, 0x18) == 0)).filter(|s| s.group() == 0) else { return no };
    let cut = sb.size() > space;
    let is = |evidence, checked| {
        let end = if cut { End::Claimed } else { End::Exact };
        Judged::Is(Verdict::Candidate(Candidate { start, length: sb.size().min(space), end, checked, part: false, evidence, variant: Some(sb.variant().into()) }))
    };
    let mut evidence = vec!["superblock"];
    if sb.checksums() {
        evidence.push(if sb.right() { "checksum" } else { "damaged" });
    }
    if sb.is_journal() {
        return is(evidence, LENGTH);
    }
    let Some(g) = window(2) else { return Judged::Read(vec![head, ask(2, (sb.home + 1) * sb.block, 32)]) };
    let table = n32(g, 8) * sb.block;
    // The second inode.
    let inode = table + sb.inode_size();
    if g.len() < 32 || inode >= space {
        evidence.push("cut");
        return if cut { is(evidence, LENGTH) } else { no };
    }
    let Some(i) = window(3) else { return Judged::Read(vec![head, ask(2, (sb.home + 1) * sb.block, 32), ask(3, inode, 128)]) };
    if n16(i, 0) >> 12 != 4 || n16(i, 0x1a) < 2 {
        return no;
    }
    evidence.push(if cut { "cut" } else { "root" });
    is(evidence, LENGTH)
}
