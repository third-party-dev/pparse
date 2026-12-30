//! The android_sparse parser plugin: a partition as fastboot gets it, without what is empty. Format notes: docs/formats/FORMAT-android_sparse.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{version, size, block_size, chunks, unset, checksum}`. Its first child is an `entry` `{index: 0, size}` with the partition, as a mapped source, and the last one is its `data`. If it was split for fastboot, the other files are given as `volumes`.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod image;

use alloc::vec;
use image::{HEAD, Head, MARK, Sparse, chunk};
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::{Disk, GIVEN};
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{judge_file, probe_head};
use pparse_sdk::{Judged, Mapping, Plugin, Probe, export_plugin};

#[derive(Default)]
struct Plug(Disk<Sparse>);

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "android_sparse",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".simg"],
                magic: vec![(0, MARK)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                tags: Some(vec![Tag::at("header", 0, MARK).required(8, Number::U16Le, Test::Range(28, 28)).required(10, Number::U16Le, Test::Range(12, 12))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["dev+android-sparse"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 256,
            takes: vec![GIVEN],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        /// Chunks that are read one by one. The rest is for the parser.
        const STEPS: u64 = 6;
        const NEAR: u64 = 4096;
        judge_file(input, |f| {
            let f = f.from(offset - input.span.offset);
            let space = f.end();
            let start = f.up_to(0, NEAR)?;
            let Some(h) = Head::parse(start) else { return Ok(Verdict::No) };
            let (mut at, mut left, mut far, mut seen) = (h.head, h.chunks, 0, start.len() as u64);
            while left > 0 && far < STEPS {
                if at + h.own + 4 > seen {
                    (far, seen) = (far + 1, at + NEAR);
                }
                match chunk(&f, &h, at, NEAR) {
                    Ok(Some((.., next))) => (at, left) = (next, left - 1),
                    Err(Miss::Cut) => break,
                    Ok(None) => return Ok(Verdict::No),
                    Err(e) => return Err(e),
                }
                if at > space {
                    break;
                }
            }
            let (length, end, more) = if at > space || at == space && left > 0 {
                (space, End::Claimed, Some("cut"))
            } else if left > 0 {
                // If it is all of the file, the parser finds the same end.
                (space, End::Open, None)
            } else {
                (at, End::Exact, Some("end"))
            };
            let mut evidence = vec!["header", "chunks"];
            evidence.extend(more);
            Ok(Verdict::Candidate(Candidate { start: offset, length, end, checked: HEAD, part: false, evidence, variant: None }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, HEAD, |b| Probe::Is(Head::parse(b).is_some()))
    }

    fn new() -> Self {
        Plug::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.0.fixed(value);
        Ok(())
    }

    const MAPS: bool = true;

    fn map<'a>(&'a mut self, offset: u64, length: u64, _note: &[u64], input: &'a Input<'a>) -> Mapping<'a> {
        self.0.map(offset, length, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_android_sparse, Plug);
