//! The ubifs parser plugin: the file system of Linux for flash chips, in a volume of UBI or as an image by itself. Format notes: docs/formats/FORMAT-ubifs.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{version, uuid, compression, block_size, erase_size, size, features, state, journal}`. Its children are an `entry` for each name of a file, with its full path. What was written after the index comes from the journal. If the
//! index is damaged, all nodes are read, and the newest ones count.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod index;
mod node;
mod walk;

use alloc::vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::{File, judge_file, probe_head};
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use node::{MARK, MASTER, SB, Sb, right};
use walk::Ubifs;

#[derive(Default)]
struct Plug {
    files: Files<Ubifs>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "ubifs",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".ubifs"],
                magic: vec![(0, MARK)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                // The kind of the node, and its length.
                tags: Some(vec![Tag::at("superblock", 0, MARK).required(16, Number::U32Le, Test::Range(4096, 4096)).required(20, Number::U8, Test::Range(6, 6))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+ubifs"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let at = offset - input.span.offset;
        judge_file(input, |f: &File| {
            let f = f.from(at);
            let b = f.up_to(0, Sb::LENGTH)?;
            let Some(sb) = Sb::parse(b).filter(|_| right(b, SB)) else { return Ok(Verdict::No) };
            let mut evidence = vec!["superblock", "checksum"];
            let cut = sb.size() > f.end();
            // One of the next two blocks begins with a master node. On a chip with UBI, they are elsewhere.
            let (a, b) = (f.up_to(sb.erase, 512), f.up_to(2 * sb.erase, 512));
            if right(a?, MASTER) || right(b?, MASTER) {
                evidence.push("master");
            } else if 3 * sb.erase <= f.end() {
                return Ok(Verdict::No);
            }
            evidence.extend(cut.then_some("cut"));
            let (length, end) = if cut { (f.end(), End::Claimed) } else { (sb.size(), End::Exact) };
            Ok(Verdict::Candidate(Candidate { start: offset, length, end, checked: Sb::LENGTH, part: false, evidence, variant: None }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, Sb::LENGTH, |b| Probe::Is(Sb::parse(b).is_some()))
    }

    fn new() -> Self {
        Plug::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.files.fixed(value);
        Ok(())
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.files.step(input)
    }
}

export_plugin!(pparse_plugin_v1_ubifs, Plug);
