//! The F2FS parser plugin. Format notes: docs/formats/FORMAT-f2fs.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{label, uuid, block_size, size, features, devices, state, journal, free_areas, free}`. Its children are an `entry` for each name of a file, with its full path, then an `area` for what no file uses. A compressed
//! file is a mapped source over the disk: a cluster is unpacked where somebody reads it.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod inode;
mod map;
mod sb;
mod walk;

use alloc::vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::{File, judge_file, probe_head};
use pparse_sdk::{Judged, Mapping, Plugin, Probe, export_plugin};
use sb::{Cp, LENGTH, MAGIC, PLACE, Sb};
use walk::F2fs;

#[derive(Default)]
struct Plug {
    files: Files<F2fs>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "f2fs",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".f2fs"],
                magic: vec![(PLACE, MAGIC)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                // The sizes of a block and of a segment.
                tags: Some(vec![Tag::at("superblock", PLACE, MAGIC).required(16, Number::U32Le, Test::Range(12, 16)).required(20, Number::U32Le, Test::Range(9, 9))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+f2fs"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            // The inode, the disk, and a source with the blocks in their order.
            inputs: 3,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;
    const MAPS: bool = true;

    /// The tag is that of the superblock, or that of its copy if the first one is damaged. The checkpoint tells them apart, and from bytes that look like one.
    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let Some(at) = (offset - input.span.offset).checked_sub(PLACE) else { return Judged::Is(Verdict::No) };
        judge_file(input, |f: &File| {
            let Some(sb) = Sb::parse(f.up_to(at + PLACE, LENGTH)?).filter(Sb::right) else { return Ok(Verdict::No) };
            for back in [0, sb.block()] {
                let Some(start) = at.checked_sub(back) else { continue };
                let g = f.from(start);
                let mut evidence = vec!["superblock"];
                evidence.extend(sb.summed().then_some("checksum"));
                if Cp::newest(&g, &sb)?.is_none() {
                    // It can be behind the end, and then only the checksum says anything.
                    if g.end() >= (sb.cp() + 1) << sb.bits || !sb.summed() || back > 0 {
                        continue;
                    }
                } else {
                    evidence.push("checkpoint");
                }
                let cut = sb.size() > g.end();
                evidence.extend(cut.then_some("cut"));
                let (length, end) = if cut { (g.end(), End::Claimed) } else { (sb.size(), End::Exact) };
                return Ok(Verdict::Candidate(Candidate { start: offset - PLACE - back, length, end, checked: PLACE + LENGTH, part: false, evidence, variant: None }));
            }
            Ok(Verdict::No)
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, PLACE + LENGTH, |b| Probe::Is(b.get(PLACE as usize..).and_then(Sb::parse).is_some()))
    }

    fn new() -> Self {
        Plug::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.files.fixed(value);
        Ok(())
    }

    fn map<'a>(&'a mut self, offset: u64, length: u64, _note: &[u64], input: &'a Input<'a>) -> Mapping<'a> {
        self.files.map(offset, length, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.files.step(input)
    }
}

export_plugin!(pparse_plugin_v1_f2fs, Plug);
