//! Is there a file system at a hit (spec/hunting.md, "judge")? The superblock says where all tables are, and the list of the table of owners leads to a block between it and the directories.

use alloc::vec;
use pparse_sdk::Judged;
use pparse_sdk::reads::Miss;
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::msg::Input;
use pparse_sdk::walk::{File, judge_file};

use crate::sb::*;

pub fn judge(hit: u64, input: &Input) -> Judged {
    let at = hit.saturating_sub(input.span.offset);
    judge_file(input, |f: &File| {
        let f = f.from(at);
        let b = f.up_to(0, 128)?;
        let mut evidence = vec!["superblock"];
        let (size, version) = match (Sb::parse(b), Old::parse(b)) {
            (Some(s), _) => {
                if s.size <= f.end() {
                    let p = match f.get(s.id_table, 8) {
                        Err(Miss::Cut) => return Ok(Verdict::No),
                        p => n64(p?, 0),
                    };
                    if !(s.dir_table..s.id_table).contains(&p) {
                        return Ok(Verdict::No);
                    }
                    evidence.push("tables");
                }
                (s.size, None)
            }
            (_, Some(o)) => (o.size, Some(["1", "2", "3"][o.major as usize - 1])),
            _ => return Ok(Verdict::No),
        };
        let cut = size > f.end();
        evidence.extend(cut.then_some("cut"));
        let end = if cut { End::Claimed } else { End::Exact };
        Ok(Verdict::Candidate(Candidate { start: hit, length: size.min(f.end()), end, checked: LENGTH, part: false, evidence, variant: version.map(Into::into) }))
    })
}
